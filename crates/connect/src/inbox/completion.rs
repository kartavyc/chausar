//! Finish the inbox record from the connector's durable receipt. The engine recovers
//! interrupted receipts before this runs, and starts the job runner only afterwards.

use super::{OutboxEvent, OutboxMachine, OutboxState, Thread, ThreadEvent, ThreadMachine, message};
use chausar_kernel::external::{self, ReceiptState};
use chausar_kernel::rusqlite::{self, OptionalExtension, params};
use chausar_kernel::{Error, Ms, NewEvent, Receipt, Result, Tx, new_id};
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
    let direct = matches!(t.channel.as_str(), crate::adapters::lark::ID | crate::adapters::linq::ID);
    let still_answering = if direct {
        // Provider timestamps can tie. Keep a newly arrived message open even then.
        tx.query_row(
            "SELECT coalesce(json_extract(meta,?)=(
                SELECT external_id FROM inbox_messages
                WHERE workspace_id=? AND thread_id=? AND direction='in'
                ORDER BY received_at DESC, rowid DESC LIMIT 1
             ),0) FROM inbox_messages WHERE id=?",
            params![format!("$.{}_reply_to", t.channel), t.workspace_id, t.id, id],
            |r| r.get::<_, bool>(0),
        )?
    } else if super::send::EMAIL.contains(&t.channel.as_str()) {
        // A reply to a reviewed arrival can leave after a newer email has reached this thread.
        tx.query_row(
            "SELECT CASE WHEN json_type(meta,'$.mail_reply') IS NULL THEN 1 ELSE
             coalesce(json_extract(meta,'$.mail_reply.message_id')=(
                SELECT id FROM inbox_messages
                WHERE workspace_id=? AND thread_id=? AND direction='in'
                ORDER BY received_at DESC, rowid DESC LIMIT 1
             ),0) END FROM inbox_messages WHERE id=?",
            params![t.workspace_id, t.id, id],
            |r| r.get(0),
        )?
    } else {
        true
    };
    if still_answering
        && current.last_inbound_at.is_none_or(|last| last <= at)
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

// The provider callback runs only for a fresh attempt, after its receipt is committed.
// Bind it under the caller's guard so a connector tool using the same key cannot
// settle an unrelated Inbox message.
pub(super) fn link_send(tx: &Tx, t: &Thread, id: &str, account: &str) -> Result<String> {
    let tool = format!("{}.send", t.channel);
    let key = format!("{tool}:inbox:{account}:{id}");
    let receipt: String = tx.query_row(
        "SELECT id FROM receipts WHERE workspace_id=? AND tool=? AND key=? AND state='sending'",
        params![t.workspace_id, tool, key],
        |r| r.get(0),
    )?;
    if tx.execute(
        "UPDATE inbox_outbox SET receipt_id=? WHERE id=? AND workspace_id=? AND thread_id=? AND state='sending'",
        params![receipt, id, t.workspace_id, t.id],
    )? != 1
    {
        return Err(Error::conflict("Review this reply again."));
    }
    Ok(receipt)
}

