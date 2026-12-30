//! How far this engine's database had come, kept outside it, so a copy put back is noticed.
//!
//! A backup brought back, or a copy put back by hand (Finder, Time Machine, a disk image, a server
//! snapshot), is an older database. Without this, every yes in it would count again: two approved
//! messages that already left would leave a second time, a revoked phone would be let in, a
//! withdrawn consent would be given again.
//!
//! The engine writes a mark: the line of history the data is on (an id kept in `settings`, new
//! at every put back), every earlier line, and the sequence number of its newest event on its
//! line. Numbers are only compared on the same line: a copy from an earlier line is put back
//! whatever its number says, so an older copy and then a newer one are both noticed (finding 53). It is sealed with the engine's key and written to the home
//! (`mark.sealed`) and, when the engine runs from the command line or the app, also to a witness
//! beside the home (`../.chausar-marks/`), so a home folder put back on its own is noticed too. It is
//! written a moment after anything changes, before anything leaves this computer
//! (`Ctx::external`, after its receipt is written, so a copy made before can never be ahead) and when
//! the engine stops.
//!
//! At open, a database that is behind its mark, one that is not the database the mark is of, or
//! one with no mark at all (a new computer, or a home from before marks) is put back: every
//! workspace is held asleep (`hold::Why::PutBack`) until the owner has seen what would start and
//! switched it on, exactly as a workspace moved here arrives. Earlier yeses then no longer count
//! unless the owner keeps them. The page says from when the data is; whatever left after that is
//! unknown, because the receipts of it are not in the copy.
//!
//! What may only be decided forward travels in the mark too and is put back over the old copy before
//! anything runs, when the copy is of the same database ([`CARRIED`], [`NEWEST`], [`STILL`]):
//! forgotten people, do-not-contact entries, consents and their withdrawals, devices and their
//! roles, revocations and workspaces, rules and their limits and uses, who may use what, the safe's
//! keys, invoice number series, which service is at work after a careers move. They are taken as they were at the mark, so a later yes counts as
//! much as a later no.
//!
//! Not noticed: a whole computer put back together with its witness, and a copy made and put back
//! within the second before the next mark when nothing left in between.

use crate::db::Tx;
use crate::policy::spending;
use crate::vault::{
    BROWSER_SAVED_SIGNIN_PREFIX, MAIL_REPLY_PREFIX, browser_saved_signin_glob, clear_browser_saved_signins,
};
use crate::{Kernel, Ms, Result, hold};
use rusqlite::types::{Value as Sql, ValueRef};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

pub(crate) mod browser_signins;

#[cfg(test)]
mod browser_signin_tests;

/// The name of the line of history this data is on. Every put back starts a new line, so a copy
/// from any earlier line, older or newer than another, is told apart by its name, not its number.
const LINEAGE: &str = "engine.lineage";
/// Every earlier line this data came from (a JSON list), kept so the mark knows them all.
const PAST: &str = "engine.lineage.past";
const PUT_BACK: &str = "engine.put_back";
/// The last put-back noticed, never removed: a module that could not have its state carried (an
/// `Other` or `NoMark` copy) asks its own question again when its answer is older than this.
const LAST: &str = "engine.put_back.last";
const FILE: &str = "mark.sealed";
/// What left this computer, kept beside the mark in parts: each write adds only the receipts that
/// changed since the last one, so its cost does not grow with the home. See [`receipts`].
const JOURNAL: &str = "mark.receipts";
/// The columns of a receipt the mark keeps: what it is and how far it got, nothing readable about
/// whom it was for (forgetting a person clears those, and a part written earlier would keep them).
const KEPT: &[&str] = &["id", "workspace_id", "tool", "key", "state", "attempts", "created_at", "updated_at"];
/// Folded together again when this many parts were added since.
const FOLD_AFTER: usize = 256;

/// Tables taken whole as they were at the mark: what may only be decided forward.
pub const CARRIED: &[&str] = &[
    // the kernel's: forgotten people (salted hashes), rules and their uses, the safe
    "forgotten_addresses",
    "policies",
    "secrets",
    // business: addresses not to write to (hashes), invoice number series
    "suppressions",
    "money_series",
    // outreach: do-not-contact entries, consents given and withdrawn
    "outreach_suppressions",
    "consent_records",
    // server: devices with their roles, workspaces and revocations
    "devices",
    // who may use what
    "provider_allowed",
    "careers_access",
    "browser_profile_agents",
    "browser_site_permissions",
    // careers: which service is at work after a move to Chausar, so an old one is not taken as live
    "careers_cutovers",
    "careers_enabled",
    "careers_shadows",
];
/// Columns taken as they were at the mark, for rows the copy still has: `(table, key, columns)`.
pub const NEWEST: &[(&str, &str, &[&str])] = &[
    ("inbox_people", "id", &["opted_out_at", "opt_out_note"]),
    ("dashboard_shares", "token_hash", &["revoked_at"]),
    ("careers_pages", "token_hash", &["expires_at"]),
    ("agents", "id", &["profile"]),
    ("routines", "id", &["state"]),
];
/// Rows the copy has but the database at the mark no longer had are removed: `(table, key)`.
/// An account removed after the copy was made does not come back.
pub const STILL: &[(&str, &str)] = &[
    ("connections", "id"),
    ("inbox_reply_facts", "id"),
    ("inbox_reply_library", "id"),
    ("inbox_business_notes", "id"),
];

/// Why a database was taken as put back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// Behind how far it had come: a backup brought back, or an older copy put back.
    Behind,
    /// Not the database the mark is of.
    Other,
    /// No mark: a new computer, a home copied without it, or a home from before marks.
    NoMark,
    /// As far as its mark, but opened in another place than the one it last ran in: the whole
    /// folder copied to another computer, or to another folder on this one (finding 60).
    Elsewhere,
}
/// What the owner is told about a database that was put back.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PutBack {
    pub why: Why,
    /// The newest change in the data that was put back.
    pub data_from: Option<Ms>,
    /// When the engine had last marked how far it had come, if it knew.
    pub had_come_to: Option<Ms>,
    pub noticed_at: Ms,
    /// What was taken over from the mark, by table, so later decisions hold.
    pub carried: BTreeMap<String, usize>,
    /// What could not be put back as it was at the mark: the owner decides before anything that
    /// depends on it acts again.
    #[serde(default)]
    pub not_put_back: Vec<NotPut>,
    /// It last ran in another place. The old place may still be working: only one of the two may.
    #[serde(default)]
    pub elsewhere: bool,
}

