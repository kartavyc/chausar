//! Owner review of a send carried over in a workspace file.

use super::{
    Direction, MESSAGE_SELECT, Message, OutboxEvent, OutboxMachine, OutboxState, Thread, load_message,
    message, timer,
};
use crate::{
    adapters::{lark, teams, whatsapp_device},
    connection,
};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Actor, Code, Ctx, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

pub(super) fn needs_review(db: &Connection, ws: &str, m: &Message) -> Result<bool> {
    if m.direction != Direction::Out
        || !matches!(m.delivery, Some(OutboxState::Uncertain | OutboxState::Sending))
    {
        return Ok(false);
    }
    if m.receipt_id.is_none() {
        // Current file imports tag the message and normalize its delivery state.
        if m.delivery != Some(OutboxState::Uncertain) || m.meta["imported_send_review"].as_i64() != Some(1) {
            return Ok(false);
        }
    } else {
        // Older archives copied the link to the source receipt. Require a local file arrival,
        // and rule out a send which entered the outbox lifecycle on this engine after arrival.
        let arrival = db
            .query_row(
                "SELECT seq, entity_id FROM events WHERE workspace_id=? AND topic='transfers'
             AND kind='imported' ORDER BY seq DESC LIMIT 1",
                [ws],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?;
        let Some((seq, bundle)) = arrival else { return Ok(false) };
        let copied: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM transfers WHERE workspace_id=?1 AND bundle_id=?2
                 AND direction='in' AND source='file' AND json_extract(counts,'$.inbox_outbox')>0)
               AND NOT EXISTS(SELECT 1 FROM events WHERE workspace_id=?1 AND entity_id=?3
                 AND topic='inbox_outbox' AND kind='state' AND seq>?4)",
            params![ws, bundle, m.id, seq],
            |r| r.get(0),
        )?;
        if !copied {
            return Ok(false);
        }
    }
    // An outbox row can be in flight before its receipt ID is written back. Check the
    // receipt key as well so import review can never settle a local attempt.
    Ok(db.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM inbox_outbox o
           JOIN inbox_threads t ON t.workspace_id=o.workspace_id AND t.id=o.thread_id
           JOIN receipts r ON r.workspace_id=o.workspace_id
             AND (r.id=o.receipt_id OR r.key=o.key OR r.key=t.channel||'.send:inbox:'||t.connection_id||':'||o.id)
           WHERE o.workspace_id=? AND o.id=?)",
        params![ws, m.id],
        |r| r.get(0),
    )?)
}

pub(super) fn show_review(db: &Connection, ws: &str, m: &mut Message) -> Result<()> {
    if needs_review(db, ws, m)? {
        m.delivery = Some(OutboxState::Uncertain);
        m.receipt_id = None;
        m.error = None;
        m.scheduled_for = None;
        if !m.meta.is_object() {
            m.meta = json!({});
        }
        m.meta["imported_send_review"] = json!(1);
    }
    Ok(())
}

pub(super) fn chat_pending(db: &Connection, t: &Thread, account: &connection::Connection) -> Result<bool> {
    if t.group_chat || !matches!(t.channel.as_str(), lark::ID | teams::ID | whatsapp_device::ID) {
        return Ok(false);
    }
    let chat = if t.channel == lark::ID {
        // Lark stores a connection-local thread key. Compare the provider's chat ID.
        let Some((_, chat)) = t.external_thread.split_once(':') else { return Ok(false) };
        chat
    } else {
        &t.external_thread
    };
    let mut q = db.prepare_cached(&format!(
        "{MESSAGE_SELECT}
         JOIN inbox_threads t ON t.workspace_id=m.workspace_id AND t.id=m.thread_id
         WHERE t.workspace_id=?1 AND t.channel=?2 AND t.id<>?3 AND t.group_chat=0 AND m.direction='out'
           AND (CASE WHEN t.channel='lark' THEN substr(t.external_thread, instr(t.external_thread, ':')+1)
                ELSE t.external_thread END)=?4
           AND o.state IN ('uncertain','sending')
           AND EXISTS(SELECT 1 FROM inbox_messages incoming
               JOIN inbox_seen s ON s.workspace_id=incoming.workspace_id AND s.message_id=incoming.id
                   AND s.external_id=incoming.external_id AND s.source=?5
               WHERE incoming.workspace_id=t.workspace_id AND incoming.thread_id=t.id AND incoming.direction='in')",
    ))?;
    // The filing record survives removal of the old connection and is scoped to its account.
    let ws = &t.workspace_id;
    let messages =
        q.query_map(params![ws, t.channel, t.id, chat, super::ingest::source(account)], load_message)?;
    for m in messages {
        if needs_review(db, ws, &m?)? {
            return Ok(true);
        }
    }
    Ok(false)
}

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
        if !needs_review(tx, ws, &m)? {
            return Err(Error::conflict("This message no longer needs an import review."));
        }
        if m.delivery == Some(OutboxState::Sending) {
            tx.advance::<OutboxMachine>(&m.id, OutboxEvent::LoseTrack, None)?;
        }
        tx.execute(
            "UPDATE inbox_outbox SET receipt_id=NULL, error=NULL, scheduled_for=NULL WHERE workspace_id=? AND id=?",
            params![ws, m.id],
        )?;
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
