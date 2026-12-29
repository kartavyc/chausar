//! A model client has one direct conversation per workspace, current reader grant and agent.

use super::{Delivery, MessageSend, MessageSent};
use crate::agent::{self, AgentState};
use crate::conversation::{self, ConversationKind, message_sides};
use crate::message::{self, NewMessage};
use crate::run::{self, RunKind, flow, waits::kind};
use crate::types::{Part, Sender};
use chausar_kernel::people::{nothing_here, readers::ReaderAccess};
use chausar_kernel::{Actor, Ctx, Error, Event, Kernel, Result, Setup, Tx, new_id};
use chausar_server::{MODEL_CHAT_PREFIX, ModelClientWork};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub(crate) mod mcp;
pub(crate) mod member;
mod privacy;

pub(crate) fn private(origin: &str) -> bool {
    origin.starts_with(MODEL_CHAT_PREFIX)
}

pub(crate) fn private_chat(db: &Connection, id: &str) -> Result<bool> {
    privacy::is_private(db, id)
}

pub(crate) fn current_reader(tx: &Tx, chat: &str, device: &str) -> Result<bool> {
    privacy::visible_for(
        tx,
        chat,
        |ws| {
            if tx.member_can_write(device, ws)? {
                Ok(Some(tx.chat_reader_key(ws, device)?))
            } else {
                Ok(None)
            }
        },
        None,
    )
}

/// A model-client transcript can only be used for chat replies by its bound bot and reader.
pub(crate) fn accepts_run(
    tx: &Tx,
    ws: &str,
    chat: &str,
    agent: &str,
    kind: RunKind,
    actor: &Actor,
) -> Result<bool> {
    if kind != RunKind::Chat {
        return Ok(false);
    }
    let reader = match actor {
        Actor::Owner => "owner".into(),
        Actor::Person { device_id, role: chausar_kernel::Role::Member }
            if tx.member_can_write(device_id, ws)? =>
        {
            tx.chat_reader_key(ws, device_id)?
        }
        _ => return Ok(false),
    };
    if tx
        .prepare_cached("SELECT 1 FROM conversations WHERE id=? AND origin GLOB ?")?
        .exists(params![chat, format!("{}*", message_sides::PREFIX)])?
    {
        return Ok(tx
            .prepare_cached(
                "SELECT 1 FROM conversations c JOIN conversation_agents a ON a.conversation_id=c.id
             WHERE c.id=?1 AND c.workspace_id=?2 AND c.kind='side' AND c.origin=?3
             GROUP BY c.id HAVING count(*)=1 AND max(a.agent_id)=?4",
            )?
            .exists(params![chat, ws, message_sides::binding(ws, &reader), agent])?
            && message_sides::anchor(tx, ws, chat)?.is_some()
            && crate::access::private_side_has_agent(tx, ws, chat, agent)?);
    }
    // The same reader and bot own either kind of private transcript. MCP runs
    // additionally require the issuing key on creation and while working.
    let binding = origin(ws, &reader, agent);
    let member_chat =
        matches!(actor, Actor::Person { .. }).then(|| format!("{}*", member::prefix(ws, &reader, agent)));
    Ok(tx
        .prepare_cached(
            "SELECT 1 FROM conversations c JOIN conversation_agents a ON a.conversation_id=c.id
         WHERE c.id=?1 AND c.workspace_id=?2 AND (c.origin IN (?3, ?5) OR c.origin GLOB ?6)
         AND c.kind='direct' AND c.parent_id IS NULL AND c.channel_id IS NULL AND c.about IS NULL
         GROUP BY c.id HAVING count(*)=1 AND max(a.agent_id)=?4",
        )?
        .exists(params![chat, ws, binding, agent, format!("{binding}{}", mcp::ORIGIN_SUFFIX), member_chat])?)
}

fn origin(ws: &str, reader: &str, agent: &str) -> String {
    // A device name, token or caller-supplied conversation never becomes a lookup key.
    // The existing reader key changes when a workspace grant is lost.
    let key = Sha256::digest(format!("{ws}\0{reader}\0{agent}"));
    format!("{MODEL_CHAT_PREFIX}{}", hex::encode(key))
}

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(ModelClientWork { stop, owns_event }));
    s.provide(Arc::new(ReaderAccess(privacy::record_visible)));
    mcp::register(s);
    member::register(s);
}

const CLIENT_TITLE: &str = "Model client";
const DISCONNECTED: &str = "The model client disconnected.";

