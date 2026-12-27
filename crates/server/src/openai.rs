//! Translate the OpenAI chat protocol at the edge. The operation registry still owns the work.

use crate::devices::connections::{self, ConnectionGuard};
use crate::{Admitted, App, guard, teammates, tls};
use axum::extract::{DefaultBodyLimit, Extension, State, rejection::JsonRejection};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chausar_kernel::people::agents::AgentLevel;
use chausar_kernel::{Actor, Code, Ctx, Error, Event as EngineEvent, Kernel, Role};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

pub const MODEL_CHAT_PREFIX: &str = "model-client:";
/// Installed by the agents module. A chat response owns one turn, and its records cannot
/// start workflows just because a model client wrote a message or a reply changed state.
pub struct ModelClientWork {
    pub stop: fn(&Kernel, &str),
    pub owns_event: fn(&Kernel, &EngineEvent) -> chausar_kernel::Result<bool>,
}

mod completion;

#[derive(Clone)]
struct Api {
    app: App,
    loopback_listener: bool,
}

pub(crate) fn routes(app: App, loopback_listener: bool) -> Router {
    Router::new()
        .route("/v1/models", get(models))
        .route("/v1/chat/completions", post(complete))
        .route("/api/v1/models", get(models))
        .route("/api/v1/chat/completions", post(complete))
        .layer(DefaultBodyLimit::max(1024 * 1024))
        .layer(axum::middleware::map_response(|mut r: Response| async move {
            r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            r
        }))
        .with_state(Api { app, loopback_listener })
}

struct Failure(StatusCode, &'static str, &'static str);
type Answer<T> = Result<T, Failure>;

impl Failure {
    fn body(&self) -> Value {
        json!({"error":{"message":self.2,"type":self.1,"param":null,"code":null}})
    }
    fn auth() -> Self {
        Self(StatusCode::UNAUTHORIZED, "authentication_error", "Use a connected device credential.")
    }
    fn model() -> Self {
        Self(StatusCode::NOT_FOUND, "not_found_error", "That model is unavailable.")
    }
    fn input(message: &'static str) -> Self {
        Self(StatusCode::BAD_REQUEST, "invalid_request_error", message)
    }
    fn unavailable() -> Self {
        Self(StatusCode::BAD_GATEWAY, "api_error", "The bot could not finish this reply.")
    }
    fn timeout() -> Self {
        Self(StatusCode::GATEWAY_TIMEOUT, "api_error", "The bot did not answer in time.")
    }
}

impl From<Error> for Failure {
    fn from(e: Error) -> Self {
        // Provider, operation and parsing errors can contain private data.
        match e.code {
            Code::AuthRequired => Self::auth(),
            Code::NotFound => Self::model(),
            Code::InvalidInput => Self::input("Check the model and the final user message."),
            Code::Denied | Code::ApprovalRequired | Code::BudgetExceeded => {
                Self(StatusCode::FORBIDDEN, "permission_error", "This credential cannot send this message.")
            }
            Code::Conflict | Code::NotAllowedNow => Self(
                StatusCode::CONFLICT,
                "invalid_request_error",
                "This bot conversation is busy or paused.",
            ),
            Code::RateLimited => Self(StatusCode::TOO_MANY_REQUESTS, "rate_limit_error", "Try again later."),
            Code::Timeout => Self::timeout(),
            _ => Self::unavailable(),
        }
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        (self.0, Json(self.body())).into_response()
    }
}

struct Caller {
    k: Kernel,
    actor: Actor,
    device: Option<String>,
    connection: Option<ConnectionGuard>,
}

impl Caller {
    fn open(api: &Api, headers: &HeaderMap, local: bool, tls: bool) -> Answer<Self> {
        if headers.contains_key("x-chausar-relay") || guard::panel(headers) || (!local && !tls) {
            return Err(Failure::auth());
        }
        let k = api.app.k.clone();
        let admit = || api.app.admitted(headers).map_err(|_| Failure::auth());
        let Admitted { actor, device } = admit()?;
        match (&actor, &device) {
            (Actor::Owner, None) if local && api.loopback_listener => {}
            (Actor::Person { device_id, .. }, Some(id)) if device_id == id => {}
            _ => return Err(Failure::auth()),
        }
        let connection = device.as_deref().map(|d| connections::track(&k, d)).transpose()?;
        // Recheck after registering, so neither revoke nor a concurrent role change can slip by.
        let current = admit()?;
        if current.actor != actor || current.device != device {
            return Err(Failure::auth());
        }
        let caller = Self { k, actor, device, connection };
        caller.current()?;
        Ok(caller)
    }

    fn current(&self) -> Answer<()> {
        if self.connection.as_ref().is_some_and(ConnectionGuard::is_cancelled) {
            return Err(Failure::auth());
        }
        Ok(())
    }

    fn ctx(&self, ws: Option<&str>) -> Ctx {
        self.k.ctx(self.actor.clone(), ws).with_paired(self.device.is_some()).with_remote_origin(true)
    }

    async fn call<T: DeserializeOwned>(&self, c: &Ctx, name: &str, input: Value) -> Answer<T> {
        self.current()?;
        let result = match &self.connection {
            Some(connection) => tokio::select! {
                biased;
                _ = connection.cancelled() => return Err(Failure::auth()),
                result = c.call(name, input) => result,
            },
            None => c.call(name, input).await,
        };
        self.current()?;
        serde_json::from_value(result?).map_err(|_| Failure::unavailable())
    }

