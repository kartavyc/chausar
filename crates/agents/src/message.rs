//! Messages and their parts: storage, edits, reactions, search and paging.

use crate::types::*;
use chausar_kernel::{Actor, Error, Ms, NewEvent, Result, Tx, enum_col, json_col, new_id};
use rusqlite::{Connection, OptionalExtension, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

mod branch_quotes;
mod forward;
pub(crate) mod image;
mod ops;
pub(crate) mod quotes;
mod record;
mod remove;
pub(crate) mod side_result;
mod team_post;
pub(crate) use ops::register;
pub use ops::{
    MessageEdit, MessageEditRow, MessageHit, MessagePin, MessageReact, MessagesList, MessagesSearch,
};
pub use quotes::MessageQuote;

chausar_kernel::machine! {
    /// One message from first word to finished.
    MessageMachine: "message" on "messages";
    states MessageState {
        Writing = "writing" ("Being written."),
        Complete = "complete" final ("Finished."),
        Stopped = "stopped" final ("Stopped before it was finished."),
        Failed = "failed" final ("It could not be finished."),
    }
    events MessageEvent { Finish = "finish", Stop = "stop", Fail = "fail" }
    Writing: Finish => Complete, Stop => Stopped, Fail => Failed;
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Reaction {
    pub emoji: String,
    /// `owner` or agent ids.
    pub by: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Message {
    pub id: String,
    /// Position in time. Larger is newer.
    pub seq: i64,
    pub workspace_id: String,
    pub conversation_id: String,
    pub sender: Sender,
    /// Display only on shared chat reads. Never part of the sender's authority.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub historical_author: Option<chausar_server::transfer::HistoricalAuthor>,
    pub state: MessageState,
    pub parts: Vec<Part>,
    pub reply_to: Option<String>,
    pub run_id: Option<String>,
    /// Set on every message an agent wrote.
    pub provenance: Option<Provenance>,
    pub pinned: bool,
    pub reactions: Vec<Reaction>,
    pub edited_at: Option<Ms>,
    pub created_at: Ms,
    pub updated_at: Ms,
}

impl Message {
    pub(crate) fn is_team_post(&self) -> bool {
        self.parts.iter().any(|p| matches!(p, Part::TeamPost { .. }))
    }

    pub(crate) fn for_model(mut self, db: &Connection) -> Result<Self> {
        if let Some(id) = &self.reply_to
            && !db
                .prepare_cached(&format!("SELECT 1 FROM messages WHERE id=? AND NOT {TEAM_POST}"))?
                .exists([id])?
        {
            self.reply_to = None;
        }
        self.parts.retain(|p| {
            !matches!(
                p,
                Part::File { excluded_at: Some(_), .. }
                    | Part::TeamPost { .. }
                    | Part::AutomatedUpdate { .. }
                    | Part::RoomDigest { .. }
            )
                && !matches!(p, Part::Question { id, .. } if id.starts_with(crate::agent::first_task::ANSWER_PREFIX))
        });
        Ok(self)
    }
}

pub(crate) fn human_reader(actor: &Actor) -> bool {
    matches!(actor, Actor::Owner | Actor::Person { .. })
}

pub(crate) const TEAM_POST: &str = "EXISTS (
    SELECT 1 FROM message_parts p WHERE p.message_id=messages.id AND p.body->>'$.type'='team_post')";

pub(crate) fn is_team_post(c: &Connection, id: &str) -> Result<bool> {
    Ok(c.prepare_cached(&format!(
        "SELECT 1 FROM messages WHERE id=?1 AND {TEAM_POST}
         UNION ALL SELECT 1 FROM events WHERE entity_id=?1 AND topic='messages'
         AND kind='created' AND data->>'$.team_post'=1 LIMIT 1"
    ))?
    .exists([id])?)
}

/// The stored columns back into who said it. Anything unclear is never taken for the owner.
pub(crate) fn sender(kind: &str, agent: Option<String>, device: Option<String>) -> Sender {
    match (kind, agent, device) {
        ("owner", _, _) => Sender::Owner,
        ("agent", Some(agent_id), _) => Sender::Agent { agent_id },
        ("person", _, Some(device_id)) => Sender::Person { device_id },
        _ => Sender::Chausar,
    }
}
pub(crate) fn check_emoji(emoji: &str) -> Result<()> {
    if emoji.is_empty() || emoji.chars().count() > 8 || emoji.is_ascii() {
        return Err(Error::invalid("Choose one emoji."));
    }
    Ok(())
}
pub fn parts(c: &Connection, id: &str) -> Result<Vec<Part>> {
    let mut q = c.prepare_cached("SELECT body FROM message_parts WHERE message_id=? ORDER BY idx")?;
    Ok(q.query_map([id], |r| json_col(r, "body"))?.collect::<rusqlite::Result<_>>()?)
}
fn load(c: &Connection, r: &Row) -> Result<Message> {
    let id: String = r.get("id")?;
    let mut q =
        c.prepare_cached("SELECT emoji, actor FROM message_reactions WHERE message_id=? ORDER BY at")?;
    let mut reactions: Vec<Reaction> = vec![];
    for row in q.query_map([&id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (emoji, by) = row?;
        match reactions.iter_mut().find(|x| x.emoji == emoji) {
            Some(x) => x.by.push(by),
            None => reactions.push(Reaction { emoji, by: vec![by] }),
        }
    }
    let sender = sender(&r.get::<_, String>("sender")?, r.get("agent_id")?, r.get("device_id")?);
    let mut parts = parts(c, &id)?;
    let mut state: MessageState = enum_col(r, "state")?;
    let run_id: Option<String> = r.get("run_id")?;
    for part in &mut parts {
        if matches!(part, Part::Tool { state: ToolState::Waiting, .. }) {
            crate::run::write::refresh_wait(c, run_id.as_deref().unwrap_or_default(), part)?;
        }
    }
    // Older builds could leave an open tool in a completed segment, even after Stop. A
    // correction alone does not end a tool: its exact turn can still deliver a result.
    if state == MessageState::Writing
        || parts.iter().any(|p| matches!(p, Part::Tool { state: ToolState::Running, .. }))
    {
        let turn = r.get::<_, Option<u32>>("turn")?;
        let active = match (&run_id, turn) {
            (Some(run), Some(turn)) if matches!(state, MessageState::Writing | MessageState::Complete) => {
                crate::run::holds(c, run, turn)?
            }
            _ => false,
        };
        if !active {
            // The provider is finished during a goal check, but a pending file
            // reply is still open. This grants no further writes to the provider.
            if state == MessageState::Writing
                && !c
                    .prepare_cached("SELECT 1 FROM runs WHERE id=? AND turn=? AND state='checking'")?
                    .exists(params![run_id, turn])?
            {
                state = MessageState::Stopped;
            }
            for p in &mut parts {
                if let Part::Tool { state: tool, .. } = p
                    && *tool == ToolState::Running
                {
                    *tool = ToolState::Interrupted;
                }
            }
        }
    }
    Ok(Message {
        parts,
        seq: r.get("seq")?,
        workspace_id: r.get("workspace_id")?,
        conversation_id: r.get("conversation_id")?,
        state,
        reply_to: r.get("reply_to")?,
        run_id,
        provenance: matches!(sender, Sender::Agent { .. })
            .then(|| {
                Ok::<_, rusqlite::Error>(Provenance { provider: r.get("provider")?, model: r.get("model")? })
            })
            .transpose()?,
        sender,
        historical_author: None,
        pinned: r.get("pinned")?,
        reactions,
        edited_at: r.get("edited_at")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
        id,
    })
}
pub fn get(c: &Connection, id: &str) -> Result<Message> {
    let mut q = c.prepare_cached("SELECT * FROM messages WHERE id=?")?;
    let mut rows = q.query([id])?;
    match rows.next()? {
        Some(r) => load(c, r),
        None => Err(Error::not_found("message", id)),
    }
}
pub(crate) fn in_workspace(c: &Connection, ws: &str, id: &str) -> Result<Message> {
    let m = get(c, id)?;
    if m.workspace_id == ws { Ok(m) } else { Err(Error::not_found("message", id)) }
}
/// Only completed turns of unarchived, workspace-visible chats. A group
/// means several agents, not a private membership list. Side and working
/// threads, imported history and hidden agents are not sharing destinations.
pub(super) fn shareable(c: &Connection, ws: &str, chat: &str, id: &str, updated: Ms) -> Result<bool> {
    if crate::queue::openai::private_chat(c, chat)? {
        return Ok(false);
    }
    Ok(c.query_row(
        "SELECT EXISTS(
         SELECT 1 FROM messages m JOIN conversations c ON c.id=m.conversation_id
         WHERE m.workspace_id=?1 AND c.workspace_id=?1 AND c.id=?2 AND m.id=?3
         AND m.updated_at=?4 AND m.state='complete' AND m.sender IN ('owner','person','agent')
         AND c.state IN ('open','paused') AND c.kind IN ('direct','group')
         AND c.origin<>'history_import'
         AND NOT EXISTS (SELECT 1 FROM message_parts p WHERE p.message_id=m.id AND p.idx=0
             AND p.body->>'$.type'='automated_update')
         AND NOT EXISTS (SELECT 1 FROM conversation_agents ca LEFT JOIN agents a
              ON a.id=ca.agent_id AND a.workspace_id=?1
              WHERE ca.conversation_id=coalesce(c.channel_id,c.id) AND (a.id IS NULL OR a.hidden OR a.state<>'active'))
         AND (m.agent_id IS NULL OR EXISTS (SELECT 1 FROM agents a WHERE a.id=m.agent_id
              AND a.workspace_id=?1 AND NOT a.hidden AND a.state='active')))",
        params![ws, chat, id, updated],
        |r| r.get(0),
    )?)
}

/// Reader-only messages stay out of model history, memory evidence and the
/// cap on consecutive agent turns. Branches give messages fresh ids.
pub(crate) const AGENT_HISTORY: &str = "NOT EXISTS (
    SELECT 1 FROM message_parts p WHERE p.message_id=messages.id AND p.idx=0
    AND (p.item='channel-routing' OR p.body->>'$.type' IN ('team_post','automated_update','room_digest','context_reset')
         OR (p.body->>'$.type'='question' AND p.body->>'$.id' GLOB 'first_task:*')
         OR (p.body->>'$.type'='card' AND p.body->>'$.kind'='side_result')))";

pub(crate) fn context_floor(db: &Connection, id: &str) -> Result<i64> {
    Ok(db.query_row(
        "SELECT coalesce((SELECT m.seq FROM messages m JOIN message_parts p ON p.message_id=m.id AND p.idx=0
         WHERE m.conversation_id=? AND m.sender='chausar' AND p.body->>'$.type'='context_reset'
         ORDER BY m.seq DESC LIMIT 1),0)",
        [id],
        |r| r.get(0),
    )?)
}

