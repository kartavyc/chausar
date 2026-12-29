//! Opening the pairing dialog again never creates a second session. An interrupted
//! create keeps its credentials and exact session available for explicit owner cleanup.
use super::{
    bridge::{self, PairingSession, Status},
    *,
};
use crate::connection::{ConnectionEvent, ConnectionMachine};
use crate::signin::Step;
use chausar_kernel::{
    ById, JobCtx, JobHandler, Ms, NewJob, Op, Outcome, SECOND, Secret, Tx, external, new_id,
    rusqlite::{OptionalExtension, params},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const EXPIRE: &str = "connect.whatsapp_expire";
const WINDOW: Ms = 120 * SECOND;

#[derive(Serialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
enum WhatsAppPairing {
    Pending { png: Option<String>, remaining_ms: Ms },
    Linked { number: String },
    Recovery { attempt: String, session: String },
    Cleaned,
    Expired,
}

#[derive(Deserialize, JsonSchema)]
struct WhatsAppPairRequest {
    id: String,
    /// Set only after the owner chooses to clear this exact interrupted attempt.
    cleanup_attempt: Option<String>,
}

pub(super) fn register(s: &mut Setup) {
    s.job(EXPIRE, Expire);
    s.ops.add(
        Op::new(Effect::Admin, "connections.whatsapp_pair", "Check WhatsApp device pairing").ui_only(),
        |ctx: Ctx, i: WhatsAppPairRequest| async move {
            owner(&ctx)?;
            match i.cleanup_attempt {
                Some(attempt) => cleanup(&ctx, &i.id, &attempt).await,
                None => check(&ctx, &i.id).await,
            }
        },
    );
}

// Cancelling the displayed QR can only remove this unfinished attempt.
fn qr(ctx: &Ctx, row: &Connection, expires_at: Ms) -> Result<Step> {
    ctx.read(|db| {
        let snapshot = db.unchecked_transaction()?;
        let current = connection::get(&snapshot, &row.workspace_id, &row.id)?;
        if current.state != ConnectionState::SigningIn
            || current.config != row.config
            || current.expires_at != Some(expires_at)
            || current.account.is_some()
        {
            return Err(changed());
        }
        let review = crate::removal::Review::require(ctx, &snapshot)?;
        Ok(Step::Qr {
            connection_id: row.id.clone(),
            expires_at,
            removal_review: review.connection(&current)?,
        })
    })
}

/// Called under the ordinary sign-in lock, including for a resumed form.
pub(crate) async fn begin(ctx: &Ctx, row: &Connection, values: &BTreeMap<String, String>) -> Result<Step> {
    owner(ctx)?;
    if let Some(expires_at) = row.expires_at {
        if !values.is_empty() {
            return Err(changed());
        }
        return qr(ctx, row, expires_at);
    }
    if row.account.is_some() || row.config != json!({}) {
        return Err(changed());
    }
    let port = values
        .get("port")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("3000")
        .parse::<u16>()
        .ok()
        .filter(|&p| p > 0)
        .ok_or_else(|| Error::invalid("Enter the local WAHA port number."))?;
    let secret = Secret::new(values.get("api_key").ok_or_else(changed)?.trim());
    let attempt = new_id("pair");
    let mut target = row.clone();
    target.config = json!({"port":port,"pairing_attempt":attempt});
    let bridge = Bridge::new(&target, port, &secret)?;
    let expires_at = ctx.write(|tx| {
        let current = connection::get(tx, &row.workspace_id, &row.id)?;
        if current.state != ConnectionState::SigningIn || current.expires_at.is_some() {
            return Err(changed());
        }
        if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM connections WHERE workspace_id=? AND connector=? AND id<>?
                 AND state='signing_in' AND expires_at IS NOT NULL
                 AND json_type(cursor, '$.created_at') IS NULL AND json_type(cursor, '$.qr_at') IS NULL)",
            params![row.workspace_id, ID, row.id],
            |r| r.get::<_, bool>(0),
        )? {
            return Err(recovery_needed());
        }
        let until = tx.now + WINDOW;
        ctx.k.vault().put(tx, &bridge::key(row), &secret)?;
        tx.execute(
            "UPDATE connections SET config=?,expires_at=? WHERE id=?",
            params![target.config.to_string(), until, row.id],
        )?;
        tx.enqueue(NewJob::new(&row.workspace_id, EXPIRE, json!({"id":row.id})).at(until))?;
        Ok(until)
    })?;
    match bridge.create(ctx, &target, &attempt).await {
        Ok(()) => ctx.write(|tx| connection::set_cursor(tx, &row.id, &json!({"created_at":tx.now})))?,
        // Only a certain refusal may return to the credential form. A missing reply
        // still opens the pairing panel so the owner can see what needs recovery.
        Err(e) if matches!(e.code, Code::AuthRequired | Code::Unavailable) => {
            ctx.write(|tx| {
                ctx.k.vault().remove_prefix(tx, &bridge::key(row))?;
                tx.execute("UPDATE connections SET config='{}', expires_at=NULL WHERE id=?", [&row.id])?;
                Ok(())
            })?;
            return Err(e);
        }
        Err(e) if e.code == Code::Uncertain => {}
        Err(e) => return Err(e),
    }
    qr(ctx, &target, expires_at)
}