    async fn bots(&self, headers: &HeaderMap) -> Answer<Vec<Bot>> {
        #[derive(Deserialize)]
        struct Workspace {
            id: String,
        }
        let chosen = headers
            .get("x-chausar-workspace")
            .map(|h| h.to_str().map_err(|_| Failure::input("Choose a valid workspace.")))
            .transpose()?;
        let spaces: Vec<Workspace> = self.call(&self.ctx(None), "workspaces.list", json!({})).await?;
        if chosen.is_some_and(|ws| !spaces.iter().any(|w| w.id == ws)) {
            return Err(Failure::model());
        }
        if matches!(self.actor, Actor::Person { role: Role::Viewer, .. }) {
            return Ok(vec![]);
        }
        let mut bots = Vec::new();
        for ws in spaces.iter().filter(|w| chosen.is_none_or(|ws| w.id == ws)) {
            let ctx = self.ctx(Some(&ws.id));
            let list: Vec<Bot> = self.call(&ctx, "agents.list", json!({})).await?;
            let scope = self.k.agent_scope(&self.actor, Some(&ws.id))?;
            bots.extend(list.into_iter().filter(|b| {
                b.workspace_id == ws.id
                    && b.state == "active"
                    && scope.as_ref().is_none_or(|s| s.level(&b.id) >= AgentLevel::Chat)
            }));
        }
        self.current()?;
        Ok(bots)
    }

    fn check_turn(&self, bot: &Bot) -> Answer<()> {
        self.current()?;
        if let Some(device) = &self.device {
            let allowed = self.k.db().read(|db| {
                Ok(teammates::member_can_write(db, device, &bot.workspace_id)?
                    && self
                        .k
                        .scope_in(db, device, &bot.workspace_id)?
                        .is_none_or(|s| s.level(&bot.id) >= AgentLevel::Chat))
            })?;
            if !allowed {
                return Err(Failure::auth());
            }
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct Bot {
    id: String,
    name: String,
    workspace_id: String,
    state: String,
}

async fn models(
    State(api): State<Api>,
    local: Option<Extension<guard::DirectHost>>,
    tls: Option<Extension<axum::extract::ConnectInfo<tls::Peer>>>,
    headers: HeaderMap,
) -> Answer<Json<Value>> {
    let caller = Caller::open(&api, &headers, local.is_some(), tls.is_some())?;
    let bots = caller.bots(&headers).await?;
    let data: Vec<_> = bots
        .iter()
        .map(|bot| {
            json!({
                "id":bot.id,"object":"model","created":0,"owned_by":"chausar","name":bot.name,
            })
        })
        .collect();
    caller.current()?;
    Ok(Json(json!({"object":"list","data":data})))
}

#[derive(Deserialize)]
struct Request {
    model: String,
    messages: Vec<Message>,
    stream: Option<bool>,
}

#[derive(Deserialize)]
struct Message {
    role: String,
    content: Option<Value>,
}

impl Request {
    fn text(&self) -> Answer<String> {
        let content = self.messages.last().filter(|m| m.role == "user").and_then(|m| m.content.as_ref());
        let text = match content {
            Some(Value::String(text)) => text.clone(),
            Some(Value::Array(parts)) => parts
                .iter()
                .filter(|p| p["type"] == "text")
                .filter_map(|p| p["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            _ => String::new(),
        };
        let text = text.trim();
        if text.is_empty() || text.len() > 400_000 || self.messages.len() > 1000 {
            return Err(Failure::input("End the request with a user message containing text."));
        }
        Ok(text.to_owned())
    }
}

async fn complete(
    State(api): State<Api>,
    local: Option<Extension<guard::DirectHost>>,
    tls: Option<Extension<axum::extract::ConnectInfo<tls::Peer>>>,
    headers: HeaderMap,
    body: Result<Json<Value>, JsonRejection>,
) -> Answer<Response> {
    let caller = Caller::open(&api, &headers, local.is_some(), tls.is_some())?;
    if matches!(caller.actor, Actor::Person { role: Role::Viewer, .. }) {
        return Err(Failure(
            StatusCode::FORBIDDEN,
            "permission_error",
            "This credential cannot send messages.",
        ));
    }
    let Json(body) = body.map_err(|e| {
        if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
            Failure(e.status(), "invalid_request_error", "This request is too large.")
        } else {
            Failure::input("Send a model and messages in JSON.")
        }
    })?;
    let invalid = || Failure::input("Send a model and messages in JSON.");
    if !body.is_object() || body["messages"].as_array().is_none_or(|m| m.iter().any(|v| !v.is_object())) {
        return Err(invalid());
    }
    let request: Request = serde_json::from_value(body).map_err(|_| invalid())?;
    let model = request.model.trim();
    if model.is_empty() || model.len() > 200 {
        return Err(Failure::input("Choose a model."));
    }
    let text = request.text()?;
    let bots = caller.bots(&headers).await?;
    let bot = if let Some(found) = bots.iter().position(|bot| bot.id == model) {
        bots.into_iter().nth(found).ok_or_else(Failure::model)?
    } else {
        let mut named = bots.into_iter().filter(|bot| bot.name == model);
        let found = named.next().ok_or_else(Failure::model)?;
        if named.next().is_some() {
            return Err(Failure::input("More than one bot has that name. Use its model ID."));
        }
        found
    };
    completion::begin(caller, bot, text, request.stream == Some(true)).await
}
