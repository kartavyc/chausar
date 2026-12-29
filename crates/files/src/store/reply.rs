//! New direct-chat deliverables exist only on the writer's in-memory SQLite
//! connection until a successful reply. They cannot be read, exported, backed
//! up or mistaken for files by the watcher. A restart discards the drafts.
pub mod goal;
mod install;
pub(crate) use install::{recover, retry};

use super::{File, FileState, Store, WriteOpts, version_changed};
use crate::paths::{LINKED, RelPath};
use chausar_kernel::{
    Actor, Autonomy, Code, Ctx, Effect, Error, Facts, NewEvent, Result, Tx,
    approval::{self, Approval},
    new_id, policy,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Only a checked edit of a live workspace record may enter the ordinary
/// journal. Mismatches stay private even when a later check refuses the call.
pub fn workspace_edit(tx: &Tx, ws: &str, run: &str, input: &Value) -> Result<bool> {
    let id = input["expect_id"].as_str();
    let version = input["expect_version"].as_u64().and_then(|v| u32::try_from(v).ok());
    // The schema's shape check does not validate scalar types. A malformed
    // constraint must not be interpreted as an omitted one.
    if (id.is_none() && !input["expect_id"].is_null())
        || (version.is_none() && !input["expect_version"].is_null())
        || (id.is_none() && version.unwrap_or(0) == 0)
    {
        return Ok(false);
    }
    let rel = RelPath::parse(input["path"].as_str().ok_or_else(stopped)?)?;
    let key = rel.key();
    if !tx
        .prepare_cached(
            "SELECT 1 FROM files WHERE workspace_id=?1 AND key=?2 AND state='live'
             AND (?3 IS NULL OR id=?3) AND (?4 IS NULL OR version=?4)",
        )?
        .exists(params![ws, key, id, version])?
    {
        return Ok(false);
    }
    if let (None, Some(version)) = (id, version) {
        // A competing save discards the temp row. Its first version may
        // have the same number as the draft the agent is still revising.
        let mut q = tx.prepare_cached(
            "SELECT output->>'$.path' FROM run_calls WHERE run_id=? AND workspace_id=?
             AND name='files.write' AND state='done' AND json_valid(output)
             AND json_type(input,'$.attach_to_reply')='true'
             AND input->>'$.expect_id' IS NULL AND input->>'$.expect_version' IS NULL",
        )?;
        let mut rows = q.query(params![run, ws])?;
        while let Some(row) = rows.next()? {
            if let Some(path) = row.get::<_, Option<String>>(0)?
                && crate::paths::key_of(&path) == key
            {
                return Err(version_changed(&rel, version));
            }
        }
    }
    Ok(true)
}

/// Use the durable admission decision for both approval and execution.
/// A discarded draft must never fall through to an immediate workspace save.
pub fn private_call(db: &Connection, ws: &str, run: &str, call: &str) -> Result<bool> {
    let input: Value = db
        .query_row(
            "SELECT input FROM run_calls WHERE id=? AND workspace_id=? AND run_id=?
             AND name='files.write' AND NOT replay AND state IN ('started','asked')",
            params![call, ws, run],
            |row| chausar_kernel::json_col(row, "input"),
        )
        .optional()?
        .ok_or_else(stopped)?;
    if !approval::reply_write("files.write", &input) {
        return Err(stopped());
    }
    Ok(approval::private_receipt("files.write", &input))
}

pub fn summary(input: &Value) -> Value {
    json!({"path":input["path"],"attach_to_reply":true})
}

// Count both the redacted tool receipt and raw bytes. No other workspace
// can infer a pending file from the public usage totals or this limit.
fn check_size(tx: &Tx, run: &str, extra: usize) -> Result<()> {
    let used: i64 = tx.query_row(
        "SELECT coalesce(sum(coalesce(length(bytes),0)+length(cast(input AS BLOB))+coalesce(length(cast(request AS BLOB)),0)+coalesce(length(cast(facts AS BLOB)),0)),0)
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
pub fn admit(tx: &Tx, call: &str, run: &str, turn: u32, input: &Value, digest: &str) -> Result<Value> {
    tx.execute_batch(include_str!("reply/drafts.sql"))?;
    let receipt = input.to_string();
    check_size(tx, run, receipt.len())?;
    let changed = tx.execute(
        "INSERT INTO reply_drafts(call,run,turn,chat,input,workspace,agent,requester,continuation,digest)
         SELECT ?1,r.id,r.turn,r.conversation_id,?4,r.workspace_id,r.agent_id,r.actor,r.turn,?5 FROM runs r
         JOIN conversations c ON c.id=r.conversation_id AND c.workspace_id=r.workspace_id
         WHERE r.id=?2 AND r.turn=?3 AND r.turn_open AND r.state='working'
           AND r.kind='chat' AND r.parent_run_id IS NULL AND r.task_id IS NULL
           AND c.kind='direct' AND c.state='open'",
        params![call, run, turn, receipt, digest],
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

pub fn bind_review(tx: &Tx, call: &str, id: &str, digest: &str, input: &Value, facts: &Facts) -> Result<()> {
    if !active(tx)? {
        return Err(stopped());
    }
    let rel = RelPath::parse(input["path"].as_str().ok_or_else(stopped)?)?;
    let request = input.to_string();
    let shown = serde_json::to_string(facts)?;
    let run: String = tx
        .query_row("SELECT run FROM reply_drafts WHERE call=?", [call], |r| r.get(0))
        .optional()?
        .ok_or_else(stopped)?;
    check_size(tx, &run, request.len() + shown.len())?;
    if tx.execute(
        "UPDATE reply_drafts SET approval=?,request=?,facts=?,pending_key=?
        WHERE call=? AND digest=? AND approval IS NULL AND file IS NULL",
        params![id, request, shown, rel.key(), call, digest],
    )? != 1
    {
        return Err(stopped());
    }
    Ok(())
}

pub fn load_review(tx: &Tx, call: &str, a: &Approval) -> Result<(Value, Facts, String)> {
    if !active(tx)? {
        return Err(stopped());
    }
    tx.query_row(
        "SELECT d.request,d.facts,d.digest FROM reply_drafts d
         JOIN runs r ON r.id=d.run AND r.turn=d.continuation AND r.actor=d.requester
           AND r.conversation_id=d.chat AND r.workspace_id=d.workspace AND r.agent_id=d.agent
         JOIN conversations c ON c.id=d.chat AND c.workspace_id=d.workspace
         JOIN run_calls h ON h.id=d.call AND h.run_id=d.run AND h.turn=d.turn AND h.workspace_id=d.workspace
           AND h.approval_id=d.approval AND h.digest=d.digest AND h.name='files.write'
           AND NOT h.replay AND h.state='asked' AND h.effect='write'
         JOIN run_waits w ON w.run_id=d.run AND w.workspace_id=d.workspace
           AND w.kind='approval' AND w.key='approval:'||d.approval AND w.state='open'
         WHERE d.call=? AND d.approval=? AND d.run=? AND d.agent=? AND d.workspace=?
           AND r.state IN ('working','waiting') AND r.kind='chat' AND r.task_id IS NULL AND r.parent_run_id IS NULL
           AND c.kind='direct' AND c.state='open' AND d.file IS NULL",
        params![call,a.id,a.actor.run_id(),a.actor.agent_id(),a.workspace_id],
        |r| Ok((chausar_kernel::json_col(r,"request")?,chausar_kernel::json_col(r,"facts")?,r.get(2)?))
    ).optional()?.ok_or_else(stopped)
}

/// At turn open the approval inputs still have no turn number. The writer's
/// trigger has already carried surviving drafts forward. Guard the provider
/// immediately, but require the full continued() checks before releasing files.
pub fn has_private_continuation(tx: &Tx, run: &str, turn: u32) -> Result<bool> {
    if turn <= 1 || !active(tx)? {
        return Ok(false);
    }
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM reply_drafts WHERE run=?1 AND continuation=?2 AND turn<?2)",
        params![run, turn],
        |row| row.get(0),
    )?)
}

/// Keep the original call and turn. Every intervening turn must be an
/// approval continuation of the same human request. A pending request can
/// be shared by duplicate calls, so only its recorded origin qualifies.
pub fn continued(tx: &Tx, run: &str, turn: u32) -> Result<Vec<String>> {
    if turn <= 1 {
        return Ok(Vec::new());
    }
    // An explicit workspace edit may be the only write in this process.
    // Never require the temporary table to exist for such a receipt.
    let staged = if active(tx)? {
        "EXISTS (SELECT 1 FROM reply_drafts d WHERE d.call=a.id AND d.run=r.id
          AND d.turn=a.turn AND d.continuation=r.turn AND d.workspace=r.workspace_id
          AND d.chat=r.conversation_id AND d.agent=r.agent_id AND d.requester=r.actor
          AND d.digest=a.digest AND d.approval IS a.approval_id AND d.file=a.output)"
    } else {
        "0"
    };
    let mut q = tx.prepare_cached(&format!(
        "WITH settled AS (
           SELECT i.id AS input_id,i.turn,i.kind,h.id,e.seq,h.state,p.result=h.output AS matches_result
           FROM runs r JOIN run_inputs i ON i.run_id=r.id
           JOIN run_waits w ON w.run_id=r.id AND w.workspace_id=r.workspace_id
             AND w.kind='approval' AND w.key=i.ref AND w.state='met'
           JOIN approvals p ON p.id=substr(i.ref,length('approval:')+1) AND p.workspace_id=r.workspace_id
             AND p.actor->>'$.kind'='agent' AND p.actor->>'$.run_id'=r.id
             AND p.actor->>'$.agent_id'=r.agent_id
           JOIN events e ON e.entity_id=p.id AND e.workspace_id=p.workspace_id
             AND e.topic='approvals' AND e.kind='created'
           JOIN run_calls h ON h.id=e.data->>'$.call_id' AND h.approval_id=p.id
             AND h.run_id=r.id AND h.workspace_id=r.workspace_id AND h.turn<i.turn
             AND h.name=p.tool AND h.effect=p.effect AND NOT h.replay
           WHERE r.id=?1 AND i.turn<=?2 AND i.ref='approval:'||p.id AND i.kind IN ('news','status')
             AND ((h.state='done' AND p.state='done') OR
                  (h.state='failed' AND p.state IN ('failed','withdrawn','declined','expired')))
         )
         SELECT a.id FROM runs r JOIN run_calls a ON a.run_id=r.id AND a.workspace_id=r.workspace_id
         JOIN conversations c ON c.id=r.conversation_id AND c.workspace_id=r.workspace_id
         JOIN run_inputs i ON i.id=(SELECT max(id) FROM run_inputs WHERE run_id=r.id AND kind='message')
         JOIN messages m ON m.id=i.ref AND m.conversation_id=c.id AND m.workspace_id=r.workspace_id
         WHERE r.id=?1 AND r.turn=?2 AND r.state IN ('working','done') AND r.kind='chat'
           AND r.task_id IS NULL AND r.parent_run_id IS NULL AND c.kind='direct' AND c.state='open'
           AND i.turn BETWEEN 1 AND a.turn AND m.state='complete' AND m.edited_at IS NULL
           AND m.sender IN ('owner','person') AND m.sender=r.actor->>'$.kind'
           AND m.device_id IS r.actor->>'$.device_id'
           AND NOT EXISTS (SELECT 1 FROM messages n WHERE n.conversation_id=c.id
             AND n.sender IN ('owner','person') AND n.seq>m.seq)
           AND a.turn<r.turn AND a.name='files.write' AND a.effect='write' AND a.state='done'
           AND NOT a.replay AND a.digest<>'' AND a.output IS NOT NULL
           AND json_valid(a.input) AND json_type(a.input,'$.attach_to_reply')='true'
           AND NOT EXISTS (SELECT 1 FROM run_inputs n WHERE n.run_id=r.id AND n.turn>a.turn
             AND n.id NOT IN (SELECT input_id FROM settled))
           AND (SELECT count(DISTINCT turn) FROM settled WHERE turn>a.turn)=r.turn-a.turn
           AND (a.approval_id IS NULL OR EXISTS (SELECT 1 FROM settled s
             JOIN events origin ON origin.entity_id=m.id AND origin.workspace_id=r.workspace_id
               AND origin.topic='messages' AND origin.kind='created' AND origin.seq<s.seq
             WHERE s.id=a.id AND s.kind='news' AND s.state='done' AND s.matches_result))
           AND ({staged} OR EXISTS (SELECT 1 FROM approvals p WHERE p.id=a.approval_id
             AND json_type(p.input,'$.attach_to_reply')='true' AND p.input->>'$.path'=a.input->>'$.path'
             AND p.input->>'$.expect_version' IS a.input->>'$.expect_version'
             AND p.input->>'$.expect_id' IS a.input->>'$.expect_id'))"
    ))?;
    Ok(q.query_map(params![run, turn], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}

/// Metadata only. The approval preview can bind the previous revision
/// without giving a general file lookup access to unpublished bytes.
pub(crate) fn previous(tx: &Tx, ws: &str, run: &str, rel: &RelPath) -> Result<Option<File>> {
    if !active(tx)? {
        return Ok(None);
    }
    Ok(tx
        .query_row(
            "SELECT file FROM reply_drafts WHERE workspace=? AND run=? AND key=? AND file IS NOT NULL
             ORDER BY rowid DESC LIMIT 1",
            params![ws, run, rel.key()],
            |row| chausar_kernel::json_col(row, "file"),
        )
        .optional()?)
}

impl Store {
    pub(crate) fn stage_reply(
        &self,
        c: &Ctx,
        path: &str,
        bytes: &[u8],
        opts: WriteOpts,
        expected_id: Option<&str>,
    ) -> Result<File> {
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
        c.write_with_approval_result("files.write", |tx| {
            if c.approval().is_some() {
                approval::check_reply_approval(c, tx)?;
                // Reclaim the review copies before counting the staged bytes.
                // A failed write rolls this back with the rest of staging.
                tx.execute("UPDATE reply_drafts SET request=NULL,facts=NULL WHERE call=?", [call])?;
            }
            if !active(tx)?
                || !tx
                    .prepare_cached(
                        "SELECT 1 FROM reply_drafts d
                 JOIN runs r ON r.id=d.run AND r.turn=d.continuation AND r.conversation_id=d.chat
                   AND r.actor=d.requester AND r.agent_id=d.agent AND r.workspace_id=d.workspace
                 JOIN run_calls a ON a.id=d.call AND a.run_id=r.id
                   AND a.turn=d.turn AND a.workspace_id=r.workspace_id
                 WHERE d.call=? AND d.run=? AND r.agent_id=? AND r.workspace_id=?
                   AND a.name='files.write' AND d.file IS NULL AND a.digest=d.digest AND NOT a.replay
                   AND d.approval IS ?5 AND a.approval_id IS d.approval
                   AND ((?5 IS NULL AND r.turn_open AND r.state='working' AND a.state='started')
                      OR (?5 IS NOT NULL AND a.state='asked' AND r.state IN ('working','waiting')))",
                    )?
                    .exists(params![call, run_id, agent_id, ws, c.approval()])?
            {
                return Err(stopped());
            }
            let rel = &loc.rel;
            if loc.disk.try_exists()? || occupied(tx, ws, rel)? {
                return Err(version_changed(rel, 1));
            }
            check_size(tx, run_id, bytes.len())?;
            Store::check_quota(tx, ws, &sha, size)?;
            let old = previous(tx, ws, run_id, rel)?;
            let version = old.as_ref().map_or(0, |f| f.version);
            if expected_id.is_some_and(|id| old.as_ref().is_none_or(|f| f.id != id))
                || opts.expect_version.is_some_and(|want| want != version)
            {
                return Err(version_changed(rel, version));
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
                 key=?,file=?,bytes=?,note=?,pending_key=NULL WHERE call=?",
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

// A draft is not yet a workspace write. Check the current rules and all
// contributors before publishing. A past one-time approval can satisfy Ask
// for that revision only. An automatic write needs current permission.
fn still_allowed(tx: &Tx, run: &str, id: Option<&str>, file: &File, autonomy: Autonomy) -> Result<bool> {
    let (agent, mut authors): (String, Vec<String>) =
        tx.query_row("SELECT agent_id,hands FROM runs WHERE id=?", [run], |r| {
            Ok((r.get(0)?, chausar_kernel::json_col(r, "hands")?))
        })?;
    authors.push(agent.clone());
    if let Some(id) = id {
        authors.extend(approval::get(tx, id)?.agents);
    }
    authors.sort();
    authors.dedup();
    let facts = crate::ops::path_summary("Write")(&json!({"path": &file.path}));
    let q = policy::Question {
        workspace_id: &file.workspace_id,
        agent_id: Some(&agent),
        workflow_id: None,
        authors: &authors,
        tool: "files.write",
        usual: Effect::Write,
        effect: Effect::Write,
        facts: &facts,
        autonomy,
        timezone: "UTC",
    };
    Ok(match policy::recheck(tx, tx.now, &q)?.rule {
        policy::Rule::Deny => false,
        policy::Rule::Ask => id.is_some(),
        policy::Rule::Allow => true,
    })
}

/// None means an ordinary workspace save. For a draft, verify every revision
/// against its actual successful host call, without trusting provider events.
pub fn publish(
    tx: &Tx,
    run: &str,
    turn: u32,
    chat: &str,
    call: &str,
    f: &File,
    autonomy: Autonomy,
) -> Result<Option<bool>> {
    if !active(tx)? {
        return Ok(None);
    }
    let rel = RelPath::parse(&f.path)?;
    let Some(last) = tx
        .query_row(
            "SELECT call FROM reply_drafts WHERE run=? AND continuation=? AND chat=? AND key=?
         AND file IS NOT NULL ORDER BY rowid DESC LIMIT 1",
            params![run, turn, chat, rel.key()],
            |row| row.get::<_, String>(0),
        )
        .optional()?
    else {
        return Ok(None);
    };
    let ws = &f.workspace_id;
    if last != call || occupied(tx, ws, &rel)? {
        return Ok(Some(false));
    }
    let mut query = tx.prepare_cached(
        "SELECT d.file,d.bytes,d.note,a.state='done' AND a.name='files.write' AND a.output=d.file AND NOT a.replay
         AND a.digest=d.digest AND a.approval_id IS d.approval AND a.effect='write'
         AND EXISTS (SELECT 1 FROM runs r WHERE r.id=d.run AND r.workspace_id=d.workspace
           AND r.agent_id=d.agent AND r.actor=d.requester AND r.conversation_id=d.chat AND r.turn=d.continuation)
         AND (d.approval IS NULL OR EXISTS(
            SELECT 1 FROM approvals p JOIN run_inputs i ON i.run_id=d.run AND i.kind='news' AND i.ref='approval:'||p.id
              AND i.turn>d.turn AND i.turn<=d.continuation
            WHERE p.id=d.approval AND p.state='done' AND p.tool=a.name AND p.result=d.file
              AND p.workspace_id=d.workspace AND p.actor->>'$.agent_id'=d.agent AND p.actor->>'$.run_id'=d.run)),d.approval
         FROM reply_drafts d LEFT JOIN run_calls a ON a.id=d.call AND a.run_id=d.run AND a.turn=d.turn AND a.workspace_id=?1
         WHERE d.run=?2 AND d.continuation=?3 AND d.chat=?4 AND d.key=?5 ORDER BY d.rowid"
    )?;
    let mut rows = query.query(params![ws, run, turn, chat, rel.key()])?;
    let mut history = Vec::new();
    while let Some(row) = rows.next()? {
        if !row.get::<_, Option<bool>>(3)?.unwrap_or(false) {
            return Ok(Some(false));
        }
        let approved = row.get::<_, Option<String>>(4)?;
        if !still_allowed(tx, run, approved.as_deref(), f, autonomy)? {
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
        WHERE id IN (SELECT call FROM reply_drafts WHERE run=? AND continuation=? AND chat=? AND key=?)",
        params![run, turn, chat, rel.key()],
    )?;
    tx.after_commit(move || prepared.publish());
    Ok(Some(true))
}