pub(crate) fn recover(k: &Kernel) -> Result<()> {
    // No HTTP response survived the restart. A lost response cannot start provider work again.
    k.db().write(|tx| {
        let sql = format!(
            "SELECT r.id FROM runs r JOIN conversations c ON r.conversation_id=c.id
            WHERE c.origin GLOB ?1 AND r.key GLOB ?1 AND r.key NOT GLOB ?2 AND r.state IN {}",
            run::OPEN
        );
        let mut q = tx.prepare(&sql)?;
        let ids = q
            .query_map([format!("{MODEL_CHAT_PREFIX}*"), format!("{}*", mcp::RUN_KEY_PREFIX)], |r| {
                r.get::<_, String>(0)
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for id in ids {
            flow::stop(tx, &id, DISCONNECTED, false)?;
        }
        Ok(())
    })
}

fn owns_event(k: &Kernel, e: &Event) -> Result<bool> {
    let sql = match e.topic.as_str() {
        "conversations" => return k.db().read(|db| private_chat(db, &e.entity_id)),
        "messages" => "SELECT conversation_id FROM messages WHERE id=?1",
        "runs" | "usage" => "SELECT conversation_id FROM runs WHERE id=?1",
        "jobs" => {
            "SELECT r.conversation_id FROM jobs j JOIN runs r ON r.id=json_extract(j.payload,'$.id')
                   WHERE j.id=?1 AND j.kind='agents.run'"
        }
        _ => return Ok(false),
    };
    k.db().read(|db| {
        let chat = db.prepare_cached(sql)?.query_row([&e.entity_id], |r| r.get::<_, String>(0)).optional()?;
        match chat.as_deref().or_else(|| e.data["conversation_id"].as_str()) {
            Some(id) => private_chat(db, id),
            None => Ok(false),
        }
    })
}

pub(super) fn send(c: &Ctx, request: Option<&str>, input: MessageSend) -> Result<MessageSent> {
    if !input.quotes.is_empty() {
        return Err(Error::invalid("Send text only in this conversation."));
    }
    let ws = c.workspace()?;
    let mcp = request.is_some_and(|request| request.starts_with(chausar_server::MCP_REQUEST_PREFIX));
    let title = if mcp { mcp::TITLE } else { CLIENT_TITLE };
    if request.is_some() && c.is_paired() && c.actor == Actor::Owner {
        return Err(nothing_here());
    }
    let text = input.text.trim();
    if text.is_empty() || text.len() > 400_000 {
        return Err(Error::invalid("Write something or attach a file."));
    }
    c.write(|tx| {
        let selected = if request.is_some() {
            None
        } else {
            Some(conversation::in_workspace(tx, ws, &input.conversation_id)?)
        };
        let to = if input.to.is_empty() {
            selected.as_ref().map_or(input.to.as_slice(), |chat| chat.agent_ids.as_slice())
        } else {
            &input.to
        };
        let [agent] = to else {
            return Err(Error::invalid("Choose one bot to reply."));
        };
        if !input.files.is_empty()
            || !input.skills.is_empty()
            || input.requested_tool.is_some()
            || input.page_excerpt.is_some()
            || input.expect_files.as_ref().is_some_and(|files| !files.is_empty())
            || input.expect_skills.as_ref().is_some_and(|skills| !skills.is_empty())
        {
            return Err(Error::invalid("Send text only in this conversation."));
        }
        if input.expected_agents.as_deref().is_some_and(|expected| expected != to) {
            return Err(Error::conflict("The agent for this message changed. Check the chat again."));
        }
        let a = agent::in_workspace(tx, ws, agent)?;
        // The MCP client targets an explicitly assigned agent, even when its
        // sidebar row is hidden. Keep the model endpoint's visibility rule.
        if (a.hidden && !mcp) || a.state != AgentState::Active {
            return Err(Error::not_found("agent", agent));
        }
        crate::access::check_caller(tx, ws, std::slice::from_ref(agent))?;
        if let Actor::Person { device_id, .. } = &c.actor
            && !tx.member_can_write(device_id, ws)?
        {
            return Err(nothing_here());
        }
        let reader = privacy::reader_key(&c.k, tx, &c.actor, ws)?.ok_or_else(nothing_here)?;
        let origin = origin(ws, &reader, agent);
        let side = selected.as_ref().filter(|chat| chat.origin.starts_with(message_sides::PREFIX));
        let (origin, existing): (_, Option<String>) = if mcp {
            (format!("{origin}{}", mcp::ORIGIN_SUFFIX), None)
        } else if let Some(chat) = selected.as_ref().filter(|chat| chat.origin.starts_with(member::PREFIX)) {
            member::audience(c, tx, chat)?;
            (origin, Some(chat.id.clone()))
        } else if let Some(side) = side {
            let [assigned] = side.agent_ids.as_slice() else { return Err(nothing_here()) };
            if !accepts_run(tx, ws, &side.id, assigned, RunKind::Chat, &c.actor)? {
                return Err(nothing_here());
            }
            if assigned != agent {
                return Err(Error::conflict("The agent for this message changed. Check the chat again."));
            }
            (origin, Some(side.id.clone()))
        } else {
            let existing = tx
                .query_row(
                    "SELECT c.id FROM conversations c WHERE workspace_id=? AND origin=? AND (?3 IS NULL OR id=?3)
                     AND kind='direct' AND parent_id IS NULL AND channel_id IS NULL AND about IS NULL
                     ORDER BY created_at, id LIMIT 1",
                    params![ws, &origin, selected.as_ref().map(|chat| &chat.id)],
                    |r| r.get(0),
                )
                .optional()?;
            (origin, existing)
        };
        let chat = match existing {
            Some(id) => {
                if side.is_none()
                    && !crate::access::chat_readers(tx, ws, &id)?
                        .is_some_and(|agents| agents.len() == 1 && agents.contains(agent))
                {
                    return Err(chausar_kernel::people::nothing_here());
                }
                let open = tx.query_row(
                    &format!(
                        "SELECT state='open' AND NOT EXISTS(
                        SELECT 1 FROM runs WHERE conversation_id=?1 AND state IN {})
                        FROM conversations WHERE id=?1",
                        run::OPEN
                    ),
                    [&id],
                    |row| row.get::<_, bool>(0),
                )?;
                if !open {
                    return Err(Error::conflict("Wait for the current reply or resume the chat."));
                }
                id
            }
            None if selected.is_some() => return Err(nothing_here()),
            None => conversation::insert(
                tx,
                ws,
                conversation::New {
                    title: title.into(),
                    kind: ConversationKind::Direct,
                    agent_ids: std::slice::from_ref(agent),
                    about: None,
                    parent: None,
                    origin,
                },
            )?,
        };
        if let Some(reply) = &input.reply_to
            && message::get(tx, reply)?.conversation_id != chat
        {
            return Err(Error::not_found("message", reply));
        }
        if request.is_some() {
            chausar_server::admit_client_request(tx, agent)?;
        }
        let message_id = new_id("msg");
        let sender = Sender::of(&c.actor);
        message::insert(
            tx,
            NewMessage {
                id: Some(message_id.clone()),
                reply_to: input.reply_to,
                ..NewMessage::new(ws, &chat, &sender, vec![Part::text(text)])
            },
        )?;
        let mut run = flow::NewRun::new(&chat, agent, RunKind::Chat, title, &c.actor).input(
            kind::MESSAGE,
            Some(message_id.clone()),
            "",
        );
        run.key = request.map(|request| format!("{MODEL_CHAT_PREFIX}{request}"));
        let run_id = flow::start(tx, ws, run)?;
        flow::next(tx, &chat)?;
        Ok(MessageSent { message_id, run_id: Some(run_id), delivery: Delivery::Started, reason: None })
    })
}

fn stop(k: &Kernel, request: &str) {
    let key = format!("{MODEL_CHAT_PREFIX}{request}");
    let stopped = k.db().write(|tx| {
        let id: Option<String> = tx
            .query_row(
                &format!(
                    "SELECT r.id FROM runs r JOIN conversations c ON r.conversation_id=c.id
                      WHERE r.key=?1 AND c.origin GLOB ?2 AND r.state IN {}",
                    run::OPEN
                ),
                [key, format!("{MODEL_CHAT_PREFIX}*")],
                |r| r.get(0),
            )
            .optional()?;
        let Some(id) = id else { return Ok(None) };
        flow::stop(tx, &id, DISCONNECTED, false)?;
        Ok(Some(id))
    });
    match stopped {
        Ok(Some(id)) => {
            if let Some(live) = k.ext::<run::live::Live>() {
                live.cancel(&id);
            }
        }
        Ok(None) => {}
        Err(e) => tracing::warn!(code = ?e.code, "could not stop a model client reply"),
    }
}
