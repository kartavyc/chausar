//! A task ID is the run ID returned by submit_task. Only its issuing key may follow it.
//! Never relay raw engine events, provider errors, approvals or other chat participants.
use super::{
    Client, Credential, MCP_REQUEST_PREFIX, Run, Submitted, auth, callback, task_agent, unavailable,
};
use crate::{
    MODEL_CHAT_PREFIX,
    devices::{Sessions, hash},
    guard::DirectHost,
};
use axum::extract::{FromRequestParts, Path, rejection::JsonRejection};
use axum::http::{StatusCode, header, request::Parts};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Code, Error, Kernel, Result};
use futures::stream;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{convert::Infallible, time::Duration};

pub(in crate::mcp_client) fn routes() -> Router<Kernel> {
    Router::new()
        .route("/api/v1/tasks", post(create))
        .route("/api/v1/tasks/{id}", get(read))
        .route("/api/v1/tasks/{id}/events", get(events))
        .route("/api/v1/tasks/{id}/messages", post(message))
}

fn failure(e: Error) -> Response {
    let status = match e.code {
        Code::AuthRequired => {
            return (
                StatusCode::UNAUTHORIZED,
                [(header::WWW_AUTHENTICATE, "Bearer realm=\"chausar-mcp\"")],
                Json(json!({"error":{"code":"auth_required"}})),
            )
                .into_response();
        }
        Code::NotFound | Code::Denied => return StatusCode::NOT_FOUND.into_response(),
        Code::InvalidInput => StatusCode::BAD_REQUEST,
        Code::RateLimited => StatusCode::TOO_MANY_REQUESTS,
        Code::Conflict | Code::NotAllowedNow => StatusCode::CONFLICT,
        _ => StatusCode::SERVICE_UNAVAILABLE,
    };
    (status, Json(json!({"error":{"code":e.code}}))).into_response()
}

impl FromRequestParts<Kernel> for Client {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, k: &Kernel) -> std::result::Result<Self, Response> {
        let headers = &parts.headers;
        if headers.contains_key(header::ORIGIN) {
            return Err(StatusCode::FORBIDDEN.into_response());
        }
        if parts.extensions.get::<DirectHost>().is_none()
            || headers.contains_key("x-chausar-relay")
            || headers.get_all(header::AUTHORIZATION).iter().count() != 1
        {
            return Err(failure(auth()));
        }
        let client = Self::open(k.clone(), headers).map_err(failure)?;
        if headers.get_all("x-chausar-workspace").iter().any(|ws| ws != client.key.workspace_id.as_str()) {
            return Err(failure(unavailable()));
        }
        Ok(client)
    }
}

pub(super) struct Snapshot {
    pub(super) run: Run,
    pub(super) question: Option<Value>,
    pub(super) view: Value,
}

fn stale() -> Error {
    Error::conflict("This question is closed.")
}

impl Client {
    pub(super) async fn snapshot(&self, id: &str) -> Result<Snapshot> {
        let run = self.run(id).await?;
        let mut question = None;
        let mut output = String::new();
        let status = match run.state.as_str() {
            "done" => {
                output = run.result.clone().unwrap_or_default();
                "completed"
            }
            "failed" => "failed",
            "stopped" => "cancelled",
            "over_budget" => "needs_input",
            _ => {
                let messages: Vec<Value> = self
                    .call(
                        &self.ctx(),
                        "messages.list",
                        json!({"conversation_id":run.conversation_id,"limit":500}),
                    )
                    .await?;
                for m in messages.iter().rev().filter(|m| {
                    m["run_id"] == id
                        && m["sender"]["kind"] == "agent"
                        && m["sender"]["agent_id"] == run.agent_id
                }) {
                    for part in m["parts"].as_array().into_iter().flatten() {
                        if part["type"] == "text"
                            && let Some(text) = part["text"].as_str()
                        {
                            if !output.is_empty() {
                                output.push_str("\n\n");
                            }
                            output.push_str(text);
                        }
                        // Only ordinary question cards are answerable. A plan, secure handoff
                        // or approval must still be handled in the app.
                        if part["type"] == "question"
                            && part["answer"].is_null()
                            && part["gone"].is_null()
                            && let Some(q) = part["id"].as_str().filter(|id| id.starts_with("qst_"))
                            && run.waiting.iter().any(|w| {
                                w["kind"] == "owner"
                                    && w["key"] == format!("question:{q}")
                                    && w["until"].as_i64().is_none_or(|t| t > self.k.now())
                            })
                        {
                            question = Some(part.clone());
                        }
                    }
                }
                if run.state == "blocked"
                    || question.is_some()
                    || run.waiting.iter().any(|w| matches!(w["kind"].as_str(), Some("owner" | "approval")))
                {
                    "needs_input"
                } else {
                    "working"
                }
            }
        };
        let timestamp = |ms| chrono::DateTime::from_timestamp_millis(ms).map(|t| t.to_rfc3339());
        let mut view = json!({
            "id":id, "object":"task", "bot_id":run.agent_id, "status":status, "output":output,
            "question":question.as_ref().map(|q| &q["text"]),
            "error":(status == "failed").then_some("task_failed"),
            "created_at":timestamp(run.created_at), "updated_at":timestamp(run.updated_at),
        });
        if let Some(q) = &question {
            view["options"] = q["options"].clone();
            view["multiple"] = q["multiple"].clone();
        }
        // One reviewed revision authorizes at most one reply, even with a stationary clock.
        // A question can stream before the provider finishes its turn. Settling into
        // waiting does not replace the card the client just reviewed.
        let revision = if let Some(q) = &question {
            hash(&json!([self.key.id, run.workspace_id, id, run.agent_id, run.turn, q]).to_string())
        } else {
            hash(&json!([self.key.id, run.workspace_id, run.state, run.turn, question, view]).to_string())
        };
        view["revision"] = json!(revision);
        self.check(&run)?;
        Ok(Snapshot { run, question, view })
    }