/// One row, or part of one: `[column, value]` pairs.
type Row = Vec<(String, Value)>;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Mark {
    v: u32,
    lineage: String,
    /// Every earlier line of this data. A copy on one of them is a copy put back.
    #[serde(default)]
    past: Vec<String>,
    seq: i64,
    at: Ms,
    /// The place it was written in ([`place`]). Empty in a mark from before places.
    #[serde(default)]
    place: String,
    // A database rollback must not silently raise or clear the host's ceiling.
    #[serde(default)]
    spending_limit: Option<String>,
    /// Rows by table, each a list of `[column, value]`.
    carried: BTreeMap<String, Vec<Vec<(String, Value)>>>,
    newest: BTreeMap<String, Vec<(Value, Row)>>,
    still: BTreeMap<String, Vec<Value>>,
}

static WITNESS: OnceLock<PathBuf> = OnceLock::new();

/// This place: something of the folder that a copy does not take along. On Unix the folder's own
/// file number (inode), which stays the same when the folder or a folder above it is renamed, or
/// its disk is attached elsewhere, and is new for any copy, on this computer or another. Elsewhere
/// the folder's full path. Only a hash of it is kept, sealed inside the mark, and never shown.
fn place(root: &Path) -> String {
    #[cfg(unix)]
    let what = {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(root).map(|m| format!("ino {}", m.ino())).ok()
    };
    #[cfg(not(unix))]
    let what: Option<String> = None;
    let what = what.unwrap_or_else(|| {
        let p = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        format!("path {}", p.to_string_lossy())
    });
    let id = hex::encode(Sha256::digest(format!("chausar place {what}").as_bytes()));
    id[..24].to_string()
}
static WRITING: Mutex<()> = Mutex::new(());
/// Per home: the newest event the receipts kept beside the mark have reached, and how many parts
/// were added since they were folded together. None until folded at open.
static JOURNALS: Mutex<BTreeMap<PathBuf, (i64, usize)>> = Mutex::new(BTreeMap::new());
/// The same for the uses of rules: the newest row kept (by rowid), and parts added since folding.
static USES: Mutex<BTreeMap<PathBuf, (i64, usize)>> = Mutex::new(BTreeMap::new());

/// Also keep the mark in `dir`, outside the home. Set once, before the kernel opens.
pub fn witness(dir: impl Into<PathBuf>) {
    let _ = WITNESS.set(dir.into());
}
/// Where the command line and the app keep the witness: beside the home, not in it.
pub fn witness_beside(home: &Path) -> Option<PathBuf> {
    home.parent().map(|p| p.join(".chausar-marks"))
}
fn witness_file(root: &Path) -> Option<PathBuf> {
    let dir = WITNESS.get()?;
    let id = hex::encode(Sha256::digest(root.to_string_lossy().as_bytes()));
    Some(dir.join(format!("{}.sealed", &id[..24])))
}

fn sql_json(v: ValueRef) -> Value {
    match v {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => json!({ "i": i }),
        ValueRef::Real(r) => json!({ "r": r }),
        ValueRef::Text(t) => json!({ "t": String::from_utf8_lossy(t) }),
        ValueRef::Blob(b) => json!({ "b": hex::encode(b) }),
    }
}
fn json_sql(v: &Value) -> Sql {
    match v {
        Value::Object(o) => {
            if let Some(i) = o.get("i").and_then(Value::as_i64) {
                Sql::Integer(i)
            } else if let Some(r) = o.get("r").and_then(Value::as_f64) {
                Sql::Real(r)
            } else if let Some(t) = o.get("t").and_then(Value::as_str) {
                Sql::Text(t.to_string())
            } else if let Some(b) = o.get("b").and_then(Value::as_str) {
                Sql::Blob(hex::decode(b).unwrap_or_default())
            } else {
                Sql::Null
            }
        }
        _ => Sql::Null,
    }
}
fn has(c: &Connection, table: &str) -> Result<bool> {
    Ok(c.query_row("SELECT 1 FROM sqlite_master WHERE type='table' AND name=?", [table], |_| Ok(()))
        .optional()?
        .is_some())
}
fn columns(c: &Connection, table: &str) -> Result<Vec<String>> {
    let mut q = c.prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))?;
    Ok(q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}
/// Identifies this line of the engine's data. A detected restore or copy starts a new line.
pub fn lineage(c: &Connection) -> Result<Option<String>> {
    Ok(c.query_row("SELECT value FROM settings WHERE key=?", [LINEAGE], |r| r.get(0)).optional()?)
}
fn past(c: &Connection) -> Result<Vec<String>> {
    let v: Option<String> =
        c.query_row("SELECT value FROM settings WHERE key=?", [PAST], |r| r.get(0)).optional()?;
    Ok(v.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default())
}

