//! Repair a lost send response. A search hit alone is not proof, and no hit
//! cannot distinguish a failed send from a mailbox still indexing the message.
use super::{Direction, Message, OutboxState, Thread, completion, message, routing, thread};
use crate::{
    adapters::{graph, mail},
    connection::{self, Connection, ConnectionState},
    hub::Hub,
};
use chausar_kernel::{
    Actor, Code, Ctx, Error, Ms, Result,
    external::{self, ReceiptState},
    rusqlite::{Connection as Db, OptionalExtension, params},
};
use serde_json::{Value, json};

pub(super) fn changed() -> Error {
    Error::conflict(
        "The original email account or receipt is unavailable. Check Sent in that account before writing again.",
    )
}
pub(super) fn inconclusive() -> Error {
    Error::new(Code::Uncertain, "No exact match yet. Wait and check Sent again. Nothing was resent.")
}

pub(super) struct Target {
    account: Connection,
    pub(super) email: String,
    thread: Thread,
    receipt: String,
    at: Ms,
    pub(super) rfc: String,
    version: String,
}

// Never resolve an unpinned account, including a sole replacement account.
// Check these bindings on the way in, between reads, and under the final write.
fn target(db: &Db, ws: &str, m: &Message) -> Result<Target> {
    let t = thread(db, ws, &m.thread_id)?;
    if !super::send::EMAIL.contains(&t.channel.as_str())
        || m.direction != Direction::Out
        || m.delivery != Some(OutboxState::Uncertain)
    {
        return Err(changed());
    }
    let id = t.connection_id.as_deref().ok_or_else(changed)?;
    let row = connection::get(db, ws, id).map_err(|_| changed())?;
    let who = row.account.as_ref().ok_or_else(changed)?;
    if row.connector != t.channel
        || row.state != ConnectionState::Ready
        || row.orphaned
        || who.id.trim().is_empty()
    {
        return Err(changed());
    }
    let addr = who.email.as_deref().ok_or_else(changed)?;
    let domain = addr.rsplit_once('@').map(|(_, s)| s).ok_or_else(changed)?;
    if domain.is_empty()
        || !domain.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
        || !m.id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(changed());
    }
    let route = m.meta["reply_route"].as_str().ok_or_else(changed)?;
    routing::check(db, &t, Some(route)).map_err(|_| changed())?;
    let rfc = format!("<{}@{}>", m.id, domain);
    let receipt = external::get(db, m.receipt_id.as_deref().ok_or_else(changed)?).map_err(|_| changed())?;
    if receipt.workspace_id.as_deref() != Some(ws)
        || receipt.tool != format!("{}.send", t.channel)
        || receipt.key != format!("{}.send:inbox:{id}:{}", t.channel, m.id)
        || receipt.state != ReceiptState::Uncertain
        || receipt.attempts == 0
        || receipt.request["message_id"] != rfc
        || (t.channel == "mail"
            && match m.meta["sent_mailbox"].as_str() {
                Some(key) => key != mailbox_key(&row),
                None => row.updated_at > receipt.created_at,
            })
        || m.meta["message_id"] != rfc
    {
        return Err(changed());
    }
    if m.meta["purpose"] == "job_application" {
        let to = routing::recipient(db, &t).map_err(|_| changed())?;
        if receipt.request["to"] != to
            || receipt.request["connection_id"] != id
            || receipt.request["mailbox"] != crate::adapters::email::binding(&row)
            || receipt.request["text"] != m.text
            || receipt.request["subject"] != m.subject.as_deref().unwrap_or_default()
            || !receipt.request["cc"].is_null()
            || !receipt.request["bcc"].is_null()
            || m.meta["sent_to"] != json!(super::direct_email::recipient_hash(&to))
        {
            return Err(changed());
        }
    }
    let version = crate::content_hash(&json!([
        route,
        row.created_at,
        row.updated_at,
        row.config,
        row.scopes,
        row.method,
        row.belongs_to,
        t.external_thread,
        receipt,
        rfc
    ]));
    Ok(Target {
        email: addr.into(),
        account: row,
        thread: t,
        receipt: receipt.id,
        at: receipt.created_at,
        rfc,
        version,
    })
}

