//! File synthetic email in the same schema that the engine reads for inbox evidence.

use super::{Msg, Opened, Said};
use chausar_connect::inbox::{OutboxEvent, OutboxMachine, ThreadEvent, ThreadMachine, ingest};
use chausar_kernel::address::Address;
use chausar_kernel::{Error, Result, Tx};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(super) fn address(raw: &str) -> String {
    ingest::normalise("mail", raw)
}

pub(super) fn recipient_digest(raw: &str) -> Result<String> {
    let recipient = Address::parse(raw, Some("email"))?;
    Ok(hex::encode(Sha256::digest(json!(recipient.key()).to_string().as_bytes())))
}

pub(super) fn mailbox_digest(ws: &str, account: &str) -> String {
    hex::encode(Sha256::digest(json!(["sandbox", ws, account]).to_string().as_bytes()))
}

pub(super) fn exists(db: &Connection, ws: &str, thread: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM inbox_threads WHERE workspace_id=? AND id=? AND channel='mail')",
        params![ws, thread],
        |r| r.get(0),
    )?)
}

/// The simulated mailbox already confirmed this send or delivered this email. File it and its
/// state together, so a reply event can never point to a message the engine cannot read.
pub(super) fn file(tx: &Tx, m: &Msg, receipt: Option<&str>) -> Result<(String, String)> {
    let ws = &m.workspace;
    let mail = m.mail.as_ref().ok_or_else(|| Error::internal("The sandbox message is not email."))?;
    let (person, identity, _) = ingest::identity(tx, ws, "mail", &m.address, None)?;
    tx.execute(
        "INSERT INTO inbox_threads(id,workspace_id,channel,connection_id,external_thread,subject,person_id,
          reply_identity,group_chat,state,last_message_at,unread,created_at,updated_at)
         VALUES(?,?,'mail',?,?,?,?,?,0,'open',?,0,?,?) ON CONFLICT(id) DO NOTHING",
        params![m.thread, ws, m.connection, m.thread, m.subject, person, identity, m.at, tx.now, tx.now],
    )?;
    let direction = if m.out { "out" } else { "in" };
    let author = if m.out { tx.actor() } else { &identity };
    let sender = (!m.out).then_some(&identity);
    tx.execute(
        "INSERT INTO inbox_messages(id,workspace_id,thread_id,direction,author,identity_id,text,subject,
          attachments,external_id,sent_at,received_at,meta)
         VALUES(?,?,?,?,?,?,?,?,'[]',?,?,?,?)",
        params![
            m.id,
            ws,
            m.thread,
            direction,
            author,
            sender,
            m.text,
            m.subject,
            mail.external_id,
            m.at,
            m.at,
            m.inbox_meta().to_string()
        ],
    )?;
    if m.out {
        let key = if m.key.is_empty() { m.id.as_str() } else { &m.key };
        tx.execute(
            "INSERT INTO inbox_outbox(id,workspace_id,thread_id,state,key,receipt_id,created_at,updated_at)
             VALUES(?,?,?,'sending',?,?,?,?)",
            params![m.id, ws, m.thread, key, receipt, tx.now, tx.now],
        )?;
        tx.advance::<OutboxMachine>(&m.id, OutboxEvent::Accept, None)?;
        tx.execute(
            "UPDATE inbox_threads SET last_message_at=max(last_message_at,?), unread=0, waiting_on=? WHERE id=?",
            params![m.at, m.id, m.thread],
        )?;
        tx.advance::<ThreadMachine>(&m.thread, ThreadEvent::Replied, None)?;
    } else {
        let source = format!("mail:{}", m.connection.as_deref().unwrap_or_default());
        tx.execute(
            "INSERT INTO inbox_seen(workspace_id,source,external_id,message_id,at) VALUES(?,?,?,?,?)",
            params![ws, source, mail.external_id, m.id, m.at],
        )?;
        tx.execute(
            "UPDATE inbox_threads SET last_message_at=max(last_message_at,?1),
             last_inbound_at=max(coalesce(last_inbound_at,0),?1), unread=unread+1, waiting_on=NULL
             WHERE id=?2",
            params![m.at, m.thread],
        )?;
        tx.advance::<ThreadMachine>(&m.thread, ThreadEvent::Received, None)?;
    }
    Ok((person, identity))
}

pub(super) fn open_thread(db: &Connection, ws: &str, id: &str) -> Result<Option<Opened>> {
    if !exists(db, ws, id)? {
        return Ok(None);
    }
    let mut query = db.prepare(
        "SELECT m.*, coalesce(m.identity_id, t.reply_identity) AS correspondent,
         i.address, o.state AS delivery
         FROM inbox_messages m
         JOIN inbox_threads t ON t.id=m.thread_id
         JOIN inbox_identities i ON i.id=coalesce(m.identity_id, t.reply_identity)
         LEFT JOIN inbox_outbox o ON o.id=m.id
         WHERE m.workspace_id=? AND m.thread_id=? ORDER BY m.rowid",
    )?;
    let mut people = vec![];
    let messages = query
        .query_map(params![ws, id], |r| {
            let direction: String = r.get("direction")?;
            let identity_id: String = r.get("correspondent")?;
            if direction == "in" {
                people.push(
                    json!({"id": identity_id, "channel": "mail", "address": r.get::<_, String>("address")?}),
                );
            }
            Ok(Said {
                id: r.get("id")?,
                thread_id: r.get("thread_id")?,
                direction,
                identity_id,
                text: r.get("text")?,
                subject: r.get("subject")?,
                received_at: r.get("received_at")?,
                sent_at: r.get("sent_at")?,
                external_id: r.get("external_id")?,
                delivery: r.get("delivery")?,
                meta: chausar_kernel::db::json_col::<Value>(r, "meta")?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Some(Opened { thread: json!({"id": id}), person: json!({"identities": people}), messages }))
}

/// Keep the simulated external copy while removing the local evidence, including a correspondent
/// that was only recorded here for this conversation.
pub(super) fn forget_thread(tx: &Tx, ws: &str, thread: &str) -> Result<Option<usize>> {
    let person: Option<String> = tx
        .query_row(
            "SELECT person_id FROM inbox_threads WHERE workspace_id=? AND id=? AND channel='mail'",
            params![ws, thread],
            |r| r.get(0),
        )
        .optional()?;
    let Some(person) = person else { return Ok(None) };
    tx.execute("DELETE FROM inbox_outbox WHERE thread_id=?", [thread])?;
    tx.execute(
        "UPDATE inbox_seen SET message_id=NULL
         WHERE message_id IN (SELECT id FROM inbox_messages WHERE thread_id=?)",
        [thread],
    )?;
    let messages = tx.execute("DELETE FROM inbox_messages WHERE thread_id=?", [thread])?;
    tx.execute("DELETE FROM inbox_threads WHERE id=?", [thread])?;
    tx.execute(
        "DELETE FROM inbox_identities WHERE person_id=?1
         AND NOT EXISTS (SELECT 1 FROM inbox_threads WHERE person_id=?1)",
        [&person],
    )?;
    tx.execute(
        "DELETE FROM inbox_people WHERE id=?1 AND NOT EXISTS (SELECT 1 FROM inbox_threads WHERE person_id=?1)",
        [&person],
    )?;
    Ok(Some(messages))
}
