//! Review and clear one shared timeline while keeping the channel and its access grants.

use super::{Conversation, ConversationKind, discard_history, erase_transcript, in_workspace};
use crate::session::{Cleanup, channel_cleanup};
use chausar_kernel::kernel::SharedWorkspace;
use chausar_kernel::people::agents::{AgentLevel, Tie};
use chausar_kernel::{Actor, ById, Code, Ctx, Error, Ms, Op, Result, Setup};
use chausar_server::devices::{WorkspacePerson, team_access};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ConversationClear {
    pub id: String,
    /// Required for a channel. Use the revision from conversations.clear_preview.
    pub revision: Option<String>,
}

#[derive(Serialize, JsonSchema)]
struct ChannelAgent {
    id: String,
    name: String,
}

#[derive(Serialize, JsonSchema)]
struct ChannelClearReview {
    revision: String,
    title: String,
    agents: Vec<ChannelAgent>,
    readers: Vec<WorkspacePerson>,
    pending_invite: bool,
    messages: u32,
    queued: u32,
    active: usize,
    provider_copies: u32,
}

#[derive(Serialize, JsonSchema)]
struct ChannelClearPreview {
    #[serde(flatten)]
    review: ChannelClearReview,
    cleanup: Vec<Cleanup>,
}

pub(super) fn owner(c: &Ctx) -> Result<()> {
    if c.actor != Actor::Owner || c.approval().is_some() || c.model_request().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner can clear a conversation."));
    }
    Ok(())
}

pub(super) fn eligible(chat: &Conversation) -> bool {
    chat.kind == ConversationKind::Group
        && chat.parent_id.is_none()
        && chat.channel_id.is_none()
        && chat.origin != "history_import"
}

fn channel(db: &Connection, ws: &str, id: &str) -> Result<Conversation> {
    let chat = in_workspace(db, ws, id)?;
    if !eligible(&chat) || crate::queue::openai::private_chat(db, id)? {
        return Err(Error::invalid("Choose a main team chat to clear."));
    }
    Ok(chat)
}

pub(super) fn changed() -> Error {
    Error::conflict("The channel, its history or its audience changed. Review it before clearing.")
}

fn review(c: &Ctx, db: &Connection, chat: &Conversation, now: Ms) -> Result<ChannelClearReview> {
    let id = &chat.id;
    let ws = &chat.workspace_id;
    let mut readers = vec![];
    let mut access = None;
    let mut pending_invite = false;
    if c.k.ext::<SharedWorkspace>().is_some() {
        let team = team_access(db, ws, &c.actor, now)?;
        access = Some(team.revision);
        pending_invite = team.pending_invite;
        for person in team.readers {
            let actor = Actor::Person { device_id: person.device_id.clone(), role: person.role };
            match c.k.check_agent_access(db, &actor, ws, id, AgentLevel::View) {
                Ok(()) => readers.push(person),
                Err(e) if matches!(e.code, Code::NotFound | Code::Denied) => {}
                Err(e) => return Err(e),
            }
        }
    }
    let mut agents = Vec::with_capacity(chat.agent_ids.len());
    let mut names = db.prepare_cached("SELECT name FROM agents WHERE workspace_id=? AND id=?")?;
    for agent in &chat.agent_ids {
        let name = names.query_row([ws, agent], |r| r.get(0))?;
        agents.push(ChannelAgent { id: agent.clone(), name });
    }
    let messages =
        db.query_row("SELECT count(*) FROM messages WHERE conversation_id=?", [id], |r| r.get(0))?;
    let mut queue = db.prepare_cached(
        "SELECT id,state,updated_at FROM queued_messages WHERE conversation_id=? ORDER BY id",
    )?;
    let queued: Vec<(String, String, Ms)> =
        queue.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut active: Vec<_> = chat.active.iter().map(|run| &run.id).collect();
    active.sort_unstable();
    let provider_copies = db.query_row(
        "SELECT count(*) FROM (SELECT DISTINCT provider_id,session_key FROM agent_session_history WHERE conversation_id=?)",
        [id], |r| r.get(0),
    )?;
    let gone = crate::gone::conversation_gone(db, id)?;
    let last_clear: Option<i64> = db.query_row(
        "SELECT max(seq) FROM events WHERE entity_id=? AND topic='conversations' AND kind='cleared'",
        [id],
        |r| r.get(0),
    )?;
    let revision = serde_json::to_vec(&(
        ws,
        id,
        &chat.title,
        chat.state,
        &agents,
        &readers,
        access,
        &gone[0].version,
        &queued,
        &active,
        last_clear,
    ))?;
    Ok(ChannelClearReview {
        revision: hex::encode(Sha256::digest(revision)),
        title: chat.title.clone(),
        agents,
        readers,
        pending_invite,
        messages,
        queued: chat.queued,
        active: active.len(),
        provider_copies,
    })
}

pub(super) fn clear(c: &Ctx, id: &str, revision: &str) -> Result<()> {
    let ws = c.workspace()?;
    c.write(|tx| {
        let chat = channel(tx, ws, id)?;
        if review(c, tx, &chat, tx.now)?.revision != revision {
            return Err(changed());
        }
        // Discussion and branch visibility inherits the channel's past participants.
        if let Some(Tie::Agents(agents)) = crate::access::conversation(tx, id)? {
            tx.execute(
                "UPDATE conversations SET agent_access_history=? WHERE id=?",
                params![serde_json::to_string(&agents)?, id],
            )?;
        }
        // Ending the last reply normally advances the queue in the same transaction.
        tx.execute("DELETE FROM queued_messages WHERE conversation_id=?", [id])?;
        super::message_sides::remove_for(tx, ws, id, None)?;
        discard_history(tx, &chat, "The conversation was cleared.", true)?;
        erase_transcript(tx, ws, id, json!({"channel_history":true}))
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("conversations.clear_preview", "Review clearing a team channel").ui_only().owner_only(),
        |c: Ctx, i: ById| async move {
            owner(&c)?;
            let ws = c.workspace()?;
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                let chat = channel(&snapshot, ws, &i.id)?;
                Ok(ChannelClearPreview {
                    review: review(&c, &snapshot, &chat, c.k.now())?,
                    cleanup: channel_cleanup(&snapshot, ws, &chat.id)?,
                })
            })
        },
    );
}
