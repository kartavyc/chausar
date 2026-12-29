//! New direct-chat deliverables exist only on the writer's in-memory SQLite
//! connection until a successful reply. They cannot be read, exported, backed
//! up or mistaken for files by the watcher. A restart discards the drafts.
mod install;
pub(crate) use install::{recover, retry};

use super::{File, FileState, Store, WriteOpts, version_changed};
use crate::paths::{LINKED, RelPath};
use chausar_kernel::{Actor, Code, Ctx, Error, NewEvent, Result, Tx, new_id};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub fn private_write(name: &str, input: &Value) -> bool {
    name == "files.write"
        && input["attach_to_reply"] == true
        && input["expect_id"].is_null()
        && input["expect_version"].as_u64().unwrap_or(0) == 0
}

pub fn summary(input: &Value) -> Value {
    json!({"path":input["path"],"attach_to_reply":true})
}

// Count both the redacted tool receipt and raw bytes. No other workspace
// can infer a pending file from the public usage totals or this limit.
fn check_size(tx: &Tx, run: &str, extra: usize) -> Result<()> {
    let used: i64 = tx.query_row(
        "SELECT coalesce(sum(coalesce(length(bytes),0)+length(cast(input AS BLOB))),0)
         FROM reply_drafts WHERE run=?",
        [run],
        |row| row.get(0),
    )?;
    if used.saturating_add(extra as i64) > 64 * 1024 * 1024 {
        return Err(Error::new(
            Code::BudgetExceeded,
            "These files are too large for one reply. Attach fewer or smaller files.",
        ));
    }
    Ok(())
}

fn stopped() -> Error {
    Error::new(Code::Cancelled, "This work was stopped.")
}

/// Save the redacted receipt separately from the public call log. The call
/// digest still covers the real input, including the file body.
pub fn admit(tx: &Tx, call: &str, run: &str, turn: u32, input: &Value) -> Result<Value> {
    tx.execute_batch(include_str!("reply/drafts.sql"))?;
    let receipt = input.to_string();
    check_size(tx, run, receipt.len())?;
    let changed = tx.execute(
        "INSERT INTO reply_drafts(call,run,turn,chat,input)
         SELECT ?1,r.id,r.turn,r.conversation_id,?4 FROM runs r
         JOIN conversations c ON c.id=r.conversation_id AND c.workspace_id=r.workspace_id
         WHERE r.id=?2 AND r.turn=?3 AND r.turn_open AND r.state='working'
           AND r.kind='chat' AND r.parent_run_id IS NULL AND r.task_id IS NULL
           AND c.kind='direct' AND c.state='open'",
        params![call, run, turn, receipt],
    )?;
    if changed != 1 {
        return Err(Error::new(Code::Denied, "This piece of work may not use that tool."));
    }
    Ok(summary(input))
}

fn active(tx: &Tx) -> Result<bool> {
    Ok(tx.prepare_cached("SELECT 1 FROM sqlite_temp_schema WHERE name='reply_drafts'")?.exists([])?)
}

pub fn discard(tx: &Tx, run: &str) -> Result<()> {
    if active(tx)? {
        tx.execute("DELETE FROM reply_drafts WHERE run=?", [run])?;
    }
    Ok(())
}

