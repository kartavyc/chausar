//! Pulling what arrives: one durable polling job per connection, so no public address is needed
//! (Telegram long polling, Gmail history, IMAP, Graph delta, Slack socket mode). The cursor moves
//! in the same transaction that files the messages, so a crash neither loses nor repeats any.

mod gmail;
mod mail_folders;
pub(crate) mod teams;

use crate::adapters::chat::discord;
use crate::connection::{self, Connection};
use crate::connector::Inbound;
use crate::hub::Hub;
use crate::inbox::ingest::{self, Filed};
use chausar_kernel::{
    Code, Ctx, Error, JobCtx, JobHandler, Kernel, Ms, NewJob, Outcome, Result, SECOND, Setup, Tx,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

pub const POLL_JOB: &str = "connect.poll";
const DEFAULT_EVERY: i64 = 60;

pub fn enqueue(tx: &Tx, c: &Connection) -> Result<()> {
    if c.connector == crate::adapters::teams::ID && connection::cursor(tx, &c.id)?.is_none() {
        return Ok(());
    }
    if c.connector == "discord" && !discord::listening(&c.config) {
        return Ok(());
    }
    tx.enqueue(
        NewJob::new(&c.workspace_id, POLL_JOB, json!({ "connection_id": c.id }))
            .dedupe(format!("poll:{}", c.id))
            .lane(format!("poll:{}", c.id))
            .attempts(8),
    )?;
    mail_folders::resume(tx, c)
}

/// A running poll may already have returned Done to the runner. Retire it in the
/// mode transaction so its eventual settlement cannot swallow a new listener.
pub(crate) fn discord_mode_changed(ctx: &Ctx, tx: &Tx, c: &Connection) -> Result<()> {
    use chausar_kernel::rusqlite::OptionalExtension;
    let old: Option<String> = tx
        .query_row(
            "SELECT id FROM jobs WHERE dedupe=? AND state IN ('queued','running','waiting')",
            [format!("poll:{}", c.id)],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = old {
        tx.cancel_job(&id, "Discord listening changed")?;
    }
    let hub = hub(ctx)?;
    let id = c.id.clone();
    tx.after_commit(move || hub.discord.forget(&id));
    enqueue(tx, c)
}

/// After a restart, make sure every working connection is being polled.
pub fn schedule_all(k: &Kernel) -> Result<()> {
    let hub = k.ext::<Hub>().ok_or_else(|| Error::internal("connect hub missing"))?;
    k.db().write(|tx| {
        let rows: Vec<Connection> = {
            let mut q = tx.prepare("SELECT * FROM connections WHERE state IN ('ready','needs_attention')")?;
            q.query_map([], connection::load)?.collect::<chausar_kernel::rusqlite::Result<_>>()?
        };
        for c in &rows {
            // Older moves may have woken before the missing sign-in was recorded.
            if connection::works(c) && !connection::expire_if_missing(tx, &hub, c)? {
                enqueue(tx, c)?;
            }
        }
        Ok(())
    })
}

/// File items and move the cursor together.
pub fn receive(ctx: &Ctx, c: &Connection, items: &[Inbound], cursor: Option<&Value>) -> Result<Filed> {
    ctx.write(|tx| {
        let f = ingest::file(tx, c, items)?;
        if let Some(cur) = cursor {
            connection::set_cursor(tx, &c.id, cur)?;
        }
        Ok(f)
    })
}

struct Poller;
#[async_trait::async_trait]
impl JobHandler for Poller {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        #[derive(Deserialize)]
        struct P {
            connection_id: String,
        }
        let p: P = job.payload()?;
        match poll_once(&job, &p.connection_id, Some(&job.job.id)).await? {
            Pass::Stopped | Pass::Expired(_) => Outcome::done(),
            Pass::Changed | Pass::Busy => Ok(Outcome::Again { at: job.k.now() + 5 * SECOND }),
            Pass::Throttled(at, _) | Pass::Checked(at, _) => Ok(Outcome::Again { at }),
        }
    }
}

// A recorded sign-in failure or pause must survive the error shown to the person.
enum Pass {
    Stopped,
    Changed,
    Busy,
    Expired(Error),
    Throttled(Ms, Error),
    Checked(Ms, Option<gmail::GmailCheck>),
}

async fn poll_once(ctx: &Ctx, id: &str, job: Option<&str>) -> Result<Pass> {
    let manual_gmail = job.is_none();
    // A cancelled handler can still be starting or finishing a Gateway read.
    let retired = |db: &chausar_kernel::rusqlite::Connection| -> Result<bool> {
        Ok(!db.prepare_cached("SELECT 1 FROM jobs WHERE id=? AND state='running'")?.exists([job])?)
    };
    let hub = hub(ctx)?;
    let ws = ctx.workspace()?;
    let Some((row, guard, cursor, bot_revision)) = ctx.read(|db| {
        let row = connection::get(db, ws, id)?;
        if row.connector == "discord" && retired(db)? {
            return Ok(None);
        }
        let guard = if row.connector == "gmail" {
            // Separate from OAuth token refresh so a page can refresh its own token.
            hub.refresh_lock(&format!("poll:{id}")).try_lock_owned().ok()
        } else {
            None
        };
        let bot_revision = if row.connector == "telegram" {
            crate::adapters::telegram::revision(ctx, db, id)?
        } else if row.connector == "discord" {
            crate::adapters::chat::discord::revision(ctx, db, id)?
        } else {
            None
        };
        Ok(Some((row, guard, connection::cursor(db, id)?, bot_revision)))
    })?
    else {
        return Ok(Pass::Stopped);
    };
    if !connection::works(&row) || (manual_gmail && (row.connector != "gmail" || row.orphaned)) {
        return Ok(Pass::Stopped);
    }
    if row.connector == "gmail" {
        if guard.is_none() {
            return Ok(Pass::Busy);
        }
        if let Some(at) = cursor.as_ref().and_then(|v| v["retry_at"].as_i64()).filter(|at| *at > ctx.k.now())
        {
            return Ok(Pass::Throttled(
                at,
                Error::new(Code::RateLimited, "Gmail asked us to wait before checking again."),
            ));
        }
    }
    let (adapter, _) = hub.connector(&row.connector)?;
    let conn = hub.conn(ctx, row.clone())?;
    let result = adapter.poll(&conn, cursor.clone()).await;
    // Do not file late arrivals, change a replacement account's state or
    // restore a cursor that was cleared when the owner disconnected.
    ctx.write(|tx| {
        let current = connection::get(tx, ws, &row.id)?;
        if !connection::works(&current) || (row.connector == "discord" && retired(tx)?) {
            return Ok(Pass::Stopped);
        }
        if current.updated_at != row.updated_at
            || current.connector != row.connector
            || current.state != row.state
            || current.config != row.config
            || current.orphaned != row.orphaned
            || current.belongs_to.as_ref().map(|x| (&x.type_, &x.id))
                != row.belongs_to.as_ref().map(|x| (&x.type_, &x.id))
            || current.account.as_ref().map(|a| (&a.id, &a.email))
                != row.account.as_ref().map(|a| (&a.id, &a.email))
            || connection::cursor(tx, &row.id)? != cursor
            || (row.connector == "telegram"
                && crate::adapters::telegram::revision(ctx, tx, id)? != bot_revision)
            || (row.connector == "discord"
                && crate::adapters::chat::discord::revision(ctx, tx, id)? != bot_revision)
        {
            return Ok(Pass::Changed);
        }
        let batch = match result {
            Ok(None) => return Ok(Pass::Stopped),
            Ok(Some(b)) => b,
            Err(e) if e.code == Code::AuthRequired => {
                connection::record_problem(tx, &current, &e.message, true)?;
                return Ok(Pass::Expired(e));
            }
            Err(e) if e.code == Code::RateLimited => {
                let wait = e
                    .data
                    .as_ref()
                    .and_then(|d| d.get("retry_after"))
                    .and_then(Value::as_i64)
                    .unwrap_or(60)
                    .clamp(1, 86400);
                let at = tx.now + wait * SECOND;
                if row.connector == "gmail" {
                    let mut paused = cursor.unwrap_or_else(|| json!({}));
                    paused["retry_at"] = json!(at);
                    connection::set_cursor(tx, &row.id, &paused)?;
                    if manual_gmail {
                        enqueue(tx, &current)?;
                    }
                }
                return Ok(Pass::Throttled(at, e));
            }
            Err(e) => return Err(e),
        };
        if current.connector == crate::adapters::teams::ID {
            crate::mcp::restrictions::require_personal(tx, ws)?;
        }
        let filed = if current.connector == "telegram" {
            ingest::file_telegram(ctx, tx, &current, &batch.items)?
        } else if current.connector == "discord" {
            ingest::file_discord(ctx, tx, &current, &batch.items)?
        } else {
            ingest::file_poll(tx, &current, &batch.items)?
        };
        if let Some(cur) = batch.cursor.as_ref() {
            connection::set_cursor(tx, &row.id, cur)?;
        }
        tx.execute(
            "UPDATE connections SET last_used_at=?1,last_ok_at=?1 WHERE id=?2",
            chausar_kernel::rusqlite::params![tx.now, row.id],
        )?;
        let every = row
            .config
            .get("poll_seconds")
            .and_then(|v| v.as_i64().or_else(|| v.as_str()?.parse().ok()))
            .unwrap_or(DEFAULT_EVERY)
            .clamp(5, 31_536_000);
        let at = if batch.more { tx.now } else { tx.now + every * SECOND };
        let report = if manual_gmail {
            // Restore an exhausted background job. Dedupe leaves a working one in place.
            enqueue(tx, &current)?;
            if batch.more {
                tx.execute(
                    "UPDATE jobs SET run_at=min(run_at,?1) WHERE dedupe=?2 AND state='queued'",
                    chausar_kernel::rusqlite::params![tx.now, format!("poll:{}", row.id)],
                )?;
            }
            Some(gmail::report(&row.id, cursor.as_ref(), &batch, &filed))
        } else {
            None
        };
        Ok(Pass::Checked(at, report))
    })
}

pub fn register(s: &mut Setup) {
    gmail::register(s);
    mail_folders::register(s);
    teams::register(s);
    s.job(POLL_JOB, Poller);
}

pub fn hub(ctx: &Ctx) -> Result<Arc<Hub>> {
    ctx.k.ext::<Hub>().ok_or_else(|| Error::internal("connect hub missing"))
}
