//! Only Recall's answer about a specific participant can establish departure. Keep
//! that evidence with its receipt so later visits never depend on an old credential.
use super::{MeetingPhase, MeetingVisit, link, owner, phase, recall, streaming, visit};
use crate::{connection, content_hash};
use chausar_kernel::{
    Code, Ctx, Error, NewEvent, Receipt, Result, Tx,
    external::{self, ReceiptState},
    rusqlite::{Connection, params},
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

fn mismatch() -> Error {
    Error::conflict(
        "Recall.ai could not verify this participant for this visit. Check the original account and participant ID.",
    )
}

pub(super) fn receipt(db: &Connection, ws: &str, id: &str) -> Result<Receipt> {
    let missing = || Error::new(Code::NotFound, "This meeting is not in this workspace.");
    let r = external::get(db, id).map_err(|_| missing())?;
    if r.workspace_id.as_deref() != Some(ws) || r.tool != "meetings.join" {
        return Err(missing());
    }
    Ok(r)
}

pub(super) fn bot_id(r: &Receipt) -> Option<Uuid> {
    let id = Uuid::parse_str(r.response.as_ref()?["bot"].as_str()?).ok()?;
    (r.state == ReceiptState::Confirmed && !id.is_nil()).then_some(id)
}

pub(super) fn terminal(r: &Receipt) -> Option<MeetingPhase> {
    bot_id(r)?;
    let p: MeetingPhase = serde_json::from_value(r.response.as_ref()?["terminal"].clone()).ok()?;
    p.ended().then_some(p)
}

pub(super) fn recording_denied(r: &Receipt) -> bool {
    r.response.as_ref().is_some_and(|response| response["recording_denied"] == true)
}

pub(super) fn denial_in(data: &Value) -> bool {
    data["status_changes"]
        .as_array()
        .is_some_and(|changes| changes.iter().any(|change| change["code"] == "recording_permission_denied"))
}

pub(super) fn unused(db: &Connection, ws: &str, bot: &Value) -> Result<bool> {
    Ok(db.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM receipts WHERE workspace_id=? AND tool='meetings.join'
          AND state='confirmed' AND json_extract(response,'$.bot')=?)",
        params![ws, bot.as_str().ok_or_else(mismatch)?],
        |row| row.get(0),
    )?)
}

fn original(c: &Ctx, db: &Connection, r: &Receipt) -> Result<(recall::Api, String)> {
    let id = r.request["connection_id"].as_str().ok_or_else(mismatch)?;
    let (api, binding) = recall::account_in(c, db, id)?;
    let same_key = match r.request.get("binding") {
        Some(saved) => saved == &binding,
        None => legacy_account(db, id, r.created_at)?,
    };
    if r.request["region"] != api.region || !same_key {
        return Err(Error::conflict("Reconnect the original Recall.ai account to check this meeting."));
    }
    Ok((api, binding))
}

fn save(tx: &Tx, ws: &str, r: &Receipt, bot: Uuid, observed: MeetingPhase, denied: bool) -> Result<()> {
    let mut response = json!({"bot":bot.to_string()});
    if observed.ended() {
        response["terminal"] = json!(observed);
    }
    if denied || recording_denied(r) {
        response["recording_denied"] = json!(true);
    }
    tx.execute(
        "UPDATE receipts SET response=?,error=NULL,updated_at=? WHERE id=?",
        params![response.to_string(), tx.now, r.id],
    )?;
    tx.emit(NewEvent::new(ws, "receipts", "updated", &r.id, json!({"tool":"meetings.join"})))?;
    Ok(())
}

pub(super) struct Session {
    pub api: recall::Api,
    pub bot: Uuid,
    pub review: String,
    pub terminal: Option<MeetingPhase>,
    pub consented: bool,
    pub recording_denied: bool,
    pub live_captions: bool,
    pub live_revoked: bool,
}

pub(super) fn review_token(r: &Receipt, binding: &str, bot: Uuid) -> String {
    content_hash(&json!([r.id, binding, bot.to_string()]))
}

fn session_in(c: &Ctx, db: &Connection, r: &Receipt) -> Result<Session> {
    let bot = bot_id(r).ok_or_else(|| {
        Error::conflict("The participant is unconfirmed. Check Recall.ai and the receipt in Activity.")
    })?;
    let (api, binding) = original(c, db, r)?;
    Ok(Session {
        api,
        bot,
        review: review_token(r, &binding, bot),
        terminal: terminal(r),
        consented: r.request["everyone_agreed"] == true && r.request["confirm_cost"] == true,
        recording_denied: recording_denied(r),
        live_captions: streaming::selected(r),
        live_revoked: streaming::selected(r) && streaming::revoked(r),
    })
}