// An IMAP login can change without changing the address used for SMTP.
// Never retain the user name, host or mailbox name in a message.
pub(super) fn mailbox_key(row: &Connection) -> String {
    let c = &row.config;
    crate::content_hash(&json!([
        row.id,
        c["address"],
        c["username"],
        c["imap_host"],
        c["imap_port"],
        c["plain"],
        c["sent_folder"]
    ]))
}

/// A capability for the current view, never trusted on the next request.
#[derive(Debug, Clone, serde::Serialize, schemars::JsonSchema)]
pub struct SentCheck {
    pub message_id: String,
    pub account: String,
    pub version: String,
}
pub(super) fn offer(db: &Db, ws: &str, m: &Message) -> Option<SentCheck> {
    if m.delivery != Some(OutboxState::Uncertain) {
        return None;
    }
    let t = target(db, ws, m).ok()?;
    Some(SentCheck { message_id: m.id.clone(), account: t.email, version: t.version })
}

fn failure(e: Error) -> Error {
    match e.code {
        Code::AuthRequired | Code::Conflict => changed(),
        Code::Uncertain | Code::NotFound => inconclusive(),
        Code::RateLimited => {
            Error::new(Code::RateLimited, "The mail service needs a pause. Check Sent again later.")
        }
        _ => Error::unavailable("Could not check Sent. Nothing was resent."),
    }
}

pub(super) async fn check(c: &Ctx, id: &str, version: Option<&str>, gmail_only: bool) -> Result<Message> {
    if !matches!(c.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can check Sent."));
    }
    lookup(c, id, version, gmail_only).await
}

/// Only the durable check for the original employer email may run unattended.
/// Keep the public inbox operation owner-only.
pub async fn check_application(job: &chausar_kernel::JobCtx, id: &str, receipt: &str) -> Result<()> {
    let ws = job.workspace()?;
    let m = job.read(|db| message(db, ws, id))?;
    if job.job.kind != "outreach.check_application"
        || m.meta["purpose"] != "job_application"
        || m.receipt_id.as_deref() != Some(receipt)
    {
        return Err(changed());
    }
    let saved = job.read(|db| target(db, ws, &m))?;
    lookup(job, id, Some(&saved.version), false).await?;
    Ok(())
}

async fn lookup(c: &Ctx, id: &str, version: Option<&str>, gmail_only: bool) -> Result<Message> {
    let ws = c.workspace()?;
    let hub = c.k.ext::<Hub>().ok_or_else(changed)?;
    let _guard = hub
        .refresh_lock(&format!("email-sent:{ws}:{id}"))
        .try_lock_owned()
        .map_err(|_| Error::conflict("This email is already being checked."))?;
    let m = c.read(|db| message(db, ws, id))?;
    if super::send::cc::marked(&m) && !c.is_host_owner() {
        return Err(super::member_mail::denied());
    }
    if m.delivery != Some(OutboxState::Uncertain) {
        return Ok(m);
    }
    let saved = c.read(|db| target(db, ws, &m))?;
    if (gmail_only && saved.thread.channel != "gmail") || version.is_some_and(|v| v != saved.version) {
        return Err(changed());
    }
    let verify = |db: &Db| {
        let current = target(db, ws, &message(db, ws, id)?)?;
        if current.version != saved.version {
            return Err(changed());
        }
        Ok(())
    };
    let conn = hub.conn(c, saved.account.clone()).map_err(|_| changed())?;
    let recheck = || c.read(verify);
    let mut answer = match saved.thread.channel.as_str() {
        "gmail" => super::gmail::evidence(&conn, &saved, recheck).await?,
        "mail" => mail::find_sent(&conn, &saved.rfc, recheck).await.map_err(failure)?,
        "outlook" => graph::find_sent(&conn, &saved.rfc, recheck).await.map_err(failure)?,
        _ => return Err(changed()),
    };
    c.write(|tx| {
        verify(tx)?;
        // A reply can have created a different local conversation while the
        // send was uncertain. Do not replace it or move anyone's messages.
        let occupied: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM inbox_threads WHERE workspace_id=?
             AND channel=? AND connection_id=? AND external_thread=? AND id!=?)",
            params![ws, saved.thread.channel, saved.account.id, answer["thread"].as_str(), saved.thread.id],
            |r| r.get(0),
        )?;
        if occupied {
            answer["thread"] = Value::Null;
        }
        external::settle(tx, &saved.receipt, true, Some("matched Message-ID in Sent"))?;
        tx.execute(
            "UPDATE receipts SET response=?,error=NULL WHERE id=?",
            params![answer.to_string(), saved.receipt],
        )?;
        completion::accepted(
            tx,
            &saved.thread,
            id,
            &saved.account.id,
            Some(&saved.receipt),
            &answer,
            saved.at,
        )?;
        message(tx, ws, id)
    })
}

