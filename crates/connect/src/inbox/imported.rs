//! Owner review of a send carried over in a workspace file.

use super::{Direction, Message, OutboxEvent, OutboxMachine, OutboxState, message, timer};
use chausar_kernel::{Actor, Code, Ctx, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
struct SettleImportedReply {
    message_id: String,
    /// The result the owner verified in the original service.
    sent: bool,
}

fn settle(c: &Ctx, i: SettleImportedReply) -> Result<Message> {
    if !matches!(c.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can settle an imported reply."));
    }
    let ws = c.workspace()?;
    c.write(|tx| {
        let m = message(tx, ws, &i.message_id)?;
        // The archive importer marks only outgoing messages whose receipts stayed behind.
        if m.direction != Direction::Out
            || m.delivery != Some(OutboxState::Uncertain)
            || m.receipt_id.is_some()
            || m.meta["imported_send_review"].as_i64() != Some(1)
        {
            return Err(Error::conflict("This message no longer needs an import review."));
        }
        tx.execute(
            "UPDATE inbox_messages SET meta=json_remove(meta,'$.imported_send_review') WHERE id=?",
            [&m.id],
        )?;
        let event = if i.sent { OutboxEvent::FoundSent } else { OutboxEvent::FoundNotSent };
        tx.advance::<OutboxMachine>(&m.id, event, None)?;
        if i.sent {
            timer::accepted(tx, &m.id)?;
        } else {
            timer::not_sent(tx, &m.id)?;
        }
        message(tx, ws, &m.id)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("inbox.settle_imported_reply", "Record the outcome of an imported reply").ui_only(),
        |c: Ctx, i: SettleImportedReply| async move { settle(&c, i) },
    );
}
