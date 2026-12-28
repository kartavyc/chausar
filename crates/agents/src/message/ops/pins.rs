use super::{MessagePin, get, human_reader, in_workspace, visible};
use crate::message::Message;
use chausar_kernel::{Ctx, Error, NewEvent, Result, forget::GONE};
use rusqlite::{named_params, params};
use serde_json::json;

const MAX_PINS: u32 = 20;

// Privacy erasure can leave the message row and its pin flag behind. Omit empty rows and
// erasure markers from both the pin list and the cap. A Team post may still have attachments.
pub(super) const HAS_CONTENT: &str = "EXISTS (
    SELECT 1 FROM message_parts part WHERE part.message_id=messages.id
    AND NOT (part.body->>'$.text' IS :forgotten AND (
        part.body->>'$.type' IN ('note','text') OR
        (part.body->>'$.type'='team_post' AND coalesce(json_array_length(part.body,'$.attachments'),0)=0)
    )))";

pub(super) fn set(ctx: &Ctx, input: MessagePin) -> Result<Message> {
    let ws = ctx.workspace()?;
    let human = human_reader(&ctx.actor);
    // The kernel opens an immediate transaction, so two requests cannot take the same slot.
    ctx.write(|tx| {
        let message = visible(tx, human, in_workspace(tx, ws, &input.id)?)?;
        if message.pinned == input.pinned {
            return Ok(message);
        }
        if input.pinned {
            let has_content = tx
                .prepare_cached(&format!("SELECT 1 FROM messages WHERE id=:id AND {HAS_CONTENT}"))?
                .exists(named_params! { ":id": input.id, ":forgotten": GONE })?;
            if !has_content {
                return Err(Error::not_found("message", &input.id));
            }
            // The room has one cap, including Team pins that are only shown to human readers.
            let full = tx
                .prepare_cached(&format!(
                    "SELECT 1 FROM messages WHERE workspace_id=:workspace AND conversation_id=:conversation
                     AND pinned=1 AND {HAS_CONTENT} LIMIT 1 OFFSET :offset",
                ))?
                .exists(named_params! {
                    ":workspace": ws,
                    ":conversation": message.conversation_id,
                    ":forgotten": GONE,
                    ":offset": MAX_PINS - 1,
                })?;
            if full {
                return Err(Error::conflict("Unpin a message before adding another."));
            }
        }
        tx.execute("UPDATE messages SET pinned=? WHERE id=?", params![input.pinned, input.id])?;
        tx.emit(NewEvent::new(
            ws,
            "messages",
            "updated",
            &input.id,
            json!({"conversation_id": message.conversation_id}),
        ))?;
        visible(tx, human, get(tx, &input.id)?)
    })
}
