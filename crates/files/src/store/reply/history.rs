//! Verify the full chain of private writes before reusing or publishing a draft.
use super::{File, RelPath, Result, Tx, active, version_changed};
use rusqlite::{OptionalExtension, params};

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
    receipts(tx, run, turn, false)
}

// A review can check the history while waiting for the next decision or
// checking a goal. Only a working or finished chat can consume the receipts.
fn receipts(tx: &Tx, run: &str, turn: u32, reviewing: bool) -> Result<Vec<String>> {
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
         WHERE r.id=?1 AND r.turn=?2 AND (r.state IN ('working','done') OR (?3 AND r.state IN ('waiting','checking'))) AND r.kind='chat'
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
    Ok(q.query_map(params![run, turn, reviewing], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}

/// Metadata only. The approval preview can bind the previous revision
/// without giving a general file lookup access to unpublished bytes.
pub(crate) fn previous(tx: &Tx, ws: &str, run: &str, rel: &RelPath) -> Result<Option<File>> {
    if !active(tx)? {
        return Ok(None);
    }
    let result: Option<(File, u32)> = tx
        .query_row(
            "SELECT file,continuation FROM reply_drafts WHERE workspace=? AND run=? AND key=? AND file IS NOT NULL
             ORDER BY rowid DESC LIMIT 1",
            params![ws, run, rel.key()],
            |row| Ok((chausar_kernel::json_col(row, "file")?, row.get(1)?)),
        )
        .optional()?;
    let Some((file, turn)) = result else { return Ok(None) };
    if !intact(tx, run, turn, &file)? {
        return Err(version_changed(rel, file.version));
    }
    Ok(Some(file))
}

/// Every revision must belong to the same request. Checking just the last
/// call would let an automatic rewrite import a previous request's history.
pub(super) fn intact(tx: &Tx, run: &str, turn: u32, file: &File) -> Result<bool> {
    let path = RelPath::parse(&file.path)?;
    let mut query = tx.prepare_cached(
        "SELECT turn,call FROM reply_drafts WHERE run=? AND key=? AND file IS NOT NULL ORDER BY turn",
    )?;
    let mut rows = query.query(params![run, path.key()])?;
    let mut first = turn;
    let mut earlier = Vec::new();
    while let Some(row) = rows.next()? {
        let at: u32 = row.get(0)?;
        if at > turn {
            return Ok(false);
        }
        if at < turn {
            first = first.min(at);
            earlier.push(row.get::<_, String>(1)?);
        }
    }
    if !earlier.is_empty() {
        let eligible = receipts(tx, run, turn, true)?;
        if earlier.iter().any(|id| !eligible.contains(id)) {
            return Ok(false);
        }
    }
    if tx
        .prepare_cached(
            "SELECT 1 FROM run_calls WHERE run_id=? AND name='files.write' AND json_valid(output)
           AND output->>'$.id'=? AND output->>'$.version'>?",
        )?
        .exists(params![run, file.id, file.version])?
    {
        return Ok(false);
    }
    // Losing a receipt deletes its private row. If that write could have
    // replaced this version, there is no longer proof of the latest bytes.
    let mut lost = tx.prepare_cached(
        "SELECT input->>'$.path' FROM run_calls WHERE run_id=? AND turn BETWEEN ? AND ?
         AND name='files.write' AND (state='lost' OR (state='done' AND output IS NULL))
         AND json_valid(input) AND json_type(input,'$.attach_to_reply')='true'",
    )?;
    let mut unknown = lost.query(params![run, first, turn])?;
    while let Some(call) = unknown.next()? {
        let name: Option<String> = call.get(0)?;
        if name.as_deref().and_then(|p| RelPath::parse(p).ok()).is_none_or(|p| p.key() == path.key()) {
            return Ok(false);
        }
    }
    Ok(true)
}