impl Store {
    pub(crate) fn stage_reply(&self, c: &Ctx, path: &str, bytes: &[u8], opts: WriteOpts) -> Result<File> {
        let Actor::Agent { agent_id, run_id } = &c.actor else { return Err(stopped()) };
        let ws = c.workspace()?;
        let call = c.tool_call().ok_or_else(stopped)?;
        let rel = RelPath::parse(path)?;
        if rel.is_root() || rel.components().next().is_some_and(|x| x.eq_ignore_ascii_case(LINKED)) {
            return Err(Error::invalid("Give the file a name inside a folder."));
        }
        let loc = self.locate(ws, path)?;
        let sha = hex::encode(Sha256::digest(bytes));
        let size = bytes.len() as u64;
        let mime = crate::mime::sniff(loc.rel.name(), &bytes[..bytes.len().min(4096)]);
        c.write(|tx| {
            if !active(tx)?
                || !tx
                    .prepare_cached(
                        "SELECT 1 FROM reply_drafts d
                 JOIN runs r ON r.id=d.run AND r.turn=d.turn AND r.conversation_id=d.chat
                 JOIN run_calls a ON a.id=d.call AND a.run_id=r.id
                   AND a.turn=d.turn AND a.workspace_id=r.workspace_id
                 WHERE d.call=? AND d.run=? AND r.agent_id=? AND r.workspace_id=? AND r.turn_open
                   AND r.state='working' AND a.state='started' AND a.name='files.write' AND d.file IS NULL",
                    )?
                    .exists(params![call, run_id, agent_id, ws])?
            {
                return Err(stopped());
            }
            let rel = &loc.rel;
            if loc.disk.try_exists()? || occupied(tx, ws, rel)? {
                return Err(version_changed(rel, 1));
            }
            check_size(tx, run_id, bytes.len())?;
            Store::check_quota(tx, ws, &sha, size)?;
            let old = tx
                .query_row(
                    "SELECT file FROM reply_drafts WHERE run=? AND key=? AND file IS NOT NULL
                 ORDER BY rowid DESC LIMIT 1",
                    params![run_id, rel.key()],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
                .map(|s| serde_json::from_str::<File>(&s))
                .transpose()?;
            if let Some(prev) = &old
                && opts.expect_version == Some(0)
            {
                return Err(version_changed(rel, prev.version));
            }
            let f = File {
                id: old.as_ref().map_or_else(|| new_id("file"), |v| v.id.clone()),
                workspace_id: ws.into(),
                path: old.as_ref().map_or_else(|| rel.to_string(), |v| v.path.clone()),
                name: old.as_ref().map_or_else(|| rel.name().to_string(), |v| v.name.clone()),
                mime,
                size,
                version: old.as_ref().map_or(1, |v| v.version + u32::from(v.sha256 != sha)),
                sha256: sha,
                state: FileState::Live,
                by: c.actor.to_string(),
                created_at: old.map_or(tx.now, |v| v.created_at),
                updated_at: tx.now,
                trashed_at: None,
                draft: false,
                missing: vec![],
                withheld: None,
            };
            // Concurrent calls can reach the writer in a different order from
            // admission. Use the order of the actual writes for version history.
            tx.execute(
                "UPDATE reply_drafts SET rowid=(SELECT max(rowid)+1 FROM reply_drafts),
                 key=?,file=?,bytes=?,note=? WHERE call=?",
                params![rel.key(), json!(f).to_string(), bytes, opts.note, call],
            )?;
            Ok(f)
        })
    }
}

fn occupied(tx: &Tx, ws: &str, rel: &RelPath) -> Result<bool> {
    Ok(tx
        .prepare_cached(
            "SELECT 1 FROM files WHERE workspace_id=? AND state='live'
        AND (key=?2 OR substr(key,1,length(?2)+1)=?2||'/' OR substr(?2,1,length(key)+1)=key||'/')",
        )?
        .exists(params![ws, rel.key()])?)
}

/// None means an ordinary workspace save. For a draft, verify every revision
/// against its actual successful host call, without trusting provider events.
pub fn publish(tx: &Tx, run: &str, turn: u32, chat: &str, call: &str, f: &File) -> Result<Option<bool>> {
    if !active(tx)? {
        return Ok(None);
    }
    let rel = RelPath::parse(&f.path)?;
    let Some(last) = tx
        .query_row(
            "SELECT call FROM reply_drafts WHERE run=? AND turn=? AND chat=? AND key=?
         AND file IS NOT NULL ORDER BY rowid DESC LIMIT 1",
            params![run, turn, chat, rel.key()],
            |row| row.get::<_, String>(0),
        )
        .optional()?
    else {
        return Ok(None);
    };
    let ws = &f.workspace_id;
    if last != call
        || occupied(tx, ws, &rel)?
        || tx
            .prepare_cached(
                "SELECT 1 FROM terminals WHERE workspace_id=? AND state='running'
         AND by<>'owner' AND confinement<>'confined'",
            )?
            .exists([ws])?
    {
        return Ok(Some(false));
    }
    let mut query = tx.prepare_cached(
        "SELECT d.file,d.bytes,d.note,a.state='done' AND a.name='files.write' AND a.output=d.file AND NOT a.replay
         FROM reply_drafts d LEFT JOIN run_calls a ON a.id=d.call AND a.run_id=d.run AND a.turn=d.turn AND a.workspace_id=?1
         WHERE d.run=?2 AND d.turn=?3 AND d.chat=?4 AND d.key=?5 ORDER BY d.rowid"
    )?;
    let mut rows = query.query(params![ws, run, turn, chat, rel.key()])?;
    let mut history = Vec::new();
    while let Some(row) = rows.next()? {
        if !row.get::<_, Option<bool>>(3)?.unwrap_or(false) {
            return Ok(Some(false));
        }
        let v: File = serde_json::from_str(&row.get::<_, String>(0)?)?;
        if v.id != f.id || v.path != f.path || v.by != f.by || v.workspace_id != *ws {
            return Ok(Some(false));
        }
        if v.version as usize == history.len() {
            continue;
        }
        if v.version as usize != history.len() + 1 {
            return Ok(Some(false));
        }
        history.push((v, row.get::<_, Vec<u8>>(1)?, row.get::<_, Option<String>>(2)?));
    }
    if history.len() != f.version as usize {
        return Ok(Some(false));
    }
    // Do not expose a partial history if any revision fails validation.
    let Some(prepared) = install::prepare(tx, f, &history)? else { return Ok(Some(false)) };
    tx.execute(
        "INSERT INTO files(id,workspace_id,path,key,name,mime,size,sha256,version,state,
                           by,mtime,created_at,updated_at)
         VALUES(?,?,?,?,?,?,?,?,?,'live',?,?,?,?)",
        params![
            f.id,
            ws,
            f.path,
            rel.key(),
            f.name,
            f.mime,
            f.size as i64,
            f.sha256,
            f.version,
            f.by,
            prepared.mtime(),
            f.created_at,
            f.updated_at
        ],
    )?;
    for (v, _, note) in &history {
        Store::check_quota(tx, ws, &v.sha256, v.size)?;
        tx.execute(
            "INSERT INTO file_versions(file_id,version,sha256,size,path,by,note,at) VALUES(?,?,?,?,?,?,?,?)",
            params![v.id, v.version, v.sha256, v.size as i64, v.path, v.by, note, v.updated_at],
        )?;
        tx.emit(NewEvent::new(
            ws,
            "files",
            if v.version == 1 { "created" } else { "updated" },
            &f.id,
            json!({"path":f.path,"version":v.version,"by":f.by}),
        ))?;
    }
    let body = if crate::mime::is_text(&f.mime) && f.size <= super::INDEX_TEXT_MAX {
        String::from_utf8_lossy(&history.last().ok_or_else(stopped)?.1)
    } else {
        if crate::documents::text::extractable(&f.mime) {
            tx.enqueue(
                chausar_kernel::NewJob::new(
                    ws,
                    crate::index::JOB,
                    json!({"file_id":f.id,"version":f.version}),
                )
                .dedupe(format!("files.index:{}:{}", f.id, f.version)),
            )?;
        }
        "".into()
    };
    crate::index::put(tx, f, &body)?;
    tx.execute(
        "UPDATE run_calls SET input=(SELECT input FROM reply_drafts WHERE call=run_calls.id)
        WHERE id IN (SELECT call FROM reply_drafts WHERE run=? AND turn=? AND chat=? AND key=?)",
        params![run, turn, chat, rel.key()],
    )?;
    tx.after_commit(move || prepared.publish());
    Ok(Some(true))
}
