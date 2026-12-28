//! The join receipt grants streaming for one participant and one visit. Only the receipt
//! keeps consent metadata. Webhook payloads and projected captions live in this process.
mod buffer;
mod webhook;

use super::{departure, owner, participant, recall, transcript};
use buffer::Buffer;
use chausar_kernel::{
    Code, Ctx, DONE, Done, Error, Kernel, Ms, NewEvent, Receipt, Result, Secret, Setup, external, hold,
    rusqlite::{Connection, params},
};
use hmac::{Hmac, KeyInit};
use serde_json::{Value, json};
use sha2::Sha256;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use uuid::Uuid;

pub(crate) use webhook::routes;

const PATH: &str = "/hooks/connect/recall/transcript";
const GRANT_MS: Ms = 75 * 60 * 1000;
const TERMS: &str = "recall-streaming-en-v1";

pub(super) struct Streaming {
    callback: String,
    signing: Hmac<Sha256>,
    buffer: Mutex<Buffer>,
}

impl Streaming {
    fn new(origin: &str, secret: Secret) -> Option<Self> {
        use base64::{Engine, engine::general_purpose::STANDARD};

        let origin = url::Url::parse(origin).ok()?;
        if origin.scheme() != "https"
            || !origin.domain().is_some_and(|host| host.contains('.'))
            || !origin.username().is_empty()
            || origin.password().is_some()
            || origin.path() != "/"
            || origin.query().is_some()
            || origin.fragment().is_some()
        {
            return None;
        }
        let key = secret.expose().strip_prefix("whsec_")?;
        let decoded = STANDARD.decode(key).ok()?;
        if decoded.len() < 16 {
            return None;
        }
        let signing = Hmac::new_from_slice(&decoded).ok()?;
        Some(Self {
            callback: format!("{}{PATH}", origin.origin().ascii_serialization()),
            signing,
            buffer: Mutex::default(),
        })
    }

    fn buffer(&self) -> MutexGuard<'_, Buffer> {
        self.buffer.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub(super) fn configure(&self, request: &mut Value, body: &mut Value) {
        request["streaming"] = json!({
            "terms": TERMS,
            "callback": self.callback,
            "grant_ms": GRANT_MS,
            "everyone_agreed": true,
            "confirm_cost": true
        });
        let recording = &mut body["recording_config"];
        recording["transcript"]["provider"] =
            json!({"recallai_streaming":{"mode":"prioritize_low_latency","language_code":"en"}});
        recording["audio_mixed_raw"] = Value::Null;
        recording["audio_separate_raw"] = Value::Null;
        recording["video_separate_mp4"] = Value::Null;
        recording["retention"] = Value::Null;
        recording["realtime_endpoints"] = json!([{
            "type":"webhook", "url":self.callback, "events":["transcript.data"]
        }]);
    }
}

pub(crate) fn register(setup: &mut Setup) {
    if let Ok(origin) = std::env::var("CHAUSAR_RECALL_STREAMING_WEBHOOK_ORIGIN")
        && let Ok(secret) = std::env::var("CHAUSAR_RECALL_STREAMING_WEBHOOK_SIGNING_SECRET")
        && let Some(streaming) = Streaming::new(&origin, Secret::new(secret))
    {
        setup.provide(Arc::new(streaming));
    }
}

pub(crate) fn start(k: &Kernel) {
    let Some(streaming) = k.ext::<Streaming>() else { return };
    let stop = k.stopping();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        loop {
            tokio::select! {
                biased;
                _ = stop.cancelled() => {
                    *streaming.buffer() = Buffer::default();
                    break;
                }
                _ = interval.tick() => streaming.buffer().expire(Instant::now()),
            }
        }
    });
}

pub(super) fn selected(r: &Receipt) -> bool {
    r.request.get("streaming").is_some()
}

pub(super) fn reserve(request: &mut Value, now: Ms) {
    if let Some(streaming) = request.get_mut("streaming") {
        streaming["until"] = json!(now.saturating_add(GRANT_MS));
    }
}

