//! One pairing attempt per connection. Opening the dialog again never creates a
//! second session. Expiry and unlink invalidate local access before contacting WAHA.
use super::{
    bridge::{self, Status},
    *,
};
use crate::connection::{ConnectionEvent, ConnectionMachine};
use crate::signin::Step;
use chausar_kernel::{
    ById, DONE, Done, JobCtx, JobHandler, Ms, NewJob, Op, Outcome, SECOND, Secret, Tx, rusqlite::params,
};
use serde::Serialize;
use std::collections::BTreeMap;

const EXPIRE: &str = "connect.whatsapp_expire";
const WINDOW: Ms = 120 * SECOND;

#[derive(Serialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
enum WhatsAppPairing {
    Pending { png: Option<String>, remaining_ms: Ms },
    Linked { number: String },
    Expired,
}

pub(super) fn register(s: &mut Setup) {
    s.job(EXPIRE, Expire);
    s.ops.add(
        Op::new(Effect::Admin, "connections.whatsapp_pair", "Check WhatsApp device pairing").ui_only(),
        |ctx: Ctx, i: ById| async move { check(&ctx, &i.id).await },
    );
}

/// Called under the ordinary sign-in lock, including for a resumed form.
pub(crate) async fn begin(ctx: &Ctx, row: &Connection, values: &BTreeMap<String, String>) -> Result<Step> {
    owner(ctx)?;
    if let Some(expires_at) = row.expires_at {
        if !values.is_empty() {
            return Err(changed());
        }
        return Ok(Step::Qr { connection_id: row.id.clone(), expires_at });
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
    let bridge = Bridge::new(row, port, &secret)?;
    let expires_at = ctx.write(|tx| {
        let current = connection::get(tx, &row.workspace_id, &row.id)?;
        if current.state != ConnectionState::SigningIn || current.expires_at.is_some() {
            return Err(changed());
        }
        let until = tx.now + WINDOW;
        ctx.k.vault().put(tx, &bridge::key(row), &secret)?;
        tx.execute(
            "UPDATE connections SET config=?,expires_at=? WHERE id=?",
            params![json!({"port":port}).to_string(), until, row.id],
        )?;
        tx.enqueue(NewJob::new(&row.workspace_id, EXPIRE, json!({"id":row.id})).at(until))?;
        Ok(until)
    })?;
    if let Err(e) = bridge.create(ctx, row).await {
        // Only a certain refusal may return to the credential form.
        if matches!(e.code, Code::AuthRequired | Code::Unavailable) {
            ctx.write(|tx| {
                ctx.k.vault().remove_prefix(tx, &bridge::key(row))?;
                tx.execute("UPDATE connections SET config='{}', expires_at=NULL WHERE id=?", [&row.id])?;
                Ok(())
            })?;
        }
        return Err(e);
    }
    ctx.write(|tx| connection::set_cursor(tx, &row.id, &json!({"created_at":tx.now})))?;
    Ok(Step::Qr { connection_id: row.id.clone(), expires_at })
}

async fn check(ctx: &Ctx, id: &str) -> Result<WhatsAppPairing> {
    owner(ctx)?;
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
    if ctx.k.now() >= until {
        return expire(ctx, id).await;
    }
    let cursor = ctx.read(|db| connection::cursor(db, id))?.ok_or_else(changed)?;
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
            connection::set_cursor(tx, id, &json!({"qr_at":tx.now}))?;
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

pub(crate) async fn remove(ctx: &Ctx, id: &str) -> Result<Done> {
    owner(ctx)?;
    let _guard = crate::poll::hub(ctx)?.sign_in_lock(id).lock_owned().await;
    let row = lookup(ctx, id)?;
    let bridge = Bridge::load(ctx, &row)?;
    ctx.write(|tx| {
        clear(ctx, tx, id)?;
        tx.execute("DELETE FROM inbox_reply_facts WHERE id=?", [id])?;
        tx.execute("DELETE FROM inbox_reply_library WHERE id=?", [id])?;
        tx.advance::<ConnectionMachine>(id, ConnectionEvent::Remove, Some("owner removed it"))
    })?;
    if let Some(bridge) = bridge {
        bridge.delete(ctx, &row).await.map_err(|_| uncertain_unlink())?;
    }
    Ok(DONE)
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
