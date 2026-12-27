//! Small database helpers, per-workspace settings, and the two ways this module asks for something
//! to happen after a change is saved: a to-do for whoever runs the service, or a call to another
//! module.

use chausar_kernel::rusqlite::{self, Connection, OptionalExtension, Params, Row, params};
use chausar_kernel::{
    Code, Ctx, Error, JobCtx, JobHandler, Kernel, NewEvent, NewJob, Outcome, Result, Tx, new_id,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

pub fn all<T>(
    c: &Connection,
    sql: &str,
    p: impl Params,
    f: impl FnMut(&Row) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    let mut q = c.prepare_cached(sql)?;
    let rows = q.query_map(p, f)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}
pub fn opt<T>(
    c: &Connection,
    sql: &str,
    p: impl Params,
    f: impl FnOnce(&Row) -> rusqlite::Result<T>,
) -> Result<Option<T>> {
    Ok(c.prepare_cached(sql)?.query_row(p, f).optional()?)
}
pub fn count(c: &Connection, sql: &str, p: impl Params) -> Result<i64> {
    Ok(c.prepare_cached(sql)?.query_row(p, |r| r.get(0))?)
}
pub fn strings(c: &Connection, sql: &str, p: impl Params) -> Result<Vec<String>> {
    all(c, sql, p, |r| r.get(0))
}
/// Tell the rest of the engine that a record changed in a way its lifecycle does not show.
pub fn changed(tx: &Tx, ws: &str, table: &str, id: &str, what: &str) -> Result<()> {
    tx.emit(NewEvent::new(ws, table, "changed", id, json!({ "what": what })))?;
    Ok(())
}

pub fn setting<T: DeserializeOwned>(c: &Connection, ws: &str, key: &str) -> Result<Option<T>> {
    let raw: Option<String> =
        opt(c, "SELECT value FROM careers_settings WHERE workspace_id=? AND key=?", [ws, key], |r| r.get(0))?;
    Ok(raw.map(|s| serde_json::from_str(&s)).transpose()?)
}
pub fn set(tx: &Tx, ws: &str, key: &str, value: &Value) -> Result<()> {
    tx.execute(
        "INSERT INTO careers_settings VALUES(?,?,?,?) ON CONFLICT DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at",
        params![ws, key, value.to_string(), tx.now],
    )?;
    Ok(())
}

/// One piece of work for whoever runs the service. The same key never creates a second one, even
/// after the first is done: that is what makes "exactly one reminder" true.
pub fn todo(
    tx: &Tx,
    ws: &str,
    candidate: Option<&str>,
    kind: &str,
    key: &str,
    detail: &str,
    data: Value,
) -> Result<bool> {
    let id = new_id("todo");
    let n = tx.execute(
        "INSERT INTO careers_todos(id,workspace_id,candidate_id,kind,key,detail,data,state,created_at,updated_at) VALUES(?,?,?,?,?,?,?,'open',?,?) ON CONFLICT DO NOTHING",
        params![id, ws, candidate, kind, key, detail, data.to_string(), tx.now, tx.now],
    )?;
    if n == 1 {
        tx.emit(NewEvent::new(
            ws,
            "careers_todos",
            "created",
            &id,
            json!({"kind": kind, "candidate_id": candidate, "detail": detail}),
        ))?;
    }
    Ok(n == 1)
}

/// Call another module once the current change is saved. `key` makes it happen at most once while
/// the call is still waiting.
pub fn after(tx: &Tx, ws: &str, op: &str, input: Value, key: &str) -> Result<()> {
    tx.enqueue(
        NewJob::new(ws, "careers.call", json!({ "op": op, "input": input, "key": key }))
            .dedupe(format!("careers.call:{op}:{key}"))
            .attempts(6),
    )?;
    Ok(())
}
/// Follow-ups this module queues for itself. They run on Chausar's own authority, so they only stop
/// or block something, or keep what a person ticked or said. Nothing here can reach anybody.
const QUEUED: &[&str] =
    &["consent.record", "outreach.exclusions_save", "outreach.hold_all", "outreach.stop", "suppression.add"];
/// Performs calls queued by `after`.
pub struct CallJob;
#[async_trait::async_trait]
impl JobHandler for CallJob {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        #[derive(serde::Deserialize)]
        struct Call {
            op: String,
            input: Value,
        }
        let c: Call = job.payload()?;
        if !QUEUED.contains(&c.op.as_str()) {
            return Err(Error::internal(format!("{} cannot be queued", c.op)));
        }
        Ok(Outcome::Done(job.step("call", || job.call(&c.op, c.input)).await?))
    }
    async fn gave_up(&self, k: &Kernel, job: &chausar_kernel::job::Job, error: &Error) {
        let Some(ws) = job.workspace_id.clone() else { return };
        let op = job.payload["op"].as_str().unwrap_or("another part").to_string();
        let done = k.db().write_as("system:careers", |tx| {
            let summary = format!("A step in {op} did not go through: {}", error.message);
            crate::flags::raise(tx, &ws, None, "ops", &format!("call:{}", job.id), &summary)
        });
        if let Err(e) = done {
            tracing::error!(error = %e.message, "could not record a failed call");
        }
    }
}

/// Call an operation that may belong to a module that is not installed here.
pub async fn maybe(ctx: &Ctx, op: &str, input: Value) -> Result<Option<Value>> {
    if !exists(ctx, op).await? {
        return Ok(None);
    }
    ctx.call(op, input).await.map(Some)
}
/// Whether this Chausar has it: an operation, or something a connected service can do, which is not
/// in the list of operations.
pub async fn exists(ctx: &Ctx, op: &str) -> Result<bool> {
    match ctx.tool(op).await {
        Ok(_) => Ok(true),
        Err(e) if e.code == Code::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}
/// Call an operation this step cannot do without.
pub async fn need(ctx: &Ctx, op: &str, what: &str, input: Value) -> Result<Value> {
    maybe(ctx, op, input).await?.ok_or_else(|| {
        Error::new(Code::Missing, format!("{what} is not available in this Chausar."))
            .recovery("Nothing was done. Try again once it is installed.")
            .detail(op)
    })
}