pub(super) fn session(c: &Ctx, id: &str) -> Result<Session> {
    let ws = owner(c)?;
    c.read(|db| session_at(c, db, ws, id))
}

pub(super) fn session_at(c: &Ctx, db: &Connection, ws: &str, id: &str) -> Result<Session> {
    session_in(c, db, &receipt(db, ws, id)?)
}

impl Session {
    pub async fn read(&self, c: &Ctx, id: &str) -> Result<Value> {
        owner(c)?;
        let data = self.api.get(self.bot).await?;
        self.observe(c, id, &data)?;
        Ok(data)
    }

    pub(super) fn observe(&self, c: &Ctx, id: &str, data: &Value) -> Result<()> {
        let ws = owner(c)?;
        let observed = phase(data);
        let denied = denial_in(data);
        let write = || {
            c.write(|tx| {
                let r = receipt(tx, ws, id)?;
                let current = session_in(c, tx, &r)?;
                // A known UUID is enough if Recall no longer includes metadata or the URL.
                // Contradictory evidence must never release this room or revive a finished visit.
                let marker = &data["metadata"]["chausar_visit"];
                if current.review != self.review
                    || !data["meeting_url"].is_null()
                        && !link::matches_room(ws, &data["meeting_url"], &r.request)
                    || !marker.is_null() && marker != &r.request["visit"]
                    || current.terminal.is_some_and(|previous| !previous.may_advance_to(observed))
                {
                    return Err(mismatch());
                }
                if observed.ended() && current.terminal != Some(observed) || denied && !recording_denied(&r) {
                    save(tx, ws, &r, self.bot, observed, denied)?;
                }
                Ok(())
            })
        };
        if self.live_captions && (observed.ended() || denied) {
            streaming::invalidate(&c.k, id, write)
        } else {
            write()
        }
    }
}

#[derive(Deserialize, JsonSchema)]
pub(super) struct MeetingReconcile {
    id: String,
    bot: String,
}

// Older receipts predate the per-dispatch marker. Accept the owner's explicit
// reference only with a matching creation time, name and unchanged connection.
// A retried legacy receipt has no trustworthy dispatch timestamp.
fn legacy_account(db: &Connection, id: &str, created: chausar_kernel::Ms) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM secrets WHERE name=? AND updated_at<=?)
         AND NOT EXISTS(SELECT 1 FROM transitions WHERE entity_id=? AND machine='connection'
           AND event='repair' AND at>=?)",
        params![connection::secret_name(id, "token"), created, id, created],
        |row| row.get(0),
    )?)
}

fn legacy_match(r: &Receipt, data: &Value) -> bool {
    let created = data["created_at"]
        .as_str()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|t| t.timestamp_millis());
    r.attempts == 1
        && data["bot_name"] == "Chausar (taking notes)"
        && data["metadata"]["chausar_visit"].is_null()
        && created.is_some_and(|at| at.abs_diff(r.created_at) <= 60_000)
}

pub(super) async fn reconcile(c: &Ctx, i: MeetingReconcile) -> Result<MeetingVisit> {
    let ws = owner(c)?;
    let (saved, api, binding) = c.read(|db| {
        let r = receipt(db, ws, &i.id)?;
        if !matches!(r.state, ReceiptState::Confirmed | ReceiptState::Uncertain)
            || r.response.is_some()
            || r.request["everyone_agreed"] != true
            || r.request["confirm_cost"] != true
        {
            return Err(mismatch());
        }
        let (api, binding) = original(c, db, &r)?;
        Ok((r, api, binding))
    })?;
    let bot = Uuid::parse_str(i.bot.trim()).ok().filter(|b| !b.is_nil()).ok_or_else(mismatch)?;
    let data = api.get(bot).await?;
    if !link::matches_room(ws, &data["meeting_url"], &saved.request) {
        return Err(mismatch());
    }
    c.write(|tx| {
        let r = receipt(tx, ws, &i.id)?;
        if r.state != saved.state
            || r.request != saved.request
            || r.attempts != saved.attempts
            || r.response.is_some()
            || original(c, tx, &r)?.1 != binding
            || !unused(tx, ws, &json!(bot.to_string()))?
        {
            return Err(mismatch());
        }
        match (r.request.get("visit"), r.request.get("binding")) {
            (Some(Value::String(marker)), Some(_)) if data["metadata"]["chausar_visit"] == *marker => {}
            (None, None) if legacy_match(&r, &data) => {}
            _ => return Err(mismatch()),
        }
        // Activity may already have settled creation. Never undo its decision, and
        // never confirm an uncertain receipt separately from saving the provider ID.
        if r.state == ReceiptState::Uncertain {
            external::settle(tx, &i.id, true, None)?;
        }
        save(tx, ws, &r, bot, phase(&data), denial_in(&data))?;
        visit(&receipt(tx, ws, &i.id)?)
    })
}
