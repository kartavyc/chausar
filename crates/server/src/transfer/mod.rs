//! Taking a workspace out of this engine, bringing one in, and moving one between engines.
//!
//! - `plan`: which tables travel, as data or as powers, and which stay and why. Decided for every
//!   table of the assembled engine; a test fails when one is not.
//! - `pack` and `unpack`: one file that streams (rows per table, bytes by their SHA-256, a
//!   manifest), checked whole before anything is written, brought in all or nothing.
//! - What arrives is held asleep by the kernel (`chausar_kernel::hold`) until the owner has seen
//!   what would start and switched it on (`transfer.waking`, `transfer.wake`).
//! - `crate::servers` moves a workspace between the owner's own engines with these pieces.

pub mod bytes;
pub mod http;
pub mod instance;
pub mod pack;
pub mod plan;
mod team;
pub use team::{HistoricalAuthor, chat_authors};
pub mod unpack;

use chausar_kernel::hold::{Keep, Otherwise, WakeList, Waking, WakingKind};
use chausar_kernel::rusqlite::{self, Connection, OptionalExtension, params};
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, Kernel, Op, Result, Setup, Tx, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// How long a download link and an unfinished upload last.
const KEEP_FILES: i64 = 24 * 3_600_000;
const TICKET_LIFE: i64 = 2 * 3_600_000;

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct ExportInput {
    pub workspace_id: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Exported {
    pub file_id: String,
    /// A file name for the owner's computer.
    pub name: String,
    pub size: u64,
    /// Where to download it, on this engine, once. A capability: do not share it.
    pub url: String,
    pub rows: u64,
    /// Files, pictures and attachments in it, and their size.
    pub pieces: u64,
    pub bytes: u64,
    /// Bytes a record names that were not found on this computer.
    pub missing: u64,
    /// What stays with this engine, in plain words.
    pub stays: Vec<String>,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct FileInput {
    /// From `POST /transfer/in`.
    pub file_id: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Inspected {
    pub workspace_id: String,
    pub name: String,
    pub made_at: i64,
    pub source_version: String,
    pub rows: BTreeMap<String, u64>,
    pub pieces: u64,
    pub bytes: u64,
    /// This workspace is here already.
    pub here: bool,
    /// What stays behind wherever it came from, in plain words.
    pub stays: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Imported {
    #[serde(flatten)]
    pub arrived: unpack::Arrived,
    /// What would start, for the owner to look at before switching it on.
    pub waking: WakeList,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct WorkspaceInput {
    pub workspace_id: String,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct WakeInput {
    pub workspace_id: String,
    /// `content` of the list the owner saw. If anything changed since, nothing is switched on.
    pub seen: String,
    /// What to keep as it was; everything else takes its default.
    #[serde(default)]
    pub keep: Keep,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Ticket {
    pub ticket: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PlanOut {
    /// Tables that travel, and whether each is data or a power.
    pub travels: BTreeMap<String, String>,
    /// What stays with an engine, in plain words.
    pub stays: Vec<String>,
}

pub(crate) fn free_space(p: &std::path::Path) -> u64 {
    crate::resources::free_space(p).unwrap_or(u64::MAX)
}
pub(crate) fn dir(k: &Kernel) -> Result<PathBuf> {
    k.home().dir("transfers")
}
pub fn path_of(k: &Kernel, id: &str) -> Result<PathBuf> {
    if !bytes::is_id(id) {
        return Err(Error::not_found("workspace file", id));
    }
    Ok(dir(k)?.join(format!("{id}.chausar")))
}
fn owner(c: &Ctx) -> Result<()> {
    match c.actor {
        Actor::Owner | Actor::System { .. } => Ok(()),
        _ => Err(Error::new(Code::Denied, "Only the owner can move workspaces between engines.")),
    }
}
fn person(c: &Ctx) -> Result<()> {
    match c.actor {
        Actor::Owner => Ok(()),
        _ => Err(Error::new(Code::Denied, "Only the owner can switch a workspace on.")
            .recovery("The owner switches it on in Settings, Data, after looking at what would start.")),
    }
}
pub fn stays(c: &Connection) -> Result<Vec<String>> {
    Ok(plan::Plan::of(c)?.stays_in_words())
}
/// Files older than a day go; a download link is good once a day at most.
fn tidy(k: &Kernel) -> Result<()> {
    let old: Vec<String> = k.db().write(|tx| {
        let mut q = tx.prepare("SELECT id FROM transfer_files WHERE expires_at<?")?;
        let ids: Vec<String> = q.query_map([tx.now], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        tx.execute("DELETE FROM transfer_files WHERE expires_at<?", [tx.now])?;
        Ok(ids)
    })?;
    for id in old {
        if let Ok(p) = path_of(k, &id) {
            std::fs::remove_file(&p).ok();
            std::fs::remove_file(p.with_extension("part")).ok();
        }
    }
    Ok(())
}

/// Write a workspace file on this engine; `ticket` makes it a move to the engine that gave it.
pub async fn export_file(k: &Kernel, ws: &str, ticket: Option<String>) -> Result<(String, pack::Packed)> {
    tidy(k)?;
    let id = new_id("xfr");
    let path = path_of(k, &id)?;
    let (k2, ws2, p2) = (k.clone(), ws.to_string(), path.clone());
    let packed = tokio::task::spawn_blocking(move || pack::export(&k2, &ws2, ticket.as_deref(), &p2))
        .await
        .map_err(|e| Error::internal(e.to_string()))?;
    let packed = match packed {
        Ok(p) => p,
        Err(e) => {
            std::fs::remove_file(&path).ok();
            return Err(e);
        }
    };
    k.db().write(|tx| {
        tx.execute(
            "INSERT INTO transfer_files(id,direction,workspace_id,name,size,done,created_at,expires_at) VALUES(?,'out',?,?,?,1,?,?)",
            params![id, ws, format!("{id}.chausar"), packed.size as i64, tx.now, tx.now + KEEP_FILES],
        )?;
        Ok(())
    })?;
    Ok((id, packed))
}

/// Take a workspace file that is already on this computer as if it had been uploaded; returns its
/// id for `transfer.inspect` and `transfer.import`. For tools and tests.
pub fn receive_file(k: &Kernel, from: &std::path::Path) -> Result<String> {
    let id = new_id("xfr");
    let to = path_of(k, &id)?;
    std::fs::copy(from, &to)?;
    let size = std::fs::metadata(&to)?.len();
    k.db().write(|tx| {
        tx.execute(
            "INSERT INTO transfer_files(id,direction,name,size,done,created_at,expires_at) VALUES(?,'in','file',?,1,?,?)",
            params![id, size as i64, tx.now, tx.now + KEEP_FILES],
        )?;
        Ok(())
    })?;
    Ok(id)
}

/// Check a received file and bring it in, all or nothing. Blocking; call from `spawn_blocking`.
pub fn import_file(k: &Kernel, actor: &str, id: &str) -> Result<unpack::Arrived> {
    let file = path_of(k, id)?;
    let done: Option<bool> = k.db().read(|c| {
        Ok(c.query_row("SELECT done FROM transfer_files WHERE id=? AND direction='in'", [id], |r| r.get(0))
            .optional()?)
    })?;
    if done != Some(true) || !file.is_file() {
        return Err(Error::new(Code::NotAllowedNow, "That file has not arrived completely yet.")
            .recovery("Send it again; an interrupted upload goes on from where it stopped."));
    }
    let stage = dir(k)?.join(format!("{id}.stage"));
    let out = (|| {
        let checked = unpack::check(k, &file, &stage)?;
        let mut placed = vec![];
        let r = k.db().write_as(actor, |tx| {
            let a = unpack::bring_in(k, tx, &file, &checked, &mut placed)?;
            record(tx, id, &a)?;
            team::record(tx, id, &a.workspace_id, &checked.header.authors)?;
            Ok(a)
        });
        if r.is_err() {
            // All or nothing, bytes included.
            for p in placed.iter().rev() {
                if p.is_dir() {
                    std::fs::remove_dir_all(p).ok();
                } else {
                    std::fs::remove_file(p).ok();
                }
            }
        }
        r
    })();
    std::fs::remove_dir_all(&stage).ok();
    out
}
/// A one-time ticket for one workspace: a file carrying it may replace this engine's own copy that
/// left, and brings the work under way.
pub(crate) fn new_ticket(tx: &Tx, ws: &str) -> Result<String> {
    let ticket = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    let hash = hex::encode(Sha256::digest(ticket.as_bytes()));
    tx.execute("DELETE FROM transfer_tickets WHERE expires_at<?", [tx.now])?;
    tx.execute(
        "INSERT INTO transfer_tickets(hash,workspace_id,expires_at) VALUES(?,?,?)",
        params![hash, ws, tx.now + TICKET_LIFE],
    )?;
    Ok(ticket)
}
/// A download link for a file made here; only its hash is kept.
pub(crate) fn out_token(tx: &Tx, file_id: &str) -> Result<String> {
    let token = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    let hash = hex::encode(Sha256::digest(token.as_bytes()));
    tx.execute("UPDATE transfer_files SET token_hash=? WHERE id=?", params![hash, file_id])?;
    Ok(token)
}
/// An empty file on its way here, filled by whoever fetches it.
pub(crate) fn incoming(k: &Kernel, size: u64) -> Result<String> {
    let id = new_id("xfr");
    k.db().write(|tx| {
        tx.execute(
            "INSERT INTO transfer_files(id,direction,name,size,done,created_at,expires_at) VALUES(?,'in','fetch',?,0,?,?)",
            params![id, size as i64, tx.now, tx.now + KEEP_FILES],
        )?;
        Ok(())
    })?;
    Ok(id)
}
pub(crate) fn arrived_whole(k: &Kernel, id: &str) -> Result<()> {
    k.db().write(|tx| Ok(tx.execute("UPDATE transfer_files SET done=1 WHERE id=?", [id]).map(|_| ())?))
}

fn record(tx: &Tx, id: &str, a: &unpack::Arrived) -> Result<()> {
    tx.execute(
        "INSERT OR REPLACE INTO transfers(bundle_id,direction,workspace_id,source,counts,at) VALUES(?,'in',?,?,?,?)",
        params![id, a.workspace_id, if a.moving { "move" } else { "file" }, serde_json::to_string(&a.added)?, tx.now],
    )?;
    tx.emit(chausar_kernel::NewEvent::new(
        &a.workspace_id,
        "transfers",
        "imported",
        id,
        serde_json::json!({ "added": a.added }),
    ))?;
    Ok(())
}

// ---- the server module's own part of the arrival page: powers switched off on the way ----------

fn off_item(c: &Connection, tbl: &str, key: &str) -> Result<Option<(WakingKind, String, String)>> {
    let one = |sql: &str| -> Result<Option<(String, String)>> {
        Ok(c.query_row(sql, [key], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).optional()?)
    };
    Ok(match tbl {
        "consent_records" => one("SELECT address, purpose FROM consent_records WHERE id=?")?.map(|(a, p)| {
            (
                WakingKind::Consent,
                format!("{a} agreed to hear from you"),
                format!("Recorded on another engine, for \"{p}\". It counts only if you accept it."),
            )
        }),
        "dashboard_shares" => one("SELECT d.title, '' FROM dashboard_shares s JOIN dashboards d ON d.id=s.dashboard_id WHERE s.token_hash=?")?
            .map(|(t, _)| (WakingKind::Share, format!("{t}, shared by link"), "Anyone with the link could open it.".into())),
        "careers_pages" => one("SELECT c.name, '' FROM careers_pages p JOIN careers_candidates c ON c.id=p.candidate_id WHERE p.id=?")?
            .map(|(n, _)| (WakingKind::Share, format!("A page for {n}"), "Anyone with its link could open it and answer.".into())),
        _ => None,
    })
}
pub(crate) fn waking(c: &Connection, ws: &str) -> Result<Vec<Waking>> {
    let mut q = c.prepare(
        "SELECT DISTINCT tbl, row_key FROM transfer_arrived WHERE workspace_id=? ORDER BY tbl, row_key",
    )?;
    let rows: Vec<(String, String)> =
        q.query_map([ws], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut out = vec![];
    for (tbl, key) in rows {
        if let Some((kind, title, detail)) = off_item(c, &tbl, &key)? {
            let short = hex::encode(&Sha256::digest(key.as_bytes())[..8]);
            out.push(Waking {
                id: format!("server:{tbl}:{short}"),
                kind,
                title,
                detail,
                next_at: None,
                otherwise: Otherwise::Off,
            });
        }
    }
    Ok(out)
}
pub(crate) fn wake(tx: &Tx, ws: &str, keep: &Keep) -> Result<()> {
    let mut q = tx.prepare("SELECT tbl, row_key, col, value FROM transfer_arrived WHERE workspace_id=?")?;
    let rows: Vec<(String, String, String, Option<String>)> = q
        .query_map([ws], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    drop(q);
    for (tbl, key, col, value) in rows {
        let short = hex::encode(&Sha256::digest(key.as_bytes())[..8]);
        if !keep.keeps(&format!("server:{tbl}:{short}")) {
            continue;
        }
        let value: Value = value.as_deref().map(serde_json::from_str).transpose()?.unwrap_or(Value::Null);
        let v = match &value {
            Value::Number(n) => rusqlite::types::Value::Integer(n.as_i64().unwrap_or(0)),
            Value::String(s) => rusqlite::types::Value::Text(s.clone()),
            _ => rusqlite::types::Value::Null,
        };
        match tbl.as_str() {
            // Consents are never changed: the owner's acceptance is a new record of the same agreement.
            "consent_records" => {
                let cols = plan::columns(tx, "consent_records")?;
                let list: Vec<&String> = cols.iter().filter(|c| *c != "seq").collect();
                let pick: Vec<String> = list
                    .iter()
                    .map(|c| match c.as_str() {
                        "id" => "?2".into(),
                        "valid_until" => "?3".into(),
                        "recorded_by" => "'owner'".into(),
                        "recorded_at" => "?4".into(),
                        c => format!("\"{c}\""),
                    })
                    .collect();
                let names = list.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>().join(",");
                tx.execute(
                    &format!(
                        "INSERT INTO consent_records({names}) SELECT {} FROM consent_records WHERE id=?1",
                        pick.join(",")
                    ),
                    params![key, new_id("cns"), v, tx.now],
                )?;
            }
            "dashboard_shares" => {
                tx.execute(
                    &format!("UPDATE dashboard_shares SET \"{col}\"=? WHERE token_hash=? AND workspace_id=?"),
                    params![v, key, ws],
                )?;
            }
            "careers_pages" => {
                tx.execute(
                    &format!("UPDATE careers_pages SET \"{col}\"=? WHERE id=? AND workspace_id=?"),
                    params![v, key, ws],
                )?;
            }
            _ => {}
        }
    }
    tx.execute("DELETE FROM transfer_arrived WHERE workspace_id=?", [ws])?;
    Ok(())
}

pub fn register(s: &mut Setup) {
    instance::register(s);
    team::register(s);
    s.ops.add(
        Op::read("transfer.plan", "What travels with a workspace").describe("Which records travel with a workspace, as data or as something that acts, and what stays with each engine.").ui_only(),
        |c: Ctx, _: chausar_kernel::Empty| async move {
            c.read(|db| {
                let p = plan::Plan::of(db)?;
                let travels = p
                    .travel
                    .iter()
                    .map(|t| (t.table.clone(), match t.fate {
                        plan::Fate::Power(w, _) => format!("power: {w}"),
                        plan::Fate::Dropped { why, .. } => format!("never from a file: {why}"),
                        _ => "data".into(),
                    }))
                    .collect();
                Ok(PlanOut { travels, stays: p.stays_in_words() })
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "transfer.export", "Export a workspace for another engine")
            .describe("Everything in one workspace, files included, as one checked file to bring in on another Chausar. Keys and passwords never go along.")
            .ui_only()
            .timeout(3600),
        |c: Ctx, i: ExportInput| async move {
            owner(&c)?;
            let (id, p) = export_file(&c.k, &i.workspace_id, None).await?;
            let (token, name): (String, String) = c.write(|tx| {
                Ok((
                    out_token(tx, &id)?,
                    tx.query_row("SELECT name FROM workspaces WHERE id=?", [&i.workspace_id], |r| r.get(0))?,
                ))
            })?;
            let stays = c.read(stays)?;
            Ok(Exported {
                file_id: id,
                name: format!("{}.chausar", name.replace(['/', '\\', ':'], " ")),
                size: p.size,
                url: format!("/transfer/out/{token}"),
                rows: p.rows.values().sum(),
                pieces: p.files,
                bytes: p.bytes,
                missing: p.missing.len() as u64,
                stays,
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "transfer.inspect", "Look inside a workspace file")
            .describe(
                "Check a received workspace file whole and say what is in it, without bringing anything in.",
            )
            .ui_only()
            .timeout(3600),
        |c: Ctx, i: FileInput| async move {
            owner(&c)?;
            let k = c.k.clone();
            tokio::task::spawn_blocking(move || {
                let file = path_of(&k, &i.file_id)?;
                let stage = dir(&k)?.join(format!("{}.look", i.file_id));
                let r = unpack::check(&k, &file, &stage);
                std::fs::remove_dir_all(&stage).ok();
                let ck = r?;
                let here = k.db().read(|db| {
                    Ok(db.query_row(
                        "SELECT EXISTS(SELECT 1 FROM workspaces WHERE id=?)",
                        [&ck.header.workspace_id],
                        |r| r.get(0),
                    )?)
                })?;
                let stays = k.db().read(stays)?;
                Ok(Inspected {
                    workspace_id: ck.header.workspace_id,
                    name: ck.header.name,
                    made_at: ck.header.made_at,
                    source_version: ck.header.source_version,
                    pieces: ck.manifest.entries.iter().filter(|e| e.name.starts_with("bytes/")).count()
                        as u64,
                    rows: ck.rows,
                    bytes: ck.bytes,
                    here,
                    stays,
                })
            })
            .await
            .map_err(|e| Error::internal(e.to_string()))?
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "transfer.import", "Import a workspace from another engine")
            .describe("Bring in a workspace file, all or nothing. It arrives asleep: nothing in it acts until the owner has looked at what would start and switched it on.")
            .ui_only()
            .timeout(3600),
        |c: Ctx, i: FileInput| async move {
            owner(&c)?;
            let (k, actor) = (c.k.clone(), c.actor.to_string());
            let arrived = tokio::task::spawn_blocking(move || import_file(&k, &actor, &i.file_id))
                .await
                .map_err(|e| Error::internal(e.to_string()))??;
            let waking = c.read(|db| c.k.waking(db, &arrived.workspace_id))?;
            Ok(Imported { arrived, waking })
        },
    );
    s.ops.add(
        Op::read("transfer.waking", "What would start in a workspace")
            .describe("For a workspace that is asleep: everything that would start if it were switched on, in plain words.")
            .ui_only(),
        |c: Ctx, i: WorkspaceInput| async move {
            person(&c)?;
            c.read(|db| c.k.waking(db, &i.workspace_id))
        },
    );
    s.ops.add(
        Op::read("transfer.put_back", "Whether this data was put back from an older copy")
            .describe("When this engine noticed that its data is older than it had come to (a backup brought back, or a copy put back by hand): why, from when the data is, and what was kept from later.")
            .ui_only(),
        |c: Ctx, _: chausar_kernel::Empty| async move {
            person(&c)?;
            c.read(chausar_kernel::mark::put_back_said)
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "transfer.wake", "Switch on a workspace that is asleep")
            .describe("Switch on exactly what the owner saw. Rules that allow without asking, agents' freedom, earlier yeses and shared links are off unless kept.")
            .ui_only(),
        |c: Ctx, i: WakeInput| async move {
            person(&c)?;
            c.k.wake(&c.actor.to_string(), &i.workspace_id, &i.seen, &i.keep)
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "transfer.expect", "Expect a workspace from another engine")
            .describe("Give a one-time ticket for one workspace, so the owner's other engine can move it here with its work under way.")
            .ui_only(),
        |c: Ctx, i: WorkspaceInput| async move {
            owner(&c)?;
            if !bytes::is_id(&i.workspace_id) {
                return Err(Error::invalid("That is not a workspace id."));
            }
            let ticket = c.write(|tx| new_ticket(tx, &i.workspace_id))?;
            Ok(Ticket { ticket })
        },
    );
}

// A file has no receipts. Keep the delivery history, but never copy a local receipt link or a
// provider error. A send in flight on the source has an unknown outcome on the receiving engine.
fn portable_outbox(cols: &[String], row: &mut [Value]) {
    let index = |name: &str| cols.iter().position(|column| column == name);
    for name in ["receipt_id", "error"] {
        if let Some(i) = index(name) {
            row[i] = Value::Null;
        }
    }
    if let Some(i) = index("state")
        && matches!(row[i].as_str(), Some("sending" | "uncertain"))
    {
        row[i] = Value::from("uncertain");
        if let Some(i) = index("scheduled_for") {
            row[i] = Value::Null;
        }
    }
}

// A portable copy is a record, not permission to resume paid work on another machine.
// Jobs, receipts, account revisions and polling URLs belong only to the originating engine.
// Project the live state into a historical one on the copy, leaving the original untouched.
fn portable_generation(cols: &[String], row: &mut [Value]) {
    let index = |name: &str| cols.iter().position(|column| column == name);
    if let Some(i) = index("input") {
        let mut input = row[i]
            .as_str()
            .and_then(|s| serde_json::from_str::<serde_json::Map<String, Value>>(s).ok())
            .unwrap_or_default();
        input.retain(|k, _| !k.starts_with('_'));
        row[i] = Value::String(Value::Object(input).to_string());
    }
    for name in ["receipt_id", "job_id"] {
        if let Some(i) = index(name) {
            row[i] = Value::Null;
        }
    }
    let accepted = index("provider_job_id").and_then(|i| row[i].as_str()).is_some_and(|id| !id.is_empty());
    let local = index("provider").is_some_and(|i| row[i] == "system_speech");
    if let Some(i) = index("state")
        && matches!(row[i].as_str(), Some("queued" | "submitted" | "dispatching" | "stopping"))
    {
        row[i] = Value::from(if local {
            "cancelled"
        } else if accepted {
            "paused"
        } else {
            "uncertain"
        });
    }
}

#[test]
fn a_moved_generation_cannot_poll_or_dispatch_again() {
    let columns =
        ["input", "job_id", "receipt_id", "provider_job_id", "state", "provider"].map(str::to_owned);
    let mut row = [
        Value::from(
            r#"{"prompt":"lighthouse","_account":"local","_status_url":"private","_result_url":"private"}"#,
        ),
        "job".into(),
        "receipt".into(),
        "order".into(),
        "submitted".into(),
        "fal".into(),
    ];
    for _ in 0..2 {
        portable_generation(&columns, &mut row);
        assert_eq!(row[0], r#"{"prompt":"lighthouse"}"#);
        assert!(row[1].is_null() && row[2].is_null());
        assert_eq!(row[3], "order");
        assert_eq!(row[4], "paused");
    }
    row[3] = Value::Null;
    row[4] = "stopping".into();
    portable_generation(&columns, &mut row);
    assert_eq!(row[4], "uncertain");
}
