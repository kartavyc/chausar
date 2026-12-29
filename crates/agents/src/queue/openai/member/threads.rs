//! Independent desktop transcripts. A group message is a navigation anchor
//! only. No title, excerpt, history or memory crosses either way.
use super::{audience, binding};
use crate::{
    access,
    conversation::{self, ConversationKind, ConversationState},
    message,
    types::{Part, Sender},
};
use chausar_kernel::{
    ById, Ctx, Error, Ms, Op, Result, Setup,
    people::{agents::AgentLevel, nothing_here},
};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MemberThreadAnchor {
    room_id: String,
    message_id: String,
    expected_updated_at: Ms,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct StartMemberThread {
    agent_id: String,
    title: String,
    source: Option<MemberThreadAnchor>,
}

#[derive(Serialize, JsonSchema)]
struct MemberThread {
    id: String,
    title: String,
    state: ConversationState,
    is_default: bool,
    follow_up: bool,
}

#[derive(Serialize, JsonSchema)]
struct MemberThreadLink {
    is_default: bool,
    follow_up: bool,
    room_id: Option<String>,
    message_id: Option<String>,
}

pub(crate) fn check_title(title: &str) -> Result<()> {
    if title.trim().is_empty() || title.chars().count() > 120 || title.chars().any(char::is_control) {
        return Err(Error::invalid("Use a chat title of up to 120 characters on one line."));
    }
    Ok(())
}

fn source_room(
    c: &Ctx,
    db: &Connection,
    agent: &str,
    message_id: &str,
    expected: Option<&MemberThreadAnchor>,
) -> Result<String> {
    let ws = c.workspace()?;
    let m = message::in_workspace(db, ws, message_id)?;
    c.k.check_agent_access(db, &c.actor, ws, &m.conversation_id, AgentLevel::Chat)?;
    if expected.is_some_and(|s| s.room_id != m.conversation_id || s.expected_updated_at != m.updated_at)
        || !message::shareable(db, ws, &m.conversation_id, &m.id, m.updated_at)?
        || matches!(&m.sender, Sender::Agent {agent_id} if agent_id != agent)
        || m.parts.iter().any(|p| {
            matches!(p, Part::ImportedTurn { .. } | Part::AutomatedUpdate { .. } | Part::ContextReset)
        })
    {
        return Err(nothing_here());
    }
    let room = conversation::in_workspace(db, ws, &m.conversation_id)?;
    if room.kind != ConversationKind::Group
        || room.parent_id.is_some()
        || room.state != ConversationState::Open
        || room.channel_state.is_some_and(|s| s != ConversationState::Open)
        || !room.agent_ids.iter().any(|id| id == agent)
        || access::chat_readers(db, ws, &room.id)?.is_none()
    {
        return Err(nothing_here());
    }
    Ok(room.id)
}

fn start(c: &Ctx, input: StartMemberThread) -> Result<ById> {
    let ws = c.workspace()?;
    let title = input.title.trim();
    check_title(title)?;
    c.write(|tx| {
        conversation::channel::writer(tx, c, ws)?;
        let origin = binding(c, tx, &input.agent_id)?;
        let source = input.source.as_ref();
        if let Some(anchor) = source {
            source_room(c, tx, &input.agent_id, &anchor.message_id, Some(anchor)).map_err(|_| {
                Error::conflict("The chat or message changed. Review it before opening a side chat.")
            })?;
            // Repeating the action from the same message (including a lost
            // response) must resume the renamed thread, never the default.
            if let Some(id) = tx
                .query_row(
                    "SELECT id FROM conversations WHERE workspace_id=? AND origin=? AND member_source=?
                 AND member_thread='follow_up' AND state='open' ORDER BY created_at,id LIMIT 1",
                    params![ws, origin, anchor.message_id],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
            {
                audience(c, tx, &conversation::in_workspace(tx, ws, &id)?)?;
                return Ok(ById { id });
            }
        }
        let id = conversation::insert(
            tx,
            ws,
            conversation::New {
                title: title.into(),
                kind: ConversationKind::Direct,
                agent_ids: std::slice::from_ref(&input.agent_id),
                about: None,
                parent: None,
                origin,
            },
        )?;
        tx.execute(
            "UPDATE conversations SET member_thread=?, member_source=? WHERE id=?",
            params![if source.is_some() { "follow_up" } else { "named" }, source.map(|s| &s.message_id), id],
        )?;
        Ok(ById { id })
    })
}

fn list(c: &Ctx, agent: &str) -> Result<Vec<MemberThread>> {
    c.read(|db| {
        let db = db.unchecked_transaction()?;
        let origin = binding(c, &db, agent)?;
        let mut q = db.prepare_cached(
            "SELECT c.id,c.title,c.member_thread IS NULL,c.member_thread IS 'follow_up',c.state
             FROM conversations c JOIN conversation_agents a ON a.conversation_id=c.id
             WHERE c.workspace_id=? AND c.origin=? AND c.origin GLOB 'model-client:member:*' AND a.agent_id=?
               AND c.kind='direct' AND c.parent_id IS NULL AND c.channel_id IS NULL AND c.about IS NULL
               AND NOT EXISTS(SELECT 1 FROM conversation_agents b WHERE b.conversation_id=c.id AND b.agent_id<>a.agent_id)
             ORDER BY c.pinned DESC,c.last_at DESC,c.id DESC",
        )?;
        let rows = q.query_map(params![c.workspace()?, origin, agent], |r| {
            Ok(MemberThread {
                id: r.get(0)?,
                title: r.get(1)?,
                is_default: r.get(2)?,
                follow_up: r.get(3)?,
                state: chausar_kernel::enum_col(r, "state")?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })
}

fn link(c: &Ctx, id: &str) -> Result<MemberThreadLink> {
    c.read(|db| {
        let db = db.unchecked_transaction()?;
        let chat = conversation::in_workspace(&db, c.workspace()?, id)?;
        audience(c, &db, &chat)?;
        let (kind, source): (Option<String>, Option<String>) =
            db.query_row("SELECT member_thread,member_source FROM conversations WHERE id=?", [id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        let follow_up = kind.as_deref() == Some("follow_up");
        let room_id = source
            .as_ref()
            .filter(|_| follow_up)
            .and_then(|message| source_room(c, &db, &chat.agent_ids[0], message, None).ok());
        Ok(MemberThreadLink {
            is_default: kind.is_none(),
            follow_up,
            message_id: source.filter(|_| room_id.is_some()),
            room_id,
        })
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("conversations.start_member_thread", "Start a private chat").ui_only().for_team(),
        |c: Ctx, i: StartMemberThread| async move { start(&c, i) },
    );
    s.ops.add(
        Op::read("conversations.member_threads", "List my private chats with an agent").ui_only(),
        |c: Ctx, i: ById| async move { list(&c, &i.id) },
    );
    s.ops.add(
        Op::read("conversations.member_thread_source", "Find the original team message").ui_only(),
        |c: Ctx, i: ById| async move { link(&c, &i.id) },
    );
}