/// The mark of the database as it is now.
fn now_mark(c: &Connection, at: Ms) -> Result<Mark> {
    let lineage = lineage(c)?.unwrap_or_default();
    let seq: i64 = c.query_row("SELECT coalesce(max(seq),0) FROM events", [], |r| r.get(0))?;
    let mut m = Mark {
        v: 2,
        lineage,
        past: past(c)?,
        seq,
        at,
        place: String::new(),
        spending_limit: c
            .query_row("SELECT value FROM settings WHERE key=?", [spending::KEY], |r| r.get(0))
            .optional()?,
        carried: BTreeMap::new(),
        newest: BTreeMap::new(),
        still: BTreeMap::new(),
    };
    for t in CARRIED {
        if !has(c, t)? {
            continue;
        }
        let cols = columns(c, t)?;
        let (filter, args) = if *t == "secrets" {
            (
                " WHERE name NOT GLOB ? AND name NOT GLOB ?",
                vec![browser_saved_signin_glob(), format!("{MAIL_REPLY_PREFIX}*")],
            )
        } else {
            ("", vec![])
        };
        let mut q = c.prepare(&format!("SELECT * FROM \"{t}\"{filter}"))?;
        let rows = q
            .query_map(rusqlite::params_from_iter(args), |r| {
                (0..cols.len())
                    .map(|i| Ok((cols[i].clone(), sql_json(r.get_ref(i)?))))
                    .collect::<rusqlite::Result<Vec<_>>>()
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        m.carried.insert(t.to_string(), rows);
    }
    for (t, key, cols) in NEWEST {
        if !has(c, t)? {
            continue;
        }
        let have = columns(c, t)?;
        let cols: Vec<&str> = cols.iter().copied().filter(|x| have.iter().any(|h| h == x)).collect();
        if cols.is_empty() {
            continue;
        }
        let list = cols.iter().map(|x| format!("\"{x}\"")).collect::<Vec<_>>().join(",");
        let mut q = c.prepare(&format!("SELECT \"{key}\", {list} FROM \"{t}\""))?;
        let rows = q
            .query_map([], |r| {
                let k = sql_json(r.get_ref(0)?);
                let vals = (0..cols.len())
                    .map(|i| Ok((cols[i].to_string(), sql_json(r.get_ref(i + 1)?))))
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok((k, vals))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        m.newest.insert(t.to_string(), rows);
    }
    for (t, key) in STILL {
        if !has(c, t)? {
            continue;
        }
        // Disconnect is a state change, not a deletion. Keep the ids that
        // may survive recovery, never credentials or the text of reply facts.
        let filter = if *t == "connections" { " WHERE state <> 'removed'" } else { "" };
        let mut q = c.prepare(&format!("SELECT \"{key}\" FROM \"{t}\"{filter}"))?;
        let keys = q.query_map([], |r| Ok(sql_json(r.get_ref(0)?)))?.collect::<rusqlite::Result<_>>()?;
        m.still.insert(t.to_string(), keys);
    }
    Ok(m)
}

fn write_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension("tmp");
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}
fn read_file(k: &Kernel, path: &Path) -> Option<Mark> {
    let sealed = std::fs::read(path).ok()?;
    let plain = k.vault().sealer().open(&sealed).ok()?;
    serde_json::from_slice(&plain).ok()
}

/// Write the mark now, to the home and the witness. Anything that leaves this computer waits for it.
pub fn write(k: &Kernel) -> Result<()> {
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let mut m = k.db().read(|c| now_mark(c, k.now()))?;
    m.place = place(k.home().root());
    let sealed = k.vault().sealer().seal(&serde_json::to_vec(&m)?)?;
    let root = k.home().root();
    receipts::add(k)?;
    uses::add(k)?;
    write_file(&root.join(FILE), &sealed)
        .map_err(|e| crate::Error::internal(format!("could not write how far the data has come: {e}")))?;
    if let Some(w) = witness_file(root)
        && let Err(e) = write_file(&w, &sealed)
    {
        tracing::warn!(error = %e, witness = %w.display(), "could not write the witness of how far the data has come");
    }
    Ok(())
}

/// At open, before anything runs. `fresh` when the database was made just now.
pub(crate) fn check(k: &Kernel, fresh: bool) -> Result<()> {
    // Whatever this process knew of the receipts beside the mark, they are folded again from here.
    JOURNALS.lock().unwrap_or_else(|e| e.into_inner()).remove(k.home().root());
    USES.lock().unwrap_or_else(|e| e.into_inner()).remove(k.home().root());
    let had = k.db().read(lineage)?;
    if had.is_none() {
        let id = crate::new_id("lin");
        k.db().write(|tx| {
            tx.execute(
                "INSERT INTO settings(key,value,updated_at) VALUES(?,?,?)",
                params![LINEAGE, id, tx.now],
            )?;
            Ok(())
        })?;
    }
    if fresh {
        browser_signins::check(k)?;
        return write(k);
    }
    let root = k.home().root().to_path_buf();
    let marks: Vec<Mark> = [Some(root.join(FILE)), witness_file(&root)]
        .into_iter()
        .flatten()
        .filter_map(|p| read_file(k, &p))
        .collect();
    let mine = k.db().read(lineage)?.unwrap_or_default();
    // The mark written last says where the data had come to; the other is older.
    let best = marks.iter().max_by_key(|m| (m.at, m.seq));
    let seq = k.db().last_seq()?;
    // Opened in another place: its mark was written somewhere else, or the witness kept beside
    // the homes of this computer has a folder but nothing for this one, which a mark in the home
    // says it had.
    let here = place(&root);
    let witness_lost = witness_file(&root)
        .is_some_and(|w| w.parent().is_some_and(Path::exists) && !w.exists())
        && root.join(FILE).exists();
    let elsewhere = best.is_some_and(|m| !m.place.is_empty() && m.place != here) || witness_lost;
    let why = match best {
        // A mark that cannot be read counts as none: the engine cannot tell, so it holds.
        None => Some(Why::NoMark),
        // A home from before lines: an older copy of this one.
        Some(_) if had.is_none() => Some(Why::Behind),
        Some(m) if m.lineage == mine && m.seq > seq => Some(Why::Behind),
        Some(m) if m.lineage == mine => None,
        // On a line this data has left: put back, whatever its number says.
        Some(m) if m.past.contains(&mine) => Some(Why::Behind),
        Some(_) => Some(Why::Other),
    };
    let why = why.or(elsewhere.then_some(Why::Elsewhere));
    if let Some(why) = why {
        let from = best.filter(|_| why == Why::Behind);
        let left = if from.is_some() { receipts::read(k) } else { vec![] };
        let used = if from.is_some() { uses::read(k) } else { vec![] };
        put_back(k, why, from, best, &left, &used, elsewhere)?;
        tracing::warn!(
            ?why,
            "this data was put back from a copy; every workspace is asleep until the owner looks"
        );
    }
    browser_signins::check(k)?;
    write(k)
}

fn put_back(
    k: &Kernel,
    why: Why,
    from: Option<&Mark>,
    latest: Option<&Mark>,
    left: &[Row],
    used: &[Row],
    elsewhere: bool,
) -> Result<()> {
    k.db().write(|tx| {
        clear_browser_saved_signins(tx)?;
        // A working copy may already have been sent or discarded. Its version
        // and vault value must come from the same uninterrupted editor history.
        if has(tx, "inbox_mail_recovery")? {
            tx.execute("DELETE FROM inbox_mail_recovery", [])?;
        }
        if has(tx, "secrets")? {
            tx.execute("DELETE FROM secrets WHERE name GLOB ?", [format!("{MAIL_REPLY_PREFIX}*")])?;
        }
        // A previous account pool may have been turned off since the backup.
        // Requiring a fresh review also invalidates waiting offers.
        tx.execute("DELETE FROM settings WHERE key GLOB 'account:primary-pool:*'", [])?;
        // A copy cannot prove uninterrupted permission to draft from a Slack
        // thread. Keep the conversation and routing preferences, but require
        // a fresh grant. Old queued jobs are tied to the previous grant ID.
        if has(tx, "inbox_slack_reviews")? {
            tx.execute("DELETE FROM inbox_slack_reviews", [])?;
        }
        // A restored copy cannot prove that note sharing is still allowed.
        // Even while held, show retained notes as private. The mark contains
        // IDs only and drops any note forgotten or replaced since the copy.
        if has(tx, "inbox_business_notes")? {
            tx.execute("UPDATE inbox_business_notes SET binding='' WHERE binding<>''", [])?;
        }
        // An invitation pending in this copy may have been used or withdrawn
        // since. Requiring a new code preserves departures and revocations,
        // including if the clock moves back. Keep redemption history intact.
        if has(tx, "pairings")? {
            tx.execute("UPDATE pairings SET expires_at=0 WHERE used_at IS NULL AND expires_at>0", [])?;
        }
        let data_from: Option<Ms> = tx.query_row("SELECT max(at) FROM events", [], |r| r.get(0))?;
        let mut carried = BTreeMap::new();
        let mut not_put_back = vec![];
        // A new line starts here. It remembers every line before it: the mark's, this copy's own,
        // and the ones this copy came from, so none of them can come back unnoticed.
        let mut lines = past(tx)?;
        lines.extend(had_lineage(tx)?);
        if let Some(m) = from.or(latest) {
            lines.extend(m.past.iter().cloned());
            lines.push(m.lineage.clone());
        }
        lines.sort();
        lines.dedup();
        for (key, value) in [(LINEAGE, crate::new_id("lin")), (PAST, serde_json::to_string(&lines)?)] {
            tx.execute(
                "INSERT INTO settings(key,value,updated_at) VALUES(?,?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at",
                params![key, value, tx.now],
            )?;
        }
        if let Some(m) = from {
            carry(tx, m, &mut carried, &mut not_put_back)?;
            if let Some(limit) = &m.spending_limit {
                tx.execute(
                    "INSERT INTO settings(key,value,updated_at) VALUES(?1,?2,?3) ON CONFLICT(key) DO UPDATE SET value=?2, updated_at=?3",
                    params![spending::KEY, limit, tx.now],
                )?;
            }
            // A mark from before the receipts were kept beside it has them inside.
            let mut left = left.to_vec();
            left.extend(m.carried.get("receipts").into_iter().flatten().cloned());
            let payments = in_savepoint(tx, || receipts::carry_payments(tx, &left));
            settle("account_payments", left.len(), payments, &mut carried, &mut not_put_back);
            let r = in_savepoint(tx, || receipts::carry(tx, &left));
            settle("receipts", left.len(), r, &mut carried, &mut not_put_back);
            let r = in_savepoint(tx, || uses::carry(tx, used));
            settle("policy_uses", used.len(), r, &mut carried, &mut not_put_back);
        }
        let mut q = tx.prepare("SELECT id FROM workspaces WHERE id NOT IN (SELECT workspace_id FROM holds WHERE why<>'operator')")?;
        let all: Vec<String> = q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        drop(q);
        for ws in all {
            hold::put(tx, &ws, hold::Why::PutBack)?;
        }
        let said = PutBack {
            why,
            data_from,
            had_come_to: from.map(|m| m.at),
            noticed_at: tx.now,
            carried,
            not_put_back,
            elsewhere,
        };
        tx.execute(
            "INSERT INTO settings(key,value,updated_at) VALUES(?,?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at",
            params![PUT_BACK, serde_json::to_string(&said)?, tx.now],
        )?;
        tx.execute(
            "INSERT INTO settings(key,value,updated_at) VALUES(?,?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at",
            params![LAST, serde_json::to_string(&said)?, tx.now],
        )?;
        Ok(())
    })
}
fn had_lineage(tx: &Tx) -> Result<Option<String>> {
    lineage(tx)
}

/// Put what may only be decided forward back as it was at the mark.
///
/// Never by emptying a table and filling it again: that would set off a module's triggers (consents
/// are never removed) and take child rows along. Rows are compared by primary key: what is missing
/// is added, what differs is changed, and only what the mark no longer has is removed. A table
/// that only grows ([`ONLY_GROWS`], or one with unreviewed triggers) gets additions only. Each
/// table goes in its own savepoint; what does not go in is named in `not_put_back`.
fn carry(tx: &Tx, m: &Mark, counts: &mut BTreeMap<String, usize>, failed: &mut Vec<NotPut>) -> Result<()> {
    for (t, rows) in &m.carried {
        if t == "receipts" || !has(tx, t)? {
            continue;
        }
        let only_grows = ONLY_GROWS.contains(&t.as_str()) || has_unreviewed_triggers(tx, t)?;
        let r = in_savepoint(tx, || table(tx, t, rows, only_grows));
        settle(t, rows.len(), r, counts, failed);
    }
    for (t, rows) in &m.newest {
        let Some((_, key, cols)) = NEWEST.iter().find(|(x, _, _)| x == t) else { continue };
        if !has(tx, t)? {
            continue;
        }
        let r = in_savepoint(tx, || {
            let (mut n, mut misfit) = (0, 0);
            for (k, vals) in rows {
                let vals: Vec<_> = vals.iter().filter(|(c, _)| cols.contains(&c.as_str())).collect();
                if vals.is_empty() {
                    continue;
                }
                let set = vals.iter().map(|(c, _)| format!("\"{c}\"=?")).collect::<Vec<_>>().join(",");
                let mut args: Vec<Sql> = vals.iter().map(|(_, v)| json_sql(v)).collect();
                args.push(json_sql(k));
                match tx.execute(
                    &format!("UPDATE \"{t}\" SET {set} WHERE \"{key}\"=?"),
                    rusqlite::params_from_iter(args),
                ) {
                    Ok(x) => n += x,
                    Err(_) => misfit += 1,
                }
            }
            Ok((n, misfit))
        });
        settle(t, rows.len(), r, counts, failed);
    }
    for (t, keys) in &m.still {
        let Some((_, key)) = STILL.iter().find(|(x, _)| x == t) else { continue };
        if !has(tx, t)? {
            continue;
        }
        let r = in_savepoint(tx, || {
            let mut q = tx.prepare(&format!("SELECT \"{key}\" FROM \"{t}\""))?;
            let here: Vec<Value> =
                q.query_map([], |r| Ok(sql_json(r.get_ref(0)?)))?.collect::<rusqlite::Result<_>>()?;
            drop(q);
            let (mut n, mut misfit) = (0, 0);
            for h in here.iter().filter(|h| !keys.contains(h)) {
                match tx.execute(&format!("DELETE FROM \"{t}\" WHERE \"{key}\"=?"), [json_sql(h)]) {
                    Ok(x) => n += x,
                    Err(_) => misfit += 1,
                }
            }
            Ok((n, misfit))
        });
        settle(&format!("{t} removed"), keys.len(), r, counts, failed);
    }
    Ok(())
}

/// Tables the mark only ever adds to, whatever their triggers say.
pub const ONLY_GROWS: &[&str] = &["consent_records", "forgotten_addresses", "policy_uses"];
/// Triggers reviewed against the writes restore makes, by table and trigger name.
pub const RESTORE_TRIGGERS: &[(&str, &str)] = &[
    // NEWEST writes the profile, so the archive trigger cannot run.
    ("agents", "channel_folders_agent_archived"),
    // STILL only deletes removed connections. These triggers only run on updates.
    ("connections", "slack_review_account_changed"),
    ("connections", "business_notes_account_changed"),
    ("connections", "mail_recovery_account_changed"),
    // CARRIED keeps the resulting revision after the trigger runs on an update.
    ("devices", "device_handoff_revision"),
    // NEWEST restores opt-outs. Both the permission and the private
    // working copy have already been cleared before replaying the mark.
    ("inbox_people", "slack_review_contact_stopped"),
    ("inbox_people", "mail_recovery_contact_stopped"),
];
/// NEWEST updates columns in place, preserving an agent's portrait when its
/// permissions change. A retained device is also updated in place. Deleting a device
/// or connection absent from the mark intentionally cascades to its dependent records.
/// No whole-table CARRIED replacement may silently detach child rows.
pub const WITH_CHILDREN: &[&str] = &["agents", "connections", "devices", "inbox_people", "routines"];

/// What could not be put back as it was at the mark.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct NotPut {
    pub table: String,
    /// Rows that did not go in.
    pub rows: usize,
}

fn has_unreviewed_triggers(c: &Connection, t: &str) -> Result<bool> {
    let mut q = c.prepare("SELECT name FROM sqlite_master WHERE type='trigger' AND tbl_name=?")?;
    for name in q.query_map([t], |r| r.get::<_, String>(0))? {
        if !RESTORE_TRIGGERS.contains(&(t, name?.as_str())) {
            return Ok(true);
        }
    }
    Ok(false)
}
fn primary_key(c: &Connection, t: &str) -> Result<Vec<String>> {
    let mut q = c.prepare(&format!("SELECT name FROM pragma_table_info('{t}') WHERE pk>0 ORDER BY pk"))?;
    Ok(q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}
fn in_savepoint<T>(tx: &Tx, f: impl FnOnce() -> Result<T>) -> Result<T> {
    tx.execute_batch("SAVEPOINT carry")?;
    match f() {
        Ok(v) => {
            tx.execute_batch("RELEASE carry")?;
            Ok(v)
        }
        Err(e) => {
            tx.execute_batch("ROLLBACK TO carry; RELEASE carry")?;
            Err(e)
        }
    }
}
fn settle(
    t: &str,
    all: usize,
    r: Result<(usize, usize)>,
    counts: &mut BTreeMap<String, usize>,
    failed: &mut Vec<NotPut>,
) {
    match r {
        Ok((n, misfit)) => {
            counts.insert(t.to_string(), n);
            if misfit > 0 {
                tracing::warn!(table = %t, rows = misfit, "rows kept at the mark did not fit the copy");
                failed.push(NotPut { table: t.to_string(), rows: misfit });
            }
        }
        Err(e) => {
            tracing::warn!(table = %t, error = ?e, "a table kept at the mark could not be put back");
            failed.push(NotPut { table: t.to_string(), rows: all });
        }
    }
}
/// One carried table: returns (rows added, changed or removed; rows that did not fit).
fn table(tx: &Tx, t: &str, rows: &[Row], only_grows: bool) -> Result<(usize, usize)> {
    let have = columns(tx, t)?;
    let pk = primary_key(tx, t)?;
    let (mut n, mut misfit) = (0, 0);
    let mut marked = std::collections::BTreeSet::new();
    for row in rows {
        // An older mark can contain host-only sign-ins or working copies.
        if t == "secrets"
            && row.iter().any(|(col, value)| {
                col == "name"
                    && value["t"].as_str().is_some_and(|v| {
                        v.starts_with(BROWSER_SAVED_SIGNIN_PREFIX) || v.starts_with(MAIL_REPLY_PREFIX)
                    })
            })
        {
            continue;
        }
        let row: Vec<&(String, Value)> = row.iter().filter(|(c, _)| have.contains(c)).collect();
        if row.is_empty() {
            continue;
        }
        // Without a primary key, the whole row is what it is.
        let key: Vec<&(String, Value)> = if pk.is_empty() {
            row.clone()
        } else {
            row.iter().copied().filter(|(c, _)| pk.contains(c)).collect()
        };
        marked.insert(serde_json::to_string(&key.iter().map(|(_, v)| v).collect::<Vec<_>>())?);
        let at = key.iter().map(|(c, _)| format!("\"{c}\" IS ?")).collect::<Vec<_>>().join(" AND ");
        let key_args: Vec<Sql> = key.iter().map(|(_, v)| json_sql(v)).collect();
        let cols = row.iter().map(|(c, _)| format!("\"{c}\"")).collect::<Vec<_>>().join(",");
        let now: Option<Vec<Value>> = tx
            .query_row(
                &format!("SELECT {cols} FROM \"{t}\" WHERE {at}"),
                rusqlite::params_from_iter(key_args.clone()),
                |r| (0..row.len()).map(|i| Ok(sql_json(r.get_ref(i)?))).collect(),
            )
            .optional()?;
        match now {
            None => {
                let marks = vec!["?"; row.len()].join(",");
                let vals: Vec<Sql> = row.iter().map(|(_, v)| json_sql(v)).collect();
                match tx.execute(
                    &format!("INSERT INTO \"{t}\"({cols}) VALUES({marks})"),
                    rusqlite::params_from_iter(vals),
                ) {
                    Ok(_) => n += 1,
                    Err(_) => misfit += 1,
                }
            }
            Some(v) if v.iter().zip(&row).all(|(a, (_, b))| a == b) => {}
            Some(_) if only_grows => {}
            Some(_) => {
                let rest: Vec<_> = row.iter().copied().filter(|(c, _)| !pk.contains(c)).collect();
                if rest.is_empty() {
                    continue;
                }
                let set = rest.iter().map(|(c, _)| format!("\"{c}\"=?")).collect::<Vec<_>>().join(",");
                let mut args: Vec<Sql> = rest.iter().map(|(_, v)| json_sql(v)).collect();
                args.extend(key_args.iter().cloned());
                let update = || -> Result<usize> {
                    Ok(tx.execute(
                        &format!("UPDATE \"{t}\" SET {set} WHERE {at}"),
                        rusqlite::params_from_iter(args),
                    )?)
                };
                let revision =
                    rest.iter().find_map(|(c, v)| (t == "devices" && c == "handoff_revision").then_some(v));
                let changed = if let Some(revision) = revision {
                    // Restore the already-recorded revision after the live trigger observes the
                    // access change. A put-back forks the lineage that handoffs are bound to.
                    in_savepoint(tx, || {
                        let n = update()?;
                        let mut args = vec![json_sql(revision), json_sql(revision)];
                        args.extend(key_args);
                        tx.execute(
                            &format!("UPDATE devices SET handoff_revision=? WHERE handoff_revision IS NOT ? AND {at}"),
                            rusqlite::params_from_iter(args),
                        )?;
                        Ok(n)
                    })
                } else {
                    update()
                };
                match changed {
                    Ok(_) => n += 1,
                    Err(_) => misfit += 1,
                }
            }
        }
    }
    // Removed after the copy was made: what the mark no longer has goes.
    if !only_grows && !pk.is_empty() {
        let list = pk.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>().join(",");
        let mut q = tx.prepare(&format!("SELECT {list} FROM \"{t}\""))?;
        let here: Vec<Vec<Value>> = q
            .query_map([], |r| (0..pk.len()).map(|i| Ok(sql_json(r.get_ref(i)?))).collect())?
            .collect::<rusqlite::Result<_>>()?;
        drop(q);
        let at = pk.iter().map(|c| format!("\"{c}\" IS ?")).collect::<Vec<_>>().join(" AND ");
        for k in here {
            if marked.contains(&serde_json::to_string(&k.iter().collect::<Vec<_>>())?) {
                continue;
            }
            match tx.execute(
                &format!("DELETE FROM \"{t}\" WHERE {at}"),
                rusqlite::params_from_iter(k.iter().map(json_sql)),
            ) {
                Ok(_) => n += 1,
                Err(_) => misfit += 1,
            }
        }
    }
    Ok((n, misfit))
}

/// What the owner is told, if this data was put back and not every workspace is awake yet.
pub fn put_back_said(c: &Connection) -> Result<Option<PutBack>> {
    let v: Option<String> =
        c.query_row("SELECT value FROM settings WHERE key=?", [PUT_BACK], |r| r.get(0)).optional()?;
    Ok(v.and_then(|v| serde_json::from_str(&v).ok()))
}

/// The sequence number the mark in the home says the data had come to, if it can be read.
pub fn written(k: &Kernel) -> Option<i64> {
    read_file(k, &k.home().root().join(FILE)).map(|m| m.seq)
}

/// The last put-back this database noticed, even after every workspace is awake again.
pub fn last_put_back(c: &Connection) -> Result<Option<PutBack>> {
    let v: Option<String> =
        c.query_row("SELECT value FROM settings WHERE key=?", [LAST], |r| r.get(0)).optional()?;
    Ok(v.and_then(|v| serde_json::from_str(&v).ok()))
}

/// Keep the mark a moment behind the database while it runs, and write it once more at stop.
pub(crate) fn keep_writing(k: Kernel) {
    tokio::spawn(async move {
        let mut rx = k.db().watch();
        let stop = k.stopping();
        loop {
            let changed = tokio::select! {
                _ = stop.cancelled() => break,
                r = rx.recv() => !matches!(r, Err(tokio::sync::broadcast::error::RecvError::Closed)),
            };
            if !changed {
                break;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
            while rx.try_recv().is_ok() {}
            let k2 = k.clone();
            if let Ok(Err(e)) = tokio::task::spawn_blocking(move || {
                write(&k2).and_then(|_| receipts::fold_if_grown(&k2)).and_then(|_| uses::fold_if_grown(&k2))
            })
            .await
            {
                tracing::warn!(error = ?e, "could not write how far the data has come");
            }
        }
        if let Err(e) = write(&k) {
            tracing::warn!(error = ?e, "could not write how far the data has come at stop");
        }
    });
}

/// What left this computer, kept beside the mark so a copy put back does not send it again.
///
/// The file is a list of parts, each `[length: u32 little endian][sealed JSON]`. A write adds one
/// part with the receipts changed since the last (found by their events, so the cost is that of
/// the change, not of the home); at open, and after [`FOLD_AFTER`] parts, it is folded into one by
/// writing it whole beside and renaming it over. A part cut short by a stop half way is the last
/// one and is ignored: the call it was written for had not left yet.
mod receipts {
    use super::*;
    use crate::external::{ReceiptEvent, ReceiptMachine};
    use std::io::Write;

    #[derive(Serialize, Deserialize)]
    pub(super) struct Part {
        pub(super) upto: i64,
        pub(super) rows: Vec<Row>,
    }

    fn files(root: &Path) -> (PathBuf, Option<PathBuf>) {
        (root.join(JOURNAL), witness_file(root).map(|w| w.with_extension("receipts")))
    }
    fn rows(c: &Connection, ids: Option<&[String]>) -> Result<Vec<Row>> {
        if !has(c, "receipts")? {
            return Ok(vec![]);
        }
        // Keep amount and period with the attempt. A whole-table snapshot of
        // all past payments would make every external action slower over time.
        let list = format!(
            "{}, (SELECT json_array(id,at,currency,minor) FROM account_payments WHERE receipt_id=receipts.id)",
            KEPT.join(",")
        );
        let (sql, arg) = match ids {
            None => (format!("SELECT {list} FROM receipts"), None),
            Some(ids) => (
                format!("SELECT {list} FROM receipts WHERE id IN (SELECT value FROM json_each(?))"),
                Some(serde_json::to_string(ids)?),
            ),
        };
        let mut q = c.prepare(&sql)?;
        let map = |r: &rusqlite::Row| {
            let mut row: Row = (0..KEPT.len())
                .map(|i| Ok((KEPT[i].to_string(), sql_json(r.get_ref(i)?))))
                .collect::<rusqlite::Result<_>>()?;
            if let Some(payment) = r.get::<_, Option<String>>(KEPT.len())? {
                row.push(("payment".into(), Value::String(payment)));
            }
            Ok(row)
        };
        let out = match arg {
            None => q.query_map([], map)?.collect::<rusqlite::Result<_>>()?,
            Some(a) => q.query_map([a], map)?.collect::<rusqlite::Result<_>>()?,
        };
        Ok(out)
    }
    pub(super) fn part(k: &Kernel, p: &Part) -> Result<Vec<u8>> {
        let sealed = k.vault().sealer().seal(&serde_json::to_vec(p)?)?;
        let mut out = (sealed.len() as u32).to_le_bytes().to_vec();
        out.extend(sealed);
        Ok(out)
    }
    pub(super) fn append(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
        f.write_all(bytes)?;
        f.sync_data()
    }
    fn forget(root: &Path) {
        JOURNALS.lock().unwrap_or_else(|e| e.into_inner()).remove(root);
    }
    pub(super) fn failed(e: std::io::Error) -> crate::Error {
        crate::Error::internal(format!("could not write what has left: {e}"))
    }

    /// Add what changed since the last write; fold all of it at open or when it has grown.
    pub(super) fn add(k: &Kernel) -> Result<()> {
        let root = k.home().root().to_path_buf();
        let known = JOURNALS.lock().unwrap_or_else(|e| e.into_inner()).get(&root).copied();
        // Folding is never done here on the way out of a call: only at open, after a failed write,
        // and in the background (`keep_writing`).
        let Some((upto, parts)) = known else { return fold(k) };
        let (seq, rows) = k.db().read(|c| {
            let seq: i64 = c.query_row("SELECT coalesce(max(seq),0) FROM events", [], |r| r.get(0))?;
            let mut q = c.prepare_cached(
                "SELECT DISTINCT entity_id FROM events WHERE seq>? AND seq<=? AND topic='receipts'",
            )?;
            let ids: Vec<String> =
                q.query_map(params![upto, seq], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            drop(q);
            Ok((seq, if ids.is_empty() { vec![] } else { rows(c, Some(&ids))? }))
        })?;
        if !rows.is_empty() {
            let bytes = part(k, &Part { upto: seq, rows })?;
            let (home, witness) = files(&root);
            if let Err(e) = append(&home, &bytes) {
                forget(&root);
                return Err(failed(e));
            }
            if let Some(w) = witness
                && let Err(e) = append(&w, &bytes)
            {
                forget(&root);
                tracing::warn!(error = %e, witness = %w.display(), "could not add to the witness of what has left");
            }
        }
        let n = parts + usize::from(seq > upto);
        JOURNALS.lock().unwrap_or_else(|e| e.into_inner()).insert(root, (seq, n));
        Ok(())
    }

    /// Fold when enough parts were added since the last time. In the background.
    pub(super) fn fold_if_grown(k: &Kernel) -> Result<()> {
        let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        let known = JOURNALS.lock().unwrap_or_else(|e| e.into_inner()).get(k.home().root()).copied();
        match known {
            Some((_, n)) if n < FOLD_AFTER => Ok(()),
            _ => fold(k),
        }
    }
    /// Write every receipt as one part, beside the old file, and rename it over.
    pub(super) fn fold(k: &Kernel) -> Result<()> {
        let root = k.home().root().to_path_buf();
        let (seq, rows) = k.db().read(|c| {
            let seq: i64 = c.query_row("SELECT coalesce(max(seq),0) FROM events", [], |r| r.get(0))?;
            Ok((seq, rows(c, None)?))
        })?;
        let bytes = part(k, &Part { upto: seq, rows })?;
        let (home, witness) = files(&root);
        if let Err(e) = write_file(&home, &bytes) {
            forget(&root);
            return Err(failed(e));
        }
        if let Some(w) = witness
            && let Err(e) = write_file(&w, &bytes)
        {
            tracing::warn!(error = %e, witness = %w.display(), "could not write the witness of what has left");
        }
        JOURNALS.lock().unwrap_or_else(|e| e.into_inner()).insert(root, (seq, 1));
        Ok(())
    }

    pub(super) fn read_one(k: &Kernel, path: &Path) -> Vec<Row> {
        let Ok(bytes) = std::fs::read(path) else { return vec![] };
        let mut out = vec![];
        let mut at = 0;
        while at + 4 <= bytes.len() {
            let n = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap_or_default()) as usize;
            let Some(sealed) = bytes.get(at + 4..at + 4 + n) else { break };
            let Some(p) =
                k.vault().sealer().open(sealed).ok().and_then(|b| serde_json::from_slice::<Part>(&b).ok())
            else {
                break;
            };
            out.extend(p.rows);
            at += 4 + n;
        }
        out
    }
    fn col<'a>(r: &'a Row, c: &str) -> Option<&'a Value> {
        r.iter().find(|(x, _)| x == c).map(|(_, v)| v)
    }
    /// Every receipt kept beside the mark and its witness, the newest of each.
    pub(super) fn read(k: &Kernel) -> Vec<Row> {
        let (home, witness) = files(k.home().root());
        let mut by_id: BTreeMap<String, Row> = BTreeMap::new();
        for r in read_one(k, &home).into_iter().chain(witness.map(|w| read_one(k, &w)).unwrap_or_default()) {
            let Some(id) = col(&r, "id").map(Value::to_string) else { continue };
            let at = |r: &Row| col(r, "updated_at").and_then(|v| v.get("i")).and_then(Value::as_i64);
            if by_id.get(&id).is_none_or(|old| at(&r) >= at(old)) {
                by_id.insert(id, r);
            }
        }
        by_id.into_values().collect()
    }

    pub(super) fn carry_payments(tx: &Tx, left: &[Row]) -> Result<(usize, usize)> {
        let mut n = 0;
        for row in left {
            let Some(Value::String(payment)) = col(row, "payment") else { continue };
            let (id, at, currency, minor): (i64, Ms, String, i64) = serde_json::from_str(payment)?;
            let receipt = col(row, "id").map(json_sql).unwrap_or(Sql::Null);
            n += tx.execute(
                "INSERT INTO account_payments(id,receipt_id,at,currency,minor) VALUES(?1,?2,?3,?4,?5)
                 ON CONFLICT(receipt_id) DO UPDATE SET id=?1,at=?3,currency=?4,minor=?5 WHERE id<?1",
                params![id, receipt, at, currency, minor],
            )?;
        }
        Ok((n, 0))
    }
    /// Put what left back into the copy. A receipt the copy has is brought forward to the mark's;
    /// one it lacks is added. One the copy holds under the same key but as another receipt does
    /// not fit: what the copy has for that key then counts as may have left, so `Ctx::external`
    /// refuses it until the owner settles it, and the page names it among what was not put back.
    pub(super) fn carry(tx: &Tx, left: &[Row]) -> Result<(usize, usize)> {
        if !has(tx, "receipts")? {
            return Ok((0, 0));
        }
        let (mut n, mut misfit) = (0, 0);
        for r in left {
            let v = |c: &str| col(r, c).map(json_sql).unwrap_or(Sql::Null);
            let mine: Option<String> =
                tx.query_row("SELECT id FROM receipts WHERE id=?", [v("id")], |x| x.get(0)).optional()?;
            if mine.is_some() {
                n += tx.execute(
                    "UPDATE receipts SET state=?2, attempts=?3, updated_at=?4 WHERE id=?1 AND updated_at<=?4 AND (state IS NOT ?2 OR attempts IS NOT ?3)",
                    params![v("id"), v("state"), v("attempts"), v("updated_at")],
                )?;
                continue;
            }
            let other: Option<(String, String)> = tx
                .query_row(
                    "SELECT id, state FROM receipts WHERE workspace_id IS ? AND key=?",
                    params![v("workspace_id"), v("key")],
                    |x| Ok((x.get(0)?, x.get(1)?)),
                )
                .optional()?;
            match other {
                Some((id, state)) => {
                    misfit += 1;
                    may_have_left(tx, &id, &state)?;
                }
                None => {
                    // Only what it is and how far it got are kept; the summary names the tool.
                    n += tx.execute(
                        "INSERT INTO receipts(id,workspace_id,tool,key,summary,request,state,attempts,created_at,updated_at) VALUES(?1,?2,?3,?4,?3,'{}',?5,?6,?7,?8)",
                        params![v("id"), v("workspace_id"), v("tool"), v("key"), v("state"), v("attempts"), v("created_at"), v("updated_at")],
                    )?;
                }
            }
        }
        Ok((n, misfit))
    }
    fn may_have_left(tx: &Tx, id: &str, state: &str) -> Result<()> {
        const WHY: &str =
            "Put back from a copy: this went out as another receipt on a later copy of the data";
        if matches!(state, "failed" | "not_done") {
            tx.advance::<ReceiptMachine>(id, ReceiptEvent::TryAgain, Some(WHY))?;
        }
        if matches!(state, "sending" | "failed" | "not_done") {
            tx.advance::<ReceiptMachine>(id, ReceiptEvent::LoseTrack, Some(WHY))?;
        }
        Ok(())
    }
}

/// The uses of standing rules, kept beside the mark the way receipts are ([`receipts`]): a rule is
/// used for exactly the messages that are many. Only what a limit counts is kept: the uses of the
/// last 31 days (the longest limit looks back 30), with their rule, time and amount. Each write
/// adds the rows added since (the table only grows, so by rowid); folding keeps the last 31 days.
mod uses {
    use super::receipts::{Part, append, failed, part, read_one};
    use super::*;

    const JOURNAL: &str = "mark.uses";
    const KEPT: &[&str] = &["policy_id", "at", "amount_minor", "currency"];
    const LOOKS_BACK: Ms = 31 * crate::DAY;

    fn files(root: &Path) -> (PathBuf, Option<PathBuf>) {
        (root.join(JOURNAL), witness_file(root).map(|w| w.with_extension("uses")))
    }
    fn state(root: &Path) -> Option<(i64, usize)> {
        USES.lock().unwrap_or_else(|e| e.into_inner()).get(root).copied()
    }
    fn set(root: &Path, v: Option<(i64, usize)>) {
        let mut m = USES.lock().unwrap_or_else(|e| e.into_inner());
        match v {
            Some(v) => m.insert(root.to_path_buf(), v),
            None => m.remove(root),
        };
    }
    /// The rows after `after` (by rowid), or every row since `since`; and the newest rowid.
    fn rows(c: &Connection, after: Option<i64>, since: Ms) -> Result<(i64, Vec<Row>)> {
        if !has(c, "policy_uses")? {
            return Ok((0, vec![]));
        }
        let max: i64 = c.query_row("SELECT coalesce(max(rowid),0) FROM policy_uses", [], |r| r.get(0))?;
        let list = KEPT.join(",");
        let mut q = match after {
            Some(_) => {
                c.prepare_cached(&format!("SELECT {list} FROM policy_uses WHERE rowid>?1 AND rowid<=?2"))?
            }
            None => c.prepare_cached(&format!("SELECT {list} FROM policy_uses WHERE at>?1 AND rowid<=?2"))?,
        };
        let map = |r: &rusqlite::Row| {
            (0..KEPT.len()).map(|i| Ok((KEPT[i].to_string(), sql_json(r.get_ref(i)?)))).collect()
        };
        let out = q.query_map(params![after.unwrap_or(since), max], map)?.collect::<rusqlite::Result<_>>()?;
        Ok((max, out))
    }

    pub(super) fn add(k: &Kernel) -> Result<()> {
        let root = k.home().root().to_path_buf();
        let Some((upto, parts)) = state(&root) else { return fold(k) };
        let (max, rows) = k.db().read(|c| rows(c, Some(upto), 0))?;
        // Fewer rows than were kept: the table was renumbered (a VACUUM); fold again.
        if max < upto {
            return fold(k);
        }
        if !rows.is_empty() {
            let bytes = part(k, &Part { upto: max, rows })?;
            let (home, witness) = files(&root);
            if let Err(e) = append(&home, &bytes) {
                set(&root, None);
                return Err(failed(e));
            }
            if let Some(w) = witness
                && let Err(e) = append(&w, &bytes)
            {
                set(&root, None);
                tracing::warn!(error = %e, witness = %w.display(), "could not add to the witness of the uses of rules");
            }
        }
        set(&root, Some((max, parts + usize::from(max > upto))));
        Ok(())
    }
    pub(super) fn fold_if_grown(k: &Kernel) -> Result<()> {
        let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        match state(k.home().root()) {
            Some((_, n)) if n < FOLD_AFTER => Ok(()),
            _ => fold(k),
        }
    }
    fn fold(k: &Kernel) -> Result<()> {
        let root = k.home().root().to_path_buf();
        let (max, rows) = k.db().read(|c| rows(c, None, k.now() - LOOKS_BACK))?;
        let bytes = part(k, &Part { upto: max, rows })?;
        let (home, witness) = files(&root);
        if let Err(e) = write_file(&home, &bytes) {
            set(&root, None);
            return Err(failed(e));
        }
        if let Some(w) = witness
            && let Err(e) = write_file(&w, &bytes)
        {
            tracing::warn!(error = %e, witness = %w.display(), "could not write the witness of the uses of rules");
        }
        set(&root, Some((max, 1)));
        Ok(())
    }
    /// Every use kept beside the mark and its witness. Both hold the same uses, so of each kind
    /// the larger number counts, not the sum.
    pub(super) fn read(k: &Kernel) -> Vec<Row> {
        let (home, witness) = files(k.home().root());
        let mut most: BTreeMap<String, (usize, Row)> = BTreeMap::new();
        for rows in [Some(read_one(k, &home)), witness.map(|w| read_one(k, &w))].into_iter().flatten() {
            let mut here: BTreeMap<String, (usize, Row)> = BTreeMap::new();
            for r in rows {
                here.entry(serde_json::to_string(&r).unwrap_or_default()).or_insert((0, r)).0 += 1;
            }
            for (key, (n, r)) in here {
                let e = most.entry(key).or_insert((0, r));
                e.0 = e.0.max(n);
            }
        }
        most.into_values().flat_map(|(n, r)| std::iter::repeat_n(r, n)).collect()
    }
    /// Add the uses the copy lacks, so a limit counts them right after a put back. The table has no
    /// key: uses of the same rule at the same moment for the same amount are told apart only by how
    /// many there are, so the copy gets as many of each as were kept.
    pub(super) fn carry(tx: &Tx, used: &[Row]) -> Result<(usize, usize)> {
        if !has(tx, "policy_uses")? {
            return Ok((0, 0));
        }
        let mut kept: BTreeMap<String, (usize, &Row)> = BTreeMap::new();
        for r in used {
            kept.entry(serde_json::to_string(r).unwrap_or_default()).or_insert((0, r)).0 += 1;
        }
        let mut n = 0;
        for (times, r) in kept.into_values() {
            let v = |c: &str| r.iter().find(|(x, _)| x == c).map(|(_, v)| json_sql(v)).unwrap_or(Sql::Null);
            let args = params![v("policy_id"), v("at"), v("amount_minor"), v("currency")];
            let here: i64 = tx.query_row(
                "SELECT count(*) FROM policy_uses WHERE policy_id=?1 AND at=?2 AND amount_minor IS ?3 AND currency IS ?4",
                args,
                |x| x.get(0),
            )?;
            for _ in (here as usize)..times {
                n += tx.execute(
                    "INSERT INTO policy_uses(policy_id,at,amount_minor,currency) VALUES(?1,?2,?3,?4)",
                    args,
                )?;
            }
        }
        Ok((n, 0))
    }
}