pub(super) fn bind_callback(request: &Value, body: &mut Value, receipt: &str, visit: &str) {
    if let Some(callback) = request["streaming"]["callback"].as_str() {
        body["recording_config"]["realtime_endpoints"][0]["url"] =
            json!(format!("{callback}/{receipt}/{visit}"));
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Scope {
    workspace: String,
    receipt: String,
    visit: Uuid,
    bot: Uuid,
}

fn active(k: &Kernel, db: &Connection, stream: &Streaming, r: &Receipt, scope: &Scope) -> Result<bool> {
    let grant = &r.request["streaming"];
    let Some(connection) = r.request["connection_id"].as_str() else { return Ok(false) };
    if k.stopping().is_cancelled()
        || r.id != scope.receipt
        || r.workspace_id.as_deref() != Some(&scope.workspace)
        || r.tool != "meetings.join"
        || r.request.get("grant").is_some()
        || r.request["visit"] != scope.visit.to_string()
        || r.request["everyone_agreed"] != true
        || r.request["confirm_cost"] != true
        || grant["terms"] != TERMS
        || grant["everyone_agreed"] != true
        || grant["confirm_cost"] != true
        || grant["callback"] != stream.callback
        || !grant["until"].as_i64().is_some_and(|until| until > k.now())
        || participant::bot_id(r) != Some(scope.bot)
        || participant::terminal(r).is_some()
        || r.request["streaming_revoked"] == true
        || departure(db, &scope.workspace, &r.id)?.1
        || hold::is_held(db, &scope.workspace)?
    {
        return Ok(false);
    }
    let active_workspace: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM workspaces WHERE id=? AND state='active')",
        [&scope.workspace],
        |row| row.get(0),
    )?;
    if !active_workspace
        || !recall::binding_in(k, db, &scope.workspace, connection)
            .is_ok_and(|binding| r.request["binding"] == binding)
    {
        return Ok(false);
    }
    // The signature covers the bot but not the HTTP path. Never assign the same bot's
    // event to a different visit, including if another workspace has its own receipt.
    Ok(db.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM receipts WHERE state='confirmed' AND tool='meetings.join'
          AND id<>? AND lower(json_extract(response,'$.bot'))=?)",
        params![scope.receipt, scope.bot.to_string()],
        |row| row.get(0),
    )?)
}

fn scope_for(r: &Receipt, visit: Uuid, bot: Uuid) -> Option<Scope> {
    Some(Scope { workspace: r.workspace_id.clone()?, receipt: r.id.clone(), visit, bot })
}

pub(super) fn snapshot(c: &Ctx, id: &str, review: &str) -> Result<transcript::MeetingTranscript> {
    use transcript::MeetingCaptions::Unavailable;

    let ws = owner(c)?;
    let unavailable = || transcript::empty_live(Unavailable);
    let Some(streaming) = c.k.ext::<Streaming>() else { return Ok(unavailable()) };
    let mut buffer = streaming.buffer();
    c.read(|db| {
        let r = participant::receipt(db, ws, id)?;
        let (Some(visit), Some(bot)) = (
            r.request["visit"].as_str().and_then(|marker| Uuid::parse_str(marker).ok()),
            participant::bot_id(&r),
        ) else {
            return Ok(unavailable());
        };
        let Some(scope) = scope_for(&r, visit, bot) else { return Ok(unavailable()) };
        if !active(&c.k, db, &streaming, &r, &scope)? {
            buffer.remove(&scope);
            return Ok(unavailable());
        }
        let binding = r.request["binding"].as_str().unwrap_or_default();
        if c.cancel.is_cancelled() || participant::review_token(&r, binding, bot) != review {
            return Ok(unavailable());
        }
        Ok(buffer.snapshot(&scope, Instant::now()))
    })
}

pub(super) fn discard(k: &Kernel, id: &str) {
    if let Some(streaming) = k.ext::<Streaming>() {
        streaming.buffer().discard(id);
    }
}

pub(super) fn revoke(c: &Ctx, id: &str) -> Result<Done> {
    let ws = owner(c)?;
    c.write(|tx| {
        let r = participant::receipt(tx, ws, id)?;
        if !selected(&r) {
            return Err(Error::new(Code::NotAllowedNow, "This visit did not use streaming captions."));
        }
        if r.request["streaming_revoked"] != true {
            // Keep the separate local revocation even if a create response is in flight.
            tx.execute(
                "UPDATE receipts SET request=json_set(request,'$.streaming_revoked',json('true')),updated_at=? WHERE id=?",
                params![tx.now, id],
            )?;
            tx.emit(NewEvent::new(ws, "receipts", "updated", id, json!({"tool":"meetings.join"})))?;
        }
        Ok(())
    })?;
    discard(&c.k, id);
    Ok(DONE)
}

fn join_receipt(db: &Connection, id: &str) -> Result<Option<Receipt>> {
    match external::get(db, id) {
        Ok(r) => Ok(Some(r)),
        Err(error) if error.code == Code::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests;
