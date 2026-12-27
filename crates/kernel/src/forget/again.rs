//! A second look after someone was forgotten. Work that was running at that moment may have read
//! about them before and write it down after: a copy of a record, a result, a message. When that
//! work has ended, every table is searched again, and where more of them is left than was kept on
//! purpose, they are forgotten there once more.

use super::{Forget, Who, clear};
use crate::clock::{MINUTE, Ms};
use crate::job::{Job, JobCtx, JobHandler, NewJob, Outcome};
use crate::vault::Secret;
use crate::{Error, Kernel, Migration, Result, Tx};
use rusqlite::Connection;
use rusqlite::types::ValueRef;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

pub(crate) const KIND: &str = "kernel.forget_again";
/// Work that takes longer is not waited for. The long kind starts over by itself (agents' turns).
const PATIENCE: Ms = 10 * MINUTE;

/// Sealed until the second look, because it says who they are.
#[derive(Serialize, Deserialize)]
struct Left {
    who: Forget,
    /// Rows that still speak of them on purpose, by table.
    kept: BTreeMap<String, u64>,
}
#[derive(Serialize, Deserialize)]
struct Payload {
    secret: String,
    /// What was running then: job and attempt.
    jobs: Vec<(String, u32)>,
    until: Ms,
}

/// Arrange the second look, in the transaction that forgets.
pub(super) fn arrange(k: &Kernel, tx: &Tx, f: &Forget) -> Result<()> {
    let left = Left { who: f.clone(), kept: rows(tx, &f.workspace_id, &Who::new(f)?)? };
    let secret = format!("forget:{}", crate::new_id("look"));
    k.vault().put(tx, &secret, &Secret::new(serde_json::to_string(&left)?))?;
    let jobs = tx
        .prepare("SELECT id, attempts FROM jobs WHERE state='running'")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(String, u32)>>>()?;
    let payload = Payload { secret, jobs, until: tx.now + PATIENCE };
    tx.enqueue(NewJob::new(&f.workspace_id, KIND, serde_json::to_value(payload)?).attempts(10))?;
    Ok(())
}

pub(crate) struct Again;
#[async_trait::async_trait]
impl JobHandler for Again {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let p: Payload = job.payload()?;
        // A call made outside a job is over in a moment. Most jobs too.
        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(200)).await;
            if !running(&job, &p)? {
                break;
            }
        }
        if running(&job, &p)? && job.k.now() < p.until {
            return Ok(Outcome::Again { at: job.k.now() + 5000 });
        }
        look(&job.k, &p.secret)?;
        Outcome::done()
    }
    async fn gave_up(&self, k: &Kernel, job: &Job, _error: &Error) {
        if let Ok(p) = serde_json::from_value::<Payload>(job.payload.clone()) {
            let _ = k.db().write(|tx| k.vault().remove_prefix(tx, &p.secret));
        }
    }
}
fn running(job: &JobCtx, p: &Payload) -> Result<bool> {
    let then = json!(p.jobs).to_string();
    job.read(|c| {
        Ok(c.query_row(
            "SELECT EXISTS(SELECT 1 FROM json_each(?) x JOIN jobs j ON j.id = x.value->>0
             WHERE j.state='running' AND j.attempts = x.value->>1)",
            [&then],
            |r| r.get(0),
        )?)
    })
}

fn look(k: &Kernel, secret: &str) -> Result<()> {
    let Some(left) = k.vault().get(secret)? else { return Ok(()) };
    let left: Left = serde_json::from_str(left.expose())?;
    let ws = left.who.workspace_id.clone();
    let again = k.db().write_as("system:kernel", |tx| {
        let back: Vec<String> = rows(tx, &ws, &Who::new(&left.who)?)?
            .into_iter()
            .filter(|(table, n)| *n > left.kept.get(table).copied().unwrap_or(0))
            .map(|(table, _)| table)
            .collect();
        if !back.is_empty() {
            // What came back may be a new record with an id of its own.
            let f = k.recognise(tx, &left.who).unwrap_or_else(|_| left.who.clone());
            let all: Vec<Migration> = k.modules().iter().flat_map(|m| m.migrations()).collect();
            let made = made(&all);
            let of: BTreeSet<&str> = back.iter().filter_map(|t| module_of(&made, t)).collect();
            clear(k, tx, &f, Some(&of))?;
        }
        k.vault().remove_prefix(tx, secret)?;
        Ok(!back.is_empty())
    })?;
    if again {
        k.db().vacuum()?;
        k.db().checkpoint()?;
    }
    Ok(())
}

/// How many rows of each table speak of them, in this workspace or in none.
fn rows(c: &Connection, ws: &str, who: &Who) -> Result<BTreeMap<String, u64>> {
    let tables: Vec<String> = c
        .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' AND sql NOT LIKE 'CREATE VIRTUAL%'")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut out = BTreeMap::new();
    for t in tables {
        let here = c.prepare(&format!("SELECT * FROM \"{t}\" LIMIT 0"))?;
        let here = here.column_names().any(|n| n == "workspace_id");
        let here = if here { "workspace_id=?1 OR workspace_id IS NULL" } else { "?1 IS NOT NULL" };
        let mut q = c.prepare(&format!("SELECT * FROM \"{t}\" WHERE {here}"))?;
        let cols = q.column_count();
        let mut all = q.query([ws])?;
        let mut n = 0;
        while let Some(r) = all.next()? {
            let says = |i| matches!(r.get_ref(i), Ok(ValueRef::Text(t)) if std::str::from_utf8(t).is_ok_and(|t| who.is_in(t)));
            n += u64::from((0..cols).any(says));
        }
        if n > 0 {
            out.insert(t, n);
        }
    }
    Ok(out)
}

/// The tables each module made, from its own migrations. Longest names first.
fn made(all: &[Migration]) -> Vec<(String, &'static str)> {
    let mut out = Vec::new();
    for m in all {
        let words: Vec<&str> = m.sql.split_whitespace().collect();
        for (i, w) in words.iter().enumerate() {
            if !w.eq_ignore_ascii_case("TABLE") || i == 0 {
                continue;
            }
            if !["CREATE", "VIRTUAL"].iter().any(|b| words[i - 1].eq_ignore_ascii_case(b)) {
                continue;
            }
            let exists = words.get(i + 1).is_some_and(|w| w.eq_ignore_ascii_case("IF"));
            if let Some(name) = words.get(i + if exists { 4 } else { 1 }) {
                out.push((
                    name.split('(').next().unwrap_or_default().trim_matches('"').to_string(),
                    m.module,
                ));
            }
        }
    }
    out.sort_by_key(|(n, _)| std::cmp::Reverse(n.len()));
    out
}
/// `objects_fts_content` is part of `objects_fts`. `None` for the kernel's own.
fn module_of(made: &[(String, &'static str)], table: &str) -> Option<&'static str> {
    let part = |n: &str| table.strip_prefix(n).is_some_and(|r| r.starts_with('_'));
    let exact = made.iter().find(|(n, _)| n == table);
    exact.or_else(|| made.iter().find(|(n, _)| part(n))).map(|(_, m)| *m)
}
