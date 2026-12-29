//! The picker and recall resolve the same proof. A source is one complete
//! human text message in this room, never a team-only post or an attachment.
use chausar_kernel::{Actor, Code, Ctx, Ms, Result, Role, forget::GONE, people::agents::AgentLevel};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct ChannelMemoryReference {
    pub message_id: String,
    pub updated_at: Ms,
}

#[derive(Serialize, JsonSchema)]
pub(super) struct ChannelMemorySource {
    pub reference: ChannelMemoryReference,
    owner: bool,
    created_at: Ms,
    text: String,
}

pub(super) fn resolve(
    c: &Ctx,
    db: &Connection,
    ws: &str,
    room: &str,
    reference: ChannelMemoryReference,
) -> Result<Option<ChannelMemorySource>> {
    let Some((sender, device, owners, created_at, text)) = db
        .prepare_cached(
            "SELECT m.sender,m.device_id,o.devices,m.created_at,p.body->>'$.text'
         FROM messages m JOIN message_parts p ON p.message_id=m.id AND p.idx=0
         LEFT JOIN channel_owner_origins o ON o.message_id=m.id
         WHERE m.id=? AND m.updated_at=? AND m.workspace_id=? AND m.conversation_id=?
           AND m.state='complete' AND m.sender IN ('owner','person') AND m.run_id IS NULL
           AND p.body->>'$.type'='text' AND p.item IS NOT 'channel-routing'
           AND length(p.body->>'$.text') BETWEEN 1 AND 500
           AND NOT EXISTS(SELECT 1 FROM message_parts x WHERE x.message_id=m.id AND x.idx<>0)",
        )?
        .query_row(params![reference.message_id, reference.updated_at, ws, room], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get(3)?,
                r.get::<_, String>(4)?,
            ))
        })
        .optional()?
    else {
        return Ok(None);
    };

    if text.trim().is_empty()
        || text.encode_utf16().count() > 500
        || text.contains(GONE)
        || crate::memory::secret(&text)
        || !crate::redact::safe_to_share(&text)
        || text.chars().any(|ch| ch.is_control() && !matches!(ch, '\t' | '\n' | '\r'))
    {
        return Ok(None);
    }
    match (sender.as_str(), device, owners) {
        ("owner", None, Some(devices)) => {
            for device in serde_json::from_str::<Vec<String>>(&devices)? {
                if !db
                    .prepare_cached(
                        "SELECT 1 FROM devices WHERE id=? AND role='owner' AND revoked_at IS NULL",
                    )?
                    .exists([device])?
                {
                    return Ok(None);
                }
            }
        }
        ("person", Some(device_id), None) if c.k.db().member_can_write_in(db, &device_id, ws)? => {
            let writer = Actor::Person { device_id, role: Role::Member };
            match c.k.check_agent_access(db, &writer, ws, room, AgentLevel::Chat) {
                Ok(()) => {}
                Err(e) if matches!(e.code, Code::Denied | Code::NotFound) => return Ok(None),
                Err(e) => return Err(e),
            }
        }
        _ => return Ok(None),
    }
    Ok(Some(ChannelMemorySource { reference, owner: sender == "owner", created_at, text }))
}

pub(super) fn candidates(c: &Ctx, db: &Connection, room: &str) -> Result<Vec<ChannelMemorySource>> {
    let ws = c.workspace()?;
    let mut q = db.prepare_cached(
        "SELECT id,updated_at FROM messages WHERE conversation_id=? AND workspace_id=?
         AND sender IN ('owner','person') AND state='complete' ORDER BY seq DESC LIMIT 50",
    )?;
    let refs = q.query_map([room, ws], |r| {
        Ok(ChannelMemoryReference { message_id: r.get(0)?, updated_at: r.get(1)? })
    })?;
    let mut list = Vec::new();
    for reference in refs {
        if let Some(source) = resolve(c, db, ws, room, reference?)? {
            list.push(source);
            if list.len() == 20 {
                break;
            }
        }
    }
    Ok(list)
}

/// Prefer notes matching distinct words in the current request. Never search
/// another chat or use model output, past turns or a remote scoring service.
/// The stable sort keeps the existing newest-first order for ties.
pub(super) fn rank(db: &Connection, run: &crate::run::Run, notes: &mut [String]) -> Result<()> {
    if notes.len() < 2 {
        return Ok(());
    }
    let mut q = db.prepare_cached(
        "SELECT substr(p.body->>'$.text',1,2000) FROM run_inputs i
         JOIN messages m ON m.id=i.ref AND m.workspace_id=? AND m.conversation_id=?
         JOIN message_parts p ON p.message_id=m.id AND p.body->>'$.type'='text'
         WHERE i.run_id=? AND i.kind='message' AND m.sender IN ('owner','person')
         ORDER BY i.id DESC,p.idx LIMIT 8",
    )?;
    let mut query = BTreeSet::new();
    for part in
        q.query_map(params![run.workspace_id, run.conversation_id, run.id], |r| r.get::<_, String>(0))?
    {
        query.extend(crate::memory::words(&part?));
    }
    notes.sort_by_cached_key(|text| {
        let words = crate::memory::words(text).into_iter().collect::<BTreeSet<_>>();
        std::cmp::Reverse(words.intersection(&query).count())
    });
    Ok(())
}