/// Model history between two positions, oldest first.
pub fn range(
    c: &Connection,
    conversation: &str,
    after: i64,
    upto: i64,
    limit: usize,
) -> Result<Vec<Message>> {
    // The newest `limit`, then put back in order. A turn may be split when
    // someone interrupts. Only its final message carries the report identity.
    let mut q = c.prepare_cached(&format!(
        "SELECT messages.*, (
            SELECT r.actor FROM runs r
            WHERE r.id=messages.run_id AND r.workspace_id=messages.workspace_id
              AND r.conversation_id=messages.conversation_id AND r.agent_id=messages.agent_id
              AND r.kind='ask' AND r.state='done' AND r.turn=messages.turn
              AND messages.state='complete' AND messages.sender='agent'
              AND messages.seq=(SELECT max(m.seq) FROM messages m WHERE m.run_id=r.id
                                AND m.workspace_id=r.workspace_id AND m.conversation_id=r.conversation_id)
         ) AS report_actor
         FROM messages WHERE conversation_id=? AND seq>? AND seq<=?
         AND {AGENT_HISTORY} ORDER BY seq DESC LIMIT ?"
    ))?;
    let mut rows =
        q.query(params![conversation, after.max(context_floor(c, conversation)?), upto, limit as i64])?;
    let mut out = vec![];
    while let Some(r) = rows.next()? {
        let mut m = load(c, r)?.for_model(c)?;
        // Label only the model's copy, inside the usual speaker boundary.
        // Reading the saved actor also covers reports written before an upgrade.
        if let Some(actor) = r.get::<_, Option<String>>("report_actor")?
            && let Ok(actor) = serde_json::from_str(&actor)
            && let Some(id) = crate::ask::routine_run(&actor)
        {
            m.parts.insert(0, Part::note(format!("Routine run {}", crate::mark::word(id))));
        }
        out.push(m);
    }
    out.reverse();
    Ok(out)
}