/// Mirror a provider confirmation or an owner's decision in Activity. The
/// direct check already updated its outbox, so replay of its event is a no-op.
pub(super) struct OwnerDecision;
#[async_trait::async_trait]
impl chausar_kernel::Subscriber for OwnerDecision {
    async fn on_event(&self, k: &chausar_kernel::Kernel, e: &chausar_kernel::Event) -> Result<()> {
        let Some(ws) = e.workspace_id.as_deref() else {
            return Ok(());
        };
        if e.kind == "state" && e.data["event"] == "confirm" {
            return k
                .db()
                .write_as("system:inbox", |tx| completion::provider_confirmed(tx, ws, &e.entity_id));
        }
        if e.kind == "state" && e.data["from"] == "sending" && e.data["to"] == "uncertain" {
            return k.db().write_as("system:inbox", |tx| completion::interrupted(tx, ws, &e.entity_id));
        }
        if e.kind != "state" || e.actor != "owner" || e.data["from"] != "uncertain" {
            return Ok(());
        }
        let Some(state @ ("confirmed" | "not_done")) = e.data["to"].as_str() else {
            return Ok(());
        };
        k.db().write_as("system:inbox", |tx| {
            let candidate: Option<(String, String, String, i64)> = tx.query_row(
                "SELECT o.id,t.id,t.connection_id,CASE WHEN t.channel='sendblue'
                   THEN json_extract(m.meta,'$.sendblue_attempt') ELSE r.created_at END FROM receipts r
                 JOIN inbox_outbox o ON o.workspace_id=r.workspace_id AND o.receipt_id=r.id
                 JOIN inbox_messages m ON m.id=o.id AND m.workspace_id=o.workspace_id AND m.thread_id=o.thread_id
                 JOIN inbox_threads t ON t.id=m.thread_id AND t.workspace_id=m.workspace_id
                 WHERE r.workspace_id=? AND r.id=? AND r.state=? AND r.updated_at=?
                 AND ((t.channel IN ('gmail','mail','outlook','sendblue','linq') AND r.tool=t.channel||'.send'
                 AND r.key=r.tool||':inbox:'||t.connection_id||':'||o.id
                 AND json_extract(r.request,'$.message_id')=CASE WHEN t.channel IN ('sendblue','linq') THEN o.id
                   ELSE json_extract(m.meta,'$.message_id') END)
                 OR (((t.channel='whatsapp_device' AND r.tool='inbox.whatsapp_reply')
                       OR (t.channel='teams' AND r.tool='inbox.teams_reply')
                   OR (t.channel='lark' AND r.tool='inbox.lark_reply'))
                 AND r.key=o.key AND json_extract(r.request,'$.message_id')=o.id))
                 AND o.state='uncertain' AND m.direction='out'",
                params![ws, e.entity_id, state, e.at],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            ).optional()?;
            let Some((id, tid, account, at)) = candidate else { return Ok(()) };
            tx.execute("UPDATE receipts SET error=NULL WHERE id=?", [&e.entity_id])?;
            if state == "confirmed" {
                let t = thread(tx, ws, &tid)?;
                completion::accepted(tx, &t, &id, &account, Some(&e.entity_id), &Value::Null, at)
            } else {
                tx.execute("UPDATE inbox_outbox SET error=NULL WHERE id=?", [&id])?;
                tx.advance::<super::OutboxMachine>(
                    &id, super::OutboxEvent::FoundNotSent,
                    Some("The owner confirmed this message was not sent."),
                )?;
                super::timer::not_sent(tx, &id)
            }
        })
    }
}

