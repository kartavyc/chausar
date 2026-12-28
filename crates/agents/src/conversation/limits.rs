//! One pool of work for a team chat, its discussions and their assigned tasks.
use crate::conversation::{self, Conversation, ConversationKind};
use crate::run::{Run, flow, waits};
use chausar_kernel::{Result, Tx};
use rusqlite::{Connection, OptionalExtension};

const ACTIVE: &str = "('working','checking')";
// Admission checks shared by the scheduler and the queue count. Capacity and an
// agent's busy session are reasons to queue, so the count does not apply them.
const CANDIDATES: &str = "FROM agent_channel_runs r
    JOIN conversations c ON c.id=r.conversation_id AND c.state='open'
    JOIN conversations root ON root.id=r.channel_id AND root.state<>'archived'
    JOIN agents a ON a.id=r.agent_id AND a.state='active'
    JOIN conversation_agents ca ON ca.conversation_id=r.channel_id AND ca.agent_id=r.agent_id";

pub(crate) fn channel(chat: &Conversation) -> Option<&str> {
    (chat.kind == ConversationKind::Group && chat.parent_id.is_none() && chat.origin != "history_import")
        .then_some(chat.channel_id.as_deref().unwrap_or(&chat.id))
}

pub(crate) fn for_run(db: &Connection, run: &Run) -> Result<Option<String>> {
    Ok(db
        .query_row("SELECT channel_id FROM agent_channel_runs WHERE id=?", [&run.id], |r| r.get(0))
        .optional()?)
}

pub(crate) fn has_room(db: &Connection, channel: &str) -> Result<bool> {
    Ok(db.query_row(
        &format!(
            "SELECT c.state<>'archived' AND c.channel_active_limit > (
             SELECT count(*) FROM agent_channel_runs r WHERE r.workspace_id=c.workspace_id
                AND r.channel_id=c.id AND r.state IN {ACTIVE}) FROM conversations c WHERE c.id=?"
        ),
        [channel],
        |r| r.get(0),
    )?)
}

pub(crate) fn other_room_fills_channel(db: &Connection, chat: &Conversation) -> Result<bool> {
    let Some(channel) = channel(chat) else { return Ok(false) };
    if chat
        .active
        .iter()
        .any(|r| matches!(r.state, crate::run::RunState::Working | crate::run::RunState::Checking))
        || has_room(db, channel)?
    {
        return Ok(false);
    }
    Ok(db
        .prepare_cached(&format!(
            "SELECT 1 FROM agent_channel_runs WHERE workspace_id=?1 AND channel_id=?2
              AND conversation_id<>?3 AND state IN {ACTIVE}"
        ))?
        .exists([&chat.workspace_id, channel, &chat.id])?)
}

// Concurrent turns in different conversations have separate provider sessions. Within a chat,
// a single agent's session must still be used one turn at a time.
pub(crate) fn agent_busy(db: &Connection, conversation: &str, agent: &str) -> Result<bool> {
    Ok(db
        .prepare_cached(&format!(
            "SELECT 1 FROM runs WHERE conversation_id=? AND agent_id=? AND state IN {ACTIVE}"
        ))?
        .exists([conversation, agent])?)
}

pub(crate) fn may_start(tx: &Tx, channel: &str, run: &Run) -> Result<bool> {
    if !has_room(tx, channel)? || agent_busy(tx, &run.conversation_id, &run.agent_id)? {
        return Ok(false);
    }
    Ok(tx
        .prepare_cached(&format!("SELECT 1 {CANDIDATES} WHERE r.id=? AND r.room_state='open'"))?
        .exists([&run.id])?)
}

pub(crate) fn queued_runs(db: &Connection, ws: &str) -> Result<Vec<(String, String, String)>> {
    let mut q = db.prepare_cached(&format!(
        "SELECT r.id,r.conversation_id,r.room_id {CANDIDATES}
         WHERE r.workspace_id=? AND r.state='queued' AND r.room_state='open' AND NOT a.hidden"
    ))?;
    Ok(q.query_map([ws], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?)
}

/// Kick one eligible run. Its admission transaction schedules the next, so two wakeups cannot
/// spend the same slot. A waiting turn gives up its slot and competes again when it has news.
pub(crate) fn schedule(tx: &Tx, ws: &str, channel: &str) -> Result<()> {
    if !has_room(tx, channel)? {
        return Ok(());
    }
    for _ in 0..50 {
        let candidates: Vec<(String, bool)> = tx
            .prepare_cached(&format!(
                "SELECT r.id, r.state='queued' {CANDIDATES}
             WHERE r.workspace_id=?1 AND r.channel_id=?2 AND r.room_state='open'
               AND (r.state='queued' OR (r.state IN ('waiting','blocked') AND EXISTS(
                 SELECT 1 FROM run_inputs i WHERE i.run_id=r.id AND i.turn IS NULL)))
               AND NOT EXISTS(SELECT 1 FROM runs b WHERE b.conversation_id=r.conversation_id
                 AND b.agent_id=r.agent_id AND b.state IN {ACTIVE})
             ORDER BY r.position",
            ))?
            .query_map([ws, channel], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (id, queued) in candidates {
            if queued || waits::ready(tx, &id)? {
                return flow::kick(tx, &id);
            }
        }
        let rooms: Vec<String> = tx
            .prepare_cached(
                "SELECT c.id FROM conversations c JOIN queued_messages q ON q.conversation_id=c.id
             WHERE c.workspace_id=?1 AND (c.id=?2 OR c.channel_id=?2) AND c.state='open' AND q.state='waiting'
             GROUP BY c.id ORDER BY min(q.created_at), min(q.rowid)",
            )?
            .query_map([ws, channel], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let mut delivered = false;
        for id in rooms {
            let chat = conversation::get(tx, &id)?;
            crate::chat_ai::when_idle(tx, &chat)?;
            if crate::queue::deliver_next(tx, &chat)? {
                delivered = true;
                break;
            }
        }
        if !delivered {
            return Ok(());
        }
    }
    Ok(())
}

pub(crate) fn schedule_for_run(tx: &Tx, run: &Run) -> Result<()> {
    if let Some(id) = for_run(tx, run)? {
        schedule(tx, &run.workspace_id, &id)?;
    }
    Ok(())
}

pub(crate) fn scope(tx: &Tx, chat: &Conversation) -> Result<Option<String>> {
    if let Some(id) = channel(chat) {
        return Ok(Some(id.into()));
    }
    if chat.kind != ConversationKind::Work {
        return Ok(None);
    }
    Ok(tx
        .query_row(
            "SELECT channel_id FROM agent_channel_runs WHERE conversation_id=? LIMIT 1",
            [&chat.id],
            |r| r.get(0),
        )
        .optional()?)
}
