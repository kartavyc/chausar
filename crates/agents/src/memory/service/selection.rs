use crate::message::Message;
use crate::types::{Part, Sender};
use chausar_kernel::{Ctx, Error, Result, Secret, Vault};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

const PAGE: usize = 60;
const MAX_TURNS: usize = 24;
const MAX_TEXT_BYTES: usize = 16_384;
const MAX_BATCH_BYTES: usize = 65_536;

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "MemoryServiceRole")]
enum Role {
    Owner,
    Agent,
}

#[derive(Serialize, JsonSchema)]
#[schemars(rename = "MemoryServiceTurn")]
pub(super) struct Turn {
    role: Role,
    text: String,
}

#[derive(Serialize, JsonSchema)]
#[schemars(rename = "MemoryServiceChoice")]
pub(super) struct Choice {
    id: String,
    #[serde(flatten)]
    turn: Turn,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(rename = "MemoryServicePageRequest")]
pub(super) struct PageRequest {
    pub id: String,
    before: Option<i64>,
}

#[derive(Serialize, JsonSchema)]
#[schemars(rename = "MemoryServicePage")]
pub(super) struct Page {
    turns: Vec<Choice>,
    before: Option<i64>,
}

pub(super) fn chat_agent(db: &Connection, ws: &str, id: &str) -> Result<Option<String>> {
    if crate::queue::openai::private_chat(db, id)? {
        return Ok(None);
    }
    // An origin label can come from input. The creation event records who actually made the chat.
    Ok(db.prepare_cached(
        "SELECT a.agent_id FROM conversations c JOIN conversation_agents a ON a.conversation_id=c.id
         JOIN agents ag ON ag.id=a.agent_id AND ag.workspace_id=c.workspace_id
         WHERE c.id=?1 AND c.workspace_id=?2 AND c.kind='direct' AND c.channel_id IS NULL
           AND c.parent_id IS NULL AND c.about IS NULL AND c.origin<>'history_import'
           AND NOT EXISTS(SELECT 1 FROM conversation_agents other WHERE other.conversation_id=c.id AND other.agent_id<>a.agent_id)
           AND EXISTS(SELECT 1 FROM events e WHERE e.entity_id=c.id AND e.workspace_id=?2
                      AND e.topic='conversations' AND e.kind='created' AND e.actor='owner')
           AND NOT EXISTS(SELECT 1 FROM messages m WHERE m.conversation_id=c.id AND m.sender='person')
           AND NOT EXISTS(SELECT 1 FROM events e WHERE e.workspace_id=?2
                      AND e.topic='messages' AND e.kind='created'
                      AND e.data->>'$.conversation_id'=c.id AND e.data->>'$.sender'='person')
         LIMIT 1",
    )?.query_row(params![id, ws], |r| r.get(0)).optional()?)
}

