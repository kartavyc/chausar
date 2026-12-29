//! Only the tool host can opt into a private result, and only around the
//! registered files.read operation. In particular, a nested file lookup or
//! an approval job with the original actor cannot inherit this access.
use super::{READ_MAX, ReadIn};
use crate::{
    model::File,
    paths::RelPath,
    store::{human, reply},
};
use chausar_kernel::{Actor, Ctx, Error, Result, Tx};
use rusqlite::params;
use serde_json::Value;
use std::sync::{Arc, OnceLock};

tokio::task_local! {
    static READER: Reader;
}

#[derive(Clone)]
pub(super) struct Reader {
    turn: u32,
    digest: String,
    source: Arc<OnceLock<String>>,
}

/// This signal comes from the lookup itself, never from provider input or
/// returned metadata. It survives a concurrent discard of the temporary row.
pub async fn dispatch(c: &Ctx, turn: u32, digest: String, input: Value) -> (Result<Value>, Option<String>) {
    let reader = Reader { turn, digest, source: Arc::default() };
    let result = READER.scope(reader.clone(), c.call("files.read", input)).await;
    (result, reader.source.get().cloned())
}

pub(super) fn reader() -> Option<Reader> {
    READER.try_with(Clone::clone).ok()
}

// Check the actual host read and the successful write together. The temp
// table is connection-local, so both checks must use the kernel writer.
fn authorized(tx: &Tx, c: &Ctx, turn: u32, digest: &str) -> Result<Option<String>> {
    let Actor::Agent { agent_id, run_id } = &c.actor else { return Ok(None) };
    let Some(call) = c.tool_call() else { return Ok(None) };
    let active = c.approval().is_none()
        && !c.cancel.is_cancelled()
        && tx.prepare_cached("SELECT 1 FROM sqlite_temp_schema WHERE name='reply_drafts'")?.exists([])?
        && tx
            .prepare_cached(
                "SELECT 1 FROM run_calls a JOIN runs r ON r.id=a.run_id
             JOIN conversations h ON h.id=r.conversation_id AND h.workspace_id=r.workspace_id
             JOIN conversation_agents ca ON ca.conversation_id=h.id AND ca.agent_id=r.agent_id
             JOIN agents g ON g.id=r.agent_id AND g.workspace_id=r.workspace_id
             WHERE a.id=? AND a.name='files.read' AND a.state='started' AND a.effect='read'
               AND NOT a.replay AND a.approval_id IS NULL AND a.digest=?
               AND a.turn=r.turn AND a.workspace_id=r.workspace_id
               AND r.id=? AND r.turn=? AND r.agent_id=? AND r.workspace_id=?
               AND r.turn_open AND r.state='working' AND r.kind='chat'
               AND r.parent_run_id IS NULL AND r.task_id IS NULL
               AND h.kind='direct' AND h.state='open' AND g.state='active' AND NOT g.hidden",
            )?
            .exists(params![call, digest, run_id, turn, agent_id, c.workspace()?])?;
    if !active {
        return Ok(None);
    }
    Ok(Some(serde_json::to_string(&reply::continued(tx, run_id, turn)?)?))
}

const SOURCE: &str =
    "FROM temp.reply_drafts d JOIN runs r ON r.id=d.run AND r.turn=d.continuation AND r.conversation_id=d.chat
       AND r.actor=d.requester AND r.agent_id=d.agent AND r.workspace_id=d.workspace
     JOIN run_calls w ON w.id=d.call AND w.run_id=r.id AND w.turn=d.turn AND w.workspace_id=r.workspace_id
     WHERE d.run=?1 AND w.name='files.write' AND w.effect='write' AND w.state='done' AND NOT w.replay
       AND w.approval_id IS d.approval AND w.digest=d.digest
       AND ((d.turn=r.turn AND d.approval IS NULL) OR d.call IN (SELECT value FROM json_each(?2)))
       AND w.output=d.file AND w.digest<>'' AND d.file->>'$.workspace_id'=r.workspace_id
       AND d.file->>'$.by'='agent:'||r.agent_id";

/// Recheck on delivery, after encoding and before the host returns the bytes.
pub fn current(tx: &Tx, c: &Ctx, turn: u32, digest: &str, source: &str) -> Result<bool> {
    let Some(continued) = authorized(tx, c, turn, digest)? else { return Ok(false) };
    Ok(tx.prepare_cached(&format!("SELECT 1 {SOURCE} AND d.call=?3"))?.exists(params![
        c.actor.run_id(),
        continued,
        source
    ])?)
}

impl Reader {
    pub(super) fn lookup(&self, c: &Ctx, i: &ReadIn) -> Result<Option<(File, Vec<u8>)>> {
        let key = if i.id.is_none() {
            i.path.as_deref().map(RelPath::parse).transpose()?.map(|p| p.key())
        } else {
            None
        };
        c.write(|tx| {
            let Some(continued) = authorized(tx, c, self.turn, &self.digest)? else { return Ok(None) };
            // Pick the actual write first. Filtering by receipt eligibility
            // before ordering could silently substitute an older revision.
            let mut stmt = tx.prepare_cached(&format!(
                "SELECT d.call,d.file,d.bytes {SOURCE}
                 AND d.rowid=(SELECT rowid FROM temp.reply_drafts WHERE run=?1
                    AND ((?3 IS NOT NULL AND file->>'$.id'=?3) OR key=?4)
                    AND (?5 IS NULL OR file->>'$.version'=?5)
                    ORDER BY rowid DESC LIMIT 1)"
            ))?;
            let mut rows = stmt.query(params![c.actor.run_id(), continued, i.id, key, i.version])?;
            let Some(row) = rows.next()? else { return Ok(None) };
            let f: File = serde_json::from_str(&row.get::<_, String>(1)?)?;
            if f.size > READ_MAX {
                return Err(Error::invalid(format!(
                    "{} is {} and too large to read in one go.",
                    f.name,
                    human(f.size)
                )));
            }
            let _ = self.source.set(row.get(0)?);
            Ok(Some((f, row.get(2)?)))
        })
    }
}
