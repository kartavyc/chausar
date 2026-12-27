//! A model client has one direct conversation per workspace, current reader grant and agent.

use super::{Delivery, MessageSend, MessageSent};
use crate::agent::{self, AgentState};
use crate::conversation::{self, ConversationKind};
use crate::message::{self, NewMessage};
use crate::run::{self, RunKind, flow, waits::kind};
use crate::types::{Part, Sender};
use chausar_kernel::{Actor, Ctx, Error, Event, Kernel, Result, Role, Setup, new_id};
use chausar_server::{MODEL_CHAT_PREFIX, ModelClientWork};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub(crate) fn private(origin: &str) -> bool {
    origin.starts_with(MODEL_CHAT_PREFIX)
}

pub(crate) fn private_chat(db: &Connection, id: &str) -> Result<bool> {
    Ok(db
        .prepare_cached("SELECT origin FROM conversations WHERE id=?")?
        .query_row([id], |r| r.get::<_, String>(0))
        .optional()?
        .is_some_and(|origin| private(&origin)))
}

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(ModelClientWork { stop, owns_event }));
}

const CLIENT_TITLE: &str = "Model client";
const DISCONNECTED: &str = "The model client disconnected.";

pub(crate) fn recover(k: &Kernel) -> Result<()> {
    // No HTTP response survived the restart. A lost response cannot start provider work again.
    k.db().write(|tx| {
        let sql = format!(
            "SELECT r.id FROM runs r JOIN conversations c ON r.conversation_id=c.id
            WHERE c.origin GLOB ?1 AND r.key GLOB ?1 AND r.state IN {}",
            run::OPEN
        );
        let mut q = tx.prepare(&sql)?;
        let ids = q
            .query_map([format!("{MODEL_CHAT_PREFIX}*")], |r| r.get::<_, String>(0))?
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

pub(super) fn send(c: &Ctx, request: &str, input: MessageSend) -> Result<MessageSent> {
    let ws = c.workspace()?;
    let [agent] = input.to.as_slice() else {
        return Err(Error::invalid("Choose one bot to reply."));
    };
    let text = input.text.trim();
    if text.is_empty() || text.len() > 400_000 {
        return Err(Error::invalid("Write something or attach a file."));
    }
    c.write(|tx| {
        let a = agent::in_workspace(tx, ws, agent)?;
        if a.hidden || a.state != AgentState::Active {
            return Err(Error::not_found("agent", agent));
        }
        crate::access::check_caller(tx, ws, std::slice::from_ref(agent))?;
        let reader = match &c.actor {
            Actor::Owner if !c.is_paired() => "owner".to_owned(),
            Actor::Person { role: Role::Member, .. } => {
                conversation::read_key(c, tx)?.ok_or_else(chausar_kernel::people::nothing_here)?
            }
            _ => return Err(chausar_kernel::people::nothing_here()),
        };
        // Use an opaque binding. A device name, token or caller-supplied conversation never
        // becomes a lookup key. The reader key changes when a workspace grant is lost.
        let key = Sha256::digest(format!("{ws}\0{reader}\0{agent}"));
        let origin = format!("{MODEL_CHAT_PREFIX}{}", hex::encode(key));
        let existing: Option<String> = tx
            .query_row(
                "SELECT c.id FROM conversations c WHERE workspace_id=? AND origin=? AND kind='direct'
             AND parent_id IS NULL AND channel_id IS NULL AND about IS NULL ORDER BY created_at, id LIMIT 1",
                params![ws, origin],
                |r| r.get(0),
            )
            .optional()?;
        let chat = match existing {
            Some(id) => {
                if !crate::access::chat_readers(tx, ws, &id)?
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
            None => conversation::insert(
                tx,
                ws,
                conversation::New {
                    title: CLIENT_TITLE.into(),
                    kind: ConversationKind::Direct,
                    agent_ids: std::slice::from_ref(agent),
                    about: None,
                    parent: None,
                    origin,
                },
            )?,
        };
        let message_id = new_id("msg");
        let sender = Sender::of(&c.actor);
        message::insert(
            tx,
            NewMessage {
                id: Some(message_id.clone()),
                ..NewMessage::new(ws, &chat, &sender, vec![Part::text(text)])
            },
        )?;
        let mut run = flow::NewRun::new(&chat, agent, RunKind::Chat, CLIENT_TITLE, &c.actor).input(
            kind::MESSAGE,
            Some(message_id.clone()),
            "",
        );
        run.key = Some(format!("{MODEL_CHAT_PREFIX}{request}"));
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
