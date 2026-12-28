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
    /// An ordered list for this work chat. None follows the agent and workspace.
    backups: Option<Vec<Choice>>,
    /// The backup list seen when the owner opened the picker.
    previous_backups: Option<Vec<Choice>>,
}

// Keep the existing on-disk shape when this chat inherits its backups.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Selection {
    Local { choice: Option<Choice>, backups: Vec<Choice> },
    Inherited(Choice),
}

pub(crate) fn decode(raw: Option<String>) -> Result<(Option<Choice>, Option<Vec<Choice>>)> {
    Ok(match raw.map(|s| serde_json::from_str(&s)).transpose()? {
        Some(Selection::Local { choice, backups }) => (choice, Some(backups)),
        Some(Selection::Inherited(choice)) => (Some(choice), None),
        None => (None, None),
    })
}

pub(crate) fn selected(
    db: &Connection,
    ws: &str,
    chat: &str,
) -> Result<(Option<Choice>, Option<Vec<Choice>>)> {
    decode(db.query_row(
        "SELECT p.ai_choice FROM conversations c JOIN conversations p ON p.id=coalesce(c.channel_id,c.id) AND p.workspace_id=c.workspace_id WHERE c.id=? AND c.workspace_id=?",
        [chat, ws],
        |row| row.get(0),
    )?)
}

/// Only switch a session between requests. A provider can keep its previous model when resumed.
fn apply(tx: &Tx, chat: &Conversation, choice: Option<Choice>, backups: Option<Vec<Choice>>) -> Result<()> {
    if chat.choice != choice {
        crate::next_message::invalidate_chat(tx, &chat.workspace_id, &chat.id)?;
    }
    let saved = match backups {
        Some(backups) => Some(Selection::Local { choice, backups }),
        None => choice.map(Selection::Inherited),
    };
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
        params![saved.as_ref().map(serde_json::to_string).transpose()?, tx.now, chat.id, chat.workspace_id],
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
        apply(tx, chat, next.choice.clone(), None)?;
    }
    Ok(())
}

fn changed() -> Error {
    Error::conflict("The AI for this chat changed in another window.")
        .recovery("Check the current choice and try again.")
}

fn editable_work(chat: &Conversation) -> bool {
    chat.parent_id.is_none()
        && chat.routine_run_id.is_none()
        && chat.about.as_ref().is_some_and(|about| {
            matches!((chat.origin.as_str(), about.kind.as_str()), ("task", "task") | ("agents", "teammate"))
        })
}

fn validate_chat(chat: &Conversation, backups: Option<&[Choice]>) -> Result<()> {
    if chat.channel_id.is_some()
        || chat.state == ConversationState::Archived
        || (chat.kind == ConversationKind::Work && !editable_work(chat))
        || (chat.kind != ConversationKind::Work && backups.is_some())
    {
        return Err(Error::invalid("Choose an AI in an open chat."));
    }
    Ok(())
}

fn validate_picks(
    c: &Ctx,
    tx: &Tx,
    chat: &Conversation,
    choice: Option<&Choice>,
    backups: &[Choice],
) -> Result<()> {
    if (choice.is_some() || !backups.is_empty())
        && crate::agent::required_ai::read(tx, &chat.workspace_id)?.is_some()
    {
        return Err(crate::agent::required_ai::refused());
    }
    let mut seen = std::collections::HashSet::new();
    for pick in choice.into_iter().chain(backups) {
        let hub = c.k.ext::<ProviderHub>().ok_or_else(|| Error::internal("missing provider hub"))?;
        hub.check_pick(tx, &chat.workspace_id, pick)?;
        if !seen.insert(&pick.provider_id) {
            return Err(Error::invalid("Choose each AI account only once."));
        }
    }
    Ok(())
}

pub(crate) fn choose_now(c: &Ctx, tx: &Tx, chat: &Conversation, choice: Option<&Choice>) -> Result<()> {
    validate_chat(chat, None)?;
    validate_picks(c, tx, chat, choice, &[])?;
    apply(tx, chat, choice.cloned(), None)
}