pub struct NewMessage<'a> {
    pub id: Option<String>,
    pub workspace_id: &'a str,
    pub conversation_id: &'a str,
    pub sender: &'a Sender,
    pub state: MessageState,
    pub parts: Vec<Part>,
    pub reply_to: Option<String>,
    pub run: Option<(&'a str, u32)>,
    pub provenance: Provenance,
}
impl<'a> NewMessage<'a> {
    pub fn new(
        workspace_id: &'a str,
        conversation_id: &'a str,
        sender: &'a Sender,
        parts: Vec<Part>,
    ) -> Self {
        NewMessage {
            id: None,
            workspace_id,
            conversation_id,
            sender,
            state: MessageState::Complete,
            parts,
            reply_to: None,
            run: None,
            provenance: Provenance::default(),
        }
    }
}
pub fn insert(tx: &Tx, m: NewMessage) -> Result<String> {
    // A delivery can supply its previous ID. A deleted transcript entry must stay gone.
    if let Some(id) = &m.id
        && tx
            .prepare_cached("SELECT 1 FROM events WHERE entity_id=? AND topic='messages' AND kind='deleted'")?
            .exists([id])?
    {
        return Err(Error::not_found("message", id));
    }
    let id = m.id.unwrap_or_else(|| new_id("msg"));
    let kind = match m.sender {
        Sender::Owner => "owner",
        Sender::Agent { .. } => "agent",
        Sender::Person { .. } => "person",
        Sender::Chausar => "chausar",
    };
    let device = match m.sender {
        Sender::Person { device_id } => Some(device_id.as_str()),
        _ => None,
    };
    tx.execute(
        "INSERT INTO messages(id,workspace_id,conversation_id,sender,agent_id,device_id,state,reply_to,run_id,turn,provider,model,text,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?13,?6,?7,?8,?9,?10,?11,'',?12,?12)",
        params![id, m.workspace_id, m.conversation_id, kind, m.sender.agent_id(), m.state.as_str(), m.reply_to, m.run.map(|r| r.0), m.run.map(|r| r.1), m.provenance.provider, m.provenance.model, tx.now, device],
    )?;
    for (n, p) in m.parts.iter().enumerate() {
        tx.execute(
            "INSERT INTO message_parts(message_id,idx,body) VALUES(?,?,?)",
            params![id, n as i64, serde_json::to_string(p)?],
        )?;
    }
    if !m.parts.is_empty() {
        index(tx, &id)?;
    }
    tx.execute(
        "UPDATE conversations SET last_at=?1, updated_at=?1 WHERE id=?2",
        params![tx.now, m.conversation_id],
    )?;
    let mut event = json!({"conversation_id": m.conversation_id, "sender": kind});
    if matches!(m.parts.as_slice(), [Part::TeamPost { .. }]) {
        event["team_post"] = json!(true);
    }
    if matches!(m.parts.as_slice(), [Part::Card { kind: CardKind::SideResult, .. }]) {
        event["side_result"] = json!(true);
    }
    if matches!(m.parts.as_slice(), [Part::AutomatedUpdate { .. } | Part::RoomDigest { .. }]) {
        event["reader_update"] = json!(true);
    }
    tx.emit(NewEvent::new(m.workspace_id, "messages", "created", &id, event))?;
    Ok(id)
}
/// Add a part at the end. Returns its position.
pub fn append(tx: &Tx, id: &str, item: Option<&str>, part: &Part) -> Result<u32> {
    let n: u32 =
        tx.query_row("SELECT coalesce(max(idx)+1,0) FROM message_parts WHERE message_id=?", [id], |r| {
            r.get(0)
        })?;
    tx.execute(
        "INSERT INTO message_parts(message_id,idx,item,body) VALUES(?,?,?,?)",
        params![id, n, item, serde_json::to_string(part)?],
    )?;
    Ok(n)
}
pub fn set_part(tx: &Tx, id: &str, index: u32, part: &Part) -> Result<()> {
    tx.execute(
        "UPDATE message_parts SET body=? WHERE message_id=? AND idx=?",
        params![serde_json::to_string(part)?, id, index],
    )?;
    Ok(())
}
/// Refresh the searchable text after the parts changed.
pub fn index(tx: &Tx, id: &str) -> Result<()> {
    // Search and the conversation list show human posts. Model history,
    // quoted requests and automatic summaries use plain(), which omits them.
    let text = match parts(tx, id)?.as_slice() {
        [Part::TeamPost { text, .. } | Part::AutomatedUpdate { text, .. }] => text.clone(),
        parts => plain(parts),
    };
    let seq: i64 = tx.query_row("SELECT seq FROM messages WHERE id=?", [id], |r| r.get(0))?;
    tx.execute("UPDATE messages SET text=?, updated_at=? WHERE id=?", params![text, tx.now, id])?;
    tx.execute("DELETE FROM messages_fts WHERE rowid=?", [seq])?;
    if !text.is_empty() {
        tx.execute("INSERT INTO messages_fts(rowid,text) VALUES(?,?)", params![seq, text])?;
    }
    Ok(())
}
pub fn writing(c: &Connection, id: &str) -> Result<bool> {
    let state: Option<String> =
        c.query_row("SELECT state FROM messages WHERE id=?", [id], |r| r.get(0)).optional()?;
    Ok(state.as_deref() == Some(MessageState::Writing.as_str()))
}
/// Finish a message that was being written. One with nothing in it disappears.
pub fn close(tx: &Tx, id: &str, e: MessageEvent, reason: Option<&str>) -> Result<bool> {
    if !writing(tx, id)? {
        return Ok(false);
    }
    if parts(tx, id)?.is_empty() {
        let ws: String = tx.query_row("SELECT workspace_id FROM messages WHERE id=?", [id], |r| r.get(0))?;
        tx.execute("DELETE FROM messages WHERE id=?", [id])?;
        tx.emit(NewEvent::new(&ws, "messages", "deleted", id, json!({})))?;
        return Ok(false);
    }
    index(tx, id)?;
    tx.advance::<MessageMachine>(id, e, reason)?;
    Ok(true)
}
pub fn note(tx: &Tx, ws: &str, conversation: &str, parts: Vec<Part>) -> Result<String> {
    insert(tx, NewMessage::new(ws, conversation, &Sender::Chausar, parts))
}

