//! A visit is independent of scrolling, read receipts and previews. Only
//! automatic archives are undone by a visit. Manual archives stay put.
use super::{ConversationEvent, ConversationMachine, read_key};
use crate::{access, agent};
use chausar_kernel::check_in::{PrivateChat, RoutineThreads, ValidateRoutineDestination};
use chausar_kernel::{Actor, ById, Ctx, DONE, Done, Error, Op, Result, Setup, Tx};
use rusqlite::{Connection, OptionalExtension, params};
use std::sync::Arc;

fn find(db: &Connection, ws: &str, occurrence: &str) -> Result<Option<String>> {
    // Continuing a failed occurrence can make another attempt in a new chat.
    Ok(db
        .prepare_cached(
            "SELECT id FROM conversations WHERE workspace_id=? AND routine_run_id=? AND kind='work'
             ORDER BY rowid DESC LIMIT 1",
        )?
        .query_row([ws, occurrence], |r| r.get(0))
        .optional()?)
}

// A configured destination alone cannot prove the agent ever reached it.
// Bound the lookup to this occurrence's keyed asks, including continuations.
fn reported_in(db: &Connection, ws: &str, routine: &str, occurrence: &str, chat: &str) -> Result<bool> {
    Ok(db.prepare_cached(
        "SELECT 1 FROM runs r JOIN conversations c ON c.id=r.conversation_id AND c.workspace_id=r.workspace_id
         WHERE r.workspace_id=?1 AND r.conversation_id=?2 AND r.kind='ask'
           AND r.key GLOB ?3 AND r.actor->>'$.kind'='workflow'
           AND r.actor->>'$.workflow_id'=?4 AND r.actor->>'$.run_id'=?5 AND r.actor->>'$.step'='work'",
    )?.exists(params![ws, chat, format!("wf:{occurrence}:work:*"), routine, occurrence])?)
}

pub(super) fn restored(tx: &Tx, id: &str) -> Result<()> {
    tx.execute(
        "UPDATE conversations SET auto_archived_at=NULL WHERE id=? AND auto_archived_at IS NOT NULL",
        [id],
    )?;
    Ok(())
}

fn visit(c: &Ctx, id: &str) -> Result<Done> {
    let ws = c.workspace()?;
    if !matches!(c.actor, Actor::Owner | Actor::Person { .. }) {
        return Err(Error::not_found("conversation", id));
    }
    c.write(|tx| {
        let automatic: bool = tx.query_row(
            "SELECT state='archived' AND auto_archived_at IS NOT NULL FROM conversations
             WHERE workspace_id=? AND id=? AND kind='work' AND routine_run_id IS NOT NULL",
            [ws, id], |r| r.get(0),
        ).optional()?.ok_or_else(|| Error::not_found("conversation", id))?;
        if let Some(reader) = read_key(c, tx)? {
            tx.execute(
                "INSERT INTO conversation_reads(conversation_id,device_id,read_upto,visited_at) VALUES(?,?,0,?)
                 ON CONFLICT(conversation_id,device_id) DO UPDATE SET visited_at=excluded.visited_at
                 WHERE conversation_reads.visited_at IS NULL",
                params![id, reader, tx.now],
            )?;
        } else {
            tx.execute("UPDATE conversations SET owner_visited_at=? WHERE id=? AND owner_visited_at IS NULL",
                params![tx.now, id])?;
        }
        if automatic {
            tx.advance::<ConversationMachine>(id, ConversationEvent::Restore, None)?;
            restored(tx, id)?;
        }
        Ok(DONE)
    })
}