fn check_change(chat: &Conversation, i: &ChooseAi) -> Result<bool> {
    if chat.choice == i.choice && chat.ai_backups == i.backups {
        return Ok(false);
    }
    if chat.choice != i.previous || chat.ai_backups != i.previous_backups || chat.next_ai.is_some() {
        return Err(changed());
    }
    if !chat.active.is_empty() || chat.queued > 0 {
        return Err(Error::conflict("Finish or remove pending messages before switching AI."));
    }
    validate_chat(chat, i.backups.as_deref())?;
    Ok(true)
}

async fn refresh_picks(c: &Ctx, choice: Option<&Choice>, backups: &[Choice]) {
    let ids: Vec<_> =
        choice.into_iter().chain(backups).filter_map(|pick| pick.provider_id.as_deref()).collect();
    if !ids.is_empty()
        && let Some(hub) = c.k.ext::<ProviderHub>()
    {
        hub.refresh_programs(c, Some(&ids)).await;
    }
}

async fn choose(c: Ctx, i: ChooseAi) -> Result<Conversation> {
    let ws = c.workspace()?;
    let backups = i.backups.as_deref().unwrap_or_default();
    if (i.choice.is_some() || !backups.is_empty())
        && c.read(|db| check_change(&conversation::in_workspace(db, ws, &i.id)?, &i))?
    {
        refresh_picks(&c, i.choice.as_ref(), backups).await;
    }
    c.write(|tx| {
        let chat = conversation::in_workspace(tx, ws, &i.id)?;
        if !check_change(&chat, &i)? {
            return Ok(chat);
        }
        validate_picks(&c, tx, &chat, i.choice.as_ref(), i.backups.as_deref().unwrap_or_default())?;
        apply(tx, &chat, i.choice, i.backups)?;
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

fn scheduled<'a>(chat: &Conversation, i: &'a ScheduleAi) -> Result<Option<&'a NextChatAi>> {
    if chat.choice != i.previous || chat.next_ai != i.previous_next {
        return Err(changed());
    }
    if chat.active.is_empty() && chat.queued == 0 {
        return Err(Error::conflict("This chat has finished its work. Reopen the AI picker."));
    }
    // Work chats wait for an idle point before the owner can review a new route.
    // In particular, do not stage a change behind work that needs approval or is blocked.
    if chat.kind == ConversationKind::Work {
        return Err(Error::conflict("Finish or remove pending messages before switching AI."));
    }
    validate_chat(chat, None)?;
    // Choosing the current AI again cancels a pending change, including a pending reset.
    Ok(i.next.as_ref().filter(|n| n.choice != chat.choice))
}

async fn schedule(c: Ctx, i: ScheduleAi) -> Result<Conversation> {
    let ws = c.workspace()?;
    if i.next.as_ref().is_some_and(|n| n.choice.is_some()) {
        let choice = c.read(|db| {
            let chat = conversation::in_workspace(db, ws, &i.id)?;
            Ok(scheduled(&chat, &i)?.and_then(|n| n.choice.as_ref()))
        })?;
        refresh_picks(&c, choice, &[]).await;
    }
    c.write(|tx| {
        let chat = conversation::in_workspace(tx, ws, &i.id)?;
        let next = scheduled(&chat, &i)?;
        validate_picks(&c, tx, &chat, next.and_then(|n| n.choice.as_ref()), &[])?;
        tx.execute(
            "UPDATE conversations SET next_ai=?, updated_at=? WHERE id=? AND workspace_id=?",
            params![next.map(serde_json::to_string).transpose()?, tx.now, i.id, ws],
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
        schedule,
    );
    s.ops.add(
        Op::write("conversations.choose_ai", "Choose the AI for this chat")
            .describe("Choose a connected AI and model for future replies in one idle chat, or clear the choice to follow each agent again.")
            .ui_only(),
        choose,
    );
}