// Cards that look up originals and opted-in review messages belong to their original chat.
pub(crate) const COPY_HISTORY: &str = "state<>'writing' AND NOT EXISTS (
    SELECT 1 FROM message_parts p WHERE p.message_id=messages.id AND p.idx=0
    AND (p.body->>'$.type'='room_digest'
         OR (p.body->>'$.type'='automated_update' AND messages.sender='agent')
         OR (p.body->>'$.type'='card' AND p.body->>'$.kind'='side_result')))";

/// Copy finished messages up to `upto` into another conversation.
pub fn copy(tx: &Tx, from: &str, to: &str, upto: i64) -> Result<()> {
    let mut q = tx.prepare(&format!(
        "SELECT id, updated_at FROM messages WHERE conversation_id=? AND seq<=? AND {COPY_HISTORY} ORDER BY seq"
    ))?;
    let sources: Vec<(String, Ms)> =
        q.query_map(params![from, upto], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut map = std::collections::HashMap::<String, branch_quotes::CopiedMessage>::new();
    for (old, source_revision) in sources {
        let id = new_id("msg");
        let reply: Option<String> =
            tx.query_row("SELECT reply_to FROM messages WHERE id=?", [&old], |r| r.get(0))?;
        let reply = reply.as_ref().and_then(|r| map.get(r)).map(|m| &m.id);
        let revision = tx.query_row(
            "INSERT INTO messages(id,workspace_id,conversation_id,sender,agent_id,device_id,state,reply_to,provider,model,text,pinned,edited_at,created_at,updated_at)
             SELECT ?1,workspace_id,?2,sender,agent_id,device_id,state,?3,provider,model,text,pinned,edited_at,created_at,updated_at FROM messages WHERE id=?4
             RETURNING updated_at",
            params![id, to, reply, old],
            |r| r.get(0),
        )?;
        tx.execute("INSERT INTO message_parts(message_id,idx,item,body) SELECT ?1,idx,item,body FROM message_parts WHERE message_id=?2", params![id, old])?;
        tx.execute(
            "INSERT INTO messages_fts(rowid,text) SELECT seq,text FROM messages WHERE id=? AND text<>''",
            [&id],
        )?;
        map.insert(old, branch_quotes::CopiedMessage { id, source_revision, revision });
    }
    branch_quotes::remap(tx, to, &map)
}
/// The past changed, so runtimes must not keep working from their own copy of it.
pub fn forget_sessions(tx: &Tx, conversation: &str, from_seq: i64) -> Result<()> {
    crate::session::drop_all(tx, conversation, None, None)?;
    if from_seq == 0
        && let Some(ws) = tx
            .query_row("SELECT workspace_id FROM conversations WHERE id=?", [conversation], |r| {
                r.get::<_, String>(0)
            })
            .optional()?
    {
        crate::memory::service::clear_conversation(tx, &ws, conversation)?;
    }
    tx.execute(
        "UPDATE conversations SET summary=NULL, summary_upto=0 WHERE id=? AND summary_upto>=?",
        params![conversation, from_seq],
    )?;
    Ok(())
}

/// Turn typed words into a safe FTS5 query: every word must appear, the last may be unfinished.
pub fn fts_query(text: &str, all: bool) -> Option<String> {
    let words: Vec<String> = text
        .split(|c: char| !(c.is_alphanumeric() || is_mark(c)))
        .filter(|w| !w.is_empty())
        .take(24)
        .map(|w| format!("\"{w}\""))
        .collect();
    let last = words.len().checked_sub(1)?;
    let words: Vec<String> =
        words.into_iter().enumerate().map(|(n, w)| if n == last { w + "*" } else { w }).collect();
    Some(words.join(if all { " " } else { " OR " }))
}
/// Combining marks used inside Indic words. `char` has no class for them.
fn is_mark(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036F | 0x0900..=0x0903 | 0x093A..=0x094F | 0x0951..=0x0957 | 0x0962..=0x0963 | 0x0980..=0x0DFF | 0x200C..=0x200D)
}