fn interrupted(row: &Connection, cursor: Option<&Value>) -> bool {
    row.state == ConnectionState::SigningIn
        && row.expires_at.is_some()
        && !cursor.is_some_and(|c| c["created_at"].is_i64() || c["qr_at"].is_i64())
}

fn recovery_needed() -> Error {
    Error::conflict("Continue the interrupted WhatsApp setup in Connections to clear its WAHA session first.")
}

fn cleanup_unverified() -> Error {
    Error::unavailable("Could not verify that the interrupted WhatsApp session was removed from WAHA.")
}

fn recovery(ctx: &Ctx, row: &Connection) -> Result<WhatsAppPairing> {
    let bridge = Bridge::load(ctx, row)?.ok_or_else(cleanup_unverified)?;
    Ok(WhatsAppPairing::Recovery {
        attempt: row.config["pairing_attempt"].as_str().unwrap_or(&row.id).into(),
        session: bridge.session_name().into(),
    })
}

async fn cleanup(ctx: &Ctx, id: &str, reviewed: &str) -> Result<WhatsAppPairing> {
    let _guard = crate::poll::hub(ctx)?.sign_in_lock(id).lock_owned().await;
    let row = lookup(ctx, id)?;
    let cursor = ctx.read(|db| connection::cursor(db, id))?;
    let attempt = row.config["pairing_attempt"].as_str();
    if !interrupted(&row, cursor.as_ref()) || reviewed != attempt.unwrap_or(id) {
        return Err(changed());
    }
    let bridge = Bridge::load(ctx, &row)?.ok_or_else(cleanup_unverified)?;
    let delete = format!("verified:whatsapp:cleanup:{id}:{reviewed}");
    match bridge.pairing_session(attempt).await? {
        PairingSession::Absent => {}
        PairingSession::Other => {
            return Err(Error::conflict("Chausar could not match the WAHA session to this pairing attempt."));
        }
        PairingSession::Matches => {
            let attempt = attempt.ok_or_else(changed)?;
            ctx.write(|tx| {
                reconcile(tx, &row, &bridge::create_key(&row, attempt), true)?;
                // A fresh read still found the exact attempt, so any earlier
                // unconfirmed deletion has not removed it. This name is never reused.
                reconcile(tx, &row, &delete, false)
            })?;
            let result = bridge.delete_pairing(ctx, &row, attempt, &delete).await;
            if !matches!(bridge.pairing_session(Some(attempt)).await?, PairingSession::Absent) {
                return Err(result.err().unwrap_or_else(cleanup_unverified));
            }
        }
    }
    ctx.write(|tx| {
        reconcile(tx, &row, &delete, true)?;
        clear(ctx, tx, id)?;
        tx.advance::<ConnectionMachine>(
            id,
            ConnectionEvent::Remove,
            Some("owner cleared interrupted pairing"),
        )
    })?;
    Ok(WhatsAppPairing::Cleaned)
}

