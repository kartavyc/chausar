//! A model selection belongs to one chat. Each run takes a snapshot before it starts.
use crate::conversation::{self, Conversation, ConversationKind, ConversationState, NextChatAi};
use chausar_kernel::{Ctx, Error, NewEvent, Op, Result, Setup, Tx};
use chausar_providers::{Choice, ProviderHub};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
struct ChooseAi {
    id: String,
    /// None restores each agent's own model.
    choice: Option<Choice>,
    /// Do not overwrite a different choice made in another window.
    previous: Option<Choice>,
}

pub(crate) fn decode(raw: Option<String>) -> Result<Option<Choice>> {
    Ok(raw.map(|s| serde_json::from_str(&s)).transpose()?)
}

pub(crate) fn selected(db: &Connection, ws: &str, chat: &str) -> Result<Option<Choice>> {
    decode(db.query_row(
        "SELECT p.ai_choice FROM conversations c JOIN conversations p ON p.id=coalesce(c.channel_id,c.id) AND p.workspace_id=c.workspace_id WHERE c.id=? AND c.workspace_id=?",
        [chat, ws],
        |row| row.get(0),
    )?)
}

/// Only switch a session between requests. A provider can keep its previous model when resumed.
fn apply(tx: &Tx, chat: &Conversation, choice: Option<&Choice>) -> Result<()> {
    for id in conversation::channel::children(tx, &chat.workspace_id, &chat.id)? {
        crate::session::drop_all(tx, &id, None, None)?;
        tx.emit(NewEvent::new(
            &chat.workspace_id,
            "conversations",
            "updated",
            &id,
            json!({"audience_changed":true}),
        ))?;
    }
    crate::session::drop_all(tx, &chat.id, None, None)?;
    tx.execute(
        "UPDATE conversations SET ai_choice=?, next_ai=NULL, updated_at=? WHERE id=? AND workspace_id=?",
        params![choice.map(serde_json::to_string).transpose()?, tx.now, chat.id, chat.workspace_id],
    )?;
    tx.emit(NewEvent::new(&chat.workspace_id, "conversations", "updated", &chat.id, json!({})))?;
    Ok(())
}

pub(crate) fn when_idle(tx: &Tx, chat: &Conversation) -> Result<()> {
    if let Some(next) = &chat.next_ai
        && chat.active.is_empty()
        && chat.queued == 0
    {
        // As with an immediate choice, the next run still resolves the account and checks access.
        apply(tx, chat, next.choice.as_ref())?;
    }
    Ok(())
}

fn changed() -> Error {
    Error::conflict("The AI for this chat changed in another window.")
        .recovery("Check the current choice and try again.")
}

fn validate(c: &Ctx, tx: &Tx, chat: &Conversation, choice: Option<&Choice>) -> Result<()> {
    if chat.channel_id.is_some()
        || chat.kind == ConversationKind::Work
        || chat.state == ConversationState::Archived
    {
        return Err(Error::invalid("Choose an AI in an open chat."));
    }
    if let Some(pick) = choice {
        let hub = c.k.ext::<ProviderHub>().ok_or_else(|| Error::internal("missing provider hub"))?;
        hub.check_pick(tx, &chat.workspace_id, pick)?;
    }
    Ok(())
}

pub(crate) fn choose_now(c: &Ctx, tx: &Tx, chat: &Conversation, choice: Option<&Choice>) -> Result<()> {
    validate(c, tx, chat, choice)?;
    apply(tx, chat, choice)
}

fn choose(c: Ctx, i: ChooseAi) -> Result<Conversation> {
    let ws = c.workspace()?;
    c.write(|tx| {
        let chat = conversation::in_workspace(tx, ws, &i.id)?;
        if chat.choice == i.choice {
            return Ok(chat);
        }
        if chat.choice != i.previous || chat.next_ai.is_some() {
            return Err(changed());
        }
        if !chat.active.is_empty() || chat.queued > 0 {
            return Err(Error::conflict("Finish or remove pending messages before switching AI."));
        }
        choose_now(&c, tx, &chat, i.choice.as_ref())?;
        conversation::get(tx, &i.id)
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ScheduleAi {
    id: String,
    /// The current choice and scheduled change seen when the owner opened the picker.
    previous: Option<Choice>,
    previous_next: Option<NextChatAi>,
    /// None cancels the change. A choice of None inside the change restores agent settings.
    next: Option<NextChatAi>,
}

fn schedule(c: Ctx, i: ScheduleAi) -> Result<Conversation> {
    let ws = c.workspace()?;
    c.write(|tx| {
        let chat = conversation::in_workspace(tx, ws, &i.id)?;
        if chat.choice != i.previous || chat.next_ai != i.previous_next {
            return Err(changed());
        }
        if chat.active.is_empty() && chat.queued == 0 {
            return Err(Error::conflict("This chat has finished its work. Reopen the AI picker."));
        }
        // Choosing the current AI again cancels a pending change, including a pending reset.
        let next = i.next.filter(|n| n.choice != chat.choice);
        validate(&c, tx, &chat, next.as_ref().and_then(|n| n.choice.as_ref()))?;
        tx.execute(
            "UPDATE conversations SET next_ai=?, updated_at=? WHERE id=? AND workspace_id=?",
            params![next.as_ref().map(serde_json::to_string).transpose()?, tx.now, i.id, ws],
        )?;
        tx.emit(NewEvent::new(ws, "conversations", "updated", &i.id, json!({})))?;
        conversation::get(tx, &i.id)
    })
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("conversations.schedule_ai", "Change AI after this chat finishes its work")
            .describe("Set, replace or cancel the AI choice that takes effect when this chat has no active work or queued messages.")
            .ui_only(),
        |c: Ctx, i: ScheduleAi| async move { schedule(c, i) },
    );
    s.ops.add(
        Op::write("conversations.choose_ai", "Choose the AI for this chat")
            .describe("Choose a connected AI and model for future replies in one idle chat, or clear the choice to follow each agent again.")
            .ui_only(),
        |c: Ctx, i: ChooseAi| async move { choose(c, i) },
    );
}
