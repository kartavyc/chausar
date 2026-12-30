//! Translate the OpenAI chat protocol at the edge. The operation registry still owns the work.

use crate::devices::connections::{self, ConnectionGuard};
use crate::devices::key_requests;
use crate::devices::model_keys::{Audience, Credential};
use crate::guard;
use axum::extract::{DefaultBodyLimit, Extension, State, rejection::JsonRejection};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chausar_kernel::people::agents::AgentLevel;
use chausar_kernel::rusqlite::Connection;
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
    k: Kernel,
    loopback_listener: bool,
}

pub(crate) fn routes(k: Kernel, loopback_listener: bool) -> Router {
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
        .with_state(Api { k, loopback_listener })
}

/// Status, error type, message and, when the wait is known, `Retry-After`.
struct Failure(StatusCode, &'static str, &'static str, Option<HeaderValue>);
type Answer<T> = Result<T, Failure>;

impl Failure {
    fn body(&self) -> Value {
        json!({"error":{"message":self.2,"type":self.1,"param":null,"code":null}})
    }
    fn auth() -> Self {
        Self(StatusCode::UNAUTHORIZED, "authentication_error", "Use a model client key.", None)
    }
    fn model() -> Self {
        Self(StatusCode::NOT_FOUND, "not_found_error", "That model is unavailable.", None)
    }
    fn input(message: &'static str) -> Self {
        Self(StatusCode::BAD_REQUEST, "invalid_request_error", message, None)
    }
    fn unavailable() -> Self {
        Self(StatusCode::BAD_GATEWAY, "api_error", "The bot could not finish this reply.", None)
    }
    fn timeout() -> Self {
        Self(StatusCode::GATEWAY_TIMEOUT, "api_error", "The bot did not answer in time.", None)
    }
}

impl From<Error> for Failure {
    fn from(e: Error) -> Self {
        let retry = key_requests::retry_after(&e);
        // Provider, operation and parsing errors can contain private data.
        match e.code {
            Code::AuthRequired => Self::auth(),
            Code::NotFound => Self::model(),
            Code::InvalidInput => Self::input("Check the model and the final user message."),
            Code::Denied | Code::ApprovalRequired | Code::BudgetExceeded => Self(
                StatusCode::FORBIDDEN,
                "permission_error",
                "This credential cannot send this message.",
                None,
            ),
            Code::Conflict | Code::NotAllowedNow => Self(
                StatusCode::CONFLICT,
                "invalid_request_error",
                "This bot conversation is busy or paused.",
                None,
            ),
            Code::RateLimited => {
                Self(StatusCode::TOO_MANY_REQUESTS, "rate_limit_error", "Try again later.", retry)
            }
            Code::Timeout => Self::timeout(),
            _ => Self::unavailable(),
        }
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let mut response = (self.0, Json(self.body())).into_response();
        if let Some(wait) = self.3 {
            response.headers_mut().insert(header::RETRY_AFTER, wait);
        }
        response
    }
}

struct Caller {
    k: Kernel,
    key: Credential,
    device_connection: ConnectionGuard,
    key_connection: ConnectionGuard,
}

impl Caller {
    fn open(api: &Api, headers: &HeaderMap, local: bool) -> Answer<Self> {
        if !local
            || !api.loopback_listener
            || headers.contains_key("x-chausar-relay")
            || guard::panel(headers)
        {
            return Err(Failure::auth());
        }
        let token = headers
            .get(header::AUTHORIZATION)
            .and_then(|header| header.to_str().ok())
            .and_then(|header| header.strip_prefix("Bearer "))
            .ok_or_else(Failure::auth)?;
        let k = api.k.clone();
        let key = Credential::admit(&k, token, Audience::Model)?.ok_or_else(Failure::auth)?;
        let device_connection = connections::track(&k, &key.device_id)?;
        let key_connection = connections::watch(&k, &key.id)?;
        // A revoke can commit before the request registers its cancellation handles.
        let caller = Self { k, key, device_connection, key_connection };
        caller.current()?;
        Ok(caller)
    }

    fn current(&self) -> Answer<()> {
        if self.device_connection.is_cancelled()
            || self.key_connection.is_cancelled()
            || !self.k.db().read(|db| self.key.current(db))?
        {
            return Err(Failure::auth());
        }
        Ok(())
    }

    async fn cancelled(&self) {
        tokio::select! {
            _ = self.device_connection.cancelled() => {},
            _ = self.key_connection.cancelled() => {},
        }
    }

    fn ctx(&self) -> Ctx {
        let actor = Actor::Person { device_id: self.key.device_id.clone(), role: Role::Member };
        self.k.ctx(actor, Some(&self.key.workspace_id)).with_paired(true).with_remote_origin(true)
    }

    fn turn_ctx(&self, bot: &Bot, request: String) -> Ctx {
        let k = self.k.clone();
        let key = self.key.clone();
        let bot = bot.id.clone();
        self.ctx().with_model_request(request).with_write_check(move |db| check_bot(&k, &key, db, &bot))
    }

    async fn call<T: DeserializeOwned>(&self, c: &Ctx, name: &str, input: Value) -> Answer<T> {
        self.current()?;
        let result = tokio::select! {
            biased;
            _ = self.cancelled() => return Err(Failure::auth()),
            result = c.call(name, input) => result,
        };
        self.current()?;
        serde_json::from_value(result?).map_err(|_| Failure::unavailable())
    }

    async fn bots(&self, headers: &HeaderMap) -> Answer<Vec<Bot>> {
        let ws = &self.key.workspace_id;
        let chosen = headers
            .get("x-chausar-workspace")
            .map(|h| h.to_str().map_err(|_| Failure::input("Choose a valid workspace.")))
            .transpose()?;
        if chosen.is_some_and(|chosen| chosen != ws) {
            return Err(Failure::model());
        }
        let ctx = self.ctx();
        let mut bots: Vec<Bot> = self.call(&ctx, "agents.list", json!({})).await?;
        let scope = self.k.agent_scope(&ctx.actor, Some(ws))?;
        let scripts = self.k.db().read(crate::script_access::Policy::read)?;
        bots.retain(|bot| {
            bot.workspace_id == *ws
                && bot.state == "active"
                && self.key.bot_ids.contains(&bot.id)
                && scripts.enabled(&bot.id)
                && scope.as_ref().is_none_or(|s| s.level(&bot.id) >= AgentLevel::Chat)
        });
        self.current()?;
        Ok(bots)
    }

    fn check_turn(&self, bot: &Bot) -> Answer<()> {
        if self.device_connection.is_cancelled() || self.key_connection.is_cancelled() {
            return Err(Failure::auth());
        }
        self.k.db().read(|db| check_bot(&self.k, &self.key, db, &bot.id))?;
        Ok(())
    }
}

fn check_bot(k: &Kernel, key: &Credential, db: &Connection, bot: &str) -> chausar_kernel::Result<()> {
    if !key.current(db)? || !key.permits_bot(k, db, bot)? {
        return Err(Error::new(Code::AuthRequired, "Use a model client key."));
    }
    Ok(())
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
    headers: HeaderMap,
) -> Answer<Json<Value>> {
    let caller = Caller::open(&api, &headers, local.is_some())?;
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
    headers: HeaderMap,
    body: Result<Json<Value>, JsonRejection>,
) -> Answer<Response> {
    let caller = Caller::open(&api, &headers, local.is_some())?;
    let Json(body) = body.map_err(|e| {
        if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
            Failure(e.status(), "invalid_request_error", "This request is too large.", None)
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
