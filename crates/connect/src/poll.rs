//! Pulling what arrives: one durable polling job per connection, so no public address is needed
//! (Telegram long polling, Gmail history, IMAP, Graph delta, Slack socket mode). The cursor moves
//! in the same transaction that files the messages, so a crash neither loses nor repeats any.

mod gmail;

use crate::connection::{self, Connection};
use crate::connector::Inbound;
use crate::hub::Hub;
use crate::inbox::ingest::{self, Filed};
use chausar_kernel::{
    Code, Ctx, Error, JobCtx, JobHandler, Kernel, NewJob, Outcome, Result, SECOND, Setup, Tx,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

pub const POLL_JOB: &str = "connect.poll";
const DEFAULT_EVERY: i64 = 60;

pub fn enqueue(tx: &Tx, c: &Connection) -> Result<()> {
    tx.enqueue(
        NewJob::new(&c.workspace_id, POLL_JOB, json!({ "connection_id": c.id }))
            .dedupe(format!("poll:{}", c.id))
            .lane(format!("poll:{}", c.id))
            .attempts(8),
    )?;
    Ok(())
}

/// After a restart, make sure every working connection is being polled.
pub fn schedule_all(k: &Kernel) -> Result<()> {
    k.db().write(|tx| {
        let rows: Vec<Connection> = {
            let mut q = tx.prepare("SELECT * FROM connections WHERE state IN ('ready','needs_attention')")?;
            q.query_map([], connection::load)?.collect::<chausar_kernel::rusqlite::Result<_>>()?
        };
        for c in &rows {
            enqueue(tx, c)?;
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
        let hub = job.k.ext::<Hub>().ok_or_else(|| Error::internal("connect hub missing"))?;
        let ws = job.workspace()?;
        let (row, cursor) = job.read(|db| {
            Ok((connection::get(db, ws, &p.connection_id)?, connection::cursor(db, &p.connection_id)?))
        })?;
        if !connection::works(&row) {
            return Outcome::done();
        }
        let (adapter, _) = hub.connector(&row.connector)?;
        let conn = hub.conn(&job, row.clone())?;
        let result = adapter.poll(&conn, cursor.clone()).await;
        // Do not file late arrivals, change a replacement account's state or
        // restore a cursor that was cleared when the owner disconnected.
        job.write(|tx| {
            let current = connection::get(tx, ws, &row.id)?;
            if !connection::works(&current) {
                return Outcome::done();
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
            {
                return Ok(Outcome::Again { at: tx.now + 5 * SECOND });
            }
            let batch = match result {
                Ok(None) => return Outcome::done(),
                Ok(Some(b)) => b,
                Err(e) if e.code == Code::AuthRequired => {
                    connection::record_problem(tx, &current, &e.message, true)?;
                    return Outcome::done();
                }
                Err(e) if e.code == Code::RateLimited => {
                    let wait = e
                        .data
                        .as_ref()
                        .and_then(|d| d.get("retry_after"))
                        .and_then(Value::as_i64)
                        .unwrap_or(60)
                        .clamp(1, 86400);
                    return Ok(Outcome::Again { at: tx.now + wait * SECOND });
                }
                Err(e) => return Err(e),
            };
            ingest::file(tx, &current, &batch.items)?;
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
            Ok(Outcome::Again { at })
        })
    }
}

pub fn register(s: &mut Setup) {
    gmail::register(s);
    s.job(POLL_JOB, Poller);
}

pub fn hub(ctx: &Ctx) -> Result<Arc<Hub>> {
    ctx.k.ext::<Hub>().ok_or_else(|| Error::internal("connect hub missing"))
}