    fn check(&self, run: &Run) -> Result<()> {
        self.current()?;
        if self.k.db().read(|db| task_agent(&self.k, db, &self.key, &run.id))? != run.agent_id {
            return Err(unavailable());
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    bot: String,
    input: String,
    callback_url: Option<String>,
    #[serde(default)]
    allow_questions: bool,
}

async fn create(client: Client, body: Result<Json<Create>, JsonRejection>) -> Response {
    let input = match body {
        Ok(Json(i))
            if i.bot.starts_with("agt_")
                && i.bot.len() <= 104
                && !i.input.trim().is_empty()
                && i.input.len() <= 400_000 =>
        {
            i
        }
        Ok(_) => return StatusCode::BAD_REQUEST.into_response(),
        Err(e) => return e.status().into_response(),
    };
    let result = async {
        let grant = match input.callback_url {
            Some(url) => Some(callback::authorize(&client, &input.bot, &url).await?),
            None => None,
        };
        let sent = client.start(input.bot, input.input, grant.clone(), input.allow_questions).await?;
        let mut task = client.snapshot(&sent.run_id).await?.view;
        if let Some(id) = grant {
            let secret = callback::secret(&client, &id)?;
            task["callback_secret"] = json!(secret.expose());
        }
        client.current()?;
        Ok(task)
    }
    .await;
    match result {
        Ok(view) => (StatusCode::CREATED, Json(view)).into_response(),
        Err(e) => failure(e),
    }
}

async fn read(client: Client, Path(id): Path<String>) -> Response {
    match client.snapshot(&id).await {
        Ok(task) => Json(task.view).into_response(),
        Err(e) => failure(e),
    }
}

async fn events(client: Client, Path(id): Path<String>) -> Response {
    // Subscribe before reading. Events only wake a scoped reread, including after lag.
    let changes = client.k.db().watch();
    let first = match client.snapshot(&id).await {
        Ok(task) => task,
        Err(e) => return failure(e),
    };
    if first.view["status"] == "working"
        && client.k.ext::<Sessions>().is_some_and(|s| s.count(&client.key.id) > 20)
    {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    }
    let stream = stream::unfold(Some((client, first, changes, false)), |state| async move {
        let (client, mut task, mut changes, sent) = state?;
        let stopping = client.k.stopping();
        let next = async {
            if sent {
                let mut refresh = tokio::time::Instant::now() + Duration::from_secs(3);
                loop {
                    tokio::select! {
                        biased;
                        _ = client.member.cancelled() => return Err(auth()),
                        _ = client.grant.cancelled() => return Err(auth()),
                        _ = stopping.cancelled() => return Err(unavailable()),
                        _ = tokio::time::sleep_until(refresh) => {},
                        event = changes.recv() => match event {
                            Ok(e) if e.entity_id != task.run.id
                                && e.data["conversation_id"] != task.run.conversation_id
                                && e.entity_id != client.key.device_id => continue,
                            Err(tokio::sync::broadcast::error::RecvError::Closed) => return Err(unavailable()),
                            _ => {}
                        }
                    }
                    refresh = tokio::time::Instant::now() + Duration::from_secs(3);
                    let changed = client.snapshot(&task.run.id).await?;
                    if changed.view != task.view {
                        task = changed;
                        break;
                    }
                }
            }
            client.check(&task.run)
        }
        .await;
        if next.is_err() {
            let event = Event::default().event("error").data(r#"{"error":{"code":"unavailable"}}"#);
            return Some((Ok::<_, Infallible>(event), None));
        }
        let event = Event::default().event("task").data(task.view.to_string());
        let more = task.view["status"] == "working";
        Some((Ok(event), more.then_some((client, task, changes, true))))
    });
    Sse::new(stream).keep_alive(KeepAlive::default()).into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    input: String,
    revision: String,
}

impl Snapshot {
    // This runs inside the same transaction as messages.answer or messages.send.
    pub(super) fn verify(&self, k: &Kernel, db: &Connection, key: &Credential) -> Result<()> {
        let run = &self.run;
        if task_agent(k, db, key, &run.id)? != run.agent_id {
            return Err(unavailable());
        }
        if !db.prepare_cached(
            "SELECT 1 FROM runs r JOIN conversations c ON c.id=r.conversation_id AND c.workspace_id=r.workspace_id
             WHERE r.id=? AND r.conversation_id=? AND r.state=? AND r.turn=? AND r.updated_at=?
             AND r.result IS ? AND r.actor=? AND c.state='open'"
        )?.exists(params![run.id,run.conversation_id,run.state,run.turn,run.updated_at,run.result,
            serde_json::to_string(&run.actor)?])? {
            return Err(stale());
        }
        if let Some(q) = &self.question {
            let body: Option<String> = db.query_row(
                "SELECT p.body FROM run_waits w JOIN messages m ON m.run_id=w.run_id AND m.workspace_id=w.workspace_id
                 JOIN message_parts p ON p.message_id=m.id AND w.key='question:'||p.item
                 WHERE w.run_id=? AND w.workspace_id=? AND w.state='open' AND w.kind='owner'
                 AND m.conversation_id=? AND m.sender='agent' AND m.agent_id=? AND p.item=?
                 AND (w.until IS NULL OR w.until>?)",
                params![run.id,run.workspace_id,run.conversation_id,run.agent_id,q["id"].as_str(),k.now()],
                |r| r.get(0)
            ).optional()?;
            if serde_json::from_str::<Value>(&body.ok_or_else(stale)?)? != *q {
                return Err(stale());
            }
        }
        Ok(())
    }
}

impl Client {
    async fn reply(&self, id: &str, reply: Reply) -> Result<String> {
        let reviewed = self.snapshot(id).await?;
        if reviewed.view["revision"] != reply.revision {
            return Err(stale());
        }
        let (k, key) = (self.k.clone(), self.key.clone());
        let question = reviewed.question.as_ref().map(|q| q["id"].clone());
        let ctx = self.ctx();
        if let Some(question) = question {
            let ctx = ctx.with_write_check(move |db| reviewed.verify(&k, db, &key));
            self.call::<Value>(&ctx, "messages.answer", json!({"id":question,"answer":reply.input})).await?;
            return Ok(id.to_owned());
        }
        if !matches!(reviewed.run.state.as_str(), "done" | "stopped" | "failed") {
            return Err(stale());
        }

        // MCP transcripts are single-run. Carry only the reviewed reply into a fresh,
        // text-only turn. The model-client transport marks the entire input as outside text.
        let text = json!({"previous_output":reviewed.view["output"],"follow_up":reply.input}).to_string();
        let agent = reviewed.run.agent_id.clone();
        let prefix = format!("{MCP_REQUEST_PREFIX}{}:follow:{}:", key.id, reply.revision);
        let mut request = format!("{prefix}{}", hash(&text));
        // Retain the original authorization identity even if the owner withdrew it.
        // The retry key stays stable and a new enrollment cannot inherit old work.
        if let Some(grant) = self.k.db().read(|db| callback::binding(db, &key.workspace_id, id))? {
            callback::bind(&mut request, &grant);
        }
        let pattern = format!("{MODEL_CHAT_PREFIX}{prefix}*");
        let ctx = ctx.with_model_request(request.clone()).with_write_check(move |db| {
            reviewed.verify(&k, db, &key)?;
            if db
                .prepare_cached("SELECT 1 FROM runs WHERE workspace_id=? AND key GLOB ?")?
                .exists(params![key.workspace_id, pattern])?
            {
                return Err(stale());
            }
            Ok(())
        });
        let sent = self.call::<Submitted>(&ctx, "messages.send", json!({"to":[agent],"text":text})).await;
        match sent {
            Ok(sent) => Ok(sent.run_id),
            // After a lost response the same delivery resolves to its original run.
            Err(e) if e.code == Code::Conflict => self.k.db().read(|db| {
                task_agent(&self.k, db, &self.key, id)?;
                db.query_row(
                    "SELECT id FROM runs WHERE workspace_id=? AND key=?",
                    params![self.key.workspace_id, format!("{MODEL_CHAT_PREFIX}{request}")],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or(e)
            }),
            Err(e) => Err(e),
        }
    }
}

async fn message(
    client: Client,
    Path(id): Path<String>,
    body: Result<Json<Reply>, JsonRejection>,
) -> Response {
    let reply = match body {
        Ok(Json(r)) if !r.input.trim().is_empty() && r.input.len() <= 400_000 => r,
        Ok(_) => return StatusCode::BAD_REQUEST.into_response(),
        Err(e) => return e.status().into_response(),
    };
    let result = async {
        let target = client.reply(&id, reply).await?;
        client.snapshot(&target).await
    }
    .await;
    match result {
        Ok(task) => (StatusCode::CREATED, Json(task.view)).into_response(),
        Err(e) => failure(e),
    }
}
