//! What the catalogue keeps: the owner's sources, packages read from addresses and files, the
//! keys publishers were first seen with, the owner's own signing identity, and what was installed.

use chausar_kernel::{Error, Migration, Result};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub fn migrations() -> Vec<Migration> {
    vec![Migration {
        module: "market_catalog",
        version: 1,
        sql: "
-- Places packages come from besides the catalogue that ships with Chausar. Nothing is read from
-- an address unless the owner added it here.
CREATE TABLE market_sources (
  id TEXT PRIMARY KEY,
  workspace_id TEXT NOT NULL,
  kind TEXT NOT NULL,              -- folder | address
  location TEXT NOT NULL,
  title TEXT NOT NULL,
  organisation INTEGER NOT NULL DEFAULT 0,
  problem TEXT,
  read_at INTEGER,
  created_at INTEGER NOT NULL
);
-- Packages kept as they were read: from an address when it was last read, or imported from a file.
CREATE TABLE market_kept (
  workspace_id TEXT NOT NULL,
  source_id TEXT NOT NULL,         -- a market_sources id, or 'imported'
  kind TEXT NOT NULL,
  package_id TEXT NOT NULL,
  version TEXT NOT NULL,
  hash TEXT NOT NULL,
  files TEXT NOT NULL,
  added_at INTEGER NOT NULL,
  PRIMARY KEY (workspace_id, source_id, kind, package_id, version)
);
-- The key a publisher was first installed with. Another key for the same publisher is refused.
CREATE TABLE market_keys (
  workspace_id TEXT NOT NULL,
  publisher_id TEXT NOT NULL,
  key TEXT NOT NULL,
  name TEXT NOT NULL,
  first_seen INTEGER NOT NULL,
  PRIMARY KEY (workspace_id, publisher_id)
);
-- The owner's own name as a publisher. The secret half of the key is in the vault.
CREATE TABLE market_identity (
  workspace_id TEXT PRIMARY KEY,
  publisher_id TEXT NOT NULL,
  name TEXT NOT NULL,
  key TEXT NOT NULL,
  created_at INTEGER NOT NULL
);
-- Packages installed from files: what was installed, what it made, and the version before.
CREATE TABLE market_packages (
  id TEXT PRIMARY KEY,
  workspace_id TEXT NOT NULL,
  kind TEXT NOT NULL,
  package_id TEXT NOT NULL,
  version TEXT NOT NULL,
  title TEXT NOT NULL,
  publisher TEXT NOT NULL,         -- {id, name, key?}
  source TEXT NOT NULL,            -- {id, title}
  state TEXT NOT NULL,             -- PackageMachine
  hash TEXT NOT NULL,
  files TEXT NOT NULL,
  items TEXT NOT NULL DEFAULT '[]',
  previous TEXT,                   -- {version, hash, files} before the last update
  needed_by TEXT NOT NULL DEFAULT '[]',
  error TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE INDEX market_packages_ref ON market_packages(workspace_id, kind, package_id);
",
    }]
}

chausar_kernel::machine! {
    /// A package installed from the marketplace.
    PackageMachine: "market_package" on "market_packages";
    states PackageState {
        Installing = "installing" ("Being added, one part after another."),
        Installed = "installed" ("Added. Whether it works now is in its health."),
        Failed = "failed" final ("Could not be added. Everything it had made was taken away again."),
        Removed = "removed" final ("Taken away. What stays is listed with it."),
    }
    events PackageEvent {
        Finish = "finish",
        Fail = "fail",
        Remove = "remove",
    }
    Installing: Finish => Installed, Fail => Failed;
    Installed: Remove => Removed;
}

/// Something an install made, through its owner's operation.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[schemars(rename = "MarketMade")]
pub struct Made {
    /// agent | skill | routine | workflow | dashboard | mcp
    pub kind: String,
    pub id: String,
    /// The version of it this package last put in place, for going back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "MarketPrevious")]
pub struct Previous {
    pub version: String,
    pub hash: String,
    pub files: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "MarketRow")]
pub struct Row {
    pub id: String,
    pub kind: String,
    pub package_id: String,
    pub version: String,
    pub title: String,
    pub publisher: Value,
    pub source: Value,
    pub state: String,
    pub hash: String,
    #[serde(skip)]
    pub files: BTreeMap<String, String>,
    pub items: Vec<Made>,
    #[serde(skip)]
    pub previous: Option<Previous>,
    /// Installed packages that need this one.
    pub needed_by: Vec<String>,
    pub error: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

const COLS: &str = "id, kind, package_id, version, title, publisher, source, state, hash, files, items, previous, needed_by, error, created_at, updated_at";

fn row(r: &rusqlite::Row) -> rusqlite::Result<Row> {
    let j = |i: usize| -> rusqlite::Result<String> { r.get(i) };
    Ok(Row {
        id: r.get(0)?,
        kind: r.get(1)?,
        package_id: r.get(2)?,
        version: r.get(3)?,
        title: r.get(4)?,
        publisher: serde_json::from_str(&j(5)?).unwrap_or(Value::Null),
        source: serde_json::from_str(&j(6)?).unwrap_or(Value::Null),
        state: r.get(7)?,
        hash: r.get(8)?,
        files: serde_json::from_str(&j(9)?).unwrap_or_default(),
        items: serde_json::from_str(&j(10)?).unwrap_or_default(),
        previous: r.get::<_, Option<String>>(11)?.and_then(|s| serde_json::from_str(&s).ok()),
        needed_by: serde_json::from_str(&j(12)?).unwrap_or_default(),
        error: r.get(13)?,
        created_at: r.get(14)?,
        updated_at: r.get(15)?,
    })
}

pub fn get(c: &Connection, ws: &str, id: &str) -> Result<Row> {
    c.query_row(
        &format!("SELECT {COLS} FROM market_packages WHERE id=?1 AND workspace_id=?2"),
        params![id, ws],
        row,
    )
    .optional()?
    .ok_or_else(|| Error::not_found("installed package", id))
}

/// An old id must never change the parts of a removed or unfinished package.
pub fn installed(c: &Connection, ws: &str, id: &str) -> Result<Row> {
    let row = get(c, ws, id)?;
    if row.state != "installed" {
        return Err(Error::not_found("installed package", id));
    }
    Ok(row)
}

/// Installed (and installing) packages, oldest first.
pub fn live(c: &Connection, ws: &str) -> Result<Vec<Row>> {
    let mut q = c.prepare_cached(&format!(
        "SELECT {COLS} FROM market_packages WHERE workspace_id=?1 AND state IN ('installing','installed') ORDER BY created_at, rowid"
    ))?;
    let rows = q.query_map(params![ws], row)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn find(c: &Connection, ws: &str, kind: &str, package_id: &str) -> Result<Option<Row>> {
    Ok(live(c, ws)?.into_iter().find(|r| r.kind == kind && r.package_id == package_id))
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "MarketSource")]
pub struct Source {
    pub id: String,
    /// folder | address
    pub kind: String,
    pub location: String,
    pub title: String,
    /// Shared within an organisation, not public.
    pub organisation: bool,
    /// What went wrong the last time it was read.
    pub problem: Option<String>,
    pub read_at: Option<i64>,
}

pub fn sources(c: &Connection, ws: &str) -> Result<Vec<Source>> {
    let mut q = c.prepare_cached(
        "SELECT id, kind, location, title, organisation, problem, read_at FROM market_sources WHERE workspace_id=? ORDER BY created_at",
    )?;
    let rows = q.query_map([ws], |r| {
        Ok(Source {
            id: r.get(0)?,
            kind: r.get(1)?,
            location: r.get(2)?,
            title: r.get(3)?,
            organisation: r.get::<_, i64>(4)? != 0,
            problem: r.get(5)?,
            read_at: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Kept packages by source: (source id, files).
pub fn kept(c: &Connection, ws: &str) -> Result<Vec<(String, BTreeMap<String, String>)>> {
    let mut q =
        c.prepare_cached("SELECT source_id, files FROM market_kept WHERE workspace_id=? ORDER BY added_at")?;
    let rows = q.query_map([ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    Ok(rows
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .map(|(s, f)| (s, serde_json::from_str(&f).unwrap_or_default()))
        .collect())
}

pub fn pinned_key(c: &Connection, ws: &str, publisher: &str) -> Result<Option<String>> {
    Ok(c.query_row(
        "SELECT key FROM market_keys WHERE workspace_id=? AND publisher_id=?",
        params![ws, publisher],
        |r| r.get(0),
    )
    .optional()?)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "MarketOwnIdentity")]
pub struct OwnIdentity {
    pub publisher_id: String,
    pub name: String,
    pub key: String,
    pub fingerprint: String,
}
pub fn identity(c: &Connection, ws: &str) -> Result<Option<OwnIdentity>> {
    Ok(c.query_row("SELECT publisher_id, name, key FROM market_identity WHERE workspace_id=?", [ws], |r| {
        let key: String = r.get(2)?;
        Ok(OwnIdentity {
            publisher_id: r.get(0)?,
            name: r.get(1)?,
            fingerprint: super::sign::fingerprint(&key),
            key,
        })
    })
    .optional()?)
}
