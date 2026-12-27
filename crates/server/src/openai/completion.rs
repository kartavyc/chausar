//! One HTTP response owns one model turn and stops it when the client goes away.

use super::{Answer, Bot, Caller, Failure, ModelClientWork};
use crate::teammates;
use axum::Json;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use chausar_kernel::{Code, Ctx, Error, Kernel, new_id};
use futures::stream;
use serde::Deserialize;
use serde_json::{Value, json};
use std::convert::Infallible;
use std::time::Duration;
use tokio::time::Instant;

const WAIT: Duration = Duration::from_secs(15 * 60);
const POLL: Duration = Duration::from_millis(250);

struct StopOnDrop {
    k: Kernel,
    request: String,
    armed: bool,
}

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        if self.armed
            && let Some(work) = self.k.ext::<ModelClientWork>()
        {
            (work.stop)(&self.k, &self.request);
        }
    }
}

#[derive(Deserialize)]
struct Sent {
    message_id: String,
    run_id: String,
}

#[derive(Deserialize)]
struct Run {
    conversation_id: String,
    state: String,
    result: Option<String>,
    used: Usage,
}

#[derive(Default, Deserialize)]
struct Usage {
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
}

#[derive(Deserialize)]
struct Reply {
    run_id: Option<String>,
    sender: Value,
    parts: Vec<TextPart>,
}

#[derive(Deserialize)]
struct TextPart {
    #[serde(rename = "type")]
    kind: String,
    text: Option<String>,
}

struct Completion {
    caller: Caller,
    bot: Bot,
    ctx: Ctx,
    sent: Sent,
    conversation_id: String,
    guard: StopOnDrop,
    deadline: Instant,
    created: i64,
}

impl Completion {
    async fn run(&self) -> Answer<Run> {
        self.caller.check_turn(&self.bot)?;
        let r = self.caller.call(&self.ctx, "runs.get", json!({"id":self.sent.run_id})).await?;
        self.caller.check_turn(&self.bot)?;
        Ok(r)
    }

    async fn text(&self) -> Answer<String> {
        let mut messages: Vec<Reply> = self
            .caller
            .call(
                &self.ctx,
                "messages.list",
                json!({
                    "conversation_id": self.conversation_id, "after": self.sent.message_id, "limit": 500,
                }),
            )
            .await?;
        messages.reverse();
        self.caller.check_turn(&self.bot)?;
        Ok(messages
            .into_iter()
            .filter(|m| {
                m.run_id.as_deref() == Some(self.sent.run_id.as_str()) && m.sender["agent_id"] == self.bot.id
            })
            .flat_map(|m| m.parts)
            .filter(|p| p.kind == "text")
            .filter_map(|p| p.text)
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n"))
    }

    async fn tick(&self) -> Answer<()> {
        let stopping = self.ctx.cancel.clone();
        let revoked = async {
            match &self.caller.connection {
                Some(c) => c.cancelled().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            biased;
            _ = revoked => Err(Failure::auth()),
            _ = stopping.cancelled() => Err(Failure::unavailable()),
            _ = tokio::time::sleep_until(self.deadline) => Err(Failure::timeout()),
            _ = tokio::time::sleep(POLL) => Ok(()),
        }
    }

    fn envelope(&self, object: &str, choices: Value) -> Value {
        json!({"id":format!("chatcmpl-{}", self.sent.run_id),"object":object,
            "created":self.created,"model":self.bot.id,"choices":[choices]})
    }

    fn chunk(&self, delta: Value, finish: Option<&str>) -> Event {
        let body =
            self.envelope("chat.completion.chunk", json!({"index":0,"delta":delta,"finish_reason":finish}));
        Event::default().data(body.to_string())
    }

    async fn response(mut self) -> Answer<Json<Value>> {
        loop {
            let run = self.run().await?;
            if run.done()? {
                let text = self.text().await?;
                let content = if text.is_empty() { run.result.unwrap_or_default() } else { text };
                self.guard.armed = false;
                let mut response = self.envelope("chat.completion",
                    json!({"index":0,"message":{"role":"assistant","content":content},"finish_reason":"stop"}));
                response["usage"] = json!({"prompt_tokens":run.used.input_tokens,
                    "completion_tokens":run.used.output_tokens,
                    "total_tokens":run.used.input_tokens.saturating_add(run.used.output_tokens)});
                return Ok(Json(response));
            }
            self.tick().await?;
        }
    }
}

impl Run {
    fn done(&self) -> Answer<bool> {
        match self.state.as_str() {
            "queued" | "working" | "checking" => Ok(false),
            "done" => Ok(true),
            _ => Err(Failure::unavailable()),
        }
    }
}

struct Stream {
    turn: Completion,
    sent: String,
    started: bool,
    finished: bool,
}

impl Stream {
    async fn next(&mut self) -> Answer<Event> {
        if !self.started {
            self.turn.caller.check_turn(&self.turn.bot)?;
            self.started = true;
            return Ok(self.turn.chunk(json!({"role":"assistant"}), None));
        }
        loop {
            let run = self.turn.run().await?;
            let done = run.done()?;
            let text = self.turn.text().await?;
            let text = if done && text.is_empty() { run.result.unwrap_or_default() } else { text };
            if let Some(more) = text.strip_prefix(&self.sent) {
                if !more.is_empty() {
                    let chunk = self.turn.chunk(json!({"content":more}), None);
                    self.sent = text;
                    return Ok(chunk);
                }
            } else if done {
                // A provider may replace already streamed words after a retry.
                // The client cannot retract them, so report the incomplete exchange.
                return Err(Failure::unavailable());
            }
            if done {
                self.turn.guard.armed = false;
                self.finished = true;
                return Ok(self.turn.chunk(json!({}), Some("stop")));
            }
            self.turn.tick().await?;
        }
    }
}

pub(super) async fn begin(caller: Caller, bot: Bot, text: String, streaming: bool) -> Answer<Response> {
    caller.check_turn(&bot)?;
    let request_id = new_id("req");
    let guard = StopOnDrop { k: caller.k.clone(), request: request_id.clone(), armed: true };
    let mut ctx = caller.ctx(Some(&bot.workspace_id)).with_model_request(request_id);
    if let Some(device) = &caller.device {
        let (device, ws) = (device.clone(), bot.workspace_id.clone());
        ctx = ctx.with_write_check(move |db| {
            if teammates::member_can_write(db, &device, &ws)? {
                Ok(())
            } else {
                Err(Error::new(Code::Denied, "This device was disconnected by the owner."))
            }
        });
    }
    let sent: Sent = caller.call(&ctx, "messages.send", json!({"to":[bot.id],"text":text})).await?;
    let run: Run = caller.call(&ctx, "runs.get", json!({"id":sent.run_id})).await?;
    let created = caller.k.now() / 1000;
    let turn = Completion {
        caller,
        bot,
        ctx,
        sent,
        conversation_id: run.conversation_id,
        guard,
        created,
        deadline: Instant::now() + WAIT,
    };
    if !streaming {
        return Ok(turn.response().await?.into_response());
    }
    let stream = stream::unfold(
        Some(Stream { turn, started: false, sent: String::new(), finished: false }),
        |state| async move {
            let mut state = state?;
            let done = Event::default().data("[DONE]");
            if state.finished {
                return Some((Ok::<_, Infallible>(done), None));
            }
            match state.next().await {
                Ok(event) => Some((Ok(event), Some(state))),
                Err(error) => Some((Ok(Event::default().data(error.body().to_string())), None)),
            }
        },
    );
    Ok(Sse::new(stream).keep_alive(KeepAlive::default()).into_response())
}
