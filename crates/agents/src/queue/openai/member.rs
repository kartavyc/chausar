//! A member's desktop chat has the same reader and tool restrictions as a model
//! client, but a distinct transcript. Neither an API key nor an MCP request can
//! continue it. Bind even the history to the AI that could have heard the notes.
use super::{accepts_run, origin};
use crate::{
    access, agent, compact,
    conversation::{self, Conversation, ConversationKind, ConversationState},
    run::{Run, RunKind},
};
use chausar_kernel::{
    Actor, ById, Ctx, Error, Op, Result, Role, Setup, Tx, base, hold,
    people::{agents::AgentLevel, nothing_here},
};
use chausar_providers::ProviderHub;
use chausar_server::devices::workspace_reader;
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};

pub(crate) const PREFIX: &str = "model-client:member:";

pub(super) fn prefix(ws: &str, reader: &str, agent: &str) -> String {
    let key = origin(ws, reader, agent);
    format!("{PREFIX}{}:", &key[super::MODEL_CHAT_PREFIX.len()..])
}

pub(super) fn matches(binding: &str, ws: &str, reader: &str, agent: &str) -> bool {
    reader != "owner" && binding.starts_with(&prefix(ws, reader, agent))
}

pub(super) fn binding(c: &Ctx, db: &Connection, agent: &str) -> Result<String> {
    let ws = c.workspace()?;
    let Actor::Person { device_id, role: Role::Member } = &c.actor else { return Err(nothing_here()) };
    if c.approval().is_some()
        || c.model_request().is_some()
        || c.authenticated_device().is_some_and(|id| id != device_id)
        || workspace_reader(c, db, ws)?.is_none()
        || base::workspace(db, ws)?.state != base::WorkspaceState::Active
        || hold::is_held(db, ws)?
    {
        return Err(nothing_here());
    }
    c.k.check_agent_access(db, &c.actor, ws, agent, AgentLevel::Chat)?;
    let reader = conversation::read_key(c, db)?.ok_or_else(nothing_here)?;
    let a = agent::in_workspace(db, ws, agent)?;
    if a.hidden || a.state != agent::AgentState::Active || reader == "owner" {
        return Err(nothing_here());
    }
    let hub =
        c.k.ext::<ProviderHub>().ok_or_else(|| Error::missing("provider", "No AI provider is set up."))?;
    let resolved = hub.resolve_in(db, ws, &a.ai(None))?;
    let route = compact::reading_route(&resolved);
    let account = hub.review_account_revision(db, &resolved)?;
    let revoked: Option<i64> = db.query_row(
        "SELECT max(seq) FROM events WHERE workspace_id=? AND topic='providers' AND kind='access_revoked' AND entity_id=?",
        params![ws, resolved.provider_id],
        |row| row.get(0),
    )?;
    let revision = Sha256::digest(serde_json::to_vec(&(account, revoked))?);
    Ok(format!("{}{}:{route}", prefix(ws, &reader, agent), hex::encode(revision)))
}

pub(crate) fn audience(c: &Ctx, db: &Connection, chat: &Conversation) -> Result<String> {
    let [agent] = chat.agent_ids.as_slice() else { return Err(nothing_here()) };
    if !chat.origin.starts_with(PREFIX)
        || chat.kind != ConversationKind::Direct
        || chat.state != ConversationState::Open
        || chat.parent_id.is_some()
        || chat.channel_id.is_some()
        || chat.about.is_some()
        || chat.routine_run_id.is_some()
        || chat.choice.is_some()
        || chat.next_ai.is_some()
        || chat.origin != binding(c, db, agent)?
    {
        return Err(nothing_here());
    }
    Ok(chat.origin.clone())
}

mod threads;
pub(crate) use threads::check_title;

fn open(c: &Ctx, agent: String) -> Result<ById> {
    let ws = c.workspace()?;
    c.write(|tx| {
        let origin = binding(c, tx, &agent)?;
        let id = tx.prepare_cached(
            "SELECT id FROM conversations WHERE workspace_id=? AND origin=? AND member_thread IS NULL AND state='open' ORDER BY created_at,id LIMIT 1",
        )?.query_row(params![ws, origin], |row| row.get::<_,String>(0)).optional()?;
        let id = match id {
            Some(id) => id,
            None => conversation::insert(tx, ws, conversation::New {
                title: agent::in_workspace(tx, ws, &agent)?.name,
                kind: ConversationKind::Direct,
                agent_ids: std::slice::from_ref(&agent),
                about: None,
                parent: None,
                origin,
            })?,
        };
        if !accepts_run(tx, ws, &id, &agent, RunKind::Chat, &c.actor)? {
            return Err(nothing_here());
        }
        Ok(ById { id })
    })
}

// Workspace and role changes rotate the reader key. Agent-only revocations do
// not, so retire these bindings in the same transaction that narrows access.
pub(crate) fn narrow(tx: &Tx, device: &str, ws: &str) -> Result<()> {
    let reader = tx.chat_reader_key(ws, device)?;
    let mut q = tx.prepare_cached(
        "SELECT c.id,c.origin,a.agent_id FROM conversations c JOIN conversation_agents a ON a.conversation_id=c.id
         WHERE c.workspace_id=? AND c.origin GLOB ?",
    )?;
    let chats = q
        .query_map(params![ws, format!("{PREFIX}*")], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (chat, origin, agent) in chats {
        if matches(&origin, ws, &reader, &agent) && !access::may_give(tx, ws, &[device.into()], &agent)? {
            tx.execute("UPDATE conversations SET origin='model-client:retired' WHERE id=?", [&chat])?;
            crate::session::drop_all(tx, &chat, None, None)?;
        }
    }
    Ok(())
}

pub(crate) fn for_turn(c: &Ctx, tx: &Tx, run: &Run, route: &str) -> Result<String> {
    let chat = conversation::in_workspace(tx, &run.workspace_id, &run.conversation_id)?;
    let Actor::Person { device_id, role: Role::Member } = &run.actor else { return Err(nothing_here()) };
    let same_sender = tx.prepare_cached(
        "SELECT count(*) FROM runs r JOIN run_inputs i ON i.run_id=r.id
         LEFT JOIN messages m ON m.id=i.ref AND m.workspace_id=r.workspace_id AND m.conversation_id=r.conversation_id
         WHERE r.id=?1 AND r.key IS NULL AND i.kind='message'
         HAVING count(*)>0 AND count(*)=count(CASE WHEN m.sender='person'
             AND m.device_id=?2 AND m.state='complete' THEN 1 END)",
    )?.exists(params![run.id, device_id])?;
    if !same_sender
        || run.kind != RunKind::Chat
        || run.root_run_id != run.id
        || run.parent_run_id.is_some()
        || run.task_id.is_some()
        || run.desktop_question.is_some()
        || !chat.origin.ends_with(&format!(":{route}"))
        || !access::run_is_allowed(tx, run)?
        || !crate::queue::owner_origin::inputs_are_current(tx, run)?
    {
        return Err(nothing_here());
    }
    audience(&c.k.ctx(run.actor.clone(), Some(&run.workspace_id)), tx, &chat)
}

pub(super) fn register(s: &mut Setup) {
    threads::register(s);
    s.ops.add(
        Op::write("conversations.open_member_chat", "Open a private chat with an agent").ui_only().for_team(),
        |c: Ctx, agent: ById| async move { open(&c, agent.id) },
    );
}
