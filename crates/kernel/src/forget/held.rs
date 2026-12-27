//! What Chausar holds about a person, for the file they may ask for: every module answers through
//! its `held` hook for the same person `Kernel::recognise` finds for forgetting, so the file and
//! forgetting cannot disagree about who it is.
//!
//! A hook gets a `ReadOnly` connection: it can prepare only statements that SQLite itself calls
//! read-only, on a connection that is already `query_only`. It is given no path, and writes nothing
//! anywhere else either.

use crate::{Error, Forget, Kernel, Result};
use rusqlite::{Connection, Params, Row, Statement};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A connection a `held` hook can only read through.
pub struct ReadOnly<'a>(&'a Connection);

impl<'a> ReadOnly<'a> {
    /// Only the kernel hands one out, over a read connection.
    pub(crate) fn new(c: &'a Connection) -> Self {
        Self(c)
    }
    /// A statement that reads: `SELECT` or `WITH`, and read-only by SQLite's own account.
    pub fn prepare(&self, sql: &str) -> Result<Statement<'a>> {
        let head = sql.trim_start().get(..6).unwrap_or_default().to_ascii_uppercase();
        let s = self.0.prepare(sql)?;
        if !(head.starts_with("SELECT") || head.starts_with("WITH")) || !s.readonly() {
            return Err(Error::internal("Looking at what is held about a person may only read."));
        }
        Ok(s)
    }
    pub fn query_row<T, P: Params, F: FnOnce(&Row<'_>) -> rusqlite::Result<T>>(
        &self,
        sql: &str,
        p: P,
        f: F,
    ) -> Result<T> {
        Ok(self.prepare(sql)?.query_row(p, f)?)
    }
}

/// Reading, through a full connection (forgetting, which also writes) or a `ReadOnly` one (`held`).
/// A module's lookup written against this serves both, so the two find the same rows.
pub trait Read {
    fn prepare_read(&self, sql: &str) -> Result<Statement<'_>>;
}
impl Read for Connection {
    fn prepare_read(&self, sql: &str) -> Result<Statement<'_>> {
        Ok(self.prepare(sql)?)
    }
}
impl Read for ReadOnly<'_> {
    fn prepare_read(&self, sql: &str) -> Result<Statement<'_>> {
        self.prepare(sql)
    }
}

/// One thing held about the person, as it goes into their file.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Item {
    /// What it is, in a word or two: "message", "calendar entry".
    pub kind: String,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<i64>,
    pub content: Value,
    /// The table it is from, for the test that holds the file to forgetting; not in the file.
    #[serde(skip)]
    pub table: String,
    /// Other rows whose content this item carries (a record's history), as (table, key).
    #[serde(skip)]
    pub covers: Vec<(String, String)>,
}

/// Something about them that the file leaves out on purpose, counted, and why.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LeftOut {
    /// In the words of the person who reads the file.
    pub what: String,
    pub count: usize,
    pub why: String,
    /// The tables they are from, separated by spaces.
    #[serde(skip)]
    pub table: String,
    /// The rows, for the same test; not in the file.
    #[serde(skip)]
    pub ids: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Held {
    pub items: Vec<Item>,
    pub left_out: Vec<LeftOut>,
}
impl Held {
    /// Leave out `ids` from `table`, if there are any.
    pub fn leave_out(&mut self, table: &str, what: &str, why: &str, ids: Vec<String>) {
        if !ids.is_empty() {
            self.left_out.push(LeftOut {
                what: what.into(),
                count: ids.len(),
                why: why.into(),
                table: table.into(),
                ids,
            });
        }
    }
}

/// The rows `scrub_table_with` changes for `who`, by key: for the file to count what forgetting
/// clears from other people's words.
pub fn mentioned(
    c: &impl Read,
    table: &str,
    key: &str,
    cols: &[&str],
    ws: Option<&str>,
    who: &super::Who,
) -> Result<Vec<String>> {
    let ws_clause = if ws.is_some() { "(workspace_id = ?1 OR workspace_id IS NULL)" } else { "?1 IS NULL" };
    let sql = format!("SELECT CAST({key} AS TEXT), {} FROM {table} WHERE {ws_clause}", cols.join(", "));
    let mut q = c.prepare_read(&sql)?;
    let mut rows = q.query([&ws])?;
    let mut out = vec![];
    while let Some(r) = rows.next()? {
        let texts =
            (1..=cols.len()).map(|i| r.get::<_, Option<String>>(i)).collect::<rusqlite::Result<Vec<_>>>()?;
        if texts.iter().flatten().any(|t| who.is_in(t)) {
            out.push(r.get::<_, Option<String>>(0)?.unwrap_or_default());
        }
    }
    Ok(out)
}

