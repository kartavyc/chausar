//! Private turns deliberately discard provider echoes. On human reads only, recover
//! the saved revisions from host receipts. Do not persist extra parts: working files
//! and earlier drafts belong in chat history, not in the index of posted results.
use super::{Part, ToolState, safe_path, write_result};
use crate::message::{Message, MessageState};
use crate::types::Sender;
use chausar_files::{
    http::check_result_reader,
    model::{File, FileState},
};
use chausar_kernel::{Ctx, Result};
use rusqlite::{Connection, params};
use serde_json::json;
use std::collections::HashSet;

pub(crate) fn for_reader(c: &Ctx, db: &Connection, m: &mut Message) -> Result<()> {
    let Sender::Agent { agent_id } = &m.sender else { return Ok(()) };
    let Some(run) = &m.run_id else { return Ok(()) };
    if m.state != MessageState::Complete
        || !m.parts.iter().any(|p| matches!(p, Part::File { excluded_at: None, .. }))
        || c.k.ops().get("files.read").is_none()
        || check_result_reader(c, db).is_err()
        || !c.k.reader_can_see(db, &c.actor, &m.conversation_id)?
    {
        return Ok(());
    }
    // Only same-turn writes from this chat. Never select tool arguments or
    // reconstruct a version by looking up the current occupant of a path.
    let mut q = db.prepare_cached(
        "SELECT a.id,a.title,a.output,json_type(a.input,'$.attach_to_reply') IS 'true',f.path
         FROM messages m JOIN runs r ON r.id=m.run_id AND r.turn=m.turn AND r.agent_id=m.agent_id
           AND r.workspace_id=m.workspace_id AND r.conversation_id=m.conversation_id
         JOIN run_calls a ON a.run_id=r.id AND a.turn=m.turn AND a.workspace_id=r.workspace_id
         JOIN files f ON f.workspace_id=m.workspace_id AND f.id=CASE WHEN json_valid(a.output) THEN a.output->>'$.id' END
         JOIN file_versions v ON v.file_id=f.id AND v.version=a.output->>'$.version'
         WHERE m.id=?1 AND m.workspace_id=?2 AND m.conversation_id=?3 AND m.agent_id=?4 AND r.id=?5
           AND m.state='complete' AND r.state='done' AND r.kind='chat'
           AND a.name='files.write' AND a.state='done' AND a.effect='write' AND NOT a.replay
           AND json_valid(a.input) AND json_valid(a.output)
           AND f.state='live' AND NOT f.draft AND f.withheld IS NULL AND (f.missing IS NULL OR f.missing='[]')
           AND v.version<=f.version AND v.at>=a.created_at AND v.by='agent:'||m.agent_id
           AND v.sha256=a.output->>'$.sha256' AND v.size=a.output->>'$.size' AND v.path=a.output->>'$.path'
         ORDER BY a.rowid",
    )?;
    let mut rows = q.query(params![m.id, m.workspace_id, m.conversation_id, agent_id, run])?;
    let mut writes = Vec::new();
    let mut delivered = HashSet::new();
    while let Some(row) = rows.next()? {
        let Ok(f) = serde_json::from_str::<File>(&row.get::<_, String>(2)?) else { continue };
        let attached: bool = row.get(3)?;
        if f.workspace_id != m.workspace_id
            || f.state != FileState::Live
            || f.version == 0
            || f.sha256.len() != 64
            || !f.sha256.bytes().all(|b| b.is_ascii_hexdigit())
            || !safe_path(&f.path)
            || !safe_path(&row.get::<_, String>(4)?)
            || f.path.rsplit('/').next() != Some(&f.name)
            || crate::redact::text(&f.path) != f.path
            || f.draft
            || f.withheld.is_some()
            || !f.missing.is_empty()
        {
            continue;
        }
        if attached && m.parts.iter().any(|part| matches_attachment(part, &f)) {
            delivered.insert(f.id.clone());
        }
        writes.push((row.get::<_, String>(0)?, row.get::<_, String>(1)?, f, attached));
    }
    if delivered.is_empty() {
        return Ok(());
    }
    let mut private = false;
    // Older chats already have outputs, sometimes in an outside-text envelope.
    let mut seen: HashSet<_> = m
        .parts
        .iter()
        .filter_map(|part| {
            let Part::Tool { name, state: ToolState::Done, output: Some(output), .. } = part else {
                return None;
            };
            if name != "files.write" {
                return None;
            }
            write_result(name, output.clone()).map(|f| (f.id, f.version))
        })
        .collect();
    for (call, title, f, attached) in writes {
        private |= attached;
        if !private || (attached && !delivered.contains(&f.id)) || !seen.insert((f.id.clone(), f.version)) {
            continue;
        }
        let receipt = Part::Tool {
            call,
            name: "files.write".into(),
            title,
            summary: None,
            state: ToolState::Done,
            input: Some(json!({"path":f.path, "attach_to_reply":attached})),
            output: Some(json!({"id":f.id,"workspace_id":f.workspace_id,"version":f.version,
                "sha256":f.sha256,"name":f.name,"mime":f.mime,"path":f.path,"size":f.size})),
        };
        // The path only locates a display slot. The complete receipt, including
        // identity, comes from the host. Some hosts omit the observation entirely.
        if let Some(slot) = m.parts.iter_mut().find(|p| {
            matches!(p,
                Part::Tool { name, state: ToolState::Done, input: Some(i), output: None, .. }
                if name == "files.write" && i["path"] == f.path && i["attach_to_reply"] == attached
            )
        }) {
            *slot = receipt;
        } else {
            m.parts.push(receipt);
        }
    }
    Ok(())
}

fn matches_attachment(part: &Part, f: &File) -> bool {
    let Part::File {
        file_id,
        version: Some(version),
        sha256: Some(hash),
        size,
        name,
        mime,
        excluded_at: None,
    } = part
    else {
        return false;
    };
    *file_id == f.id
        && *version == f.version
        && *hash == f.sha256
        && *size == f.size
        && *name == f.name
        && *mime == f.mime
}
