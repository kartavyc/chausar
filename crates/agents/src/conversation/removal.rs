//! A review from agent history covers just one chat. Unlike deleting an
//! agent, this removes the selected chat even when other agents used it.
use super::*;
use sha2::{Digest, Sha256};

#[derive(Deserialize, JsonSchema)]
pub(super) struct RemoveConversation {
    pub id: String,
    pub reviewed: Option<String>,
}

#[derive(Serialize, JsonSchema)]
pub(super) struct ConversationRemovalReview {
    pub revision: String,
    title: String,
    messages: u32,
    active: usize,
    queued: u32,
    provider_copies: u32,
}

pub(super) fn review(db: &Connection, ws: &str, id: &str) -> Result<ConversationRemovalReview> {
    let chat = in_workspace(db, ws, id)?;
    if crate::queue::openai::private_chat(db, id)? {
        return Err(Error::not_found("conversation", id));
    }
    if !channel::children(db, ws, id)?.is_empty() {
        return Err(Error::conflict("Remove the discussions before deleting this team chat."));
    }
    let messages =
        db.query_row("SELECT count(*) FROM messages WHERE conversation_id=?", [id], |r| r.get(0))?;
    let provider_copies = db.query_row(
        "SELECT count(*) FROM (SELECT DISTINCT provider_id,session_key FROM agent_session_history WHERE conversation_id=?)",
        [id], |r| r.get(0))?;
    let gone = crate::gone::conversation_gone(db, id)?;
    let key = (ws, id, &chat.title, &chat.agent_ids, chat.state, &gone[0].version);
    let revision = hex::encode(Sha256::digest(serde_json::to_vec(&key)?));
    Ok(ConversationRemovalReview {
        revision,
        title: chat.title,
        messages,
        active: chat.active.len(),
        queued: chat.queued,
        provider_copies,
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("conversations.remove_preview", "Review deleting a conversation").ui_only().owner_only(),
        |c: Ctx, i: ById| async move {
            clear_channel::owner(&c)?;
            let ws = c.workspace()?;
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                review(&snapshot, ws, &i.id)
            })
        },
    );
}
