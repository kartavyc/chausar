//! Return one finished reply to the main chat without copying side-chat content.

use super::{Message, MessageState, NewMessage, get};
use crate::access;
use crate::conversation::{self, Conversation, ConversationKind, ConversationState};
use crate::queue::{self, MessageSend};
use crate::run::{Run, RunKind, RunState, waits::kind};
use crate::types::{CardKind, Part, Sender};
use chausar_kernel::{Actor, ById, Code, Ctx, Error, Op, Result, Setup, Tx, new_id};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

const RETURN: &str = "side_result";

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct StartSideWork {
    conversation_id: String,
    parent_id: String,
    agent_id: String,
    text: String,
}

#[derive(Serialize, JsonSchema)]
struct SideResult {
    conversation_id: String,
    message_id: String,
    text: String,
}

fn destination(db: &Connection, side: &Conversation, parent_id: &str) -> Result<Option<Conversation>> {
    if side.kind != ConversationKind::Side
        || side.parent_id.as_deref() != Some(parent_id)
        || side.origin.starts_with(conversation::message_sides::PREFIX)
    {
        return Ok(None);
    }
    let parent = match conversation::in_workspace(db, &side.workspace_id, parent_id) {
        Ok(parent) => parent,
        Err(e) if e.code == Code::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    Ok((matches!(parent.kind, ConversationKind::Direct | ConversationKind::Group)
        && parent.channel_id.is_none()
        && parent.origin != "history_import"
        && access::same_chat_readers(db, &side.workspace_id, &side.id, &parent.id)?)
    .then_some(parent))
}

pub(crate) fn check_start(tx: &Tx, side: &Conversation, parent: &str) -> Result<()> {
    if !destination(tx, side, parent)?.is_some_and(|p| p.state != ConversationState::Archived) {
        return Err(Error::conflict("This result can only return to a main chat with the same readers."));
    }
    if side.state != ConversationState::Open || !side.active.is_empty() || side.queued > 0 {
        return Err(Error::conflict("The side chat must be open and idle to send a result back."));
    }
    Ok(())
}

pub(crate) fn remember(tx: &Tx, run: &str, parent: &str) -> Result<()> {
    // Turn zero is internal metadata. It never enters the model's input.
    tx.execute(
        "INSERT INTO run_inputs(run_id,kind,ref,text,turn,at) VALUES(?,?,?,'',0,?)",
        params![run, RETURN, parent, tx.now],
    )?;
    Ok(())
}

fn result_text<'a>(message: &'a Message, result: Option<&str>) -> Option<&'a str> {
    let result = result?;
    let text = message.parts.iter().rev().find_map(|p| match p {
        Part::Text { text } if !text.trim().is_empty() => Some(text.as_str()),
        _ => None,
    })?;
    (text == result && crate::redact::safe_to_share(text)).then_some(text)
}