fn text_of(db: &Connection, m: Message, agent: &str, secrets: &[Secret]) -> Result<Option<Turn>> {
    use crate::message::MessageState;
    if m.state != MessageState::Complete {
        return Ok(None);
    }
    let role = match m.sender {
        Sender::Owner => Role::Owner,
        Sender::Agent { agent_id } if agent_id == agent => {
            let Some(run) = m.run_id else { return Ok(None) };
            // An answer to another reader, background task, or tool output is outside this review.
            if !db
                .prepare_cached(
                    "SELECT 1 FROM runs r WHERE r.id=?1 AND r.conversation_id=?2 AND r.agent_id=?3
                 AND r.kind='chat' AND r.parent_run_id IS NULL AND r.actor->>'$.kind'='owner'
                 AND json_type(r.people)='array' AND json_array_length(r.people)=0
                 AND NOT EXISTS(SELECT 1 FROM run_calls calls WHERE calls.run_id=r.id)",
                )?
                .exists(params![run, m.conversation_id, agent])?
            {
                return Ok(None);
            }
            Role::Agent
        }
        _ => return Ok(None),
    };
    // Real text parts only. Attachments, tool output, imports, and other cards are never serialized.
    let text = m
        .parts
        .into_iter()
        .filter_map(|p| match p {
            Part::Text { text } => Some(text),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    if text.trim().is_empty()
        || text.len() > MAX_TEXT_BYTES
        || !crate::redact::safe_to_share(&text)
        || secrets.iter().any(|s| text.contains(s.expose()))
    {
        return Ok(None);
    }
    Ok(Some(Turn { role, text }))
}

/// Screen exact saved credentials as well as the usual token and password patterns.
fn saved_secrets(db: &Connection, vault: &Vault) -> Result<Vec<Secret>> {
    let mut q = db.prepare_cached("SELECT name FROM secrets")?;
    let names = q.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let mut all = Vec::new();
    for name in names {
        if let Some((secret, _)) = vault.versioned_in(db, &name)? {
            if let Ok(value) = serde_json::from_str::<Value>(secret.expose()) {
                secret_strings(&value, &mut all);
            }
            if secret.expose().len() >= 4 {
                all.push(secret);
            }
        }
    }
    Ok(all)
}

fn secret_strings(value: &Value, all: &mut Vec<Secret>) {
    match value {
        Value::String(s) if s.len() >= 8 => all.push(Secret::new(s.clone())),
        Value::Array(a) => a.iter().for_each(|v| secret_strings(v, all)),
        Value::Object(o) => o.values().for_each(|v| secret_strings(v, all)),
        _ => {}
    }
}

pub(super) fn page(c: &Ctx, ws: &str, input: PageRequest) -> Result<Page> {
    c.read(|db| {
        let Some(agent) = chat_agent(db, ws, &input.id)? else {
            return Err(Error::invalid("Choose a one-to-one chat started by the owner."));
        };
        let secrets = saved_secrets(db, c.k.vault())?;
        let mut q = db.prepare_cached(
            "SELECT id,seq FROM messages WHERE conversation_id=?1 AND seq<?2
             AND state='complete' AND sender IN ('owner','agent') ORDER BY seq DESC LIMIT ?3",
        )?;
        let mut rows = q
            .query_map(params![input.id, input.before.unwrap_or(i64::MAX), PAGE as i64 + 1], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let before = if rows.len() > PAGE {
            rows.pop();
            rows.last().map(|(_, n)| *n)
        } else {
            None
        };
        let mut turns = Vec::new();
        for (id, _) in rows {
            if let Some(turn) = text_of(db, crate::message::get(db, &id)?, &agent, &secrets)? {
                turns.push(Choice { id, turn });
            }
        }
        Ok(Page { turns, before })
    })
}

pub(super) fn selection(
    db: &Connection,
    vault: &Vault,
    ws: &str,
    chat: &str,
    agent: &str,
    ids: &[String],
) -> Result<Option<Vec<Choice>>> {
    if ids.is_empty() || ids.len() > MAX_TURNS || ids.iter().collect::<HashSet<_>>().len() != ids.len() {
        return Ok(None);
    }
    let secrets = saved_secrets(db, vault)?;
    let mut chosen = Vec::new();
    let mut bytes = 0;
    for id in ids {
        let m = match crate::message::get(db, id) {
            Ok(m) if m.workspace_id == ws && m.conversation_id == chat => m,
            Ok(_) => return Ok(None),
            Err(e) if e.code == chausar_kernel::Code::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let seq = m.seq;
        let Some(turn) = text_of(db, m, agent, &secrets)? else { return Ok(None) };
        bytes += turn.text.len();
        chosen.push((seq, Choice { id: id.clone(), turn }));
    }
    if bytes > MAX_BATCH_BYTES {
        return Ok(None);
    }
    chosen.sort_by_key(|(seq, _)| *seq);
    Ok(Some(chosen.into_iter().map(|(_, c)| c).collect()))
}

pub(super) fn hash(v: &impl Serialize) -> Result<String> {
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(v)?)))
}

pub(super) fn body(chosen: Vec<Choice>) -> Value {
    json!({ "turns": chosen.into_iter().map(|c| c.turn).collect::<Vec<_>>() })
}