fn reconcile(tx: &Tx, row: &Connection, key: &str, happened: bool) -> Result<()> {
    let receipt: Option<String> = tx
        .query_row(
            "SELECT id FROM receipts WHERE workspace_id=? AND key=? AND state='uncertain'",
            params![row.workspace_id, key],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(receipt) = receipt {
        external::settle(tx, &receipt, happened, Some("checked the exact WAHA session"))?;
    }
    Ok(())
}

async fn check(ctx: &Ctx, id: &str) -> Result<WhatsAppPairing> {
    let row = lookup(ctx, id)?;
    match row.state {
        ConnectionState::Ready => {
            // Another panel may have finished pairing. Confirm the session again
            // before showing success, including after a phone-side revocation.
            let checked = crate::signin::test(ctx, id).await?;
            return match checked.state {
                ConnectionState::Ready => {
                    Ok(WhatsAppPairing::Linked { number: checked.account.ok_or_else(changed)?.name })
                }
                ConnectionState::Expired => Ok(WhatsAppPairing::Expired),
                _ => Err(changed()),
            };
        }
        ConnectionState::Expired => return Ok(WhatsAppPairing::Expired),
        ConnectionState::SigningIn => {}
        _ => return Err(changed()),
    }
    let until = row.expires_at.ok_or_else(changed)?;
    let cursor = ctx.read(|db| connection::cursor(db, id))?;
    if interrupted(&row, cursor.as_ref()) {
        return recovery(ctx, &row);
    }
    if ctx.k.now() >= until {
        return expire(ctx, id).await;
    }
    let mut cursor = cursor.ok_or_else(changed)?;
    let bridge = Bridge::load(ctx, &row)?.ok_or_else(expired)?;
    let (png, linked) = match bridge.status().await {
        Ok(Status::Starting) => (None, None),
        Ok(Status::Scan) => match bridge.qr().await {
            Ok(png) => (Some(png), None),
            // A scan can invalidate the QR between the status and image requests.
            Err(problem) if cursor["qr_at"].is_i64() => match bridge.status().await {
                Ok(Status::Working(who)) => (None, Some(who)),
                Ok(Status::Starting) => (None, None),
                _ => return Err(problem),
            },
            Err(problem) => return Err(problem),
        },
        // Never adopt a session that was already paired before we presented a QR.
        Ok(Status::Working(who)) if cursor["qr_at"].is_i64() => (None, Some(who)),
        Ok(Status::Ended | Status::Working(_)) => return expire(ctx, id).await,
        Err(e) if e.code == Code::AuthRequired => return expire(ctx, id).await,
        Err(e) => return Err(e),
    };
    // A cancelled or expired attempt wins over an in-flight status or QR.
    let outcome = ctx.write(|tx| {
        let current = connection::get(tx, &row.workspace_id, id)?;
        if current.state != ConnectionState::SigningIn || current.expires_at != Some(until) {
            return Err(changed());
        }
        if tx.now >= until {
            return Ok(None);
        }
        if let Some(who) = linked {
            tx.execute("UPDATE connections SET expires_at=NULL WHERE id=?", [id])?;
            connection::set_cursor(tx, id, &json!({"linked_at":tx.now}))?;
            connection::ready(tx, &current, &who, None)?;
            return Ok(Some(WhatsAppPairing::Linked { number: who.name }));
        }
        if png.is_some() && !cursor["qr_at"].is_i64() {
            cursor["qr_at"] = json!(tx.now);
            connection::set_cursor(tx, id, &cursor)?;
        }
        Ok(Some(WhatsAppPairing::Pending { png, remaining_ms: until - tx.now }))
    })?;
    match outcome {
        Some(answer) => Ok(answer),
        None => expire(ctx, id).await,
    }
}

fn clear(ctx: &Ctx, tx: &Tx, id: &str) -> Result<()> {
    ctx.k.vault().remove_prefix(tx, &format!("connection:{id}:"))?;
    tx.execute("UPDATE connections SET account=NULL, cursor=NULL, expires_at=NULL WHERE id=?", [id])?;
    Ok(())
}

fn uncertain_unlink() -> Error {
    Error::unavailable(
        "Local access ended. Check Linked devices on your phone and remove this device from WhatsApp and WAHA.",
    )
}

async fn expire(ctx: &Ctx, id: &str) -> Result<WhatsAppPairing> {
    let _guard = crate::poll::hub(ctx)?.sign_in_lock(id).lock_owned().await;
    let row = lookup(ctx, id)?;
    if row.state == ConnectionState::Expired {
        return Ok(WhatsAppPairing::Expired);
    }
    let cursor = ctx.read(|db| connection::cursor(db, id))?;
    if interrupted(&row, cursor.as_ref()) {
        return recovery(ctx, &row);
    }
    let bridge = Bridge::load(ctx, &row)?;
    let problem = expired().message;
    ctx.write(|tx| {
        let current = connection::get(tx, &row.workspace_id, id)?;
        if current.state != ConnectionState::SigningIn || current.expires_at.is_none() {
            return Err(changed());
        }
        connection::record_problem(tx, &current, &problem, true)?;
        tx.advance::<ConnectionMachine>(id, ConnectionEvent::Expire, Some(&problem))?;
        clear(ctx, tx, id)
    })?;
    if let Some(bridge) = bridge
        && bridge.delete(ctx, &row).await.is_err()
    {
        let note = uncertain_unlink();
        connection::mark_problem(ctx, id, &note.message, true);
        return Err(note);
    }
    Ok(WhatsAppPairing::Expired)
}

pub(crate) struct Unlink(Bridge, Connection);

impl Unlink {
    pub(crate) async fn finish(self, ctx: &Ctx) -> Result<()> {
        self.0.delete(ctx, &self.1).await.map_err(|_| uncertain_unlink())
    }
}

// Capture only the reviewed session, under the sign-in lock and in the transaction
// that clears it. A rejected removal must never contact WAHA.
pub(crate) fn unlink(ctx: &Ctx, tx: &Tx, row: Connection) -> Result<Option<Unlink>> {
    if interrupted(&row, connection::cursor(tx, &row.id)?.as_ref()) {
        return Err(recovery_needed());
    }
    let Some(secret) = ctx.k.vault().get_in(tx, &bridge::key(&row))? else { return Ok(None) };
    let port = row.config["port"].as_u64().and_then(|n| u16::try_from(n).ok()).ok_or_else(expired)?;
    Ok(Some(Unlink(Bridge::new(&row, port, &secret)?, row)))
}

struct Expire;
#[async_trait::async_trait]
impl JobHandler for Expire {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let ById { id } = job.payload()?;
        let ws = job.workspace()?;
        let row = job.read(|db| connection::get(db, ws, &id))?;
        if row.connector == ID
            && row.state == ConnectionState::SigningIn
            && let Some(at) = row.expires_at
        {
            if job.k.now() < at {
                return Ok(Outcome::Again { at });
            }
            expire(&job, &id).await?;
        }
        Outcome::done()
    }
}
