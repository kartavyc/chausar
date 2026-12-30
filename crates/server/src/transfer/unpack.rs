//! Reading a workspace file. Two passes over the file on disk, never all of it in memory:
//!
//! 1. **Check.** Every entry is read once, hashed and counted, bytes are put aside under their
//!    hash, and all of it must match `manifest.json`, within the limits below. Nothing is written
//!    to the database.
//! 2. **Bring in.** One transaction: rows in the plan's order, each checked to be the file's own
//!    workspace (child tables through their parents, in the database), no row clashing with one
//!    here, no reference to another workspace's records, then the bytes put in their places and
//!    the workspace held asleep. Any refusal leaves nothing behind, bytes included.

use super::bytes::{self, Store};
use super::pack::{Attachment, Entry, FORMAT, Header, Manifest, schema};
use super::plan::{OFF, Plan, Route, SHARED};
use chausar_kernel::rusqlite::{self, OptionalExtension, params, params_from_iter};
use chausar_kernel::{Code, Error, Kernel, Result, Tx, agent_limit, hold};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};

/// Limits a file is held to, whatever its manifest says.
pub const MAX_ENTRIES: usize = 5_000_000;
pub const MAX_LINE: u64 = 64 << 20;
pub const MAX_ROWS: u64 = 100_000_000;
pub const MAX_PART: u64 = 64 << 30;
const MAX_SMALL: u64 = 64 << 20;

fn refused(detail: impl std::fmt::Display) -> Error {
    Error::invalid(
        "This file is not a workspace file Chausar can bring in safely, so nothing was brought in.",
    )
    .recovery("Only bring in a file that Chausar exported, from someone you trust.")
    .detail(detail.to_string())
}
fn not_one_workspace(detail: impl std::fmt::Display) -> Error {
    Error::invalid("This file holds more than one workspace's own records, so nothing was brought in.")
        .recovery("Only bring in a file that Chausar exported, from someone you trust.")
        .detail(detail.to_string())
}

/// What the first pass found: the file is whole and matches its manifest.
#[derive(Debug, Clone)]
pub struct Checked {
    pub header: Header,
    pub manifest: Manifest,
    /// Where its bytes were put aside, by store and hash.
    pub staged: PathBuf,
    pub rows: BTreeMap<String, u64>,
    pub bytes: u64,
}

pub fn staged_blob(dir: &Path, store: Store, sha: &str) -> PathBuf {
    dir.join(format!("{}-{sha}", store.name()))
}