// Reconnecting the same sender, even through another adapter, does not
// resolve an earlier delivery. This digest is only used to block repeats,
// never to grant another connection access to the original receipt.
pub(super) fn sender_key(row: &Connection) -> Option<String> {
    super::direct_email::recipient_hash(row.account.as_ref()?.email.as_deref()?)
}

// Keep the primary stamp for direct-reply evidence. For duplicate checks,
// compare it together with the reviewed copies, including on older drafts.
fn envelope(primary: Option<String>, copies: &[String]) -> Option<std::collections::BTreeSet<String>> {
    std::iter::once(primary)
        .chain(copies.iter().map(|address| super::direct_email::recipient_hash(address)))
        .collect()
}

/// A new key must not be a back door to repeating an uncertain email.
/// Different content or a different recipient is a distinct action.
pub(super) fn avoid_duplicate(
    db: &Db,
    t: &Thread,
    m: &Message,
    to: &str,
    copies: &[String],
    loaded: &super::outgoing::Loaded,
) -> Result<()> {
    if !super::send::EMAIL.contains(&t.channel.as_str()) {
        return Ok(());
    }
    let account = connection::get(db, &t.workspace_id, t.connection_id.as_deref().ok_or_else(changed)?)?;
    let from = sender_key(&account);
    let recipients = envelope(super::direct_email::recipient_hash(to), copies);
    let mut q = db.prepare_cached(
        "SELECT m.thread_id,m.text,coalesce(json_extract(m.meta,'$.sent_content'),json_extract(m.meta,'$.sealed')),
                t.connection_id,json_extract(m.meta,'$.sent_from'),json_extract(m.meta,'$.sent_to'),
                json_extract(m.meta,'$.agent_mail_from'),json_extract(m.meta,'$.agent_mail_to'),
                json_extract(m.meta,'$.owner_cc.addresses')
         FROM inbox_outbox o JOIN inbox_messages m ON o.id=m.id AND o.workspace_id=m.workspace_id
         JOIN inbox_threads t ON t.id=m.thread_id AND t.workspace_id=m.workspace_id
         WHERE o.workspace_id=? AND t.channel IN ('mail','gmail','outlook') AND o.id<>?
         AND (o.state IN ('uncertain','sending') OR (o.state='queued' AND json_extract(m.meta,'$.agent_mail_run') IS NOT NULL))
         AND m.direction='out'",
    )?;
    let mut rows = q.query(params![t.workspace_id, m.id])?;
    while let Some(row) = rows.next()? {
        let tid: String = row.get(0)?;
        let body: String = row.get(1)?;
        let fingerprint: Option<String> = row.get(2)?;
        if !fingerprint
            .map_or_else(|| body.split_whitespace().eq(loaded.text.split_whitespace()), |v| v == loaded.hash)
        {
            continue;
        }
        let previous: Option<String> = row.get(3)?;
        let stored = |hash: usize, address: usize| -> Result<Option<String>> {
            Ok(row.get::<_, Option<String>>(hash)?.or(row
                .get::<_, Option<String>>(address)?
                .as_deref()
                .and_then(super::direct_email::recipient_hash)))
        };
        let original = stored(4, 6)?.or_else(|| {
            // Older attempts predate sent_from. Never substitute this lookup
            // for a stamped sender when the account has changed.
            sender_key(&connection::get(db, &t.workspace_id, previous.as_deref()?).ok()?)
        });
        if previous != t.connection_id && (from.is_none() || original != from) {
            continue;
        }
        let dest = stored(5, 7)?.or_else(|| {
            let prior = thread(db, &t.workspace_id, &tid).ok()?;
            super::direct_email::recipient_hash(&routing::recipient(db, &prior).ok()?)
        });
        let previous_copies =
            crate::tools::split_addresses(&row.get::<_, Option<String>>(8)?.unwrap_or_default());
        if tid == t.id || (recipients.is_some() && envelope(dest, &previous_copies) == recipients) {
            return Err(Error::conflict(
                "This email may already have been sent. Check Sent or review its receipt in Activity.",
            ));
        }
    }
    Ok(())
}