// Only called for a final occurrence, in the same transaction as its history.
// Do not use the manual archive path: it stops runs and can start learning.
fn settle(tx: &Tx, ws: &str, occurrence: &str) -> Result<bool> {
    let Some(id) = find(tx, ws, occurrence)? else { return Ok(false) };
    let eligible: bool = tx.query_row(
        "SELECT state='open' AND pinned=0 AND owner_visited_at IS NULL
          AND EXISTS(SELECT 1 FROM runs WHERE conversation_id=?1 AND workspace_id=?2 AND kind='ask'
                     AND actor->>'$.kind'='workflow' AND actor->>'$.run_id'=?3 AND actor->>'$.step'='work')
          AND NOT EXISTS(SELECT 1 FROM conversation_reads WHERE conversation_id=?1 AND visited_at IS NOT NULL)
          AND NOT EXISTS(SELECT 1 FROM messages WHERE conversation_id=?1 AND sender IN ('owner','person'))
         FROM conversations WHERE id=?1",
        [&id, ws, occurrence],
        |r| r.get(0),
    )?;
    if !eligible {
        return Ok(false);
    }
    // A delegated task can exist before it gets a run. Follow children even
    // after the parent's wait has been dropped, including across work chats.
    let busy: bool = tx.query_row(
        "WITH RECURSIVE family(id) AS (
            SELECT id FROM runs WHERE workspace_id=?1 AND conversation_id=?2
            UNION SELECT r.id FROM runs r JOIN family f ON r.parent_run_id=f.id WHERE r.workspace_id=?1
         )
         SELECT EXISTS(SELECT 1 FROM runs WHERE id IN family AND state NOT IN ('done','stopped'))
             OR EXISTS(SELECT 1 FROM run_waits WHERE run_id IN family AND state='open')
             OR EXISTS(SELECT 1 FROM run_calls WHERE run_id IN family AND state IN ('started','asked'))
             OR EXISTS(SELECT 1 FROM approvals WHERE workspace_id=?1 AND state IN ('pending','approved')
                       AND actor->>'$.kind'='agent' AND actor->>'$.run_id' IN family)
             OR EXISTS(SELECT 1 FROM tasks WHERE workspace_id=?1 AND parent_run_id IN family
                       AND state NOT IN ('done','cancelled'))
             OR EXISTS(SELECT 1 FROM queued_messages WHERE state IN ('waiting','held','after_stop')
                       AND conversation_id IN (SELECT conversation_id FROM runs WHERE id IN family))",
        [ws, &id],
        |r| r.get(0),
    )?;
    if busy {
        return Ok(true);
    }
    tx.advance::<ConversationMachine>(&id, ConversationEvent::Archive, None)?;
    tx.execute("UPDATE conversations SET auto_archived_at=? WHERE id=?", params![tx.now, id])?;
    Ok(false)
}

/// The chat a page was made in, for a button on it. Asked again at every press: another agent in the
/// chat, a run a teammate had a hand in, or a chat put away all end it.
fn private(db: &Connection, ws: &str, run: &str, agent: &str) -> Result<Option<String>> {
    let id: Option<String> = db
        .prepare_cached(
            "SELECT c.id FROM runs r
             JOIN conversations c ON c.id=r.conversation_id AND c.workspace_id=r.workspace_id
             JOIN agents a ON a.id=r.agent_id AND a.workspace_id=r.workspace_id
             WHERE r.workspace_id=? AND r.id=? AND r.agent_id=? AND r.people='[]'
               AND a.state='active' AND a.hidden=0
               AND c.kind='direct' AND c.origin='owner' AND c.state='open' AND c.about IS NULL
               AND c.channel_id IS NULL AND c.routine_run_id IS NULL
               AND EXISTS(SELECT 1 FROM conversation_agents WHERE conversation_id=c.id AND agent_id=a.id)
               AND NOT EXISTS(SELECT 1 FROM conversation_agents WHERE conversation_id=c.id AND agent_id<>a.id)",
        )?
        .query_row([ws, run, agent], |r| r.get(0))
        .optional()?;
    match id {
        Some(id) if crate::queue::openai::private_chat(db, &id)? => Ok(None),
        id => Ok(id),
    }
}

fn destination(tx: &Tx, ws: &str, id: &str, requested: Option<&str>) -> Result<()> {
    let chat = super::in_workspace(tx, ws, id)?;
    if chat.state == super::ConversationState::Archived || crate::queue::openai::private_chat(tx, id)? {
        return Err(chausar_kernel::people::nothing_here());
    }
    let people = access::caller(tx);
    access::check_chat(tx, ws, &people, id)?;
    // agents.ask can create a missing lead for a direct chat. A new lead
    // cannot already belong to a group, and review must never create one.
    let who = match requested.filter(|id| !id.is_empty()) {
        Some(id) => Some(id.to_owned()),
        None => agent::lead_id(tx, ws)?,
    };
    if let Some(id) = &who {
        // A routine saves an ID. A new agent with that display name cannot replace it.
        if agent::in_workspace(tx, ws, id)?.state == agent::AgentState::Archived {
            return Err(chausar_kernel::people::nothing_here());
        }
        access::check(tx, ws, &people, id)?;
    }
    super::channel::check_destination(tx, ws, id, who.as_deref().unwrap_or_default())
}

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(ValidateRoutineDestination(destination)));
    s.provide(Arc::new(PrivateChat(private)));
    s.provide(Arc::new(RoutineThreads {
        find,
        reported_in,
        settle,
        private_input: crate::own::private_input::routine_notice,
    }));
    s.ops.add(
        Op::write("conversations.visit", "Open a routine conversation").ui_only().for_team().idempotent(),
        |c: Ctx, i: ById| async move { visit(&c, &i.id) },
    );
}
