//! What can be asked of a conversation's queue, and sending itself.

use super::{
    ConversationState, MessageSend, QueueEvent, QueueMachine, QueueState, changed, check_recipient, item,
    list, send,
};
use crate::conversation;
use crate::run::flow;
use crate::types::*;
use chausar_kernel::{Actor, Code, Ctx, DONE, Error, Op, Result, Setup};
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct QueueOf {
    pub conversation_id: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct QueueSnapshot {
    pub text: String,
    pub state: QueueState,
}
impl QueueSnapshot {
    fn check(&self, message: &super::QueuedMessage) -> Result<()> {
        if self.text != message.text || self.state != message.state {
            return Err(Error::conflict("This message changed or is on hold. Check the queue again."));
        }
        Ok(())
    }
}

#[derive(Deserialize, JsonSchema)]
struct QueueChange {
    id: String,
    /// What was on screen when the person made this choice. Older callers pass the id alone.
    #[serde(default)]
    seen: Option<QueueSnapshot>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct QueueEdit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<QueueSnapshot>,
    pub id: String,
    pub text: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct QueueReorder {
    pub conversation_id: String,
    /// Every waiting message, in the new order.
    pub ids: Vec<String>,
}

pub(super) fn require_author(c: &Ctx, sender: &Sender) -> Result<()> {
    if &Sender::of(&c.actor) != sender {
        return Err(Error::new(
            chausar_kernel::Code::Denied,
            "Only the author can change a waiting message.",
        ));
    }
    Ok(())
}

#[derive(Deserialize, JsonSchema)]
struct QueueContinue {
    id: String,
    #[serde(default)]
    expected: Option<chausar_kernel::tool_choice::RequestedTool>,
    #[serde(default)]
    expected_text: Option<String>,
}

fn queue_event(
    c: &Ctx,
    id: &str,
    e: QueueEvent,
    seen: Option<&QueueContinue>,
    snapshot: Option<&QueueSnapshot>,
) -> Result<()> {
    let ws = c.workspace()?.to_string();
    c.write(|tx| {
        let mut m = item(tx, &ws, id)?;
        let handoff = m.reason == super::handoff::LIMIT && matches!(e, QueueEvent::Continue);
        if handoff && c.actor != Actor::Owner {
            return Err(Error::new(
                Code::Denied,
                "Only the owner can continue a handoff that reached its limit.",
            ));
        }
        if !(c.actor == Actor::Owner && (handoff || matches!(e, QueueEvent::Cancel))) {
            require_author(c, &m.sender)?;
        }
        // Owner devices share a sender. Even a matching snapshot cannot prove
        // that the window asking to remove the message holds the edit.
        if matches!(e, QueueEvent::Cancel) && m.state == QueueState::Held {
            return Err(Error::conflict(
                "This message is being edited. Wait for the edit to finish before removing it.",
            ));
        }
        if let Some(snapshot) = snapshot {
            snapshot.check(&m)?;
        }
        if let Some(seen) = seen {
            let text_changed = match &seen.expected_text {
                Some(text) => text != &m.text,
                None => m.requested_tool.is_some()
                    || matches!(m.reason.as_str(), super::correction::MISSED | super::correction::UNCONFIRMED),
            };
            if text_changed || seen.expected != m.requested_tool {
                return Err(Error::conflict("This message changed or is on hold. Check the queue again."));
            }
        }
        if matches!(e, QueueEvent::Continue | QueueEvent::Release) {
            let chat = conversation::in_workspace(tx, &ws, &m.conversation_id)?;
            if handoff && !super::handoff::check_held(tx, &chat, &m)? {
                return Err(Error::conflict("The agent for this message changed. Check the chat again."));
            }
            check_recipient(tx, &chat, &m.to, m.sender.agent_id())?;
            if !super::reply_available(tx, &chat, m.reply_to.as_deref())? {
                return Err(Error::conflict("The agent for this message changed. Check the chat again."));
            }
            super::skills::verify(tx, &chat, &m)?;
            super::request::check(tx, &chat, &m)?;
            if m.text.is_empty() && super::quotes::held_without_content(tx, &chat, &m.files)? {
                return Err(super::quotes::removed_from_queue());
            }
            super::owner_origin::queue_changed(tx, c, &mut m)?;
            tx.execute(
                "UPDATE queued_messages SET reason=CASE WHEN reason IN ('steer_missed','steer_unconfirmed')
                 THEN 'steer_next' ELSE '' END WHERE id=? AND reason IN
                 ('recipient_unavailable','skill_unavailable','tool_unavailable','quote_unavailable','steer_missed','steer_unconfirmed')",
                [id],
            )?;
        }
        tx.advance::<QueueMachine>(id, e, None)?;
        super::voice::discard(c, id);
        changed(tx, &ws, &m.conversation_id)?;
        flow::next(tx, &m.conversation_id)
    })
}

pub(crate) fn register(s: &mut Setup) {
    s.job(super::program::JOB, super::program::Resume);
    super::delivery::register(s);
    super::voice::register(s);
    super::openai::register(s);
    super::channel_routing::register(s);
    s.machine::<QueueMachine>();
    super::computer::register(s);
    super::browser_excerpt::register(s);
    super::route::register(s);
    super::request::register(s);
    super::skills::register(s);
    let o = &mut s.ops;
    o.add(
        Op::write("messages.send", "Send a message")
            .describe("Say something in a conversation. Starts work, joins the work in progress, or waits in the queue."),
        |c: Ctx, i: MessageSend| async move { send(&c, i).await },
    );
    o.add(Op::read("messages.queue", "Messages waiting their turn"), |c: Ctx, i: QueueOf| async move {
        let ws = c.workspace()?.to_string();
        c.read(|db| {
            let chat = conversation::in_workspace(db, &ws, &i.conversation_id)?;
            let mut rows = super::request::visible(list(db, &chat.id)?, &c.actor);
            if chat.state == ConversationState::Open
                && chat.channel_state != Some(ConversationState::Archived)
                && rows.iter().any(|m| m.state == QueueState::Waiting)
            {
                let full = conversation::limits::other_room_fills_channel(db, &chat)?;
                let program = chausar_providers::manage::ProgramHold::read(db)?;
                // Capacity is shared with other rooms. Do not identify their work or readers.
                for row in &mut rows {
                    match row.state {
                        QueueState::Held => break,
                        QueueState::Waiting if row.reason != super::handoff::LIMIT => {
                            if let Some(hold) = &program
                                && super::program::affected(db, &chat, row, hold)?
                            {
                                row.reason = super::program::reason(hold).into();
                            } else if full {
                                row.reason = "channel_capacity".into();
                            }
                        }
                        _ => {}
                    }
                }
            }
            Ok(rows)
        })
    });
    o.add(
        Op::write("messages.queue_hold", "Hold a queued message while editing it").ui_only().for_team(),
        |c: Ctx, i: QueueChange| async move {
            queue_event(&c, &i.id, QueueEvent::Hold, None, i.seen.as_ref())?;
            Ok(DONE)
        },
    );
    o.add(
        Op::write("messages.queue_release", "Put a held message back in line").ui_only().for_team(),
        |c: Ctx, i: QueueChange| async move {
            queue_event(&c, &i.id, QueueEvent::Release, None, i.seen.as_ref())?;
            Ok(DONE)
        },
    );
    o.add(
        Op::write("messages.queue_continue", "Send a message held after Stop").ui_only().for_team(),
        |c: Ctx, i: QueueContinue| async move {
            queue_event(&c, &i.id, QueueEvent::Continue, Some(&i), None)?;
            Ok(DONE)
        },
    );
    o.add(
        Op::write("messages.queue_cancel", "Take a message out of the queue").ui_only().for_team(),
        |c: Ctx, i: QueueChange| async move {
            queue_event(&c, &i.id, QueueEvent::Cancel, None, i.seen.as_ref())?;
            Ok(DONE)
        },
    );
    o.add(
        Op::write("messages.queue_edit", "Edit a queued message").ui_only().for_team(),
        |c: Ctx, i: QueueEdit| async move {
            let ws = c.workspace()?.to_string();
            let text = needed(&i.text, "A message needs some words.")?;
            c.write(|tx| {
                let mut m = item(tx, &ws, &i.id)?;
                require_author(&c, &m.sender)?;
                if super::quotes::references(&m.files).next().is_some() {
                    super::quotes::check_text(&text, super::quotes::references(&m.files))?;
                }
                if let Some(seen) = &i.seen {
                    seen.check(&m)?;
                }
                if text != m.text {
                    super::voice::discard(&c, &i.id);
                    super::owner_origin::queue_changed(tx, &c, &mut m)?;
                }
                tx.execute(
                    "UPDATE queued_messages SET text=?, updated_at=? WHERE id=?",
                    params![text, tx.now, i.id],
                )?;
                if m.state == QueueState::Held {
                    tx.advance::<QueueMachine>(&i.id, QueueEvent::Release, None)?;
                }
                changed(tx, &ws, &m.conversation_id)?;
                let after = list(tx, &m.conversation_id)?;
                flow::next(tx, &m.conversation_id)?;
                Ok(super::request::visible(after, &c.actor))
            })
        },
    );
    o.add(
        Op::write("messages.queue_reorder", "Reorder queued messages").ui_only().for_team(),
        |c: Ctx, i: QueueReorder| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                conversation::in_workspace(tx, &ws, &i.conversation_id)?;
                let rows = list(tx, &i.conversation_id)?;
                if c.actor != Actor::Owner {
                    for row in &rows {
                        require_author(&c, &row.sender)?;
                    }
                }
                let (mut now, mut new): (Vec<String>, Vec<String>) =
                    (rows.into_iter().map(|m| m.id).collect(), i.ids.clone());
                now.sort();
                new.sort();
                if now != new {
                    return Err(Error::conflict("The queue changed while you were moving things.")
                        .recovery("Look at it again and retry."));
                }
                for (n, id) in i.ids.iter().enumerate() {
                    tx.execute(
                        "UPDATE queued_messages SET position=?, updated_at=? WHERE id=?",
                        params![n as i64 + 1, tx.now, id],
                    )?;
                }
                changed(tx, &ws, &i.conversation_id)?;
                Ok(super::request::visible(list(tx, &i.conversation_id)?, &c.actor))
            })
        },
    );
}
