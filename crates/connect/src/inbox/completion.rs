//! Finish the inbox record from the connector's durable receipt. The engine recovers
//! interrupted receipts before this runs, and starts the job runner only afterwards.

use super::{OutboxEvent, OutboxMachine, Thread, ThreadEvent, ThreadMachine};
use chausar_kernel::external::{self, ReceiptState};
use chausar_kernel::rusqlite::{self, OptionalExtension, params};
use chausar_kernel::{Ms, NewEvent, Receipt, Result, Tx};
use serde_json::{Value, json};

pub(super) fn accepted(
    tx: &Tx,
    t: &Thread,
    id: &str,
    account: &str,
    receipt: Option<&str>,
    answer: &Value,
    at: Ms,
) -> Result<()> {
    tx.execute(
        "UPDATE inbox_messages SET external_id=?, sent_at=? WHERE id=?",
        params![answer["id"].as_str(), at, id],
    )?;
    if t.channel == crate::adapters::whatsapp_device::ID
        && let Some(external) = answer["id"].as_str()
    {
        let row = crate::connection::get(tx, &t.workspace_id, account)?;
        tx.execute(
            "INSERT OR IGNORE INTO inbox_seen(workspace_id,source,external_id,message_id,at) VALUES(?,?,?,?,?)",
            params![t.workspace_id,super::ingest::source(&row),external,id,tx.now],
        )?;
        tx.execute(
            "UPDATE inbox_messages SET meta=json_set(meta,'$.whatsapp_stanza',?) WHERE id=?",
            params![answer["whatsapp_stanza"].as_str(), id],
        )?;
    }
    let state: String = tx.query_row(
        "UPDATE inbox_outbox SET receipt_id=?, error=NULL WHERE id=? RETURNING state",
        params![receipt, id],
        |r| r.get(0),
    )?;
    let recovered = state == "uncertain";
    if let Some(th) = answer["thread"].as_str()
        && t.external_thread.starts_with("new:")
    {
        tx.execute("UPDATE inbox_threads SET external_thread=? WHERE id=?", params![th, t.id])?;
    }
    // A reply that arrived after the send still needs reading after a restart.
    let current = super::thread(tx, &t.workspace_id, &t.id)?;
    if current.last_inbound_at.is_none_or(|last| last <= at)
        && current.last_inbound_at == t.last_inbound_at
        && current.state != super::ThreadState::Closed
        && (!recovered || current.last_message_at <= at)
    {
        tx.execute(
            "UPDATE inbox_threads SET last_message_at=max(last_message_at,?), unread=0, waiting_on=?, remind_at=NULL WHERE id=?",
            params![at, id, t.id],
        )?;
        super::reminders::cancel_replaced(tx, &t.id, id)?;
        super::watch::replace(tx, &t.workspace_id, &t.id)?;
        tx.advance::<ThreadMachine>(&t.id, ThreadEvent::Replied, None)?;
    }
    tx.advance::<OutboxMachine>(
        id,
        if recovered { OutboxEvent::FoundSent } else { OutboxEvent::Accept },
        None,
    )?;
    super::timer::accepted(tx, id)?;
    tx.emit(NewEvent::new(
        &t.workspace_id,
        "inbox",
        "sent",
        &t.id,
        json!({"thread_id": t.id, "message_id": id, "connection_id": account, "channel": t.channel}),
    ))?;
    Ok(())
}

pub(crate) fn recover(tx: &Tx) -> Result<()> {
    let rows = {
        let mut q = tx.prepare(
            "SELECT id, workspace_id, thread_id FROM inbox_outbox
             WHERE state='sending' AND workspace_id NOT IN (SELECT workspace_id FROM holds)",
        )?;
        q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    for (id, ws, thread) in rows {
        let t = super::thread(tx, &ws, &thread)?;
        let Some(account) = t.connection_id.as_deref() else {
            // Without the original account we cannot establish which receipt to trust.
            tx.advance::<OutboxMachine>(&id, OutboxEvent::LoseTrack, None)?;
            continue;
        };
        let key = if t.channel == crate::adapters::whatsapp_device::ID {
            tx.query_row("SELECT key FROM inbox_outbox WHERE id=?", [&id], |r| r.get(0))?
        } else {
            format!("{}.send:inbox:{account}:{id}", t.channel)
        };
        let receipt_id: Option<String> = tx
            .query_row("SELECT id FROM receipts WHERE workspace_id=? AND key=?", params![ws, key], |r| {
                r.get(0)
            })
            .optional()?;
        let receipt = receipt_id.as_deref().map(|r| external::get(tx, r)).transpose()?;
        let event = match receipt {
            Some(r @ Receipt { state: ReceiptState::Confirmed, .. }) => {
                accepted(
                    tx,
                    &t,
                    &id,
                    account,
                    Some(&r.id),
                    r.response.as_ref().unwrap_or(&Value::Null),
                    r.updated_at,
                )?;
                continue;
            }
            Some(Receipt { state: ReceiptState::Sending | ReceiptState::Uncertain, .. }) => {
                OutboxEvent::LoseTrack
            }
            // A receipt is committed before anything leaves. Without it, the same
            // job can safely resume with its original key through normal checks.
            None | Some(Receipt { state: ReceiptState::Failed | ReceiptState::NotDone, .. }) => {
                OutboxEvent::Fail
            }
        };
        tx.execute("UPDATE inbox_outbox SET receipt_id=? WHERE id=?", params![receipt_id, id])?;
        tx.advance::<OutboxMachine>(&id, event, None)?;
    }
    Ok(())
}
