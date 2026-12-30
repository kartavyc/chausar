//! Sending a message: start work, steer the work in progress, or wait in a queue the owner can edit.

use crate::agent;
use crate::agent::first_task;
use crate::conversation::{self, Conversation, ConversationKind, ConversationState};
use crate::hand::{self, Hand};
use crate::message::quotes::{self, MessageQuote};
use crate::message::{self, MessageState, NewMessage};
use crate::run::flow::{self, NewRun};
use crate::run::live::Live;
use crate::run::waits::{self, WaitKind, kind};
use crate::run::{self, Run, RunKind, RunState};
use crate::types::*;
use chausar_kernel::tool_choice::RequestedTool;
use chausar_kernel::{Actor, Code, Ctx, Error, Ms, NewEvent, Result, Tx, enum_col, json_col, new_id};
use rusqlite::{Connection, OptionalExtension, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

pub(crate) mod browser_excerpt;
pub(crate) mod browser_tab;
pub(crate) mod channel_routing;
pub(crate) mod channel_work;
pub(crate) mod computer;
pub(crate) mod correction;
mod delivery;
mod handoff;
pub(crate) mod openai;
mod ops;
pub(crate) mod owner_origin;
mod program;
pub(crate) mod request;
mod route;
mod skills;
pub(crate) mod spoken;
mod steering;
pub(crate) mod voice;
pub(crate) use handoff::pass_floor;
pub(crate) use ops::register;
pub use ops::{QueueEdit, QueueOf, QueueReorder, QueueSnapshot};

const WAIT_BY_CHOICE: &str = "You asked for it to wait.";

chausar_kernel::machine! {
    /// A message waiting for its turn.
    QueueMachine: "queued message" on "queued_messages";
    states QueueState {
        Waiting = "waiting" ("Waiting for its turn."),
        Held = "held" ("Held while you edit it."),
        AfterStop = "after_stop" ("Waiting for you to send it again after Stop."),
        Sent = "sent" final ("Delivered."),
        Cancelled = "cancelled" final ("Taken out of the queue."),
    }
    events QueueEvent { Hold = "hold", Release = "release", Deliver = "deliver", Cancel = "cancel", Stop = "stop", Continue = "continue" }
    Waiting: Hold => Held, Deliver => Sent, Cancel => Cancelled, Stop => AfterStop;
    Held: Release => Waiting, Cancel => Cancelled, Stop => AfterStop;
    AfterStop: Continue => Waiting, Cancel => Cancelled;
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SendMode {
    /// Start if idle. Otherwise join only when both the server and recipient allow it by default.
    #[default]
    Auto,
    /// Join the work in progress.
    Steer,
    /// Wait until the work in progress has ended.
    Queue,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct MessageSend {
    /// Reuse a UUID for an identical plain direct message retry. Required with checked passages.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Ordered team seen while composing. A different lead is a different destination.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_agents: Option<Vec<String>>,
    pub conversation_id: String,
    pub text: String,
    /// Text reviewed by the person in the browser side panel. Always treated as outside data.
    pub page_excerpt: Option<String>,
    /// One live tab explicitly selected by the owner for the named agent in this chat.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser_tab: Option<String>,
    /// File ids.
    pub files: Vec<String>,
    /// Revisions in the same order as files. Older callers bind the current ones on send.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expect_files: Option<Vec<AttachmentRevision>>,
    pub mode: Option<SendMode>,
    pub reply_to: Option<String>,
    /// Checked passages, in the order chosen by the writer.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub quotes: Vec<MessageQuote>,
    /// Skills to use for this message.
    pub skills: Vec<String>,
    /// Exact revision ids in the order of skills. Older callers bind the current versions on send.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expect_skills: Option<Vec<String>>,
    /// An owner-selected tool, bound to this account, definition and agent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requested_tool: Option<RequestedTool>,
    /// Agents it is for. Leave empty to go by @names in the text.
    pub to: Vec<String>,
    /// Said during a live voice call. Each such message can start one background task at most.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub spoken: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    Started,
    /// Joined the work in progress.
    Steered,
    Queued,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MessageSent {
    pub message_id: String,
    /// Missing while the message waits in the queue.
    pub run_id: Option<String>,
    pub delivery: Delivery,
    /// Why it waits, when it does.
    pub reason: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct QueuedMessage {
    pub sender: Sender,
    /// Becomes the message's id when it is delivered, except for handoffs with an existing message.
    pub id: String,
    pub conversation_id: String,
    pub text: String,
    pub files: Vec<Part>,
    pub skills: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_tool: Option<RequestedTool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff_to: Option<Vec<String>>,
    #[serde(skip)]
    expect_skills: Option<Vec<String>>,
    pub reply_to: Option<String>,
    pub state: QueueState,
    pub reason: String,
    pub created_at: Ms,
    #[serde(skip)]
    actor: Option<Actor>,
    #[serde(skip)]
    owner_devices: Option<Vec<String>>,
    #[serde(skip)]
    to: Vec<String>,
    #[serde(skip)]
    follow_up: Option<String>,
    #[serde(skip)]
    spoken: bool,
}

#[derive(Serialize, Deserialize)]
struct QueuedSender(
    Option<Actor>,
    Vec<String>,
    // Always written, so that what follows keeps its place.
    #[serde(default)] Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] bool,
);

fn load(r: &Row) -> rusqlite::Result<QueuedMessage> {
    let QueuedSender(actor, to, follow_up, spoken) = json_col(r, "sender")?;
    let actor = actor.ok_or(rusqlite::Error::InvalidQuery)?;
    let (skills, expect_skills, requested_tool) = json_col::<skills::Saved>(r, "skills")?.parts();
    let reason: String = r.get("reason")?;
    Ok(QueuedMessage {
        id: r.get("id")?,
        conversation_id: r.get("conversation_id")?,
        text: r.get("text")?,
        files: json_col(r, "files")?,
        skills,
        expect_skills,
        requested_tool,
        handoff_to: (reason == handoff::LIMIT).then(|| to.clone()),
        reply_to: r.get("reply_to")?,
        state: enum_col(r, "state")?,
        reason,
        created_at: r.get("created_at")?,
        sender: Sender::of(&actor),
        actor: Some(actor),
        owner_devices: json_col(r, "owner_devices")?,
        to,
        follow_up,
        spoken,
    })
}
fn list(c: &Connection, conversation: &str) -> Result<Vec<QueuedMessage>> {
    let mut q = c.prepare_cached(
        "SELECT q.*, coalesce(o.devices,'null') AS owner_devices FROM queued_messages q
         LEFT JOIN channel_owner_origins o ON o.queue_id=q.id
         WHERE q.conversation_id=? AND q.state IN ('waiting','held','after_stop') ORDER BY q.position, q.created_at",
    )?;
    Ok(q.query_map([conversation], load)?.collect::<rusqlite::Result<_>>()?)
}
fn item(c: &Connection, ws: &str, id: &str) -> Result<QueuedMessage> {
    let q = c
        .query_row(
            "SELECT q.*, coalesce(o.devices,'null') AS owner_devices FROM queued_messages q
             LEFT JOIN channel_owner_origins o ON o.queue_id=q.id WHERE q.id=? AND q.workspace_id=?",
            [id, ws],
            load,
        )
        .optional()?
        .ok_or_else(|| Error::not_found("queued message", id))?;
    if q.reason == correction::PENDING {
        return Err(Error::conflict("This message changed or is on hold. Check the queue again."));
    }
    if matches!(q.state, QueueState::Sent | QueueState::Cancelled) {
        return Err(Error::new(Code::NotAllowedNow, "That message is no longer waiting.")
            .recovery("It was already delivered or taken out."));
    }
    Ok(q)
}

/// Look up attached files with the files module, so the message keeps their real names and sizes.
async fn attach(c: &Ctx, ids: &[String], expected: Option<&[AttachmentRevision]>) -> Result<Vec<Part>> {
    if ids.len() > 20 {
        return Err(Error::invalid("Attach up to 20 files at a time."));
    }
    if expected.is_some_and(|e| e.iter().map(|file| &file.id).ne(ids)) {
        return Err(Error::invalid("The attachments do not match the files you selected."));
    }
    let ws = c.workspace()?;
    let mut out = vec![];
    for (index, id) in ids.iter().enumerate() {
        let f = c.call("files.get", json!({ "id": id })).await?;
        let revision = AttachmentRevision::current(&f, ws, id)
            .filter(|r| expected.is_none_or(|e| &e[index] == r))
            .ok_or_else(|| Error::conflict("An attachment changed. Check the file and attach it again."))?;
        out.push(Part::File {
            excluded_at: None,
            file_id: id.clone(),
            version: Some(revision.version),
            sha256: Some(revision.sha256),
            name: f["name"].as_str().unwrap_or("file").into(),
            mime: f["mime"].as_str().unwrap_or("application/octet-stream").into(),
            size: f["size"].as_u64().unwrap_or(0),
        });
    }
    Ok(out)
}

/// Agents named with @ in the text, in the order they are named. `@everyone` is all of them.
pub fn mentions(text: &str, team: &[(String, String)]) -> Vec<String> {
    let lower = chausar_kernel::quotation::blocks(text)
        .into_iter()
        .filter(|b| !b.quoted)
        .map(|b| b.text)
        .collect::<Vec<_>>()
        .join("\n")
        .to_lowercase();
    let mut by_length: Vec<&(String, String)> = team.iter().collect();
    by_length.sort_by_key(|(_, n)| std::cmp::Reverse(n.len()));
    let mut out: Vec<String> = vec![];
    for (at, _) in lower.match_indices('@') {
        // An address such as a@b.in is not a mention.
        if lower[..at].chars().next_back().is_some_and(char::is_alphanumeric) {
            continue;
        }
        let rest = &lower[at + 1..];
        let ends = |n: &str| {
            rest.strip_prefix(n).is_some_and(|r| !r.chars().next().is_some_and(char::is_alphanumeric))
        };
        if ends("everyone") || ends("all") {
            for (id, _) in team {
                if !out.contains(id) {
                    out.push(id.clone());
                }
            }
        } else if let Some((id, _)) = by_length.iter().find(|(_, n)| ends(&n.to_lowercase()))
            && !out.contains(id)
        {
            out.push(id.clone());
        }
    }
    out
}
// Explicit recipients are all-or-nothing, even after a long pause. Never interpret a
// missing recipient as an invitation to choose from the words or the rest of the team.
fn available(tx: &Connection, c: &Conversation, to: &[String], sender: Option<&str>) -> Result<bool> {
    if to.len() > c.agent_ids.len()
        || (c.kind == ConversationKind::Group
            && sender.is_some_and(|id| !c.agent_ids.iter().any(|a| a == id)))
    {
        return Ok(false);
    }
    for (n, id) in to.iter().enumerate() {
        if Some(id.as_str()) == sender
            || !c.agent_ids.contains(id)
            || to[..n].contains(id)
            || !tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM agents WHERE id=?1 AND workspace_id=?2 AND state='active')",
                params![id, c.workspace_id],
                |r| r.get::<_, bool>(0),
            )?
        {
            return Ok(false);
        }
    }
    Ok(true)
}

fn check_recipient(tx: &Connection, c: &Conversation, to: &[String], sender: Option<&str>) -> Result<()> {
    if !available(tx, c, to, sender)? {
        return Err(Error::conflict("The agent for this message changed. Check the chat again."));
    }
    Ok(())
}

// Quoting a former teammate cannot silently turn the reply into a new
// request for the lead. A removed quote must not block the entire queue.
fn reply_available(tx: &Connection, c: &Conversation, reply: Option<&str>) -> Result<bool> {
    let Some(id) = reply.filter(|_| c.kind == ConversationKind::Group) else { return Ok(true) };
    Ok(tx
        .prepare_cached(
            "SELECT 1 FROM messages m WHERE m.id=? AND m.conversation_id=? AND m.workspace_id=?
          AND (m.agent_id IS NULL OR EXISTS(SELECT 1 FROM conversation_agents a
              WHERE a.conversation_id=? AND a.agent_id=m.agent_id))",
        )?
        .exists(params![id, c.id, c.workspace_id, c.channel_id.as_ref().unwrap_or(&c.id)])?)
}

/// Who answers: those named, else whoever is being replied to, else the first eligible agent.
fn speakers(
    tx: &Connection,
    c: &Conversation,
    text: &str,
    to: &[String],
    reply_to: Option<&str>,
    but: Option<&str>,
) -> Result<Vec<String>> {
    if !available(tx, c, &[], but)? || !reply_available(tx, c, reply_to)? {
        return Err(Error::conflict("The agent for this message changed. Check the chat again."));
    }
    if !to.is_empty() {
        check_recipient(tx, c, to, but)?;
        return Ok(to.to_vec());
    }
    let mut out = mentioned(tx, c, text)?;
    if out.is_empty()
        && let Some(m) = reply_to.and_then(|id| message::get(tx, id).ok())
        && let Some(a) = m.sender.agent_id()
        && c.agent_ids.iter().any(|x| x == a)
    {
        out.push(a.to_string());
    }
    out.retain(|a| Some(a.as_str()) != but);
    if c.kind == ConversationKind::Group && but.is_none() {
        if out.is_empty() {
            for id in &c.agent_ids {
                if available(tx, c, std::slice::from_ref(id), None)? {
                    out.push(id.clone());
                    break;
                }
            }
        } else {
            let mut eligible = Vec::new();
            for id in out {
                if available(tx, c, std::slice::from_ref(&id), None)? {
                    eligible.push(id);
                }
            }
            if eligible.is_empty() {
                return Err(Error::conflict("The agent for this message changed. Check the chat again."));
            }
            out = eligible;
        }
    } else if out.is_empty() {
        out.extend(c.agent_ids.iter().find(|a| Some(a.as_str()) != but).cloned());
    }
    Ok(out)
}

fn mentioned(tx: &Connection, c: &Conversation, text: &str) -> Result<Vec<String>> {
    Ok(if c.kind == ConversationKind::Group && text.contains('@') {
        let mut team = vec![];
        for id in &c.agent_ids {
            team.push((id.clone(), agent::get(tx, id)?.name));
        }
        mentions(text, &team)
    } else {
        vec![]
    })
}
fn open_run(c: &Connection, conversation: &str, agent: &str) -> Result<Option<Run>> {
    // A one-off AI was chosen only for the interrupted reply. Even while it
    // waits for quota, later messages belong to the chat's usual route.
    let f = format!(
        "conversation_id=?1 AND agent_id=?2 AND state IN {} AND choice->>'$.reply_account' IS NULL
         ORDER BY created_at LIMIT 1",
        run::OPEN
    );
    Ok(run::many(c, &f, params![conversation, agent])?.into_iter().next())
}

fn recipient_run(tx: &Tx, chat: &Conversation, m: &QueuedMessage, agent: &str) -> Result<Option<Run>> {
    let Some(id) = &m.follow_up else { return open_run(tx, &chat.id, agent) };
    Ok(run::many(
        tx,
        &format!("id=? AND workspace_id=? AND conversation_id=? AND agent_id=? AND state IN {}", run::OPEN),
        params![id, chat.workspace_id, chat.id, agent],
    )?
    .pop())
}

/// Automatic delivery, including older clients' default "steer", must not
/// redirect another person's task. An explicit join is a separate, run-
/// and turn-bound request from the author of an already queued message.
fn follows_request(actor: &Actor, run: &Run) -> bool {
    if run.reply_account.is_some() {
        return false;
    }
    match (actor, &run.actor) {
        (Actor::Person { device_id: a, .. }, Actor::Person { device_id: b, .. }) => a == b,
        (Actor::Owner, Actor::Person { .. }) | (Actor::Person { .. }, Actor::Owner) => false,
        _ => true,
    }
}

fn put_request(tx: &Tx, c: &Conversation, m: &QueuedMessage, sender: &Sender) -> Result<()> {
    let mut parts = vec![];
    if !m.text.is_empty() {
        parts.push(Part::text(m.text.clone()));
    }
    parts.extend(m.files.iter().cloned());
    message::insert(
        tx,
        NewMessage {
            id: Some(m.id.clone()),
            reply_to: m.reply_to.clone(),
            ..NewMessage::new(&c.workspace_id, &c.id, sender, parts)
        },
    )?;
    owner_origin::save_message(tx, &m.id, m.owner_devices.as_deref())?;
    if let Some(pin) = &m.requested_tool {
        request::remember(tx, &m.id, pin)?;
    } else if m.spoken {
        spoken::mark(tx, &m.id)?;
    }
    conversation::title_from(tx, &c.id, &m.text)
}

/// Put a message in the transcript and give it to whoever should answer.
fn deliver(
    tx: &Tx,
    c: &Conversation,
    m: &QueuedMessage,
    tools: Option<Vec<String>>,
) -> Result<Option<String>> {
    request::check(tx, c, m)?;
    let actor = m.actor.clone().unwrap_or(Actor::Owner);
    let sender = Sender::of(&actor);
    put_request(tx, c, m, &sender)?;
    let mut first = None;
    let hand = Hand::of(tx, &actor)?.here(tx, &c.workspace_id)?;
    crate::access::check_chat(tx, &c.workspace_id, &hand.people(), &c.id)?;
    for a in speakers(tx, c, &m.text, &m.to, m.reply_to.as_deref(), sender.agent_id())? {
        let id = match recipient_run(tx, c, m, &a)? {
            // It is waiting for something else; what was just said may be what it needs. Someone who
            // may do less than that work does not join it: what they ask is work of its own.
            Some(r)
                if tools.is_none()
                    && m.requested_tool.is_none()
                    && (matches!(r.state, RunState::Waiting | RunState::Blocked)
                        || (r.state == RunState::Queued && m.follow_up.is_some()))
                    && follows_request(&actor, &r)
                    && !hand.is_below(&r) =>
            {
                if sender == Sender::Owner {
                    waits::drop_all(tx, &r.id, &[WaitKind::Owner])?;
                }
                hand::join(tx, &r, &actor)?;
                waits::tell(tx, &r.id, kind::MESSAGE, Some(&m.id), &m.text)?;
                for s in &m.skills {
                    let (key, words) = crate::skill::request(tx, &c.workspace_id, s, &sender)?;
                    waits::tell(tx, &r.id, kind::NEWS, Some(&key), &words)?;
                }
                r.id
            }
            _ => {
                let mut n = NewRun::new(&c.id, &a, RunKind::Chat, &m.text, &actor).input(
                    kind::MESSAGE,
                    Some(m.id.clone()),
                    m.text.clone(),
                );
                if c.kind == ConversationKind::Group {
                    n.channel_request_id = Some(m.id.clone());
                }
                n.tools = tools.clone();
                for s in &m.skills {
                    let (key, words) = crate::skill::request(tx, &c.workspace_id, s, &sender)?;
                    n = n.input(kind::NEWS, Some(key), words);
                }
                flow::start(tx, &c.workspace_id, request::input(n, m.requested_tool.as_ref())?)?
            }
        };
        first.get_or_insert(id);
    }
    Ok(first)
}
/// Preserve pending instructions at Stop, including an edit in another window. A
/// late save or dismissal of that editor must not re-enable the original message.
pub(crate) fn after_stop(tx: &Tx, ws: &str, conversation: &str) -> Result<()> {
    crate::compact::deferred::stop(tx, conversation)?;
    let mut changed_any = false;
    for m in list(tx, conversation)? {
        if m.state != QueueState::AfterStop {
            tx.advance::<QueueMachine>(&m.id, QueueEvent::Stop, None)?;
            changed_any = true;
        }
    }
    if changed_any {
        changed(tx, ws, conversation)?;
    }
    Ok(())
}

fn requesters(db: &Connection, m: &QueuedMessage) -> Result<Vec<String>> {
    match (&m.sender, &m.actor) {
        (Sender::Person { device_id }, _) => Ok(vec![device_id.clone()]),
        (_, Some(actor)) => Ok(Hand::of(db, actor)?.people()),
        _ => Ok(vec![]),
    }
}

fn unavailable_reason(
    db: &Connection,
    c: &Conversation,
    m: &QueuedMessage,
    tool_unavailable: impl FnOnce() -> bool,
) -> Result<Option<&'static str>> {
    Ok(
        if !available(db, c, &m.to, m.sender.agent_id())?
            || !reply_available(db, c, m.reply_to.as_deref())?
            || !channel_routing::follow_up::still_current(db, c, m)?
        {
            Some("recipient_unavailable")
        } else if skills::unavailable(db, c, m)? {
            Some("skill_unavailable")
        } else if tool_unavailable() {
            Some("tool_unavailable")
        } else if m.text.is_empty() && quotes::held_without_content(db, c, &m.files)? {
            Some("quote_unavailable")
        } else {
            None
        },
    )
}

/// Deliver the next queued message. Skip stopped messages but still respect edit ordering.
pub fn deliver_next(tx: &Tx, c: &Conversation) -> Result<bool> {
    for m in list(tx, &c.id)? {
        // A paused conversation or editor can outlive the device, its workspace grant or
        // its ability to write. Retire the stale item instead of blocking everyone behind it.
        // The same goes for a chat the owner no longer lets them write in.
        let gone = match &m.sender {
            Sender::Person { device_id } => !tx.member_can_write(device_id, &c.workspace_id)?,
            _ => false,
        };
        let people = requesters(tx, &m)?;
        if gone || !crate::access::may_write(tx, &c.workspace_id, &people, &c.id)? {
            tx.advance::<QueueMachine>(&m.id, QueueEvent::Cancel, None)?;
            changed(tx, &c.workspace_id, &c.id)?;
            continue;
        }
        match m.state {
            QueueState::AfterStop => continue,
            QueueState::Waiting => {
                if m.reason == handoff::LIMIT {
                    if handoff::check_held(tx, c, &m)? {
                        handoff::continue_held(tx, c, &m)?;
                        tx.advance::<QueueMachine>(&m.id, QueueEvent::Deliver, None)?;
                        changed(tx, &c.workspace_id, &c.id)?;
                        return Ok(true);
                    }
                    tx.advance::<QueueMachine>(&m.id, QueueEvent::Stop, None)?;
                    changed(tx, &c.workspace_id, &c.id)?;
                    continue;
                }
                let reason = unavailable_reason(tx, c, &m, || request::check(tx, c, &m).is_err())?;
                if let Some(reason) = reason {
                    tx.advance::<QueueMachine>(&m.id, QueueEvent::Stop, None)?;
                    tx.execute("UPDATE queued_messages SET reason=? WHERE id=?", [reason, m.id.as_str()])?;
                    changed(tx, &c.workspace_id, &c.id)?;
                    continue;
                }
                if let Some(hold) = program::hold(tx, c, &m)? {
                    program::wait(tx, c, &hold)?;
                    return Ok(false);
                }
                if conversation::limits::channel(c).is_some() {
                    if m.reason == WAIT_BY_CHOICE
                        && c.active.iter().any(|r| matches!(r.state, RunState::Working | RunState::Checking))
                    {
                        return Ok(false);
                    }
                    let to = speakers(tx, c, &m.text, &m.to, m.reply_to.as_deref(), m.sender.agent_id())?;
                    for agent in to {
                        if conversation::limits::agent_busy(tx, &c.id, &agent)? {
                            return Ok(false);
                        }
                    }
                }
                tx.advance::<QueueMachine>(&m.id, QueueEvent::Deliver, None)?;
                deliver(tx, c, &m, None)?;
                return Ok(true);
            }
            _ => return Ok(false),
        }
    }
    Ok(false)
}

async fn prepare(c: &Ctx, i: MessageSend) -> Result<QueuedMessage> {
    let text = i.text.trim().to_string();
    if text.is_empty() && i.files.is_empty() && i.quotes.is_empty() {
        return Err(Error::invalid("Write something or attach a file."));
    }
    if text.len() > quotes::MAX_MESSAGE {
        return Err(
            Error::invalid("That is too long for one message.").recovery("Attach it as a file instead.")
        );
    }
    let mut files = attach(c, &i.files, i.expect_files.as_deref()).await?;
    if let Some(quote) = i.page_excerpt.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        // A pasted @name on a web page must never route work to another agent.
        if i.to.len() != 1 || quote.chars().count() > 12_256 {
            return Err(Error::invalid("Choose one agent and share a shorter page excerpt."));
        }
        files.push(Part::WebExcerpt { text: quote.to_owned() });
    }
    Ok(QueuedMessage {
        id: new_id("msg"),
        conversation_id: i.conversation_id,
        text,
        files,
        skills: i.skills,
        expect_skills: i.expect_skills,
        requested_tool: i.requested_tool,
        handoff_to: None,
        reply_to: i.reply_to,
        state: QueueState::Waiting,
        reason: String::new(),
        created_at: c.k.now(),
        sender: Sender::of(&c.actor),
        actor: Some(c.actor.clone()),
        owner_devices: owner_origin::authenticated(c),
        to: i.to,
        follow_up: None,
        spoken: i.spoken,
    })
}

pub async fn send(c: &Ctx, i: MessageSend) -> Result<MessageSent> {
    if i.browser_tab.is_some()
        && (owner_origin::authenticated(c).is_none()
            || c.approval().is_some()
            || c.model_request().is_some()
            || i.to.len() != 1
            || i.expected_agents.is_none()
            || c.read(|db| openai::private_chat(db, &i.conversation_id))?)
    {
        return Err(browser_tab::changed());
    }
    if let Some(request) = c.model_request() {
        return openai::send(c, Some(request), i);
    }
    if !i.conversation_id.is_empty() && c.read(|db| openai::private_chat(db, &i.conversation_id))? {
        return openai::send(c, None, i);
    }
    send_to(c, i, None).await
}

// Only runs.steer explicitly names work such as an agent-to-agent relay.
// A chat correction must not implicitly redirect such a request.
pub(crate) async fn send_to(c: &Ctx, i: MessageSend, named_run: Option<&str>) -> Result<MessageSent> {
    send_checked(c, i, named_run, None).await
}

pub(crate) async fn send_checked(
    c: &Ctx,
    i: MessageSend,
    named_run: Option<&str>,
    return_to: Option<&str>,
) -> Result<MessageSent> {
    send_inner(c, i, named_run, return_to, None).await
}

async fn send_inner(
    c: &Ctx,
    i: MessageSend,
    named_run: Option<&str>,
    return_to: Option<&str>,
    voice: Option<voice::Clip>,
) -> Result<MessageSent> {
    let ws = c.workspace()?.to_string();
    quotes::validate(c, &i)?;
    let mut quoted = i.quotes.clone();
    let mode = i.mode.unwrap_or_default();
    let expected = i.expected_agents.clone();
    let browser_tab = i.browser_tab.clone();
    let first_answer = i.request_id.as_deref().filter(|id| id.starts_with(first_task::ANSWER_PREFIX));
    if let Some(id) = first_answer
        && (id.strip_prefix(first_task::ANSWER_PREFIX) != i.reply_to.as_deref()
            || !matches!(c.actor, Actor::Owner | Actor::Person { role: chausar_kernel::Role::Member, .. })
            || c.approval().is_some()
            || expected.is_none()
            || named_run.is_some()
            || return_to.is_some()
            || !i.to.is_empty()
            || !i.files.is_empty()
            || !i.skills.is_empty()
            || !i.quotes.is_empty()
            || i.requested_tool.is_some()
            || i.page_excerpt.is_some()
            || mode != SendMode::Auto)
    {
        return Err(first_task::closed());
    }
    let first_answer = first_answer.map(str::to_owned);
    let admission = channel_routing::automatic::Admission::new(c, &i, named_run, return_to)?;
    let routing = admission.as_ref().filter(|a| a.channel);
    let keyed = i.request_id.is_some() && first_answer.is_none();
    if let Some(routing) = routing
        && keyed
        && let Some(sent) = c.write(|tx| routing.duplicate(c, tx, &i.conversation_id))?
    {
        return Ok(sent);
    }
    let mut m = prepare(c, i).await?;
    let live = c.k.ext::<Live>().ok_or_else(|| Error::internal("agents module is not registered"))?;
    let (mut sent, steer) = c.write(|tx| {
        chausar_kernel::hold::require_running(tx, &ws)?;
        let conv = conversation::in_workspace(tx, &ws, &m.conversation_id)?;
        if openai::private_chat(tx, &conv.id)? {
            return Err(Error::conflict("Wait for the current reply or resume the chat."));
        }
        if conv.kind == ConversationKind::Group || !quoted.is_empty() {
            conversation::channel::writer(tx,c,&ws)?;
        }
        if expected.as_ref().is_some_and(|ids| *ids != conv.agent_ids) {
            return Err(Error::conflict("The agent for this message changed. Check the chat again."));
        }
        let direct = conv.kind == ConversationKind::Direct && keyed;
        let receipt = if direct { admission.as_ref() } else { routing };
        if direct && let Some(receipt) = receipt.filter(|a| a.plain) {
            receipt.check_writer(c, tx, &ws)?;
        }
        if let Some(receipt) = receipt
            && let Some(sent) = receipt.duplicate(c, tx, &conv.id)?
        {
            return Ok((sent, None));
        }
        if let Some(parent) = return_to {
            message::side_result::check_start(tx, &conv, parent)?;
        }
        let people = Hand::of(tx, &c.actor)?.people();
        crate::access::check_chat(tx, &ws, &people, &conv.id)?;
        if let Some(tab) = browser_tab.as_deref() {
            browser_tab::share(c, tx, &conv, &m.to, tab)?;
        }
        // Start with the exact card still open. Unlike an ordinary message, answering it
        // cannot reopen an archived chat or leave an answer waiting in the queue.
        let first_answer = first_answer.as_deref().map(|id| first_task::review(tx, &conv, id)).transpose()?;
        conversation::reopen(tx, &conv)?;
        let conv = conversation::get(tx, &conv.id)?;
        if let Some(r) = &m.reply_to
            && message::get(tx, r)?.conversation_id != conv.id
        {
            return Err(Error::not_found("message", r));
        }
        if let Some(clip) = voice {
            voice::remember(c, tx, &m, clip)?;
        }
        let sender = Sender::of(&c.actor);
        quotes::check(tx, &conv, &quoted)?;
        let attachments = !m.files.is_empty();
        let has_quotes = !quoted.is_empty();
        m.files.extend(quoted.drain(..).map(|mut quote| {
            quote.comment = quote.comment.trim().to_owned();
            Part::MessageQuote { quote }
        }));
        let follow_up = if named_run.is_none() && !has_quotes {
            channel_routing::follow_up::target(tx, &conv, &m, &c.actor, mode)?
        } else {
            None
        };
        if let Some(run) = &follow_up {
            m.to = vec![run.agent_id.clone()];
            m.follow_up = Some(run.id.clone());
        }
        let who = speakers(tx, &conv, &m.text, &m.to, m.reply_to.as_deref(), sender.agent_id())?;
        for id in &who {
            crate::access::check(tx, &ws, &people, id)?;
        }
        // runs.steer read the target before this transaction. A replacement may have
        // taken the floor in the meantime, even for the very same agent.
        if let Some(id) = named_run
            && (who.len() != 1 || open_run(tx, &conv.id, &who[0])?.is_none_or(|r| r.id != id))
        {
            return Err(Error::new(Code::NotAllowedNow, "That work has already ended.")
                .recovery("Send a message instead."));
        }
        if (attachments || !m.skills.is_empty() || m.requested_tool.is_some())
            && crate::access::limited(tx, &ws, &people)?
        {
            return Err(chausar_kernel::people::agents::unavailable());
        }
        skills::bind(tx,&conv,&mut m,&who)?;
        if m.requested_tool.is_some() {
            m.to = who.clone();
            request::check(tx,&conv,&m)?;
        }
        if let Some(routing) = routing
            && let Some(sent) = routing.enqueue(c, tx, &conv, &m, &people)?
        {
            return Ok((sent, None));
        }
        let target = who.first().ok_or_else(|| Error::invalid("There is nobody here to answer.").recovery("Add an agent to this conversation."))?;
        let busy: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM runs WHERE conversation_id=? AND state IN ('queued','working','checking'))",
            [&conv.id],
            |r| r.get(0),
        )?;
        let admit = |sent: MessageSent, push: Option<route::Push>| -> Result<_> {
            if let Some(receipt) = receipt
                && (m.follow_up.is_some() || has_quotes || (direct && receipt.plain))
            {
                receipt.remember(tx, &conv.id, &sent)?;
            }
            Ok((sent, push))
        };
        let queue = |reason: &str| -> Result<(MessageSent, Option<route::Push>)> {
            // A queued mention, reply or implicit lead must not be silently
            // redirected if somebody changes the team during a pause.
            let recipients = if conv.kind == ConversationKind::Group { &who } else { &m.to };
            // Program status is projected at read time. A later pause, edit
            // or changed route must never inherit an obsolete explanation.
            let saved = match reason {
                "program_restart" | "program_review" if mode == SendMode::Queue => WAIT_BY_CHOICE,
                "program_restart" | "program_review" => "Waiting for the work in progress.",
                _ => reason,
            };
            enqueue(tx, &ws, &m, recipients, saved)?;
            flow::next(tx, &conv.id)?;
            admit(MessageSent { message_id: m.id.clone(), run_id: None, delivery: Delivery::Queued, reason: Some(reason.into()) }, None)
        };
        if conv.state == ConversationState::Paused {
            return queue("This conversation is paused.");
        }
        if let Some(hold) = program::hold(tx, &conv, &m)? {
            // An operation requiring a live run must never lose its binding.
            if first_answer.is_some() || return_to.is_some() || named_run.is_some() {
                return Err(Error::conflict("Wait for the current reply or resume the chat."));
            }
            return queue(program::reason(&hold));
        }
        let full = match conversation::limits::channel(&conv) {
            Some(channel) => !conversation::limits::has_room(tx, channel)?,
            None => false,
        };
        let joins_waiting = if let Some(r) = &follow_up
            && mode != SendMode::Queue
            && matches!(r.state, RunState::Queued | RunState::Waiting | RunState::Blocked)
            && m.requested_tool.is_none()
            && follows_request(&c.actor, r)
        {
            !Hand::of(tx, &c.actor)?.here(tx, &ws)?.is_below(r)
        } else {
            false
        };
        if joins_waiting || (!busy && !full && !crate::compact::deferred::takes_floor(tx, &conv.id)?
            && list(tx, &conv.id)?.iter().all(|m| m.state == QueueState::AfterStop)) {
            let run_id = deliver(tx, &conv, &m, None)?;
            if let Some(part) = first_answer {
                let message = m.reply_to.as_deref().ok_or_else(first_task::closed)?;
                first_task::record(tx, &conv, message, part, &m.text, &sender)?;
            }
            if let (Some(parent), Some(run)) = (return_to, &run_id) {
                message::side_result::remember(tx, run, parent)?;
            }
            flow::next(tx, &conv.id)?;
            return admit(MessageSent { message_id: m.id.clone(), run_id, delivery: Delivery::Started, reason: None }, None);
        }
        if first_answer.is_some() {
            return Err(Error::conflict("Wait for the current reply or resume the chat."));
        }
        if mode == SendMode::Queue {
            // The composer also selects Queue to protect another person's work.
            if conv.active.iter().any(|r| {
                r.state == RunState::Working && r.agent_id == *target
                    && r.requested_by.as_ref().is_some_and(|by| by != &sender)
            }) {
                return queue(steering::OTHER);
            }
            return queue(WAIT_BY_CHOICE);
        }
        if !busy && full {
            return queue("Waiting for the work in progress.");
        }
        if mode == SendMode::Auto && (!delivery::read(tx)?.join || !agent::get(tx, target)?.profile.steer) {
            return queue("Waiting for the work in progress.");
        }
        if who.len() != 1 {
            return queue(steering::MULTIPLE);
        }
        let Some(r) = recipient_run(tx, &conv, &m, target)?.filter(|r| r.state == RunState::Working) else {
            return queue(if conv.active.iter().any(|r| r.state == RunState::Working && r.agent_id != *target) {
                steering::RECIPIENT
            } else {
                "Waiting for the work in progress."
            });
        };
        if !follows_request(&c.actor, &r) {
            return queue(steering::OTHER);
        }
        if named_run != Some(r.id.as_str()) && let Some(why) = steering::separate(&r) {
            return queue(why);
        }
        if Hand::of(tx, &c.actor)?.here(tx, &r.workspace_id)?.is_below(&r) {
            return queue(steering::ACCESS);
        }
        if !m.files.is_empty() || !m.skills.is_empty() || m.requested_tool.is_some() {
            return queue(steering::CONTENT);
        }
        if m.follow_up.is_none() && let Some(why) = steering::unavailable(&live, &r) {
            return queue(why);
        }
        // An addressed continuation without a live channel already belongs
        // to this run's next turn. Helper guidance keeps its own scope too.
        let (sent, push) = if r.kind == RunKind::Chat && matches!(c.actor, Actor::Owner | Actor::Person { .. })
            && (m.follow_up.is_none() || live.steerable(&r.id, r.turn))
        {
            enqueue(tx, &ws, &m, &who, correction::PENDING)?;
            route::reserve(tx, &m, &r, &c.actor, true)?
        } else {
            route::prepare(tx, &m, &r, &c.actor)?
        };
        admit(sent, Some(push))
    })?;
    if let Some(push) = steer {
        push.offer(c, &live, &mut sent)?;
    }
    Ok(sent)
}
fn enqueue(tx: &Tx, ws: &str, m: &QueuedMessage, recipients: &[String], reason: &str) -> Result<()> {
    let n: i64 = tx.query_row(
        "SELECT count(*) FROM queued_messages WHERE conversation_id=? AND state IN ('waiting','held','after_stop') AND reason<>?",
        [m.conversation_id.as_str(), handoff::LIMIT],
        |r| r.get(0),
    )?;
    if n >= 50 && reason != handoff::LIMIT {
        return Err(Error::new(Code::NotAllowedNow, "There are already 50 messages waiting here.")
            .recovery("Take some out of the queue first."));
    }
    tx.execute(
        "INSERT INTO queued_messages(id,workspace_id,conversation_id,position,text,files,skills,reply_to,sender,reason,state,created_at,updated_at)
         VALUES(?1,?2,?3,(SELECT coalesce(max(position),0)+1 FROM queued_messages WHERE conversation_id=?3),?4,?5,?6,?7,?8,?9,'waiting',?10,?10)",
        params![m.id, ws, m.conversation_id, m.text, serde_json::to_string(&m.files)?, serde_json::to_string(&skills::Saved::for_queue(m))?, m.reply_to, serde_json::to_string(&QueuedSender(m.actor.clone(), recipients.to_vec(), m.follow_up.clone(), m.spoken))?, reason, tx.now],
    )?;
    owner_origin::save_queue(tx, &m.id, m.owner_devices.as_deref())?;
    changed(tx, ws, &m.conversation_id)
}
fn changed(tx: &Tx, ws: &str, conversation: &str) -> Result<()> {
    tx.emit(NewEvent::new(
        ws,
        "queued_messages",
        "updated",
        conversation,
        json!({ "conversation_id": conversation }),
    ))?;
    Ok(())
}

/// Answer an edited message again, as a new piece of work.
pub fn answer_again(tx: &Tx, ws: &str, actor: &Actor, id: &str) -> Result<()> {
    let m = message::get(tx, id)?;
    let c = conversation::in_workspace(tx, ws, &m.conversation_id)?;
    let text = plain(&m.parts);
    let who = speakers(tx, &c, &text, &[], m.reply_to.as_deref(), None)?;
    if computer::marked(tx, id)? {
        return Err(computer::changed());
    }
    let pin = request::previous(tx, &c, id, actor, &who)?;
    let request_id = (c.kind == ConversationKind::Group).then(|| new_id("req"));
    for a in who {
        let mut n = NewRun::new(&c.id, &a, RunKind::Chat, &text, actor).input(
            kind::MESSAGE,
            Some(id.into()),
            text.clone(),
        );
        n.channel_request_id = request_id.clone();
        flow::start(tx, ws, request::input(n, pin.as_ref())?)?;
    }
    flow::next(tx, &c.id)
}
