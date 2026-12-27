//! A model selection belongs to one chat. Each run takes a snapshot before it starts.
use crate::conversation::{self, Conversation, ConversationKind, ConversationState};
use chausar_kernel::{Ctx, Error, NewEvent, Op, Result, Setup};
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
        "SELECT ai_choice FROM conversations WHERE id=? AND workspace_id=?",
        [chat, ws],
        |row| row.get(0),
    )?)
}

fn choose(c: Ctx, i: ChooseAi) -> Result<Conversation> {
    let ws = c.workspace()?;
    c.write(|tx| {
        let chat = conversation::in_workspace(tx, ws, &i.id)?;
        if chat.choice == i.choice {
            return Ok(chat);
        }
        if chat.choice != i.previous {
            return Err(Error::conflict("The AI for this chat changed in another window.")
                .recovery("Check the current choice and try again."));
        }
        if chat.kind == ConversationKind::Work || chat.state == ConversationState::Archived {
            return Err(Error::invalid("Choose an AI in an open chat."));
        }
        if !chat.active.is_empty() || chat.queued > 0 {
            return Err(Error::conflict("Finish or remove pending messages before switching AI."));
        }
        if let Some(pick) = &i.choice {
            let hub = c.k.ext::<ProviderHub>().ok_or_else(|| Error::internal("missing provider hub"))?;
            hub.check_pick(tx, ws, pick)?;
        }
        // A provider session can keep its previous model. Rebuild from the saved conversation
        // on the next turn rather than resuming a session with a different configuration.
        crate::session::drop_all(tx, &i.id, None, None)?;
        tx.execute(
            "UPDATE conversations SET ai_choice=?, updated_at=? WHERE id=? AND workspace_id=?",
            params![i.choice.as_ref().map(serde_json::to_string).transpose()?, tx.now, i.id, ws],
        )?;
        tx.emit(NewEvent::new(ws, "conversations", "updated", &i.id, json!({})))?;
        conversation::get(tx, &i.id)
    })
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("conversations.choose_ai", "Choose the AI for this chat")
            .describe("Choose a connected AI and model for future replies in one idle chat, or clear the choice to follow each agent again.")
            .ui_only(),
        |c: Ctx, i: ChooseAi| async move { choose(c, i) },
    );
}
