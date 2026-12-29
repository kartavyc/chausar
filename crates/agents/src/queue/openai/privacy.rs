use super::origin;
use crate::{
    conversation::{self, message_sides},
    message,
};
use chausar_kernel::{Actor, Kernel, Result, Role};
use rusqlite::{Connection, OptionalExtension, params};

type ChatRoot = (String, String, Option<String>, bool);

/// Resolve a chat and its ancestors together. Older branches can still contain copies of a
/// model-client transcript. A deleted root's marker keeps those copies and its old events closed.
fn roots(db: &Connection, id: &str) -> Result<Vec<ChatRoot>> {
    let mut q = db.prepare_cached(
        "WITH RECURSIVE line(id) AS (
             VALUES(?1)
             UNION SELECT p.value FROM line JOIN conversations c ON c.id=line.id,
               json_each(json_array(c.parent_id, c.channel_id)) p WHERE p.value IS NOT NULL
         )
         SELECT c.id, c.workspace_id, c.origin, 0 FROM line JOIN conversations c ON c.id=line.id
         WHERE c.origin GLOB ?2
         UNION ALL
         SELECT e.entity_id, e.workspace_id, e.data->>'$.side_reader', 1
         FROM line JOIN events e ON e.entity_id=line.id
         WHERE e.topic='conversations' AND e.kind='deleted' AND e.data->>'$.model_client'=1",
    )?;
    let rows = q.query_map(params![id, format!("{}*", super::MODEL_CHAT_PREFIX)], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(super) fn is_private(db: &Connection, id: &str) -> Result<bool> {
    Ok(!roots(db, id)?.is_empty())
}

pub(super) fn reader_key(k: &Kernel, db: &Connection, actor: &Actor, ws: &str) -> Result<Option<String>> {
    match actor {
        Actor::Owner => Ok(Some("owner".into())),
        Actor::Person { role: Role::Member, .. } => {
            conversation::read_key(&k.ctx(actor.clone(), Some(ws)), db)
        }
        _ => Ok(None),
    }
}

pub(super) fn chat_visible(k: &Kernel, db: &Connection, actor: &Actor, chat: &str) -> Result<bool> {
    if matches!(actor, Actor::System { .. }) {
        return Ok(true);
    }
    visible_for(db, chat, |ws| reader_key(k, db, actor, ws), Some((k, actor)))
}

pub(super) fn visible_for(
    db: &Connection,
    chat: &str,
    resolve: impl Fn(&str) -> Result<Option<String>>,
    requester: Option<(&Kernel, &Actor)>,
) -> Result<bool> {
    for (id, ws, binding, deleted) in roots(db, chat)? {
        let Some(binding) = binding else { return Ok(false) };
        let Some(reader) = resolve(&ws)? else { return Ok(false) };
        if binding.starts_with(message_sides::PREFIX) {
            // A deleting side chat has no seat or anchor left to check.
            // Keep its event reachable by its original reader for cache invalidation.
            if binding != message_sides::binding(&ws, &reader)
                || (!deleted && message_sides::anchor(db, &ws, &id)?.is_none())
            {
                return Ok(false);
            }
            continue;
        }
        let agent: Option<String> = db.prepare_cached(
            "SELECT agent_id FROM conversation_agents WHERE conversation_id=? GROUP BY conversation_id HAVING count(*)=1",
        )?.query_row([id], |r| r.get(0)).optional()?;
        if !agent.is_some_and(|agent| {
            if super::member::matches(&binding, &ws, &reader, &agent) {
                // Recheck the live grant and provider even on direct message reads,
                // cached deep links and event replay. Worker checks have only a Tx.
                return requester.is_none_or(|(k, actor)| {
                    super::member::binding(&k.ctx(actor.clone(), Some(&ws)), db, &agent)
                        .is_ok_and(|current| current == binding)
                });
            }
            binding.strip_suffix(super::mcp::ORIGIN_SUFFIX).unwrap_or(&binding)
                == origin(&ws, &reader, &agent)
        }) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn conversation_id(db: &Connection, id: &str) -> Result<Option<String>> {
    let sql = match id.split_once('_').map(|(prefix, _)| prefix) {
        Some("msg") => {
            "SELECT conversation_id FROM messages WHERE id=?1
             UNION ALL SELECT conversation_id FROM queued_messages WHERE id=?1 LIMIT 1"
        }
        Some("cmem") => "SELECT conversation_id FROM channel_memories WHERE id=?1",
        Some("run") => "SELECT conversation_id FROM runs WHERE id=?1",
        Some("call") => {
            "SELECT r.conversation_id FROM run_calls c JOIN runs r ON r.id=c.run_id WHERE c.id=?1"
        }
        Some("wait") => {
            "SELECT r.conversation_id FROM run_waits w JOIN runs r ON r.id=w.run_id WHERE w.id=?1"
        }
        Some("rwk") => {
            "SELECT r.conversation_id FROM routine_wakes w JOIN runs r ON r.id=w.run_id WHERE w.id=?1"
        }
        Some("job") => "SELECT json_extract(payload,'$.id') FROM jobs WHERE id=?1 AND kind='agents.run'",
        _ => return Ok(None),
    };
    let parent: Option<String> = db.prepare_cached(sql)?.query_row([id], |r| r.get(0)).optional()?;
    if parent.is_some() {
        return Ok(parent);
    }
    // State changes do not repeat the chat ID. Keep replay of a deleted message or run private.
    Ok(db
        .prepare_cached(
            "SELECT data->>'$.conversation_id' FROM events WHERE entity_id=? AND kind='created'
             AND topic IN ('runs','messages') AND data->>'$.conversation_id' IS NOT NULL LIMIT 1",
        )?
        .query_row([id], |r| r.get(0))
        .optional()?)
}

pub(super) fn record_visible(k: &Kernel, db: &Connection, actor: &Actor, id: &str) -> Result<bool> {
    if matches!(actor, Actor::System { .. }) {
        return Ok(true);
    }
    if id.starts_with("cnv_") {
        return chat_visible(k, db, actor, id);
    }
    if id.starts_with("msg_") && !message::human_reader(actor) && message::is_team_post(db, id)? {
        return Ok(false);
    }
    match conversation_id(db, id)? {
        Some(parent) if parent.starts_with("run_") => record_visible(k, db, actor, &parent),
        Some(chat) => chat_visible(k, db, actor, &chat),
        None => Ok(true),
    }
}
