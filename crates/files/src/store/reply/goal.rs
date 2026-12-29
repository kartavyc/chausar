//! A deterministic existence check, never a way to read a pending reply.
//! The pin stays in memory for one review and has no serializable representation.
use super::{Actor, Ctx, File, FileState, RelPath, Result, Sha256, Tx, active, occupied, still_allowed};
use rusqlite::{params, types::ValueRef};
use sha2::Digest;

#[derive(PartialEq)]
pub struct Pin {
    call: String,
    digest: String,
    file: String,
}

impl Pin {
    /// Release may have skipped a file. A verdict relying on that file can
    /// only commit with the exact revision in the workspace.
    pub fn published(&self, tx: &Tx) -> Result<bool> {
        let f: File = serde_json::from_str(&self.file)?;
        Ok(crate::store::sendable_revision(
            tx,
            &f.workspace_id,
            &f.id,
            f.version,
            &f.sha256,
            &f.path,
            &f.name,
        )
        .unwrap_or(false))
    }
}

pub fn pin(
    tx: &Tx,
    c: &Ctx,
    turn: u32,
    chat: &str,
    requester: &Actor,
    path: &RelPath,
    autonomy: chausar_kernel::Autonomy,
) -> Result<Option<Pin>> {
    let Actor::Agent { agent_id, run_id } = &c.actor else { return Ok(None) };
    let ws = c.workspace()?;
    if c.cancel.is_cancelled() || !active(tx)? || occupied(tx, ws, path)? {
        return Ok(None);
    }

    // Choose the last actual write *before* testing its receipt. A damaged
    // or stale last write must not make an earlier version eligible again.
    let mut stmt = tx.prepare_cached(
        "SELECT d.call,d.digest,d.file,d.bytes,d.approval,d.turn
         FROM temp.reply_drafts d
         JOIN runs r ON r.id=d.run AND r.workspace_id=d.workspace AND r.agent_id=d.agent
           AND r.actor=d.requester AND r.conversation_id=d.chat AND r.turn=d.continuation
         JOIN conversations h ON h.id=d.chat AND h.workspace_id=d.workspace
         JOIN conversation_agents ca ON ca.conversation_id=h.id AND ca.agent_id=d.agent
         JOIN run_calls w ON w.id=d.call AND w.run_id=d.run AND w.workspace_id=d.workspace AND w.turn=d.turn
         WHERE d.rowid=(SELECT rowid FROM temp.reply_drafts WHERE run=?1 AND key=?2 ORDER BY rowid DESC LIMIT 1)
           AND r.workspace_id=?3 AND r.agent_id=?4 AND r.turn=?5 AND r.conversation_id=?6 AND r.actor=?7
           AND r.state='checking' AND r.kind='chat' AND r.parent_run_id IS NULL AND r.task_id IS NULL
           AND h.kind='direct' AND h.state='open' AND d.turn<=d.continuation
           AND w.name='files.write' AND w.state='done' AND w.effect='write' AND NOT w.replay
           AND w.digest<>'' AND w.digest=d.digest AND w.output=d.file AND w.approval_id IS d.approval
           AND json_valid(w.input) AND json_type(w.input,'$.attach_to_reply')='true'
           AND NOT EXISTS (SELECT 1 FROM run_calls newer WHERE newer.run_id=d.run
             AND newer.name='files.write' AND json_valid(newer.output)
             AND newer.output->>'$.id'=d.file->>'$.id' AND newer.output->>'$.version'>d.file->>'$.version')
           AND (d.approval IS NULL OR EXISTS(
             SELECT 1 FROM approvals p JOIN run_inputs i ON i.run_id=d.run AND i.kind='news'
               AND i.ref='approval:'||p.id AND i.turn>d.turn AND i.turn<=d.continuation
             WHERE p.id=d.approval AND p.state='done' AND p.tool=w.name AND p.result=d.file
               AND p.workspace_id=d.workspace AND p.actor->>'$.agent_id'=d.agent AND p.actor->>'$.run_id'=d.run))",
    )?;
    let mut rows =
        stmt.query(params![run_id, path.key(), ws, agent_id, turn, chat, serde_json::to_string(requester)?])?;
    let Some(row) = rows.next()? else { return Ok(None) };
    // Losing a receipt deletes its private row. If that write could have
    // replaced this version, there is no longer proof of the latest bytes.
    let mut lost = tx.prepare_cached(
        "SELECT input->>'$.path' FROM run_calls WHERE run_id=? AND turn BETWEEN ? AND ?
         AND name='files.write' AND (state='lost' OR (state='done' AND output IS NULL))
         AND json_valid(input) AND json_type(input,'$.attach_to_reply')='true'",
    )?;
    let mut unknown = lost.query(params![run_id, row.get::<_, u32>(5)?, turn])?;
    while let Some(call) = unknown.next()? {
        let name: Option<String> = call.get(0)?;
        if name.as_deref().and_then(|p| RelPath::parse(p).ok()).is_none_or(|p| p.key() == path.key()) {
            return Ok(None);
        }
    }
    let file: String = row.get(2)?;
    let Ok(f) = serde_json::from_str::<File>(&file) else { return Ok(None) };
    let ValueRef::Blob(bytes) = row.get_ref(3)? else { return Ok(None) };
    if f.workspace_id != ws
        || f.by != c.actor.to_string()
        || f.state != FileState::Live
        || f.version == 0
        || f.size == 0
        || f.size != bytes.len() as u64
        || !RelPath::parse(&f.path).is_ok_and(|p| p.key() == path.key() && p.name() == f.name)
        || hex::encode(Sha256::digest(bytes)) != f.sha256
    {
        return Ok(None);
    }
    let approved = row.get::<_, Option<String>>(4)?;
    if !still_allowed(tx, run_id, approved.as_deref(), &f, autonomy)? {
        return Ok(None);
    }
    Ok(Some(Pin { call: row.get(0)?, digest: row.get(1)?, file }))
}
