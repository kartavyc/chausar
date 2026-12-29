//! The same number of messages and the same clock reading do not imply the
//! same transcript. Stream the reviewed data into a digest without retaining
//! another copy of anyone's text, attachments or provider session IDs.
use super::*;
use std::collections::BTreeMap;

fn digest(db: &Connection, id: &str, queries: &[&str]) -> Result<(i64, String)> {
    let mut hash = Sha256::new();
    let mut count = 0;
    for sql in queries {
        hash.update([0]);
        let mut stmt = db.prepare_cached(sql)?;
        let mut rows = stmt.query([id])?;
        while let Some(row) = rows.next()? {
            let text = row.get::<_, String>(0)?;
            hash.update([1]);
            hash.update((text.len() as u64).to_be_bytes());
            hash.update(text);
            count += 1;
        }
    }
    Ok((count, hex::encode(hash.finalize())))
}

pub(super) fn transcript(db: &Connection, id: &str) -> Result<String> {
    Ok(digest(db, id, &[
        "SELECT json_array(id,text,state,updated_at,pinned) FROM messages WHERE conversation_id=? ORDER BY seq",
        "SELECT json_array(m.id,p.idx,p.body) FROM messages m JOIN message_parts p ON p.message_id=m.id
         WHERE m.conversation_id=? ORDER BY m.seq,p.idx",
        "SELECT json_array(id,text,files,skills,sender,position,state,reply_to) FROM queued_messages
         WHERE conversation_id=? ORDER BY id",
        "SELECT json_array(id,agent_id,state,turn,turn_open) FROM runs WHERE conversation_id=? ORDER BY id",
    ])?.1)
}

pub(super) fn memories(db: &Connection, id: &str) -> Result<(i64, String)> {
    digest(
        db,
        id,
        &["SELECT json_array(id,text,subject,state,updated_at) FROM memories WHERE agent_id=? ORDER BY id"],
    )
}

// Also include sessions in *kept* chats, even a binding left after the agent
// left the roster. Only the agent's own bindings are given up.
pub(super) fn history(db: &Connection, a: &Agent, shown: &mut Vec<Shown>) -> Result<bool> {
    let mut stmt = db.prepare_cached(
        "SELECT h.provider_id,h.conversation_id,h.session,EXISTS(
           SELECT 1 FROM agent_session_history s WHERE s.provider_id=h.provider_id
             AND s.session_key=h.session_key AND (s.agent_id<>h.agent_id OR NOT EXISTS(
                SELECT 1 FROM conversations x WHERE x.id=s.conversation_id AND x.workspace_id=?1)))
         FROM agent_session_history h JOIN conversations c ON c.id=h.conversation_id
         WHERE c.workspace_id=?1 AND h.agent_id=?2 ORDER BY h.provider_id,h.conversation_id,h.session_key",
    )?;
    let mut rows = stmt.query(params![a.workspace_id, a.id])?;
    let mut providers = BTreeMap::<String, (usize, usize, Sha256)>::new();
    while let Some(row) = rows.next()? {
        let (total, shared, hash) = providers.entry(row.get(0)?).or_default();
        *total += 1;
        let kept: bool = row.get(3)?;
        *shared += usize::from(kept);
        hash.update(serde_json::to_vec(&(row.get::<_, String>(1)?, row.get::<_, String>(2)?, kept))?);
    }
    let has_sessions = !providers.is_empty();
    for (provider, (total, shared, mut hash)) in providers {
        hash.update(serde_json::to_vec(&crate::session::destination(db, &provider)?)?);
        let name = crate::session::provider_name(db, &provider);
        let mut line = Shown::new("Provider sessions", format!("{name} · {total} · {shared} shared"));
        line.digest = Some(hex::encode(hash.finalize()));
        shown.push(line);
    }
    Ok(has_sessions)
}