/// Pass 1. Reads the whole file once; bytes go to `stage`.
pub fn check(k: &Kernel, file: &Path, stage: &Path) -> Result<Checked> {
    let size = std::fs::metadata(file)?.len();
    let free = super::free_space(k.home().root());
    if free < size.saturating_add(64 << 20) {
        return Err(Error::new(
            Code::Unavailable,
            "There is not enough free space on this computer to bring this file in.",
        )
        .recovery("Free some space, then try again.")
        .detail(format!("file {size}, free {free}")));
    }
    std::fs::create_dir_all(stage)?;
    let here: BTreeSet<String> = k.db().read(|c| {
        let plan = Plan::of(c)?;
        Ok(plan.travel.iter().map(|t| t.table.clone()).collect())
    })?;
    let mut ar = tar::Archive::new(std::fs::File::open(file)?);
    let mut header: Option<Header> = None;
    let mut manifest: Option<Manifest> = None;
    let mut seen: Vec<Entry> = vec![];
    let mut rows = BTreeMap::new();
    let mut total_rows = 0u64;
    let mut bytes_total = 0u64;
    for e in ar.entries()? {
        let mut e = e?;
        if manifest.is_some() {
            return Err(refused("an entry after the manifest"));
        }
        if seen.len() >= MAX_ENTRIES {
            return Err(refused("too many entries"));
        }
        if e.header().entry_type() != tar::EntryType::Regular {
            return Err(refused("an entry that is not plain bytes"));
        }
        let name =
            String::from_utf8(e.path_bytes().into_owned()).map_err(|_| refused("a name that is not text"))?;
        let size = e.header().size()?;
        if seen.iter().any(|x| x.name == name) {
            return Err(refused(format!("{name} twice")));
        }
        if header.is_none() && name != "header.json" {
            return Err(refused("no header first"));
        }
        let entry = if name == "header.json" || name == "manifest.json" {
            if size > MAX_SMALL {
                return Err(refused(format!("{name} too large")));
            }
            let mut v = vec![];
            (&mut e).take(MAX_SMALL).read_to_end(&mut v)?;
            if name == "header.json" {
                let h: Header = serde_json::from_slice(&v).map_err(|x| refused(format!("header: {x}")))?;
                if h.format != FORMAT {
                    return Err(Error::invalid("This file was made by another version of Chausar.")
                        .recovery("Use the same version on both computers, then export it again."));
                }
                if !bytes::is_id(&h.workspace_id) || h.tables.len() > 10_000 {
                    return Err(refused("header names no workspace"));
                }
                super::team::validate(k, &h.authors)?;
                header = Some(h);
                Entry { name, size, sha256: hex::encode(Sha256::digest(&v)), rows: None }
            } else {
                manifest = Some(serde_json::from_slice(&v).map_err(|x| refused(format!("manifest: {x}")))?);
                continue;
            }
        } else if let Some(table) = name.strip_prefix("rows/") {
            let h = header.as_ref().expect("header first");
            if !h.tables.iter().any(|t| t == table) || !here.contains(table) {
                return Err(not_one_workspace(format!("table {table} does not travel")));
            }
            let mut r = BufReader::with_capacity(1 << 20, (&mut e).take(size));
            let mut hasher = Sha256::new();
            let mut line = vec![];
            let mut n = 0u64;
            loop {
                line.clear();
                let got = (&mut r).take(MAX_LINE + 1).read_until(b'\n', &mut line)?;
                if got == 0 {
                    break;
                }
                if got as u64 > MAX_LINE {
                    return Err(refused(format!("a row of {table} is too long")));
                }
                hasher.update(&line);
                n += 1;
            }
            let n = n.saturating_sub(1);
            total_rows += n;
            if total_rows > MAX_ROWS {
                return Err(refused("too many rows"));
            }
            rows.insert(table.to_string(), n);
            Entry { name, size, sha256: hex::encode(hasher.finalize()), rows: Some(n) }
        } else if let Some(rest) = name.strip_prefix("bytes/") {
            let (store, sha) = rest.split_once('/').ok_or_else(|| refused(&name))?;
            let store = Store::parse(store).ok_or_else(|| refused(&name))?;
            if !bytes::is_sha(sha) || size > MAX_PART {
                return Err(refused(&name));
            }
            let at = staged_blob(stage, store, sha);
            let mut out = std::io::BufWriter::new(std::fs::File::create(&at)?);
            let (got, n) = bytes::copy_hashing(&mut e, &mut out, MAX_PART)?;
            out.flush()?;
            drop(out);
            if got != sha || n != size {
                return Err(Error::invalid(
                    "This file was changed or damaged on the way, so nothing was brought in.",
                )
                .recovery("Export it again on the other computer.")
                .detail(format!("{name} does not have its own hash")));
            }
            bytes_total += n;
            Entry { name, size, sha256: got, rows: None }
        } else {
            return Err(refused(format!("unknown entry {name}")));
        };
        seen.push(entry);
    }
    let (Some(header), Some(manifest)) = (header, manifest) else {
        return Err(Error::invalid("This file is not complete, so nothing was brought in.")
            .recovery("Export it again, and make sure it was copied whole."));
    };
    if manifest.entries != seen {
        return Err(Error::invalid(
            "This file was changed or damaged on the way, so nothing was brought in.",
        )
        .recovery("Export it again on the other computer.")
        .detail("the entries do not match the manifest"));
    }
    for a in &manifest.attachments {
        if !bytes::is_id(&a.message_id)
            || !bytes::plain_name(&a.name)
            || !seen.iter().any(|e| e.name == format!("bytes/inbox/{}", a.sha256))
        {
            return Err(refused("an attachment without its message or bytes"));
        }
    }
    Ok(Checked { header, manifest, staged: stage.to_path_buf(), rows, bytes: bytes_total })
}

