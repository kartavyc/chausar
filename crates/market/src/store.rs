//! What the market keeps: installed playbooks and packages, with the files they were installed
//! from (for updates and three-way merges) and the items they created.

use chausar_kernel::{Error, Migration, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

pub fn migrations() -> Vec<Migration> {
    vec![
        Migration {
            module: "market",
            version: 1,
            sql: "
CREATE TABLE market_installations (
  id TEXT PRIMARY KEY,
  workspace_id TEXT NOT NULL,
  kind TEXT NOT NULL,            -- playbook | package
  ref_id TEXT NOT NULL,          -- the playbook or package id
  version TEXT NOT NULL,
  title TEXT NOT NULL,
  state TEXT NOT NULL,           -- InstallMachine state
  source TEXT NOT NULL DEFAULT '{}',
  files TEXT NOT NULL DEFAULT '{}',       -- the files as installed, after the owner's own edits
  base_files TEXT NOT NULL DEFAULT '{}',  -- the files as published, for three-way merges
  answers TEXT NOT NULL DEFAULT '{}',
  items TEXT NOT NULL DEFAULT '[]',
  previous TEXT,                 -- the installation as it was before the last update, for rollback
  error TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE INDEX market_installations_ref ON market_installations(workspace_id, kind, ref_id);
",
        },
        Migration {
            module: "market",
            version: 2,
            sql: "
-- Draft invoices a playbook prepared, one per rule, record and period, so nothing is billed twice.
CREATE TABLE market_bills (
  key TEXT PRIMARY KEY,          -- installation:rule:record:period
  workspace_id TEXT NOT NULL,
  installation TEXT NOT NULL,
  invoice TEXT NOT NULL,         -- the money.invoice_create draft
  created_at INTEGER NOT NULL
);
",
        },
        Migration {
            module: "market",
            version: 3,
            sql: "
-- A bill is claimed before its draft is made: invoice is '' until the draft exists, so a crash or
-- a second run in between never makes two drafts. What was billed is kept, so payments recorded
-- or refunded after a month was billed can be compared with it.
ALTER TABLE market_bills ADD COLUMN rule TEXT NOT NULL DEFAULT '';
ALTER TABLE market_bills ADD COLUMN record TEXT NOT NULL DEFAULT '';
ALTER TABLE market_bills ADD COLUMN period TEXT NOT NULL DEFAULT '';
ALTER TABLE market_bills ADD COLUMN notes TEXT NOT NULL DEFAULT '';
ALTER TABLE market_bills ADD COLUMN amount_minor INTEGER;
ALTER TABLE market_bills ADD COLUMN currency TEXT;
ALTER TABLE market_bills ADD COLUMN claimed_at INTEGER NOT NULL DEFAULT 0;
CREATE INDEX market_bills_inst ON market_bills(workspace_id, installation);
",
        },
        Migration {
            module: "market",
            version: 4,
            sql: "
-- Reports that cover what was recorded since the last one. A render leaves a draft with the moment
-- it covers up to; the mark moves to that moment only once outreach holds exactly that text, so a
-- report that was never prepared moves nothing.
CREATE TABLE market_report_marks (
  key TEXT PRIMARY KEY,          -- installation:record:message
  workspace_id TEXT NOT NULL,
  until_at INTEGER NOT NULL,     -- everything recorded up to here was in a prepared report
  on_day TEXT NOT NULL           -- the day that report was made, in the workspace's time zone
);
CREATE TABLE market_report_drafts (
  key TEXT NOT NULL,
  workspace_id TEXT NOT NULL,
  until_at INTEGER NOT NULL,
  on_day TEXT NOT NULL,
  text_hash TEXT NOT NULL,
  made_at INTEGER NOT NULL,
  PRIMARY KEY (key, text_hash)
);
",
        },
        Migration { module: "market", version: 5, sql: include_str!("billing.sql") },
        Migration { module: "market", version: 6, sql: include_str!("install/update/journal.sql") },
    ]
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Installation {
    pub id: String,
    pub kind: String,
    pub ref_id: String,
    pub version: String,
    pub title: String,
    pub state: String,
    pub source: Value,
    #[serde(skip_serializing_if = "BTreeMap::is_empty", default)]
    pub files: BTreeMap<String, String>,
    #[serde(skip)]
    pub base_files: BTreeMap<String, String>,
    pub answers: Map<String, Value>,
    pub items: Vec<Value>,
    pub error: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

const COLS: &str = "id, kind, ref_id, version, title, state, source, files, base_files, answers, items, error, created_at, updated_at";

fn row(r: &rusqlite::Row) -> rusqlite::Result<Installation> {
    let j = |i: usize| -> rusqlite::Result<String> { r.get(i) };
    Ok(Installation {
        id: r.get(0)?,
        kind: r.get(1)?,
        ref_id: r.get(2)?,
        version: r.get(3)?,
        title: r.get(4)?,
        state: r.get(5)?,
        source: serde_json::from_str(&j(6)?).unwrap_or(Value::Null),
        files: serde_json::from_str(&j(7)?).unwrap_or_default(),
        base_files: serde_json::from_str(&j(8)?).unwrap_or_default(),
        answers: serde_json::from_str(&j(9)?).unwrap_or_default(),
        items: serde_json::from_str(&j(10)?).unwrap_or_default(),
        error: r.get(11)?,
        created_at: r.get(12)?,
        updated_at: r.get(13)?,
    })
}

pub fn get(c: &Connection, ws: &str, id: &str) -> Result<Installation> {
    c.query_row(
        &format!("SELECT {COLS} FROM market_installations WHERE id=?1 AND workspace_id=?2"),
        params![id, ws],
        row,
    )
    .optional()?
    .ok_or_else(|| Error::not_found("installation", id))
}

pub(crate) fn with_previous(c: &Connection, ws: &str, id: &str) -> Result<(Installation, Option<String>)> {
    c.query_row(
        &format!("SELECT {COLS}, previous FROM market_installations WHERE id=?1 AND workspace_id=?2"),
        params![id, ws],
        |r| Ok((row(r)?, r.get("previous")?)),
    )
    .optional()?
    .ok_or_else(|| Error::not_found("installation", id))
}

pub fn list(c: &Connection, ws: &str, kind: Option<&str>) -> Result<Vec<Installation>> {
    let mut q = c.prepare_cached(&format!(
        "SELECT {COLS} FROM market_installations WHERE workspace_id=?1 AND (?2 IS NULL OR kind=?2) ORDER BY created_at"
    ))?;
    let rows = q.query_map(params![ws, kind], row)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}
