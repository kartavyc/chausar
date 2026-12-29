//! The join receipt grants streaming for one participant and one visit. Only the receipt
//! keeps consent metadata. Webhook payloads and projected captions live in this process.
mod buffer;
mod webhook;

use super::{MeetingPhase, departure, owner, participant, recall, transcript};
use buffer::Buffer;
use chausar_kernel::{
    Clock, Code, Ctx, DONE, Db, Done, Error, Kernel, Ms, NewEvent, Receipt, Result, Secret, Setup, external,
    rusqlite::{Connection, OptionalExtension, params},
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

    fn prune(&self, db: &Db, clock: &Clock) {
        let mut buffer = self.buffer();
        buffer.expire(clock.now(), Instant::now());
        buffer.retain_scopes(|scope| {
            db.read(|db| workspace_revision(db, &scope.workspace))
                .is_ok_and(|rev| rev == Some(scope.workspace_revision))
        });
    }

    pub(super) fn configure(&self, request: &mut Value, body: &mut Value, revision: i64) {
        request["streaming"] = json!({
            "terms": TERMS,
            "callback": self.callback,
            "grant_ms": GRANT_MS,
            "workspace_revision": revision,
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
    let db = k.db().clone();
    let clock = k.clock().clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        loop {
            tokio::select! {
                biased;
                _ = stop.cancelled() => {
                    *streaming.buffer() = Buffer::default();
                    break;
                }
                _ = interval.tick() => streaming.prune(&db, &clock),
            }
        }
    });
}

pub(super) fn subscribe_chat(request: &mut Value, body: &mut Value) {
    request["streaming"]["chat"] = json!({"terms":"meet-public-mentions-v1","everyone_agreed":true});
    let recording = &mut body["recording_config"];
    recording["participant_events"] = json!({});
    recording["realtime_endpoints"][0]["events"] =
        json!(["transcript.data", "participant_events.chat_message"]);
}

pub(super) fn chat_enabled(r: &Receipt) -> bool {
    let chat = &r.request["streaming"]["chat"];
    r.request["platform"] == "Google Meet"
        && chat["terms"] == "meet-public-mentions-v1"
        && chat["everyone_agreed"] == true
}

pub(super) fn selected(r: &Receipt) -> bool {
    r.request.get("streaming").is_some()
}

pub(super) fn revoked(r: &Receipt) -> bool {
    r.request["streaming_revoked"] == true || participant::recording_denied(r)
}

pub(super) fn workspace_revision(db: &Connection, ws: &str) -> Result<Option<i64>> {
    // Like phone media, an archive or hold invalidates the grant even after restoration.
    Ok(db
        .query_row(
            "SELECT (SELECT COALESCE(MAX(seq),0) FROM events WHERE workspace_id=?1 AND entity_id=?1
                     AND (topic='holds' OR (topic='workspaces' AND kind='state')))
             FROM workspaces WHERE id=?1 AND state='active'
               AND NOT EXISTS(SELECT 1 FROM holds WHERE workspace_id=?1)",
            [ws],
            |row| row.get(0),
        )
        .optional()?)
}

pub(super) fn current_grant(db: &Connection, ws: &str, grant: &Value, now: Ms) -> Result<bool> {
    let Some(revision) = grant["workspace_revision"].as_i64() else { return Ok(false) };
    Ok(grant["until"].as_i64().is_some_and(|until| until > now)
        && workspace_revision(db, ws)? == Some(revision))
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
    workspace_revision: i64,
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
        || participant::bot_id(r) != Some(scope.bot)
        || participant::terminal(r).is_some()
        || revoked(r)
        || departure(db, &scope.workspace, &r.id)?.1
    {
        return Ok(false);
    }
    if !recall::binding_in(k, db, &scope.workspace, connection)
        .is_ok_and(|binding| r.request["binding"] == binding)
    {
        return Ok(false);
    }
    // The signature covers the bot but not the HTTP path. Never assign the same bot's
    // event to a different visit, including if another workspace has its own receipt.
    let unique_bot: bool = db.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM receipts WHERE state='confirmed' AND tool='meetings.join'
          AND id<>? AND lower(json_extract(response,'$.bot'))=?)",
        params![scope.receipt, scope.bot.to_string()],
        |row| row.get(0),
    )?;
    Ok(unique_bot && current_grant(db, &scope.workspace, grant, k.now())?)
}