pub(crate) fn post(tx: &Tx, run: &Run) -> Result<()> {
    if run.kind != RunKind::Chat
        || run.state != RunState::Done
        || (run.actor != Actor::Owner && run.side_approval.is_none())
    {
        return Ok(());
    }
    let Some((marker, parent)) = tx.query_row(
        "SELECT id,ref FROM run_inputs WHERE run_id=? AND kind=? AND turn=0 AND text='' AND ref IS NOT NULL",
        params![run.id, RETURN],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
    ).optional()? else { return Ok(()) };
    let side = conversation::in_workspace(tx, &run.workspace_id, &run.conversation_id)?;
    if side.state == ConversationState::Archived
        || !destination(tx, &side, &parent)?.is_some_and(|p| p.state != ConversationState::Archived)
        || (run.side_approval.is_some()
            && !crate::side_work::same_readers(tx, &run.id, &run.workspace_id, &parent, &side.id)?)
    {
        return Ok(());
    }
    // A correction can redirect the work after it was opted in. Do not post
    // an answer to instructions other than the request that started this run.
    let unchanged: bool = tx.query_row(
        "SELECT count(*)=1 AND count(m.id)=1
         FROM run_inputs i LEFT JOIN messages m ON m.id=i.ref AND m.edited_at IS NULL
         WHERE i.run_id=? AND i.kind=?",
        params![run.id, kind::MESSAGE],
        |r| r.get(0),
    )?;
    if !unchanged {
        return Ok(());
    }
    let source: Option<String> = tx
        .query_row(
            "SELECT id FROM messages WHERE workspace_id=? AND conversation_id=? AND run_id=? AND turn=?
         AND sender='agent' AND agent_id=? AND state='complete' ORDER BY seq DESC LIMIT 1",
            params![run.workspace_id, run.conversation_id, run.id, run.turn, run.agent_id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(source) = source else { return Ok(()) };
    if result_text(&get(tx, &source)?, run.result.as_deref()).is_none() {
        return Ok(());
    }
    // The origin is internal to the part. A message list, event or export
    // rendered from the main transcript carries only the card's own id.
    let card = new_id("msg");
    super::insert(
        tx,
        NewMessage {
            id: Some(card.clone()),
            ..NewMessage::new(
                &run.workspace_id,
                &parent,
                &Sender::Chausar,
                vec![Part::Card { kind: CardKind::SideResult, id: card.clone() }],
            )
        },
    )?;
    tx.execute("UPDATE message_parts SET item=? WHERE message_id=? AND idx=0", params![source, card])?;
    // Record the origin and post the card in the same transaction as Done.
    tx.execute("UPDATE run_inputs SET text=? WHERE id=?", params![source, marker])?;
    Ok(())
}

fn read(db: &Connection, ws: &str, id: &str) -> Result<Option<SideResult>> {
    let card = get(db, id)?;
    if card.workspace_id != ws || card.sender != Sender::Chausar {
        return Err(Error::not_found("message", id));
    }
    if !matches!(card.parts.as_slice(), [Part::Card { kind: CardKind::SideResult, id: own }] if own == id) {
        return Ok(None);
    }
    let source: Option<String> =
        db.query_row("SELECT item FROM message_parts WHERE message_id=? AND idx=0", [id], |r| r.get(0))?;
    let Some(source) = source else { return Ok(None) };
    let message = match get(db, &source) {
        Ok(m) if m.workspace_id == ws && m.state == MessageState::Complete => m,
        Ok(_) => return Ok(None),
        Err(e) if e.code == Code::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let Some(run_id) = message.run_id.as_deref() else { return Ok(None) };
    let side = conversation::in_workspace(db, ws, &message.conversation_id)?;
    if destination(db, &side, &card.conversation_id)?.is_none() {
        return Ok(None);
    }
    let result: Option<(String, Option<String>)> = db
        .query_row(
            "SELECT r.result,r.key FROM run_inputs i JOIN runs r ON r.id=i.run_id
         WHERE i.run_id=? AND i.kind=? AND i.turn=0 AND i.ref=? AND i.text=?
         AND r.workspace_id=? AND r.conversation_id=? AND r.state='done' AND r.kind='chat' AND r.result IS NOT NULL",
            params![run_id, RETURN, card.conversation_id, source, ws, side.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((result, key)) = result else { return Ok(None) };
    if crate::side_work::approval_key(RunKind::Chat, key).is_some()
        && !crate::side_work::same_readers(db, run_id, ws, &card.conversation_id, &side.id)?
    {
        return Ok(None);
    }
    Ok(result_text(&message, Some(&result)).map(str::to_owned).map(|text| SideResult {
        conversation_id: side.id,
        message_id: message.id,
        text,
    }))
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("messages.start_side_work", "Start side work and return the result").ui_only(),
        |c: Ctx, i: StartSideWork| async move {
            if c.actor != Actor::Owner {
                return Err(Error::new(
                    Code::Denied,
                    "Only the owner can send a side result to the main chat.",
                ));
            }
            queue::send_checked(
                &c,
                MessageSend {
                    conversation_id: i.conversation_id,
                    text: i.text,
                    expected_agents: Some(vec![i.agent_id]),
                    ..Default::default()
                },
                None,
                Some(&i.parent_id),
            )
            .await
        },
    );
    s.ops.add(
        Op::read("messages.side_result", "Read a finished side result").ui_only(),
        |c: Ctx, i: ById| async move {
            if !matches!(c.actor, Actor::Owner | Actor::Person { .. }) {
                return Err(chausar_kernel::people::nothing_here());
            }
            c.read(|db| read(db, c.workspace()?, &i.id))
        },
    );
}