pub(super) fn provider_confirmed(tx: &Tx, ws: &str, receipt: &str) -> Result<()> {
    let target: Option<(String, String, Option<Ms>)> = tx
        .query_row(
            "SELECT o.id,t.id,json_extract(m.meta,'$.send_last_inbound_at') FROM receipts r
             JOIN inbox_outbox o ON o.workspace_id=r.workspace_id AND o.receipt_id=r.id
             JOIN inbox_messages m ON m.id=o.id AND m.workspace_id=o.workspace_id AND m.thread_id=o.thread_id
             JOIN inbox_threads t ON t.id=o.thread_id AND t.workspace_id=o.workspace_id
             WHERE r.workspace_id=? AND r.id=? AND r.state='confirmed'
             AND r.key GLOB r.tool||':inbox:*'
             AND r.tool=t.channel||'.send'
             AND r.key=r.tool||':inbox:'||coalesce(t.connection_id,'builtin_'||t.channel)||':'||o.id
             AND o.state='sending' AND m.direction='out'",
            params![ws, receipt],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((id, thread, last_inbound_at)) = target else { return Ok(()) };
    let mut t = super::thread(tx, ws, &thread)?;
    t.last_inbound_at = last_inbound_at;
    let account = t.connection_id.clone().unwrap_or_else(|| format!("builtin_{}", t.channel));
    let r = external::get(tx, receipt)?;
    accepted(tx, &t, &id, &account, Some(receipt), r.response.as_ref().unwrap_or(&Value::Null), r.updated_at)
}

pub(super) fn claim_reviewed(
    tx: &Tx,
    t: &Thread,
    key: &str,
    text: &str,
    attachments: &[super::Attachment],
) -> Result<String> {
    let ws = &t.workspace_id;
    let existing: Option<String> = tx
        .query_row("SELECT id FROM inbox_outbox WHERE workspace_id=? AND key=?", params![ws, key], |r| {
            r.get(0)
        })
        .optional()?;
    let id = if let Some(id) = existing {
        let old = message(tx, ws, &id)?;
        if old.thread_id != t.id
            || old.text != text
            || json!(old.attachments) != json!(attachments)
            || old.delivery != Some(OutboxState::Failed)
        {
            return Err(chausar_kernel::Error::conflict("Review this reply again."));
        }
        id
    } else {
        let id = new_id("msg");
        tx.execute(
            "INSERT INTO inbox_messages(id,workspace_id,thread_id,direction,author,text,attachments,sent_at,received_at,meta)
             VALUES(?,?,?,'out','owner',?,?,?,?,?)",
            params![id,ws,t.id,text,json!(attachments).to_string(),tx.now,tx.now,json!({"purpose":"reply"}).to_string()],
        )?;
        tx.execute(
            "INSERT INTO inbox_outbox(id,workspace_id,thread_id,state,key,created_at,updated_at) VALUES(?,?,?,'draft',?,?,?)",
            params![id,ws,t.id,key,tx.now,tx.now],
        )?;
        id
    };
    tx.advance::<OutboxMachine>(&id, OutboxEvent::Send, None)?;
    Ok(id)
}

// Dropping the request while waiting for the provider leaves a durable receipt, but
// the caller no longer runs the normal outbox completion below.
pub(super) fn interrupted(tx: &Tx, ws: &str, receipt: &str) -> Result<()> {
    let id: Option<String> = tx
        .query_row(
            "SELECT o.id FROM receipts r JOIN inbox_outbox o ON o.workspace_id=r.workspace_id AND o.key=r.key
         WHERE r.id=? AND r.workspace_id=? AND r.tool IN ('inbox.whatsapp_reply','inbox.teams_reply','inbox.lark_reply') AND o.state='sending'
         AND json_extract(r.request,'$.message_id')=o.id AND r.state IN ('uncertain','confirmed','not_done')
         UNION ALL
         SELECT o.id FROM receipts r
         JOIN inbox_outbox o ON o.workspace_id=r.workspace_id AND o.id=json_extract(r.request,'$.message_id')
         JOIN inbox_threads t ON t.workspace_id=o.workspace_id AND t.id=o.thread_id
         WHERE r.id=?1 AND r.workspace_id=?2 AND r.tool=t.channel||'.send' AND t.channel IN ('sendblue','linq')
           AND r.key=r.tool||':inbox:'||t.connection_id||':'||o.id
           AND (o.receipt_id IS NULL OR o.receipt_id=r.id) AND o.state='sending'
           AND r.state IN ('uncertain','confirmed','not_done')",
            params![receipt, ws],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = id {
        tx.execute("UPDATE inbox_outbox SET receipt_id=?,error=NULL WHERE id=?", params![receipt, id])?;
        tx.advance::<OutboxMachine>(&id, OutboxEvent::LoseTrack, None)?;
    }
    Ok(())
}

pub(crate) fn recover(tx: &Tx) -> Result<()> {
    let rows = {
        let mut q = tx.prepare(
            "SELECT id, workspace_id, thread_id, receipt_id IS NOT NULL FROM inbox_outbox
             WHERE state='sending' AND workspace_id NOT IN (SELECT workspace_id FROM holds)",
        )?;
        q.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, bool>(3)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
    };
    for (id, ws, thread, has_receipt_link) in rows {
        if has_receipt_link && super::imported::needs_review(tx, &ws, &message(tx, &ws, &id)?)? {
            continue;
        }
        let t = super::thread(tx, &ws, &thread)?;
        let Some(account) = t.connection_id.as_deref() else {
            // Without the original account we cannot establish which receipt to trust.
            tx.advance::<OutboxMachine>(&id, OutboxEvent::LoseTrack, None)?;
            continue;
        };
        let key = if matches!(
            t.channel.as_str(),
            crate::adapters::whatsapp_device::ID | crate::adapters::teams::ID | crate::adapters::lark::ID
        ) {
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
