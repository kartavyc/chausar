//! An exclusion belongs to one occurrence in one message. The file and the
//! transcript remain available to readers, including other members of a group.
use super::{Message, MessageState, forget_sessions, get, in_workspace, index};
use crate::{
    conversation,
    types::{Part, Sender, plain},
};
use chausar_kernel::{Actor, Code, Ctx, Error, Ms, NewEvent, Op, Result, Role, Setup};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ExcludeImage {
    conversation_id: String,
    message_id: String,
    part: u32,
    file_id: String,
    expected_updated_at: Ms,
}

fn changed() -> Error {
    Error::conflict("This attachment changed. Check the message again.")
}

fn exclude(c: Ctx, i: ExcludeImage) -> Result<Message> {
    let ws = c.workspace()?;
    c.write(|tx| {
        match &c.actor {
            Actor::Owner => {}
            Actor::Person { role: Role::Member, device_id } if tx.member_can_write(device_id, ws)? => {}
            _ => return Err(Error::new(Code::Denied, "Only the sender can exclude an image.")),
        }
        let m = in_workspace(tx, ws, &i.message_id)?;
        if m.conversation_id != i.conversation_id || m.sender != Sender::of(&c.actor) {
            return Err(Error::not_found("message", &i.message_id));
        }
        conversation::in_workspace(tx, ws, &m.conversation_id)?;
        let Some(Part::File { file_id, mime, excluded_at, .. }) = m.parts.get(i.part as usize) else {
            return Err(changed());
        };
        if m.state != MessageState::Complete || file_id != &i.file_id || !mime.starts_with("image/") {
            return Err(changed());
        }
        // A lost response can be retried, even if another image has since changed.
        if excluded_at.is_some() {
            return super::ops::single(tx, true, m);
        }
        if m.updated_at != i.expected_updated_at {
            return Err(changed());
        }
        // Match the stored index too. Never redirect an action through a gap
        // in the saved parts, or replace unrelated fields from a newer client.
        if tx.execute(
            "UPDATE message_parts SET body=json_set(body,'$.excluded_at',?1)
             WHERE message_id=?2 AND idx=?3 AND json_extract(body,'$.type')='file'
             AND json_extract(body,'$.file_id')=?4 AND json_extract(body,'$.mime')=?5",
            params![tx.now, m.id, i.part, file_id, mime],
        )? != 1
        {
            return Err(changed());
        }
        index(tx, &m.id)?;
        tx.execute(
            "UPDATE messages SET updated_at=max(updated_at,?1+1) WHERE id=?2",
            params![m.updated_at, m.id],
        )?;
        // An earlier 'answer again' can still be waiting with a plain-text copy.
        tx.execute(
            "UPDATE run_inputs SET text=(SELECT text FROM messages WHERE id=?1)
             WHERE kind='message' AND ref=?1 AND text=?2",
            params![m.id, plain(&m.parts)],
        )?;
        forget_sessions(tx, &m.conversation_id, m.seq)?;
        tx.emit(NewEvent::new(
            ws,
            "messages",
            "updated",
            &m.id,
            json!({"conversation_id":m.conversation_id, "image_excluded":true}),
        ))?;
        super::ops::single(tx, true, get(tx, &m.id)?)
    })
}

/// A session or summary started before an exclusion may arrive after we
/// discarded the old context. Never let that result seed another turn.
pub(crate) fn excluded_since(db: &Connection, chat: &str, mark: i64) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM events WHERE seq>? AND topic='messages' AND kind='updated'
          AND json_extract(data,'$.image_excluded')=1 AND json_extract(data,'$.conversation_id')=?)",
        params![mark, chat],
        |r| r.get(0),
    )?)
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("messages.exclude_image", "Exclude an image from future AI replies").ui_only().for_team(),
        |c: Ctx, i: ExcludeImage| async move { exclude(c, i) },
    );
}
