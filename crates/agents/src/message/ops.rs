//! What can be asked of messages.

use super::{
    Message, MessageMachine, TEAM_POST, append, forget_sessions, fts_query, get, human_reader, in_workspace,
    index, load, sender,
};
mod pins;
mod provider_help;

use crate::conversation;
use crate::types::*;
use chausar_kernel::{ById, Ctx, Effect, Error, Ms, NewEvent, Op, Result, Setup};
use rusqlite::{Connection, named_params, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct MessagesList {
    pub conversation_id: String,
    /// Only messages before this message id, for paging back.
    pub before: Option<String>,
    /// Only messages after this message id.
    pub after: Option<String>,
    pub limit: Option<u32>,
    /// Only pinned ones.
    pub pinned: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MessageEdit {
    pub id: String,
    pub text: String,
    /// Have the agent answer the edited message again.
    #[serde(default)]
    pub rerun: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MessageEditRow {
    /// What it said before.
    pub text: String,
    pub by: String,
    pub at: Ms,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MessageReact {
    pub id: String,
    pub emoji: String,
    #[serde(default)]
    pub remove: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MessagePin {
    pub id: String,
    pub pinned: bool,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct MessagesSearch {
    /// Words to look for. The last one may be unfinished.
    pub query: String,
    pub conversation_id: Option<String>,
    pub agent_id: Option<String>,
    pub limit: Option<u32>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MessageHit {
    pub message_id: String,
    pub conversation_id: String,
    pub conversation_title: String,
    pub sender: Sender,
    /// Matching words are between `[` and `]`.
    pub snippet: String,
    pub at: Ms,
}

// Tool results are model input too. Keep the original parts on human screens.
fn visible(db: &Connection, human: bool, mut m: Message) -> Result<Message> {
    provider_help::for_reader(&mut m.parts);
    if human {
        return Ok(m);
    }
    if m.is_team_post() {
        return Err(Error::not_found("message", &m.id));
    }
    m.for_model(db)
}

// On disk messages.run_id identifies the writer. Recovery, prompt assembly and report
// checks must never mistake an instruction for the agent's output. On human screens, use
// the durable input links, including corrections saved before a provider acknowledged them.
// A request with several responders has no single run to inspect.
fn link_requests(db: &Connection, messages: &mut [Message]) -> Result<()> {
    let Some(first) = messages.first() else { return Ok(()) };
    let (ws, chat) = (&first.workspace_id, &first.conversation_id);
    let ids: Vec<_> = messages
        .iter()
        .filter(|m| {
            m.run_id.is_none()
                && matches!(m.sender, Sender::Owner | Sender::Person { .. })
                && !m.is_team_post()
        })
        .map(|m| &m.id)
        .collect();
    if ids.is_empty() {
        return Ok(());
    }
    let mut q = db.prepare_cached(
        "SELECT i.ref, min(r.id) FROM runs r JOIN run_inputs i ON i.run_id=r.id
         WHERE r.workspace_id=?1 AND r.conversation_id=?2 AND i.kind='message'
           AND i.ref IN (SELECT value FROM json_each(?3))
         GROUP BY i.ref HAVING min(r.id)=max(r.id)",
    )?;
    let mut links = q
        .query_map(params![ws, chat, serde_json::to_string(&ids)?], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<std::collections::HashMap<_, _>>>()?;
    for m in messages {
        if let Some(run) = links.remove(&m.id) {
            m.run_id = Some(run);
        }
    }
    Ok(())
}

fn label_authors(c: &Ctx, db: &Connection, messages: &mut [Message]) -> Result<()> {
    let Some(first) = messages.first() else { return Ok(()) };
    if !messages
        .iter()
        .any(|m| matches!(&m.sender, Sender::Person { device_id } if device_id.starts_with("author_")))
        || crate::queue::openai::private_chat(db, &first.conversation_id)?
    {
        return Ok(());
    }
    let ws = c.workspace()?;
    let labels = chausar_server::transfer::chat_authors(c, db, &first.conversation_id)?;
    for m in messages {
        if m.workspace_id == ws
            && let Sender::Person { device_id } = &m.sender
        {
            m.historical_author = labels.get(device_id).cloned();
        }
    }
    Ok(())
}

// Return the same human-facing run link for reads and changes, including retries.
pub(super) fn single(c: &Ctx, db: &Connection, m: Message) -> Result<Message> {
    let human = human_reader(&c.actor);
    let mut m = visible(db, human, m)?;
    if human {
        link_requests(db, std::slice::from_mut(&mut m))?;
        label_authors(c, db, std::slice::from_mut(&mut m))?;
    }
    Ok(m)
}

pub(crate) fn register(s: &mut Setup) {
    super::record::register(s);
    super::image::register(s);
    s.machine::<MessageMachine>();
    super::side_result::register(s);
    super::team_post::register(s);
    super::forward::register(s);
    let o = &mut s.ops;
    o.add(
        Op::read("messages.list", "Read a conversation")
            .describe("Messages in a conversation, newest first. Page back with `before`."),
        |c: Ctx, i: MessagesList| async move {
            let ws = c.workspace()?.to_string();
            let human = human_reader(&c.actor);
            c.read(|db| {
                conversation::in_workspace(db, &ws, &i.conversation_id)?;
                let seq = |id: &Option<String>| {
                    id.as_deref().map(|id| visible(db, human, get(db, id)?).map(|m| m.seq)).transpose()
                };
                let mut q = db.prepare_cached(&format!(
                    "SELECT * FROM messages WHERE conversation_id=:conversation
                     AND (:before IS NULL OR seq<:before) AND (:after IS NULL OR seq>:after)
                     AND (NOT :pinned OR (pinned=1 AND {})) AND (:human OR NOT {TEAM_POST})
                     ORDER BY seq DESC LIMIT :limit",
                    pins::HAS_CONTENT,
                ))?;
                let mut rows = q.query(named_params! {
                    ":conversation": i.conversation_id,
                    ":before": seq(&i.before)?,
                    ":after": seq(&i.after)?,
                    ":pinned": i.pinned,
                    ":human": human,
                    ":limit": i.limit.unwrap_or(60).clamp(1, 500),
                    ":forgotten": chausar_kernel::forget::GONE,
                })?;
                let mut out: Vec<Message> = vec![];
                while let Some(r) = rows.next()? {
                    out.push(visible(db, human, load(db, r)?)?);
                }
                if human {
                    link_requests(db, &mut out)?;
                    label_authors(&c, db, &mut out)?;
                    for m in &mut out {
                        crate::artifacts::history::for_reader(&c, db, m)?;
                    }
                }
                Ok(out)
            })
        },
    );
    o.add(Op::read("messages.get", "Read one message"), |c: Ctx, i: ById| async move {
        let ws = c.workspace()?.to_string();
        c.read(|db| {
            let human = human_reader(&c.actor);
            let mut m = single(&c, db, in_workspace(db, &ws, &i.id)?)?;
            if human {
                crate::artifacts::history::for_reader(&c, db, &mut m)?;
            }
            Ok(m)
        })
    });
    o.add(
        Op::write("messages.edit", "Edit a message")
            .describe("Correct a message. What it said before is kept.")
            .ui_only()
            .for_team(),
        |c: Ctx, i: MessageEdit| async move {
            let ws = c.workspace()?.to_string();
            let text = needed(&i.text, "A message needs some words.")?;
            c.write(|tx| {
                let m = in_workspace(tx, &ws, &i.id)?;
                // The words stay under the sender's name, so nobody else may change them.
                if m.sender != Sender::of(&c.actor) || m.sender == Sender::Chausar {
                    return Err(Error::invalid("You can edit your own messages. Reply to correct an agent."));
                }
                if m.is_team_post() {
                    return Err(Error::invalid("To correct a team post, write a new one."));
                }
                let before = plain(
                    &m.parts.iter().filter(|p| matches!(p, Part::Text { .. })).cloned().collect::<Vec<_>>(),
                );
                if i.rerun && crate::queue::channel_routing::automatic::pending(tx, &m.id)? {
                    return Err(Error::conflict("The lead is choosing who should answer."));
                }
                if (before != text || i.rerun)
                    && !crate::queue::channel_routing::active_roots(tx, &m)?.is_empty()
                {
                    return Err(Error::conflict("Stop the replies before changing this request."));
                }
                if before != text || i.rerun {
                    crate::queue::owner_origin::message_edited(tx, &c, &i.id)?;
                }
                if before != text {
                    let quoted = super::quotes::readers(tx, &m)?;
                    crate::memory::service::clear_message(tx, &ws, &i.id)?;
                    tx.execute(
                        "INSERT INTO message_edits(message_id,text,actor,at) VALUES(?,?,?,?)",
                        params![i.id, before, tx.actor(), tx.now],
                    )?;
                    let mut parts = vec![Part::text(text.clone())];
                    parts.extend(m.parts.into_iter().filter(|p| !matches!(p, Part::Text { .. })));
                    let key = if crate::queue::computer::marked(tx, &i.id)? {
                        Some(crate::queue::computer::MARK.into())
                    } else if let Some(key) = crate::queue::spoken::key_after_edit(tx, &i.id, i.rerun)? {
                        Some(key)
                    } else {
                        crate::queue::request::part_key(tx, &i.id)?
                    };
                    tx.execute("DELETE FROM message_parts WHERE message_id=?", [&i.id])?;
                    for (index, p) in parts.iter().enumerate() {
                        append(tx, &i.id, if index == 0 { key.as_deref() } else { None }, p)?;
                    }
                    index(tx, &i.id)?;
                    // A shared pointer must not resolve to an edit made in the
                    // same millisecond, or when the computer clock moves back.
                    tx.execute(
                        "UPDATE messages SET edited_at=?1, updated_at=max(?1,?2+1) WHERE id=?3",
                        params![tx.now, m.updated_at, i.id],
                    )?;
                    forget_sessions(tx, &m.conversation_id, m.seq)?;
                    conversation::message_sides::invalidate_source(tx, &ws, &m.conversation_id, m.seq)?;
                    tx.emit(NewEvent::new(
                        &ws,
                        "messages",
                        "updated",
                        &i.id,
                        json!({"conversation_id": m.conversation_id, "text_edited": true}),
                    ))?;
                    super::quotes::stop_readers(tx, quoted)?;
                }
                if i.rerun {
                    crate::queue::answer_again(tx, &ws, &c.actor, &i.id)?;
                }
                single(&c, tx, get(tx, &i.id)?)
            })
        },
    );
    o.add(
        Op::read("messages.history", "Earlier versions of a message").ui_only(),
        |c: Ctx, i: ById| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| {
                in_workspace(db, &ws, &i.id)?;
                let mut q = db.prepare_cached(
                    "SELECT text, actor, at FROM message_edits WHERE message_id=? ORDER BY id DESC",
                )?;
                let rows = q.query_map([&i.id], |r| {
                    Ok(MessageEditRow { text: r.get(0)?, by: r.get(1)?, at: r.get(2)? })
                })?;
                Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
            })
        },
    );
    o.add(
        Op::write("messages.react", "React to a message").describe("Add or take back an emoji on a message."),
        |c: Ctx, i: MessageReact| async move {
            let ws = c.workspace()?.to_string();
            let emoji = i.emoji.trim().to_string();
            super::check_emoji(&emoji)?;
            c.write(|tx| {
                let m = visible(tx, human_reader(&c.actor), in_workspace(tx, &ws, &i.id)?)?;
                if c.actor.agent_id().is_some()
                    && conversation::in_workspace(tx, &ws, &m.conversation_id)?.origin == "agents"
                {
                    return Err(Error::not_found("message", &i.id));
                }
                let who = match &c.actor {
                    chausar_kernel::Actor::Person { device_id, .. } => device_id.clone(),
                    _ => c.actor.agent_id().map(str::to_owned).unwrap_or_else(|| c.actor.to_string()),
                };
                if i.remove {
                    tx.execute(
                        "DELETE FROM message_reactions WHERE message_id=? AND actor=? AND emoji=?",
                        params![i.id, who, emoji],
                    )?;
                } else {
                    tx.execute(
                        "INSERT OR IGNORE INTO message_reactions(message_id,actor,emoji,at) VALUES(?,?,?,?)",
                        params![i.id, who, emoji, tx.now],
                    )?;
                }
                tx.emit(NewEvent::new(
                    &ws,
                    "messages",
                    "updated",
                    &i.id,
                    json!({"conversation_id": m.conversation_id}),
                ))?;
                single(&c, tx, get(tx, &i.id)?)
            })
        },
    );
    o.add(
        Op::write("messages.pin", "Pin a message"),
        |c: Ctx, i: MessagePin| async move { pins::set(&c, i) },
    );
    o.add(
        Op::new(Effect::Delete, "messages.remove", "Delete a message").ui_only().for_team(),
        |c: Ctx, i: ById| async move { super::remove::remove(&c, &i.id) },
    );
    o.add(
        Op::read("messages.search", "Search conversations")
            .describe("Find what was said, in any conversation here. Best matches first."),
        |c: Ctx, i: MessagesSearch| async move {
            let ws = c.workspace()?.to_string();
            let Some(query) = fts_query(&i.query, true) else { return Ok(vec![]) };
            let human = human_reader(&c.actor);
            c.read(|db| {
                let mut q = db.prepare_cached(&format!(
                    "SELECT messages.id, messages.conversation_id, c.title, messages.sender, messages.agent_id,
                            snippet(messages_fts,0,'[',']','…',16), messages.created_at, messages.device_id
                     FROM messages_fts f JOIN messages ON messages.seq=f.rowid JOIN conversations c ON c.id=messages.conversation_id
                     WHERE messages_fts MATCH ?1 AND messages.workspace_id=?2
                       AND (?3 IS NOT NULL OR c.origin NOT GLOB 'model-client:member:*')
                       AND (?3 IS NULL OR messages.conversation_id=?3) AND (?4 IS NULL OR messages.agent_id=?4)
                       AND (?5 OR (NOT {TEAM_POST} AND NOT EXISTS (
                           SELECT 1 FROM message_parts p WHERE p.message_id=messages.id AND p.idx=0 AND p.body->>'$.type'='automated_update')))
                     ORDER BY bm25(messages_fts), messages.seq DESC",
                ))?;
                let rows = q.query_map(params![query, ws, i.conversation_id, i.agent_id, human], |r| {
                    Ok(MessageHit {
                        message_id: r.get(0)?,
                        conversation_id: r.get(1)?,
                        conversation_title: r.get(2)?,
                        sender: sender(&r.get::<_, String>(3)?, r.get(4)?, r.get(7)?),
                        snippet: r.get(5)?,
                        at: r.get(6)?,
                    })
                })?;
                let limit = i.limit.unwrap_or(30).clamp(1, 200) as usize;
                let mut hits = Vec::new();
                for hit in rows {
                    let hit = hit?;
                    if c.k.reader_can_see(db, &c.actor, &hit.conversation_id)? {
                        hits.push(hit);
                        if hits.len() == limit {
                            break;
                        }
                    }
                }
                Ok(hits)
            })
        },
    );
}