/// What a file brought in.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Arrived {
    pub workspace_id: String,
    pub name: String,
    /// Rows brought in, per table.
    pub added: BTreeMap<String, u64>,
    /// Bytes put in place (files, pictures, attachments) and how many pieces.
    pub bytes: u64,
    pub pieces: u64,
    /// Things left out on the way, in plain words.
    pub left_out: Vec<String>,
    /// It replaced an older copy that had moved away from here.
    pub replaced: bool,
    /// It came as part of a move between the owner's own engines.
    pub moving: bool,
}

fn to_sql(v: &Value) -> Result<rusqlite::types::Value> {
    use base64::Engine;
    use rusqlite::types::Value as S;
    Ok(match v {
        Value::Null => S::Null,
        Value::Bool(b) => S::Integer(*b as i64),
        Value::Number(n) => match n.as_i64() {
            Some(i) => S::Integer(i),
            None => S::Real(n.as_f64().ok_or_else(|| refused("a number"))?),
        },
        Value::String(s) => S::Text(s.clone()),
        Value::Object(o) if o.len() == 1 && o.contains_key("$b64") => S::Blob(
            base64::engine::general_purpose::STANDARD
                .decode(o["$b64"].as_str().unwrap_or(""))
                .map_err(|_| refused("bytes in a row"))?,
        ),
        _ => return Err(refused("a value of an unknown kind")),
    })
}
/// Columns that may name places on a computer; such a value never comes in.
const PLACES: &[&str] =
    &["folder", "path", "disk_path", "export_path", "cwd", "log_path", "files", "base_files"];
fn blank_places(v: &mut Value) -> bool {
    match v {
        Value::String(s) if bytes::is_local_path(s) => {
            s.clear();
            true
        }
        Value::String(s) if s.starts_with('[') || s.starts_with('{') => {
            let Ok(mut inner) = serde_json::from_str::<Value>(s) else { return false };
            let changed = blank_places(&mut inner);
            if changed {
                *s = inner.to_string();
            }
            changed
        }
        // Every value is visited, so each place is blanked, not only the first.
        Value::Array(a) => a.iter_mut().map(blank_places).filter(|x| *x).count() > 0,
        Value::Object(o) => o.values_mut().map(blank_places).filter(|x| *x).count() > 0,
        _ => false,
    }
}

/// Tables whose rows are never removed. Replacing an older copy keeps its rows, and the file's
/// rows that are already here are taken as the same record (they are never changed either).
const KEPT_FOREVER: &[&str] = &["consent_records"];