/// What the kernel keeps itself and forgetting clears (`forget::clear`): logs of work about them.
fn own(c: &ReadOnly<'_>, f: &Forget) -> Result<Held> {
    let ws = f.workspace_id.as_str();
    let who = super::Who::new(f)?;
    let w = Some(ws);
    let mut h = Held::default();
    let mut log: Vec<String> = {
        let mut q = c.prepare(
            "SELECT CAST(seq AS TEXT) FROM events WHERE workspace_id = ?1
             AND entity_id IN (SELECT value FROM json_each(?2)) AND data <> '{\"forgotten\":true}'",
        )?;
        q.query_map(rusqlite::params![ws, serde_json::to_string(&f.ids())?], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?
    };
    log.extend(mentioned(c, "events", "seq", &["data"], w, &who)?);
    log.sort();
    log.dedup();
    h.leave_out(
        "events",
        "The software's log of what was done to your records, and when",
        "What changed is in the file, under each record's history. If you are forgotten, what the log says about you is cleared; that something happened stays.",
        log,
    );
    let m = |table: &str, key: &str, cols: &[&str]| {
        mentioned(c, table, key, cols, if key == "rowid" { None } else { w }, &who)
    };
    let mut work = m("transitions", "id", &["reason"])?;
    work.extend(m("jobs", "id", &["payload", "result", "error"])?);
    h.leave_out(
        "transitions jobs",
        "Work the business's software did or planned that mentions you",
        "It is the business's own record of its work. If you are forgotten, what it says about you is cleared; that the work happened stays.",
        work,
    );
    h.leave_out(
        "job_steps",
        "Steps of that work that mention you",
        "It is the business's own record of its work. If you are forgotten, what it says about you is cleared; that the work happened stays.",
        m("job_steps", "rowid", &["output"])?,
    );
    h.leave_out(
        "receipts",
        "Records of messages and requests the software sent that mention you",
        "They prove what was sent and when. If you are forgotten, what they say about you is cleared; that something was sent stays.",
        m("receipts", "id", &["summary", "request", "response", "error"])?,
    );
    let mut asked =
        m("approvals", "id", &["title", "summary", "input", "facts", "because", "answer_note", "result"])?;
    asked.extend(m("decisions", "id", &["because", "summary"])?);
    h.leave_out(
        "approvals decisions",
        "Questions the business's assistants asked the owner that mention you",
        "They are between the business and its assistants. If you are forgotten, what they say about you is cleared.",
        asked,
    );
    Ok(h)
}

impl Kernel {
    /// Every module's answer about the person `f` (already recognised), by module name, and the
    /// kernel's own as "kernel". `None`: the module has no `held` hook yet.
    pub fn held(&self, c: &Connection, f: &Forget) -> Result<Vec<(&'static str, Option<Held>)>> {
        let r = ReadOnly::new(c);
        let mut out = self
            .modules()
            .iter()
            .map(|m| {
                let h = m.held(&r, f).map_err(|e| e.detail(format!("looking in {}", m.name())))?;
                Ok((m.name(), h))
            })
            .collect::<Result<Vec<_>>>()?;
        out.push(("kernel", Some(own(&r, f)?)));
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hook_can_only_read() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE t(a TEXT); INSERT INTO t VALUES('x');").unwrap();
        let r = ReadOnly::new(&c);
        assert_eq!(r.query_row("SELECT a FROM t", [], |r| r.get::<_, String>(0)).unwrap(), "x");
        assert!(r.prepare("WITH q AS (SELECT a FROM t) SELECT * FROM q").is_ok());
        for sql in [
            "DELETE FROM t",
            "UPDATE t SET a='y'",
            "INSERT INTO t VALUES('y')",
            "PRAGMA query_only=OFF",
            "WITH q AS (SELECT 1) DELETE FROM t",
            "  delete from t",
            "ATTACH ':memory:' AS other",
        ] {
            assert!(r.prepare(sql).is_err(), "{sql} was let through");
        }
        assert_eq!(c.query_row("SELECT a FROM t", [], |r| r.get::<_, String>(0)).unwrap(), "x");
    }
}
