//! Conversations: direct, group, side and the working threads behind tasks.

use crate::agent;
use crate::message;
use crate::run::RunState;
use crate::types::*;
use chausar_kernel::kernel::{ChatReader, ChatReaders};
use chausar_kernel::people::agents::{AgentLevel, Tie};
use chausar_kernel::{
    ById, Ctx, DONE, Effect, Error, Machine, Ms, NewEvent, Op, Result, Setup, Tx, enum_col, enum_str, new_id,
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

pub(crate) mod alert_pause;
pub(crate) mod channel;
mod channel_members;
pub(crate) mod channel_memory;
mod clear_channel;
pub(crate) mod folder_access;
pub(crate) mod folders;
mod import;
pub(crate) mod limits;
mod list;
pub(crate) mod message_sides;
pub(crate) mod new_chat;
pub(crate) mod products;
mod reads;
mod removal;
pub(crate) mod reply_preview;
pub(crate) mod room_digest;
mod routine;

pub use list::ConversationsList;

/// Resolve the current workspace grant in the same transaction as the
/// read. Editing, reactions, queue ownership and steering stay per device.
pub(crate) fn reader(c: &Ctx, db: &Connection) -> Result<Option<ChatReader>> {
    let chausar_kernel::Actor::Person { device_id, role } = &c.actor else { return Ok(None) };
    if *role != chausar_kernel::Role::Member {
        return Ok(Some(ChatReader {
            cursor: format!("viewer:{device_id}"),
            devices: vec![device_id.clone()],
        }));
    }
    if let Some(resolve) = c.k.ext::<ChatReaders>() {
        return resolve.0(db, c.workspace()?, device_id).map(Some);
    }
    Ok(Some(ChatReader { cursor: device_id.clone(), devices: vec![device_id.clone()] }))
}

pub(crate) fn read_key(c: &Ctx, db: &Connection) -> Result<Option<String>> {
    Ok(reader(c, db)?.map(|r| r.cursor))
}

fn read_params(reader: Option<&ChatReader>) -> Result<(Option<&str>, Option<String>)> {
    Ok((reader.map(|r| r.cursor.as_str()), reader.map(|r| serde_json::to_string(&r.devices)).transpose()?))
}

chausar_kernel::machine! {
    /// Whether a conversation takes turns.
    ConversationMachine: "conversation" on "conversations";
    states ConversationState {
        Open = "open" ("Open. New messages are answered in order."),
        Paused = "paused" ("Paused. Messages wait in the queue until you resume."),
        Archived = "archived" ("Put away. Writing in it brings it back."),
    }
    events ConversationEvent { Pause = "pause", Resume = "resume", Archive = "archive", Restore = "restore" }
    Open: Pause => Paused, Archive => Archived;
    Paused: Resume => Open, Archive => Archived;
    Archived: Restore => Open;
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConversationKind {
    #[default]
    Direct,
    /// Several agents. Name them with @ or one is chosen.
    Group,
    /// Asked beside another conversation without disturbing it.
    Side,
    /// The thread where a task or background question is worked on.
    Work,
}

/// The run in progress in a conversation.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ActiveRun {
    pub id: String,
    pub agent_id: String,
    pub state: RunState,
    pub turn: u32,
    /// A human who started the work, for choosing a safe delivery default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_by: Option<Sender>,
    /// What it is waiting for, in words.
    pub waiting_for: Vec<String>,
}
/// An explicit reset to agent settings (choice = None) is different from no scheduled change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NextChatAi {
    pub choice: Option<chausar_providers::Choice>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Conversation {
    pub id: String,
    pub workspace_id: String,
    pub title: String,
    pub kind: ConversationKind,
    /// The occurrence that created this dedicated routine thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routine_run_id: Option<String>,
    pub state: ConversationState,
    pub agent_ids: Vec<String>,
    /// The paired device's effective level in this chat, including past participants.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_access: Option<AgentLevel>,
    /// The conversation this one branched from or sits beside.
    pub parent_id: Option<String>,
    /// A separate discussion with live membership and settings, no shared history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_state: Option<ConversationState>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub channel_quiet: bool,
    /// Only projected for the selected member opening a team chat.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub selected_member: bool,
    /// The current human reader's exact-chat setting. Zero is muted, otherwise a Unix time in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alerts_paused_until: Option<Ms>,
    pub about: Option<About>,
    pub pinned: bool,
    /// Start of the newest message with text.
    pub preview: String,
    /// The author of that exact excerpt, independent of the current order of the team.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_sender: Option<Sender>,
    pub unread: u32,
    /// In an agent-filtered list, the requested agent's ID if this reader has unseen messages from them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unread_from_agent: Option<String>,
    pub queued: u32,
    /// The owner's choice for replies in just this conversation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choice: Option<chausar_providers::Choice>,
    /// An ordered backup list for this work chat. Missing follows agent and workspace settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai_backups: Option<Vec<chausar_providers::Choice>>,
    /// Applied once every run and queued message in this chat has finished.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_ai: Option<NextChatAi>,
    pub active: Vec<ActiveRun>,
    pub last_at: Ms,
    pub origin: String,
    pub created_at: Ms,
    pub updated_at: Ms,
}

fn load(c: &Connection, r: &Row, human: bool) -> Result<Conversation> {
    let id: String = r.get("id")?;
    let channel_id: Option<String> = r.get("channel_id")?;
    if channel_id.is_some() && r.get::<_, Option<String>>("channel_state")?.is_none() {
        return Err(Error::not_found("conversation", &id));
    }
    let mut q = c.prepare_cached(
        "SELECT agent_id FROM conversation_agents WHERE conversation_id=? ORDER BY position",
    )?;
    let agent_ids =
        q.query_map([channel_id.as_ref().unwrap_or(&id)], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let mut q = c.prepare_cached(
        "SELECT id, agent_id, state, turn, actor FROM runs WHERE conversation_id=? AND state IN ('queued','working','checking','waiting','blocked') ORDER BY created_at",
    )?;
    let runs = q
        .query_map([&id], |r| {
            let actor: chausar_kernel::Actor = chausar_kernel::json_col(r, "actor")?;
            let by = matches!(actor, chausar_kernel::Actor::Owner | chausar_kernel::Actor::Person { .. })
                .then(|| Sender::of(&actor));
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, u32>(3)?,
                by,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut active = vec![];
    for (run, agent_id, state, turn, requested_by) in runs {
        let state =
            crate::run::RunMachine::parse(&state).ok_or_else(|| Error::internal("unknown run state"))?;
        let mut q = c.prepare_cached(
            "SELECT title FROM run_waits WHERE run_id=? AND state='open' ORDER BY created_at",
        )?;
        let waiting_for = q.query_map([&run], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        active.push(ActiveRun { id: run, agent_id, state, turn, requested_by, waiting_for });
    }
    let (preview, preview_sender, complete, preview_id) = c
        .prepare_cached(&format!(
            "SELECT text,sender,agent_id,device_id,state='complete',id FROM messages WHERE conversation_id=?1 AND text<>''
             AND (?2 OR (NOT {} AND NOT EXISTS (
                 SELECT 1 FROM message_parts p WHERE p.message_id=messages.id AND p.idx=0
                   AND p.body->>'$.type' IN ('automated_update','room_digest')))) ORDER BY seq DESC LIMIT 1",
            message::TEAM_POST
        ))?
        .query_row(params![id, human], |r| {
            let from = message::sender(&r.get::<_, String>(1)?, r.get(2)?, r.get(3)?);
            Ok((r.get::<_, String>(0)?, Some(from), r.get::<_, bool>(4)?, r.get::<_, String>(5)?))
        })
        .optional()?
        .unwrap_or_default();
    let title = if human
        && complete
        && matches!(preview_sender, Some(Sender::Agent { .. }))
        && (preview.contains("```") || preview.contains("~~~") || preview.contains("[chart: "))
    {
        reply_preview::message_title(c, &preview_id)?
    } else {
        None
    };
    let (choice, ai_backups) = crate::chat_ai::decode(r.get("effective_ai")?)?;
    Ok(Conversation {
        channel_state: if channel_id.is_some() { Some(enum_col(r, "channel_state")?) } else { None },
        channel_quiet: r.get("quiet")?,
        selected_member: false,
        alerts_paused_until: None,
        channel_id,
        agent_ids,
        agent_access: None,
        active,
        preview: title.unwrap_or_else(|| brief(&preview, 140)),
        preview_sender,
        workspace_id: r.get("workspace_id")?,
        title: r.get("title")?,
        kind: enum_col(r, "kind")?,
        routine_run_id: r.get("routine_run_id")?,
        state: enum_col(r, "state")?,
        parent_id: r.get("parent_id")?,
        about: r.get::<_, Option<String>>("about")?.and_then(|s| serde_json::from_str(&s).ok()),
        pinned: r.get("pinned")?,
        unread: r.get("unread")?,
        unread_from_agent: r.get("unread_from_agent")?,
        queued: r.get("queued")?,
        choice,
        ai_backups,
        next_ai: r.get::<_, Option<String>>("next_ai")?.map(|s| serde_json::from_str(&s)).transpose()?,
        last_at: r.get("last_at")?,
        origin: r.get("origin")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
        id,
    })
}
// Leave channel pictures out of list queries and agent context.
const RESET_DESCRIPTION: &str =
    "Start fresh with the agent and keep all earlier messages in this conversation.";
const RESET_NOTICE: &str = "New chat started.";

pub(crate) fn browser_agent_busy(db: &Connection, workspace: &str, agent: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM runs WHERE workspace_id=? AND agent_id=?
            AND state IN ('queued','working','checking','waiting','blocked'))",
        params![workspace, agent],
        |r| r.get(0),
    )?)
}

pub(crate) fn browser_run_busy(db: &Connection, workspace: &str, run: &str, agent: &str) -> Result<bool> {
    Ok(db
        .prepare_cached(&format!(
            "SELECT 1 FROM runs WHERE workspace_id=? AND id=? AND agent_id=? AND state IN {}",
            crate::run::OPEN
        ))?
        .exists(params![workspace, run, agent])?)
}

pub(crate) fn browser_chat_origin(
    db: &rusqlite::Connection,
    workspace: &str,
    run: &str,
    agent: &str,
) -> Result<Option<String>> {
    Ok(db
        .query_row(
            "SELECT c.id FROM runs r
         JOIN conversations c ON c.id=r.conversation_id AND c.workspace_id=r.workspace_id
         JOIN agents a ON a.id=r.agent_id AND a.workspace_id=r.workspace_id
         WHERE r.workspace_id=? AND r.id=? AND r.agent_id=? AND r.state!='stopped'
           AND c.state='open' AND a.state!='archived'
           AND (c.channel_id IS NULL OR EXISTS (
               SELECT 1 FROM conversations root
               WHERE root.id=c.channel_id AND root.workspace_id=c.workspace_id AND root.state='open'
           ))",
            params![workspace, run, agent],
            |row| row.get(0),
        )
        .optional()?)
}

const SELECT: &str = concat!("SELECT c.id,c.workspace_id,c.title,c.kind,c.routine_run_id,c.state,c.parent_id,
  c.channel_id,c.about,c.pinned,c.next_ai,c.last_at,c.origin,c.created_at,c.updated_at,channel.state AS channel_state,
  CASE WHEN c.channel_id IS NULL THEN c.ai_choice ELSE channel.ai_choice END AS effective_ai,
  coalesce(channel.channel_quiet,c.channel_quiet) AS quiet, (SELECT count(*) FROM messages m WHERE m.conversation_id=c.id AND m.seq>CASE WHEN ?1 IS NULL THEN c.read_upto ELSE coalesce(person.read_upto,0) END
  AND CASE WHEN ?1 IS NULL THEN m.sender<>'owner' ELSE m.sender<>'person' OR m.device_id IS NULL OR m.device_id NOT IN (SELECT value FROM json_each(?2)) END
  AND ", room_digest::unread!(), ") AS unread,
  (SELECT count(*) FROM queued_messages q WHERE q.conversation_id=c.id AND q.state IN ('waiting','held','after_stop')) AS queued");
const FROM: &str = "FROM conversations c
  LEFT JOIN conversations channel ON channel.id=c.channel_id AND channel.workspace_id=c.workspace_id
    AND c.kind='group' AND channel.kind='group' AND channel.channel_id IS NULL AND channel.parent_id IS NULL
  LEFT JOIN conversation_reads person ON person.conversation_id=c.id AND person.device_id=?1";

pub fn get(c: &Connection, id: &str) -> Result<Conversation> {
    get_for(c, id, None)
}
pub(crate) fn get_for(c: &Connection, id: &str, device: Option<&ChatReader>) -> Result<Conversation> {
    get_projected(c, id, device, true)
}
fn get_projected(c: &Connection, id: &str, device: Option<&ChatReader>, human: bool) -> Result<Conversation> {
    let mut q = c.prepare_cached(&format!("{SELECT}, NULL AS unread_from_agent {FROM} WHERE c.id=?3"))?;
    let (cursor, devices) = read_params(device)?;
    let mut rows = q.query(params![cursor, devices, id])?;
    match rows.next()? {
        Some(r) => load(c, r, human),
        None => Err(Error::not_found("conversation", id)),
    }
}
pub fn in_workspace(c: &Connection, ws: &str, id: &str) -> Result<Conversation> {
    in_workspace_for(c, ws, id, None)
}
fn in_workspace_for(c: &Connection, ws: &str, id: &str, device: Option<&ChatReader>) -> Result<Conversation> {
    let v = get_for(c, id, device)?;
    if v.workspace_id == ws { Ok(v) } else { Err(Error::not_found("conversation", id)) }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct ConversationCreate {
    pub title: Option<String>,
    /// Leave empty to talk to the lead agent.
    pub agent_ids: Vec<String>,
    pub kind: Option<ConversationKind>,
    pub about: Option<About>,
    /// For a side conversation: the one it sits beside. It starts knowing what was said there.
    pub parent_id: Option<String>,
    pub origin: Option<String>,
    /// The owner's optional purpose for a new main team chat.
    pub purpose: Option<String>,
    /// The owner's optional 96 × 96 RGBA picture in lowercase hexadecimal.
    pub picture: Option<String>,
    /// Optional owner selection from conversations.channel_members. Does not change access.
    pub members: Option<channel_members::ChannelMemberSelection>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct ConversationUpdate {
    pub expected_agents: Option<Vec<String>>,
    pub id: String,
    pub title: Option<String>,
    pub pinned: Option<bool>,
    /// Replace who takes part. A direct conversation with more than one agent becomes a group.
    pub agent_ids: Option<Vec<String>>,
    pub about: Option<About>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ConversationBranch {
    pub id: String,
    /// The last message to keep. Leave out to branch from the end.
    #[serde(default)]
    pub message_id: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ConversationRead {
    pub id: String,
    /// The last message seen. Leave out for all of them.
    #[serde(default)]
    pub message_id: Option<String>,
    /// Mark this message and everything after it unread instead.
    #[serde(default)]
    pub unread: bool,
    /// Auto-read an exact visible message without undoing progress made in another window.
    #[serde(default)]
    pub advance_only: bool,
}

pub struct New<'a> {
    pub title: String,
    pub kind: ConversationKind,
    pub agent_ids: &'a [String],
    pub about: Option<About>,
    pub parent: Option<(String, i64)>,
    pub origin: String,
}
pub fn insert(tx: &Tx, ws: &str, n: New) -> Result<String> {
    let id = new_id("cnv");
    let (parent, at) = n.parent.map_or((None, None), |(p, s)| (Some(p), Some(s)));
    if let Some(parent) = &parent
        && crate::queue::openai::private_chat(tx, parent)?
    {
        return Err(chausar_kernel::people::nothing_here());
    }
    tx.execute(
        "INSERT INTO conversations(id,workspace_id,title,kind,state,pinned,parent_id,branched_at,about,last_at,origin,created_at,updated_at) VALUES(?1,?2,?3,?4,'open',0,?5,?6,?7,?8,?9,?8,?8)",
        params![id, ws, n.title, enum_str(&n.kind)?, parent, at, n.about.map(|a| serde_json::to_string(&a)).transpose()?, tx.now, n.origin],
    )?;
    seat(tx, &id, n.agent_ids)?;
    tx.emit(NewEvent::new(ws, "conversations", "created", &id, json!({"kind": n.kind})))?;
    Ok(id)
}
fn seat(tx: &Tx, id: &str, agents: &[String]) -> Result<()> {
    tx.execute("DELETE FROM conversation_agents WHERE conversation_id=?", [id])?;
    for (n, a) in agents.iter().enumerate() {
        tx.execute(
            "INSERT OR IGNORE INTO conversation_agents(conversation_id,agent_id,position) VALUES(?,?,?)",
            params![id, a, n as i64],
        )?;
    }
    Ok(())
}
/// A provider can finish after a private session was discarded. Its late
/// response must not restore that session or a summary for the new audience.
pub(crate) fn history_changed_since(db: &Connection, chat: &str, mark: i64) -> Result<bool> {
    Ok(message::image::excluded_since(db, chat, mark)?
        || message_sides::source_edited_since(db, chat, mark)?
        || db
            .prepare_cached(
                "SELECT 1 FROM events WHERE seq>? AND topic='messages' AND data->>'$.conversation_id'=?
                 AND (kind='deleted' OR (kind='updated' AND data->>'$.text_edited'=1))",
            )?
            .exists(params![mark, chat])?
        || db
            .prepare_cached(
                "SELECT 1 FROM events WHERE seq>? AND entity_id=? AND topic='conversations'
                 AND (kind IN ('cleared','deleted','context_reset') OR (kind='updated'
                 AND (json_extract(data,'$.audience_changed')=1 OR json_extract(data,'$.memory_changed')=1)))",
            )?
            .exists(params![mark, chat])?)
}

pub fn last_seq(c: &Connection, id: &str) -> Result<i64> {
    Ok(c.query_row("SELECT coalesce(max(seq),0) FROM messages WHERE conversation_id=?", [id], |r| r.get(0))?)
}

pub(crate) fn context_busy(db: &Connection, chat: &Conversation) -> Result<bool> {
    Ok(!chat.active.is_empty()
        || chat.queued > 0
        || !crate::session::open_turns(db, &chat.id, None)?.is_empty())
}

pub(crate) fn direct_context(db: &Connection, chat: &Conversation) -> Result<bool> {
    Ok(chat.kind == ConversationKind::Direct
        && chat.channel_id.is_none()
        && chat.routine_run_id.is_none()
        && !crate::queue::openai::private_chat(db, &chat.id)?)
}

fn reset_context(c: &Ctx, id: &str) -> Result<()> {
    let ws = c.workspace()?;
    c.write(|tx| {
        let chat = in_workspace(tx, ws, id)?;
        crate::access::check_chat(tx, ws, &crate::access::caller(tx), id)?;
        if !direct_context(tx, &chat)? {
            return Err(Error::invalid("Choose a one-to-one conversation to start fresh."));
        }
        if context_busy(tx, &chat)? {
            return Err(Error::conflict("Wait for replies and queued messages before starting fresh."));
        }
        if last_seq(tx, id)? == message::context_floor(tx, id)? {
            return Ok(());
        }
        // An earlier failed turn could otherwise resume with its saved inputs and tool results.
        let retryable =
            crate::run::many(tx, "conversation_id=? AND state IN ('failed','over_budget')", [id])?;
        crate::run::flow::stop_all(tx, retryable, RESET_NOTICE, false)?;
        write_context_reset(tx, ws, id)
    })
}

fn write_context_reset(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    message::note(tx, ws, id, vec![Part::ContextReset])?;
    // Keep earlier provider copies on record so a subsequent deletion can remove them.
    tx.execute("DELETE FROM agent_sessions WHERE conversation_id=?", [id])?;
    tx.execute(
        "UPDATE conversations SET summary=NULL,summary_upto=?2 WHERE id=?1",
        params![id, last_seq(tx, id)?],
    )?;
    tx.emit(NewEvent::new(ws, "conversations", "context_reset", id, json!({})))?;
    Ok(())
}

pub fn create(tx: &Tx, ws: &str, i: ConversationCreate) -> Result<Conversation> {
    if i.origin
        .as_deref()
        .is_some_and(|origin| crate::queue::openai::private(origin) || crate::skill::session::tagged(origin))
    {
        return Err(Error::invalid("Choose a different conversation origin."));
    }
    let mut agents = i.agent_ids;
    let parent = i.parent_id.as_deref().map(|p| in_workspace(tx, ws, p)).transpose()?;
    if agents.is_empty() {
        agents = match &parent {
            Some(p) => p.agent_ids.iter().take(1).cloned().collect(),
            None => vec![agent::lead(tx, ws)?.id],
        };
    }
    let mut seen = std::collections::HashSet::new();
    agents.retain(|a| seen.insert(a.clone()));
    crate::access::check_caller(tx, ws, &agents)?;
    if agents.len() > 12 {
        return Err(Error::invalid("A group can have up to 12 agents."));
    }
    let mut names = vec![];
    for a in &agents {
        names.push(agent::in_workspace(tx, ws, a)?.name);
    }
    let kind = match (i.kind, &parent) {
        (Some(ConversationKind::Direct) | None, _) if agents.len() > 1 => ConversationKind::Group,
        (None, Some(_)) => ConversationKind::Side,
        (k, _) => k.unwrap_or_default(),
    };
    if kind == ConversationKind::Side && parent.is_none() {
        return Err(Error::invalid("Say which conversation this sits beside."));
    }
    let title = i.title.map(|t| brief(&t, 120)).filter(|t| !t.is_empty());
    let new = New {
        title: title.unwrap_or_else(|| {
            if kind == ConversationKind::Group { names.join(", ") } else { String::new() }
        }),
        kind,
        agent_ids: &agents,
        about: i.about,
        parent: parent.map(|p| last_seq(tx, &p.id).map(|s| (p.id, s))).transpose()?,
        origin: i.origin.unwrap_or_else(|| tx.actor().into()),
    };
    let id = insert(tx, ws, new)?;
    let chat = get(tx, &id)?;
    if i.purpose.is_some() || i.picture.is_some() {
        channel::initialize(tx, &chat, i.purpose.as_deref().unwrap_or_default(), i.picture.as_deref())?;
    }
    Ok(chat)
}

fn branch(
    tx: &Tx,
    ws: &str,
    i: ConversationBranch,
    device: Option<&ChatReader>,
    human: bool,
) -> Result<Conversation> {
    let old = in_workspace(tx, ws, &i.id)?;
    if crate::skill::session::tagged(&old.origin) {
        return Err(Error::invalid("Manage this teaching session from the agent's skills."));
    }
    let upto = match &i.message_id {
        Some(m) => {
            let m = message::get(tx, m)?;
            if m.conversation_id != old.id {
                return Err(Error::not_found("message", &m.id));
            }
            m.seq
        }
        None => last_seq(tx, &old.id)?,
    };
    let title = i.title.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| {
        if old.title.is_empty() { "Branch".into() } else { format!("{} (branch)", old.title) }
    });
    let kind =
        if old.kind == ConversationKind::Group { ConversationKind::Group } else { ConversationKind::Direct };
    let id = insert(
        tx,
        ws,
        New {
            title: brief(&title, 120),
            kind,
            agent_ids: &old.agent_ids,
            about: old.about,
            parent: Some((old.id.clone(), upto)),
            origin: tx.actor().into(),
        },
    )?;
    // A real copy, so later edits to either side stay there.
    message::copy(tx, &old.id, &id, upto)?;
    if old.kind != ConversationKind::Work && old.choice.is_some() {
        tx.execute(
            "UPDATE conversations SET ai_choice=(SELECT ai_choice FROM conversations WHERE id=?) WHERE id=?",
            params![old.id, id],
        )?;
    }
    let (summary, at): (Option<String>, i64) =
        tx.query_row("SELECT summary, summary_upto FROM conversations WHERE id=?", [&old.id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    if at <= upto && summary.is_some() {
        // Sequence numbers differ in the copy: find the copy of the last summarised message.
        let covered: i64 = tx.query_row(
            &format!(
                "SELECT count(*) FROM messages WHERE conversation_id=? AND seq<=? AND {}",
                message::COPY_HISTORY
            ),
            params![old.id, at],
            |r| r.get(0),
        )?;
        tx.execute(
            "UPDATE conversations SET summary=?1, summary_upto=coalesce((SELECT seq FROM messages WHERE conversation_id=?2 ORDER BY seq LIMIT 1 OFFSET ?3 - 1),0) WHERE id=?2",
            params![summary, id, covered.max(1)],
        )?;
    }
    reads::save(tx, &id, device.map(|r| r.cursor.as_str()), last_seq(tx, &id)?, false)?;
    get_projected(tx, &id, device, human)
}

fn discard_history(tx: &Tx, v: &Conversation, reason: &str, channel_history: bool) -> Result<()> {
    let id = &v.id;
    let running = crate::session::open_turns(tx, id, None)?;
    crate::run::stop_conversation(tx, id, reason)?;
    crate::session::release(
        tx,
        id,
        None,
        None,
        &running,
        crate::session::Reason::Transcript { channel: channel_history },
    )?;
    crate::memory::service::clear_conversation(tx, &v.workspace_id, id)?;
    tx.execute(
        "DELETE FROM messages_fts WHERE rowid IN (SELECT seq FROM messages WHERE conversation_id=?)",
        [id],
    )?;
    Ok(())
}

pub fn remove(tx: &Tx, id: &str) -> Result<()> {
    let v = get(tx, id)?;
    let private = crate::queue::openai::private_chat(tx, id)?;
    // Forgetting a record also removes its discussions. Manual deletion
    // checks for children separately so a yes can never delete more.
    if v.channel_id.is_none() {
        message_sides::remove_for(tx, &v.workspace_id, id, None)?;
        for child in channel::children(tx, &v.workspace_id, id)? {
            remove(tx, &child)?;
        }
    }
    let data = if v.origin.starts_with(message_sides::PREFIX) {
        let agents = crate::access::deletion_agents(tx, id)?;
        json!({"model_client":true, "side_reader":v.origin, "deleted_agent_ids":agents})
    } else if private {
        json!({"model_client":true})
    } else {
        json!({})
    };
    discard_history(tx, &v, "The conversation was deleted.", false)?;
    channel_members::forget(tx, &v)?;
    tx.execute("DELETE FROM conversations WHERE id=?", [id])?;
    tx.emit(NewEvent::new(&v.workspace_id, "conversations", "deleted", id, data))?;
    Ok(())
}

fn clear_history(c: &Ctx, id: &str) -> Result<()> {
    let ws = c.workspace()?;
    c.write(|tx| {
        let v = in_workspace(tx, ws, id)?;
        if clear_channel::eligible(&v) {
            return Err(clear_channel::changed());
        }
        if v.kind != ConversationKind::Direct
            || v.parent_id.is_some()
            || v.channel_id.is_some()
            || v.about.is_some()
            || crate::queue::openai::private_chat(tx, id)?
        {
            return Err(Error::invalid("Choose a one-to-one conversation to clear."));
        }
        message_sides::remove_for(tx, ws, id, None)?;
        tx.execute("DELETE FROM queued_messages WHERE conversation_id=?", [id])?;
        discard_history(tx, &v, "The conversation was cleared.", false)?;
        erase_transcript(tx, ws, id, json!({}))
    })
}

fn erase_transcript(tx: &Tx, ws: &str, id: &str, event: serde_json::Value) -> Result<()> {
    tx.execute("DELETE FROM messages WHERE conversation_id=?", [id])?;
    tx.execute("DELETE FROM runs WHERE conversation_id=?", [id])?;
    tx.execute("DELETE FROM conversation_reads WHERE conversation_id=?", [id])?;
    tx.execute(
        "UPDATE conversations SET summary=NULL,summary_upto=0,learned_upto=0,read_upto=0,last_at=?2,updated_at=?2 WHERE id=?1",
        params![id, tx.now],
    )?;
    tx.emit(NewEvent::new(ws, "conversations", "cleared", id, event))?;
    tx.emit(NewEvent::new(ws, "messages", "cleared", id, json!({"conversation_id": id})))?;
    Ok(())
}
/// Give it a title from the first thing said, once.
pub fn title_from(tx: &Tx, id: &str, text: &str) -> Result<()> {
    tx.execute("UPDATE conversations SET title=? WHERE id=? AND title=''", params![brief(text, 60), id])?;
    Ok(())
}
/// Writing in an archived conversation brings it back.
pub fn reopen(tx: &Tx, c: &Conversation) -> Result<()> {
    crate::skill::session::check_chat(
        &c.origin,
        c.state == ConversationState::Archived,
        tx.actor() == "owner",
    )?;
    if c.state == ConversationState::Archived {
        if c.channel_id.is_some() {
            return Err(Error::conflict("Restore the team chat and discussion before writing."));
        }
        tx.advance::<ConversationMachine>(&c.id, ConversationEvent::Restore, Some("New message"))?;
        routine::restored(tx, &c.id)?;
        channel::restore(tx, c)?;
    }
    Ok(())
}

fn set(c: &Ctx, id: &str, e: ConversationEvent) -> Result<Conversation> {
    let ws = c.workspace()?.to_string();
    c.write(|tx| {
        let chat = in_workspace(tx, &ws, id)?;
        if crate::skill::session::tagged(&chat.origin) {
            return Err(Error::invalid("Manage this teaching session from the agent's skills."));
        }
        if chat.channel_state == Some(ConversationState::Archived) {
            return Err(Error::conflict("Restore the team chat and discussion before writing."));
        }
        tx.advance::<ConversationMachine>(id, e, None)?;
        match e {
            ConversationEvent::Archive => {
                room_digest::release(tx, &ws, id, None)?;
                channel::archive(tx, &chat)?;
                crate::run::stop_conversation(tx, id, "The conversation was archived.")?;
                if c.actor == chausar_kernel::Actor::Owner {
                    crate::learn::archived(tx, &ws, id)?;
                }
            }
            ConversationEvent::Restore => {
                channel::restore(tx, &chat)?;
                routine::restored(tx, id)?;
                crate::run::next(tx, id)?;
            }
            ConversationEvent::Resume => crate::run::next(tx, id)?,
            ConversationEvent::Pause => crate::compact::deferred::stop(tx, id)?,
        }
        get_projected(tx, id, reader(c, tx)?.as_ref(), message::human_reader(&c.actor))
    })
}

#[derive(Deserialize, JsonSchema)]
struct TeamChatLookup {
    team_id: String,
    personal: bool,
}

#[derive(Serialize, JsonSchema)]
struct TeamChat {
    id: Option<String>,
    archived: bool,
    ambiguous: bool,
}

/// A setup may be resumed after a crash, including a workspace created
/// by an older setup. Do not guess from titles or a partial recent list.
fn starter(db: &Connection, ws: &str, input: TeamChatLookup) -> Result<TeamChat> {
    let kind = if input.personal { "direct" } else { "group" };
    let mut query = db.prepare(
        "SELECT id,state,origin=?1 FROM conversations WHERE workspace_id=?2
        AND kind=?3 AND parent_id IS NULL AND origin GLOB 'team-setup:?*'
        ORDER BY origin=?1 DESC,created_at,id LIMIT 2",
    )?;
    let mut rows = query.query(params![format!("team-setup:{}", input.team_id), ws, kind])?;
    let Some(first) = rows.next()? else {
        return Ok(TeamChat { id: None, archived: false, ambiguous: false });
    };
    let id = first.get(0)?;
    let archived = first.get::<_, String>(1)? == "archived";
    let exact: bool = first.get(2)?;
    if let Some(second) = rows.next()?
        && second.get::<_, bool>(2)? == exact
    {
        return Ok(TeamChat { id: None, archived: false, ambiguous: true });
    }
    Ok(TeamChat { id: Some(id), archived, ambiguous: false })
}

pub(crate) fn register(s: &mut Setup) {
    alert_pause::register(s);
    products::register(s);
    s.machine::<ConversationMachine>();
    channel::register(s);
    channel_members::register(s);
    channel_memory::register(s);
    folders::register(s);
    folder_access::register(s);
    import::register(s);
    message_sides::register(s);
    reads::register(s);
    removal::register(s);
    room_digest::register(s);
    routine::register(s);
    clear_channel::register(s);
    new_chat::register(s);
    let o = &mut s.ops;
    o.add(
        Op::read("conversations.team_chat", "Find this workspace’s team chat").ui_only(),
        |c: Ctx, i: TeamChatLookup| async move {
            let ws = c.workspace()?;
            c.read(|db| starter(db, ws, i))
        },
    );
    o.add(
        Op::write("conversations.create", "Start a conversation")
            .describe("Open a conversation with one agent or a group. Nothing is sent until messages.send."),
        |c: Ctx, i: ConversationCreate| async move {
            let ws = c.workspace()?.to_string();
            if i.members.is_some() {
                return c.write(|tx| channel_members::create(&c, tx, i));
            }
            if i.purpose.is_some() || i.picture.is_some() {
                channel::settings_owner(&c)?;
            }
            c.write(|tx| create(tx, &ws, i))
        },
    );
    o.add(
        Op::read("conversations.list", "List conversations")
            .describe("Recent conversations, newest first, pinned on top."),
        |c: Ctx, i: ConversationsList| async move { list::read(&c, i) },
    );
    o.add(Op::read("conversations.get", "Look at one conversation"), |c: Ctx, i: ById| async move {
        let ws = c.workspace()?.to_string();
        let scope = c.k.agent_scope(&c.actor, Some(&ws))?;
        c.read(|db| {
            let reader = reader(&c, db)?;
            let human = message::human_reader(&c.actor);
            let mut chat = get_projected(db, &i.id, reader.as_ref(), human)?;
            if chat.workspace_id != ws {
                return Err(Error::not_found("conversation", &i.id));
            }
            if human {
                alert_pause::project(db, &mut chat, reader.as_ref().map(|r| r.cursor.as_str()))?;
                chat.selected_member = channel_members::selected(&c, db, &chat)?;
            }
            if let Some(scope) = scope {
                chat.agent_access = Some(match crate::access::conversation(db, &i.id)? {
                    Some(Tie::Agents(agents)) => scope.least(&agents),
                    _ => AgentLevel::None,
                });
            }
            Ok(chat)
        })
    });
    o.add(
        Op::write("conversations.update", "Change a conversation"),
        |c: Ctx, i: ConversationUpdate| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                let old = in_workspace(tx, &ws, &i.id)?;
                if old.origin.starts_with(crate::queue::openai::member::PREFIX) {
                    crate::queue::openai::member::audience(&c, tx, &old)?;
                    if let Some(title) = &i.title {
                        crate::queue::openai::member::check_title(title)?;
                    }
                }
                if (i.agent_ids.as_ref().is_some_and(|ids| ids != &old.agent_ids) || i.about.is_some())
                    && (crate::skill::session::tagged(&old.origin)
                        || crate::queue::openai::private_chat(tx, &i.id)?)
                {
                    return Err(chausar_kernel::people::nothing_here());
                }
                if old.channel_id.is_some() && (i.agent_ids.is_some() || i.about.is_some()) {
                    return Err(Error::invalid("Change the team in the main chat."));
                }
                if i.expected_agents.as_ref().is_some_and(|seen| *seen != old.agent_ids) {
                    return Err(Error::conflict("The team or chat changed. Review it before posting."));
                }
                let group_changed = old.kind == ConversationKind::Group
                    && i.agent_ids.as_ref().is_some_and(|ids| ids != &old.agent_ids);
                // A direct session may know a private tool result absent from the transcript.
                let audience_changed = group_changed
                    || old.kind == ConversationKind::Direct
                        && (i.agent_ids.as_ref().is_some_and(|ids| ids != &old.agent_ids)
                            || old.about.is_none() && i.about.is_some());
                if let Some(ids) = &i.agent_ids {
                    if ids.is_empty() || ids.len() > 12 {
                        return Err(Error::invalid("A conversation needs between 1 and 12 agents."));
                    }
                    for a in ids {
                        agent::in_workspace(tx, &ws, a)?;
                    }
                    if group_changed {
                        channel::writer(tx, &c, &ws)?;
                        if c.actor.agent_id().is_some() || c.actor.workflow_id().is_some() {
                            return Err(Error::invalid("Change the team in the main chat."));
                        }
                    }
                    if ids != &old.agent_ids {
                        seat(tx, &i.id, ids)?;
                    }
                    if group_changed {
                        channel::roster_changed(tx, &old, ids)?;
                    }
                    if ids.len() > 1 && old.kind == ConversationKind::Direct {
                        tx.execute("UPDATE conversations SET kind='group' WHERE id=?", [&i.id])?;
                    }
                }
                let about = i.about.or(old.about).map(|a| serde_json::to_string(&a)).transpose()?;
                tx.execute(
                    "UPDATE conversations SET title=?, pinned=?, about=?, updated_at=? WHERE id=?",
                    params![
                        i.title.map_or(old.title, |t| brief(&t, 120)),
                        i.pinned.unwrap_or(old.pinned),
                        about,
                        tx.now,
                        i.id
                    ],
                )?;
                let data = if audience_changed {
                    message::forget_sessions(tx, &i.id, 0)?;
                    json!({"audience_changed":true})
                } else {
                    json!({})
                };
                tx.emit(NewEvent::new(&ws, "conversations", "updated", &i.id, data))?;
                get_projected(tx, &i.id, reader(&c, tx)?.as_ref(), message::human_reader(&c.actor))
            })
        },
    );
    o.add(
        Op::write("conversations.branch", "Branch a conversation")
            .describe("Copy a conversation up to a message and carry on separately from there."),
        |c: Ctx, i: ConversationBranch| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| branch(tx, &ws, i, reader(&c, tx)?.as_ref(), message::human_reader(&c.actor)))
        },
    );
    for (name, title, event) in [
        ("conversations.pause", "Pause a conversation", ConversationEvent::Pause),
        ("conversations.resume", "Resume a conversation", ConversationEvent::Resume),
        ("conversations.archive", "Archive a conversation", ConversationEvent::Archive),
        ("conversations.restore", "Bring back a conversation", ConversationEvent::Restore),
    ] {
        o.add(Op::write(name, title), move |c: Ctx, i: ById| async move { set(&c, &i.id, event) });
    }
    o.add(
        Op::write("conversations.reset_context", "Start fresh in a conversation")
            .ui_only()
            .for_team()
            .describe(RESET_DESCRIPTION),
        |c: Ctx, i: ById| async move {
            reset_context(&c, &i.id)?;
            Ok(DONE)
        },
    );
    o.add(
        Op::new(Effect::Delete, "conversations.clear", "Clear a conversation")
            .ui_only()
            .owner_only()
            .describe("Remove this chat's transcript. A team channel requires a review of its history and audience."),
        |c: Ctx, i: clear_channel::ConversationClear| async move {
            clear_channel::owner(&c)?;
            if let Some(revision) = i.revision {
                clear_channel::clear(&c, &i.id, &revision)?;
            } else {
                clear_history(&c, &i.id)?;
            }
            Ok(DONE)
        },
    );
    o.add(
        Op::new(Effect::Delete, "conversations.remove", "Delete a conversation")
            .describe("Delete a conversation and everything said in it.")
            .shows_or(|c: Ctx, v: serde_json::Value| async move {
                crate::gone::conversation_shown(&c, v["id"].as_str().unwrap_or_default())
            }),
        |c: Ctx, i: removal::RemoveConversation| async move {
            let ws = c.workspace()?.to_string();
            let agreed = c.agreed()?;
            c.write(|tx| {
                in_workspace(tx, &ws, &i.id)?;
                if let Some(reviewed) = &i.reviewed
                    && removal::review(tx, &ws, &i.id)?.revision != *reviewed
                {
                    return Err(Error::conflict("The chat changed. Review it again before deleting."));
                }
                if !channel::children(tx, &ws, &i.id)?.is_empty() {
                    return Err(Error::conflict("Remove the discussions before deleting this team chat."));
                }
                // Exactly what the owner's yes named goes, or nothing.
                chausar_kernel::shown::hold_to_all(
                    agreed.as_ref(),
                    crate::gone::GONE,
                    &crate::gone::conversation_gone(tx, &i.id)?,
                )?;
                remove(tx, &i.id)?;
                Ok(DONE)
            })
        },
    );
}