fn scope_for(r: &Receipt, visit: Uuid, bot: Uuid) -> Option<Scope> {
    Some(Scope {
        workspace: r.workspace_id.clone()?,
        workspace_revision: r.request["streaming"]["workspace_revision"].as_i64()?,
        receipt: r.id.clone(),
        visit,
        bot,
    })
}

pub(super) fn snapshot(
    c: &Ctx,
    id: &str,
    review: &str,
    phase: MeetingPhase,
) -> Result<transcript::MeetingTranscript> {
    window(c, id, review, Some(phase))
}

// Only a fresh provider observation may open chat intake. Looking up an existing
// question while reviewing a draft or reserving a reply cannot extend that window.
fn window(
    c: &Ctx,
    id: &str,
    review: &str,
    observed: Option<MeetingPhase>,
) -> Result<transcript::MeetingTranscript> {
    use transcript::MeetingCaptions::{Pending, Unavailable};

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
        if c.cancel.is_cancelled()
            || participant::review_token(&r, binding, bot) != review
            || observed == Some(MeetingPhase::Denied)
        {
            return Ok(unavailable());
        }
        if let Some(phase) = observed {
            let admitted = matches!(phase, MeetingPhase::InCall | MeetingPhase::Recording);
            if chat_enabled(&r) {
                buffer.admission(&scope, admitted, c.k.now(), Instant::now());
            }
            if !admitted {
                return Ok(transcript::empty_live(Pending));
            }
        } else if !chat_enabled(&r) {
            return Ok(unavailable());
        }
        Ok(buffer.snapshot(&scope, c.k.now(), Instant::now()))
    })
}

// A chat reference conveys no authority. Resolve the original line again while its
// signed lifetime, consent and participant binding still hold.
pub(super) fn mention(c: &Ctx, id: &str, review: &str, reference: &str) -> Result<transcript::MeetingLine> {
    window(c, id, review, None)?
        .lines
        .into_iter()
        .find(|line| line.chat && line.ask.as_deref() == Some(reference))
        .ok_or_else(|| Error::conflict("The meeting changed. The draft was discarded."))
}

pub(super) fn invalidate<T>(k: &Kernel, id: &str, write: impl FnOnce() -> Result<T>) -> Result<T> {
    let Some(streaming) = k.ext::<Streaming>() else { return write() };
    // Hold the same lock as ingress and snapshots until the revocation commits.
    let mut buffer = streaming.buffer();
    let out = write()?;
    buffer.discard(id);
    Ok(out)
}

pub(super) fn revoke(c: &Ctx, id: &str) -> Result<Done> {
    let ws = owner(c)?;
    let write = || {
        c.write(|tx| {
            let r = participant::receipt(tx, ws, id)?;
            if !selected(&r) {
                return Err(Error::new(Code::NotAllowedNow, "This visit did not use streaming captions."));
            }
            if r.request["streaming_revoked"] != true {
                // Keep the separate local revocation even if a create response is in flight.
                tx.execute(
                    "UPDATE receipts
                 SET request=json_set(request,'$.streaming_revoked',json('true')),updated_at=?
                 WHERE id=?",
                    params![tx.now, id],
                )?;
                tx.emit(NewEvent::new(ws, "receipts", "updated", id, json!({"tool":"meetings.join"})))?;
            }
            Ok(DONE)
        })
    };
    invalidate(&c.k, id, write)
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
