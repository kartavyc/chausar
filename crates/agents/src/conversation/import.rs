//! Selected, plain-text history only. Never resume another program's session, replay a tool,
//! impersonate an owner or start an agent. Only the client's reviewed selection crosses the wire.
use super::{Conversation, ConversationCreate, create, get, last_seq, reads};
use crate::message::{NewMessage, insert};
use crate::types::{ImportProvider, ImportSpeaker, Part, Sender};
use chausar_kernel::{Actor, Code, Ctx, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ImportedLine {
    speaker: ImportSpeaker,
    text: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ImportConversation {
    title: String,
    source: ImportProvider,
    agent_ids: Vec<String>,
    turns: Vec<ImportedLine>,
}

fn check(text: &str) -> Result<()> {
    if text.trim().is_empty() || text.contains('\0') || text.len() > 64 * 1024 {
        return Err(Error::invalid("Choose messages with text up to 64 KB each."));
    }
    if crate::redact::text(text) != text || text.contains("PRIVATE KEY-----") {
        return Err(Error::invalid("Leave out private sign-in details before saving a chat."));
    }
    Ok(())
}

fn save(c: Ctx, input: ImportConversation) -> Result<Conversation> {
    if !matches!(c.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can import a chat."));
    }
    if !c.is_host_owner() {
        return Err(Error::new(Code::Denied, "Import chats on the computer that runs Chausar."));
    }
    let ws = c.workspace()?.to_string();
    if input.turns.is_empty()
        || input.turns.len() > 200
        || input.turns.iter().map(|l| l.text.len()).sum::<usize>() > 256 * 1024
    {
        return Err(Error::invalid("Select up to 200 messages totalling at most 256 KB."));
    }
    let title = input.title.trim();
    if title.chars().count() > 120 || title.contains(['\n', '\r']) {
        return Err(Error::invalid("Use a chat title of up to 120 characters on one line."));
    }
    check(title)?;
    for line in &input.turns {
        check(&line.text)?;
    }
    c.write(|tx| {
        let chat = create(
            tx,
            &ws,
            ConversationCreate {
                title: Some(title.to_owned()),
                agent_ids: input.agent_ids,
                origin: Some("history_import".into()),
                ..Default::default()
            },
        )?;
        for line in input.turns {
            let body = Part::ImportedTurn { source: input.source, speaker: line.speaker, text: line.text };
            insert(tx, NewMessage::new(&ws, &chat.id, &Sender::Chausar, vec![body]))?;
        }
        reads::save(tx, &chat.id, None, last_seq(tx, &chat.id)?, false)?;
        get(tx, &chat.id)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("conversations.import", "Import a chat").ui_only().describe(
            "Keep selected messages from another app as quotations in a new conversation. No reply starts.",
        ),
        |c: Ctx, i: ImportConversation| async move { save(c, i) },
    );
}