/// Pass 2, inside one write transaction. `stage` holds what `check` put aside.
pub fn bring_in(
    k: &Kernel,
    tx: &Tx,
    file: &Path,
    ck: &Checked,
    placed: &mut Vec<PathBuf>,
) -> Result<Arrived> {
    let h = &ck.header;
    let ws = h.workspace_id.as_str();
    let plan = Plan::of(tx)?;
    let occupied_before = plan.get("agents").map(|_| agent_limit::occupied(tx)).transpose()?;
    // A move between the owner's own engines carries the ticket this engine gave for it.
    let moving = match &h.ticket {
        Some(t) => {
            let hash = hex::encode(Sha256::digest(t.as_bytes()));
            let n = tx.execute(
                "DELETE FROM transfer_tickets WHERE hash=? AND workspace_id=? AND expires_at>?",
                params![hash, ws, tx.now],
            )?;
            if n == 0 {
                return Err(Error::new(
                    Code::Denied,
                    "This move was not expected here, so nothing was brought in.",
                )
                .recovery("Start the move again from the other engine."));
            }
            true
        }
        None => false,
    };
    let mine: Vec<String> = schema(tx)?;
    if let Some(m) = h.schema.iter().find(|s| !mine.contains(s)) {
        return Err(Error::new(
            Code::Conflict,
            "This engine is older than the one the workspace comes from.",
        )
        .recovery("Update this engine first, then bring it in again.")
        .detail(format!("missing migration {m}")));
    }
    let mut out = Arrived { workspace_id: ws.into(), name: h.name.clone(), moving, ..Default::default() };
    // Already here: only an older copy that moved away from here may be replaced, by a move.
    let old = hold::get(tx, ws)?;
    let exists: bool =
        tx.query_row("SELECT EXISTS(SELECT 1 FROM workspaces WHERE id=?)", [ws], |r| r.get(0))?;
    if !exists {
        chausar_kernel::provisioning::admit_workspace(tx)?;
    }
    tx.execute_batch("PRAGMA defer_foreign_keys=ON;")?;
    if exists {
        // A move may replace the copy that moved away from here, or the asleep copy an earlier
        // attempt of the same move left; nothing else.
        if !(moving && old.as_ref().is_some_and(|o| matches!(o.why, hold::Why::Left | hold::Why::Arrived))) {
            return Err(Error::conflict("This workspace is already here, so nothing was brought in.")
                .recovery("Open it from the workspace list."));
        }
        for t in plan.travel.iter().rev() {
            if KEPT_FOREVER.contains(&t.table.as_str()) {
                continue;
            }
            let w = plan.belongs(&t.table).expect("travels");
            tx.execute(&format!("DELETE FROM \"{}\" WHERE {w}", t.table), [ws])?;
        }
        tx.execute("DELETE FROM transfer_arrived WHERE workspace_id=?", [ws])?;
        out.replaced = true;
    }
    tx.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS arriving_refs(v TEXT PRIMARY KEY); DELETE FROM temp.arriving_refs;",
    )?;
    let order: Vec<&str> = plan.arriving(moving).map(|t| t.table.as_str()).collect();
    let mut at = 0usize;
    let mut blanked = 0u64;
    let mut senders = h.authors.iter().map(|a| (a.key.clone(), a.key.clone())).collect();
    let mut ar = tar::Archive::new(std::fs::File::open(file)?);
    for e in ar.entries()? {
        let e = e?;
        let name = String::from_utf8_lossy(&e.path_bytes()).into_owned();
        let Some(table) = name.strip_prefix("rows/").map(str::to_string) else { continue };
        // Parents before children: the file's order must follow the plan's.
        let Some(pos) = order.iter().position(|t| *t == table) else {
            return Err(not_one_workspace(format!("table {table} does not come in from this file")));
        };
        if pos < at {
            return Err(refused(format!("{table} out of order")));
        }
        at = pos;
        let t = plan.get(&table).expect("travels").clone();
        let mut lines = BufReader::with_capacity(1 << 20, e).lines();
        let cols: Vec<String> = serde_json::from_str(&lines.next().ok_or_else(|| refused("no columns"))??)
            .map_err(|_| refused("columns"))?;
        let set: BTreeSet<&String> = cols.iter().collect();
        if set.len() != cols.len() {
            return Err(not_one_workspace(format!("columns of {table}")));
        }
        let index = matches!(t.route, Route::Index { .. });
        let (data_cols, parent_at) = if index {
            if cols.first().map(String::as_str) != Some("$parent") {
                return Err(refused("an index without its parent"));
            }
            (cols[1..].to_vec(), Some(0))
        } else {
            (cols.clone(), None)
        };
        if let Some(c) = data_cols.iter().find(|c| !t.columns.contains(c)) {
            return Err(Error::new(Code::Conflict, "This engine stores some records differently.")
                .recovery("Use the same version on both engines, then export it again.")
                .detail(format!("{table}.{c} missing here")));
        }
        let whose = match &t.route {
            Route::Own { col } => Some(
                cols.iter()
                    .position(|c| c == col)
                    .ok_or_else(|| not_one_workspace(format!("no word on whose {table} is")))?,
            ),
            _ => None,
        };
        let renumber: Vec<usize> =
            data_cols.iter().enumerate().filter(|(_, c)| t.renumber.contains(c)).map(|(i, _)| i).collect();
        let offs: Vec<(usize, &str, &str)> = if moving {
            vec![]
        } else {
            OFF.iter()
                .filter(|(tb, ..)| *tb == table)
                .filter_map(|(_, col, _, _)| data_cols.iter().position(|c| c == col).map(|i| (i, *col, "")))
                .collect()
        };
        let places: Vec<usize> = data_cols
            .iter()
            .enumerate()
            .filter(|(_, c)| PLACES.contains(&c.as_str()))
            .map(|(i, _)| i)
            .collect();
        let refs: Vec<usize> = data_cols
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                *c != "id"
                    && *c != "workspace_id"
                    && (c.ends_with("_id") || c.as_str() == "about" || c.as_str() == "ref")
            })
            .map(|(i, _)| i)
            .collect();
        let key_at = data_cols.iter().position(|c| c == "id");
        // The statement: renumbered columns get the next number here.
        let mut names = vec![];
        let mut marks = vec![];
        for (i, c) in data_cols.iter().enumerate() {
            if renumber.contains(&i) {
                if Some(c) == super::plan::integer_key_name(tx, &table)?.as_ref() {
                    continue;
                }
                names.push(format!("\"{c}\""));
                marks.push(format!("(SELECT coalesce(max(\"{c}\"),0)+1 FROM \"{table}\")"));
            } else {
                names.push(format!("\"{c}\""));
                marks.push("?".into());
            }
        }
        // Whose a child row is, through its parent; a shared row, through what uses it.
        let through = match &t.route {
            Route::Child { col, parent, parent_col } => Some((
                cols.iter()
                    .position(|c| c == col)
                    .ok_or_else(|| not_one_workspace(format!("no word on whose {table} is")))?,
                format!(
                    "SELECT EXISTS(SELECT 1 FROM \"{parent}\" WHERE \"{parent_col}\"=?2 AND {})",
                    plan.belongs(parent).expect("travels")
                ),
            )),
            Route::Shared { key, .. } => Some((
                cols.iter()
                    .position(|c| c == key)
                    .ok_or_else(|| refused(format!("{table} without its name")))?,
                format!(
                    "SELECT EXISTS(SELECT 1 FROM \"{table}\" WHERE \"{key}\"=?2 AND {})",
                    plan.belongs(&table).expect("travels")
                ),
            )),
            _ => None,
        };
        let mut owner_of = match &through {
            Some((_, sql)) => Some(tx.prepare(sql)?),
            None => None,
        };
        let sql = match &t.route {
            Route::Index { parent, rowid } => format!(
                "INSERT INTO \"{table}\"(rowid,{}) SELECT \"{rowid}\",{} FROM \"{parent}\" WHERE id=? AND workspace_id=?",
                names.join(","),
                marks.join(",")
            ),
            _ if out.replaced && KEPT_FOREVER.contains(&table.as_str()) => {
                format!("INSERT OR IGNORE INTO \"{table}\"({}) VALUES({})", names.join(","), marks.join(","))
            }
            Route::Shared { .. } => {
                format!("INSERT OR IGNORE INTO \"{table}\"({}) VALUES({})", names.join(","), marks.join(","))
            }
            _ => format!("INSERT INTO \"{table}\"({}) VALUES({})", names.join(","), marks.join(",")),
        };
        let mut ins = tx.prepare(&sql)?;
        let mut keep_ref = tx.prepare_cached("INSERT OR IGNORE INTO temp.arriving_refs(v) VALUES(?)")?;
        let mut n = 0u64;
        for line in lines {
            let mut row: Vec<Value> =
                serde_json::from_str(&line?).map_err(|_| refused(format!("a row of {table}")))?;
            if row.len() != cols.len() {
                return Err(not_one_workspace(format!("a row of {table}")));
            }
            if let Some(i) = whose
                && row[i].as_str() != Some(ws)
            {
                return Err(not_one_workspace(format!("a row of {table} belongs elsewhere")));
            }
            if table == "messages" {
                super::team::portable_sender(&cols, &mut row, &mut senders);
            } else if table == "content_generations" {
                super::portable_generation(&cols, &mut row);
            } else if table == "inbox_outbox" && !moving {
                super::portable_outbox(&cols, &mut row);
            }
            // Upload retries belong only to the device and engine which admitted the request.
            if table == "files"
                && let Some(i) = cols.iter().position(|c| c == "upload_key")
            {
                row[i] = Value::Null;
            }
            if table == "workspaces" {
                let wid = cols.iter().position(|c| c == "workspace_id");
                if wid.is_some_and(|i| row[i].as_str() != Some(ws)) {
                    return Err(not_one_workspace("the workspace row names another workspace"));
                }
            }
            let parent = parent_at.map(|i| row.remove(i));
            for &i in &places {
                if blank_places(&mut row[i]) {
                    blanked += 1;
                }
            }
            for &(i, col, _) in &offs {
                let (_, _, _, when) =
                    OFF.iter().find(|(tb, c, ..)| *tb == table && *c == col).expect("declared");
                let key = key_at.and_then(|k| row[k].as_str()).map(str::to_string).or_else(|| {
                    cols.iter()
                        .position(|c| c == "token_hash")
                        .and_then(|k| row[k].as_str().map(str::to_string))
                });
                let Some(key) = key else { continue };
                let off = match *when {
                    "granted=1" => data_cols.iter().position(|c| c == "granted").is_some_and(|g| row[g] == 1),
                    "revoked_at IS NULL" => row[i].is_null(),
                    _ => row[i].is_null() || row[i].as_i64().is_some_and(|x| x > tx.now),
                };
                if off {
                    tx.execute(
                        "INSERT OR REPLACE INTO transfer_arrived(workspace_id,tbl,row_key,col,value) VALUES(?,?,?,?,?)",
                        params![ws, table, key, col, row[i].to_string()],
                    )?;
                    row[i] = Value::from(tx.now);
                }
            }
            if moving && table == "jobs" {
                for (c, v) in [("lease_owner", Value::Null), ("lease_until", Value::Null)] {
                    if let Some(i) = data_cols.iter().position(|x| x == c) {
                        row[i] = v;
                    }
                }
                if let Some(i) = data_cols.iter().position(|x| x == "state")
                    && row[i] == "running"
                {
                    row[i] = "queued".into();
                }
            }
            for &i in &refs {
                if let Some(v) = row[i].as_str().filter(|v| bytes::is_id(v)) {
                    keep_ref.execute([v])?;
                }
            }
            let mut values = vec![];
            for (i, v) in row.iter().enumerate() {
                if !renumber.contains(&i) {
                    values.push(to_sql(v)?);
                }
            }
            if let Some(p) = &parent {
                values.push(to_sql(p)?);
                values.push(rusqlite::types::Value::Text(ws.into()));
            }
            if let (Some((i, _)), Some(q), Route::Child { .. }) = (&through, owner_of.as_mut(), &t.route) {
                let theirs: bool = q.query_row(params![ws, to_sql(&row[*i])?], |r| r.get(0))?;
                if !theirs {
                    return Err(not_one_workspace(format!(
                        "a row of {table} belongs to a record that is not this workspace's"
                    )));
                }
            }
            let done = ins.execute(params_from_iter(values)).map_err(|e| match e {
                rusqlite::Error::SqliteFailure(f, _)
                    if f.code == rusqlite::ErrorCode::ConstraintViolation =>
                {
                    not_one_workspace(format!("a row of {table} clashes with one here: {e}"))
                }
                e => e.into(),
            })?;
            if let (Some((i, _)), Some(q), Route::Shared { .. }) = (&through, owner_of.as_mut(), &t.route) {
                let theirs: bool = q.query_row(params![ws, to_sql(&row[*i])?], |r| r.get(0))?;
                if !theirs {
                    return Err(not_one_workspace(format!(
                        "a row of {table} that nothing of this workspace uses"
                    )));
                }
            }
            if index && done != 1 {
                return Err(not_one_workspace(format!("{table} for a record that is not in the file")));
            }
            if let Route::Shared { key, .. } = &t.route {
                let (_, _, body, _) = SHARED.iter().find(|(s, ..)| *s == table).expect("declared");
                let k = cols.iter().position(|c| c == key).and_then(|i| row[i].as_str());
                let b = cols.iter().position(|c| c == body).and_then(|i| row[i].as_str());
                let (Some(k), Some(b)) = (k, b) else {
                    return Err(refused(format!("{table} without content")));
                };
                if hex::encode(Sha256::digest(b.as_bytes())) != k {
                    return Err(not_one_workspace(format!("{table} named by other content")));
                }
            }
            n += 1;
        }
        drop(ins);
        // Before Outreach 10, drafts had no revision timestamp. An older reply must
        // never become consent for a draft merely because it arrived in a new workspace.
        if table == "outreach_steps" && n > 0 && t.columns.iter().any(|c| c == "revised_at") {
            tx.execute(
                "UPDATE outreach_steps SET revised_at=? WHERE workspace_id=? AND revised_at<=0",
                params![tx.now, ws],
            )?;
        }
        out.added.insert(table, n);
    }
    // Bulk workspace arrivals write the rows directly. Check the completed allocation before
    // placing anything on disk, so a refusal also rolls back ticket consumption and replacement.
    if let Some(before) = occupied_before {
        agent_limit::check_growth(tx, before, agent_limit::occupied(tx)?)?;
    }
    // No arriving record may point at another workspace's.
    let mut q = tx.prepare("SELECT m.name FROM sqlite_master m WHERE m.type='table' AND EXISTS (SELECT 1 FROM pragma_table_info(m.name) WHERE name='id') AND EXISTS (SELECT 1 FROM pragma_table_info(m.name) WHERE name='workspace_id')")?;
    let tables: Vec<String> = q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    for t in tables.iter().map(String::as_str).chain(["workspaces"]) {
        let other =
            if t == "workspaces" { "x.id<>?1" } else { "x.workspace_id IS NOT NULL AND x.workspace_id<>?1" };
        let hit: Option<String> = tx
            .query_row(
                &format!(
                    "SELECT r.v FROM temp.arriving_refs r JOIN \"{t}\" x ON x.id=r.v WHERE {other} LIMIT 1"
                ),
                [ws],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(v) = hit {
            return Err(not_one_workspace(format!(
                "a reference to {v} in {t}, which is another workspace's"
            )));
        }
    }
    tx.execute_batch("DROP TABLE temp.arriving_refs;")?;
    // Every row of the file is here, and nothing else of this workspace.
    for (table, n) in &ck.rows {
        let w = plan.belongs(table).expect("travels");
        let here: i64 =
            tx.query_row(&format!("SELECT count(*) FROM \"{table}\" WHERE {w}"), [ws], |r| r.get(0))?;
        if here as u64 != *n {
            return Err(Error::conflict("Some of this file could not be brought in, so nothing was.")
                .recovery("Use the same version on both engines, then export it again.")
                .detail(format!("{table}: file {n}, here {here}")));
        }
    }
    // Records that stay with this engine and pointed at the older copy's records that are gone now
    // (a session of an agent deleted on the other engine) go with them.
    if out.replaced {
        let stale: Vec<(String, Option<i64>)> = {
            let mut q = tx.prepare("PRAGMA foreign_key_check")?;
            q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        for (table, rowid) in stale {
            if plan.get(&table).is_none()
                && let Some(rowid) = rowid
            {
                tx.execute(&format!("DELETE FROM \"{table}\" WHERE rowid=?"), [rowid])?;
            }
        }
    }
    // Every reference between records holds, before anything is kept.
    let broken: Vec<(String, Option<i64>, String)> = {
        let mut q = tx.prepare("PRAGMA foreign_key_check")?;
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .take(5)
            .collect::<rusqlite::Result<_>>()?
    };
    if !broken.is_empty() {
        return Err(not_one_workspace(format!("records that point at records not in the file: {broken:?}")));
    }
    if blanked > 0 {
        out.left_out
            .push(format!("{blanked} places on the other computer (folders and paths) were left out."));
    }
    if !ck.manifest.missing.is_empty() {
        out.left_out.push(format!(
            "{} files or pictures were already missing where it was made.",
            ck.manifest.missing.len()
        ));
    }
    if !moving && out.added.get("inbox_outbox").is_some_and(|n| *n > 0) {
        // Record where this review came from on the copied message. No account, receipt,
        // job or authority to dispatch is created. Inbox consumes the marker on settlement.
        tx.execute(
            "UPDATE inbox_messages AS m SET meta=json_set(
                 CASE WHEN json_valid(meta) THEN
                     CASE WHEN json_type(meta)='object' THEN meta ELSE '{}' END
                 ELSE '{}' END,
                 '$.imported_send_review',1
             ) WHERE m.workspace_id=? AND m.direction='out' AND EXISTS (
                 SELECT 1 FROM inbox_outbox o WHERE o.id=m.id AND o.workspace_id=m.workspace_id
                 AND o.thread_id=m.thread_id AND o.state='uncertain' AND o.receipt_id IS NULL
             )",
            [ws],
        )?;
    }
    place_bytes(k, tx, ws, ck, placed, &mut out)?;
    hold::put(tx, ws, hold::Why::Arrived)?;
    Ok(out)
}

/// Bytes into their stores, live files into the workspace's folder, attachments to their messages.
fn place_bytes(
    k: &Kernel,
    tx: &Tx,
    ws: &str,
    ck: &Checked,
    placed: &mut Vec<PathBuf>,
    out: &mut Arrived,
) -> Result<()> {
    for e in &ck.manifest.entries {
        let Some(rest) = e.name.strip_prefix("bytes/") else { continue };
        let (store, sha) = rest.split_once('/').expect("checked");
        let store = Store::parse(store).expect("checked");
        if store == Store::Inbox {
            continue;
        }
        let at = bytes::blob(k, store, sha)?;
        if bytes::place(&staged_blob(&ck.staged, store, sha), &at)? {
            placed.push(at);
        }
        out.bytes += e.size;
        out.pieces += 1;
    }
    let plan = Plan::of(tx)?;
    // Every file and version named must have its bytes here now.
    for (table, col, store) in bytes::COLUMNS {
        let w = plan.belongs(table);
        let Some(w) = w else { continue };
        let mut q = tx.prepare(&format!("SELECT DISTINCT \"{col}\" FROM \"{table}\" WHERE {w}"))?;
        let shas: Vec<Option<String>> = q.query_map([ws], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        let lost = shas
            .iter()
            .flatten()
            .filter(|s| !bytes::is_sha(s) || !bytes::blob(k, *store, s).is_ok_and(|p| p.is_file()))
            .count();
        if lost > 0 && ck.manifest.missing.is_empty() {
            return Err(Error::conflict(
                "Some files in this workspace file have no contents, so nothing was brought in.",
            )
            .recovery("Export it again on the other computer.")
            .detail(format!("{lost} in {table}")));
        }
    }
    if plan.get("files").is_none() {
        return Ok(());
    }
    // The live files, in a folder of their own.
    let root = k.home().dir("files")?.join(ws);
    let fresh = !root.exists();
    let mut q = tx.prepare("SELECT path, sha256, mtime FROM files WHERE workspace_id=? AND state='live'")?;
    let live: Vec<(String, Option<String>, i64)> =
        q.query_map([ws], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut made = vec![];
    for (path, sha, mtime) in live {
        let to = bytes::relative(&root, &path).ok_or_else(|| refused(format!("a file named {path}")))?;
        let Some(sha) = sha.filter(|s| bytes::is_sha(s)) else { continue };
        let from = bytes::blob(k, Store::Files, &sha)?;
        if !from.is_file() {
            continue;
        }
        if let Some(d) = to.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::copy(&from, &to)?;
        // The same time as it had there, so the files module sees the file as it was recorded.
        let when = std::time::UNIX_EPOCH + std::time::Duration::from_millis(mtime.max(0) as u64);
        std::fs::File::options().write(true).open(&to)?.set_modified(when)?;
        made.push(to);
    }
    if fresh && root.exists() {
        placed.push(root);
    } else {
        placed.extend(made);
    }
    for Attachment { message_id, name, sha256 } in &ck.manifest.attachments {
        let ours: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM inbox_messages WHERE id=? AND workspace_id=?)",
            params![message_id, ws],
            |r| r.get(0),
        )?;
        if !ours {
            return Err(not_one_workspace("an attachment of a message that is not in the file"));
        }
        let dir = bytes::attachments(k, message_id)?;
        let fresh = !dir.exists();
        std::fs::create_dir_all(&dir)?;
        let to = dir.join(name);
        std::fs::copy(staged_blob(&ck.staged, Store::Inbox, sha256), &to)?;
        placed.push(if fresh { dir } else { to });
    }
    Ok(())
}
