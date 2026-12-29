//! Copies require a saved, reviewed host-owner draft. The arrival supplies
//! suggestions only. Dispatch always reads the exact list the owner approved.
use super::{Message, SendInput, Thread, pinned};
use crate::adapters::email;
use crate::connection::{self, ConnectionState};
use crate::inbox::{assist, direct_email, ingest, mail_output::Reply, member_mail, routing};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Ctx, Error, Ms, Result, forget};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OwnerCc {
    pub addresses: String,
    pub mailbox_updated_at: Ms,
    /// For a reply, echo the source of the latest visible recipient list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_source: Option<String>,
    /// Returned with the saved letter. Required to send that exact draft.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<String>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ReplyCopies {
    pub message_id: String,
    pub subject: String,
    pub addresses: Vec<String>,
    pub sender: String,
    pub mailbox_updated_at: Ms,
    pub source: String,
}

// Use arrival order even if the sender backdates a newer email. Never fall
// back to an older message if the newest one has no trustworthy headers.
pub(crate) fn offer(db: &Connection, t: &Thread) -> Result<ReplyCopies> {
    let (id, visible): (String, Option<String>) = db
        .query_row(
            "SELECT id, json_extract(meta,'$.imap_visible') FROM inbox_messages
         WHERE workspace_id=? AND thread_id=? AND direction='in'
         ORDER BY received_at DESC, rowid DESC LIMIT 1",
            params![t.workspace_id, t.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .ok_or_else(changed)?;
    let reply = Reply::read(db, t, &id)?;
    let row = connection::get(db, &t.workspace_id, t.connection_id.as_deref().ok_or_else(changed)?)?;
    let sender = row.account.as_ref().and_then(|a| a.email.clone()).ok_or_else(changed)?;
    account(db, &t.workspace_id, &row.id, Some(&sender), row.updated_at)?;
    let to = routing::recipient(db, t)?;
    let mut excluded = std::collections::HashSet::new();
    excluded.insert(direct_email::recipient_hash(&to).ok_or_else(changed)?);
    for other in connection::list(db, &t.workspace_id, None)? {
        if super::EMAIL.contains(&other.connector.as_str())
            && let Some(address) = other.account.as_ref().and_then(|a| a.email.as_deref())
            && let Some(key) = direct_email::recipient_hash(address)
        {
            excluded.insert(key);
        }
    }
    // Existing messages without a stored list still allow manually typed copies.
    let mut addresses: Vec<String> = serde_json::from_str(visible.as_deref().unwrap_or("[]"))?;
    let mut seen = std::collections::HashSet::new();
    addresses.retain(|a| {
        email::mailbox(a).is_ok()
            && direct_email::recipient_hash(a).is_some_and(|key| !excluded.contains(&key))
            && seen.insert(a.to_lowercase())
    });
    let source = crate::content_hash(&json!([reply, to, email::binding(&row), addresses]));
    Ok(ReplyCopies {
        message_id: id,
        subject: reply.subject,
        addresses,
        sender,
        mailbox_updated_at: row.updated_at,
        source,
    })
}

fn changed() -> Error {
    Error::conflict("The message changed after it was agreed, so nothing was sent.")
}

pub(crate) fn marked(m: &Message) -> bool {
    m.id.starts_with("msg_cc_") || m.meta.get("owner_cc").is_some() || m.meta.get("cc_review").is_some()
}

fn owner(c: &Ctx) -> Result<()> {
    if !c.is_host_owner() || c.approval().is_some() || c.agent_email_grant().is_some() {
        return Err(member_mail::denied());
    }
    Ok(())
}

pub(super) fn check_new(c: &Ctx, i: &SendInput) -> Result<()> {
    let Some(cc) = &i.owner_cc else { return Ok(()) };
    owner(c)?;
    if i.draft_id.is_some() {
        return Ok(());
    }
    if i.channel.as_deref() != Some("mail")
        || i.thread_id.is_some() != i.reply_to_message_id.is_some()
        || i.thread_id.is_some() != i.route.is_some()
        || i.thread_id.is_some() != i.reply_revision.is_some()
        || i.thread_id.is_some() != cc.reply_source.is_some()
        || cc.review.is_some()
        || i.template.is_some()
        || i.about.is_some()
        || i.purpose.is_some()
        || !i.attachments.is_empty()
        || i.subject.is_none()
        || i.files.len() != i.expect.len()
        || i.expect.iter().any(|f| f.version.is_none())
        || i.key.starts_with("outreach:")
        || cc.addresses.trim().is_empty()
    {
        return Err(changed());
    }
    let to = i.to.as_deref().ok_or_else(changed)?;
    email::mailbox(to)?;
    let send: email::Send = crate::connector::parse(json!({
        "to": to, "cc":cc.addresses, "subject":i.subject,"text":i.text
    }))?;
    send.check()?;
    check_limit(&cc.addresses)?;
    let from = i.from.as_ref().ok_or_else(changed)?;
    let ws = c.workspace()?;
    c.read(|db| account(db, ws, &from.connection_id, from.account_id.as_deref(), cc.mailbox_updated_at))
}

fn check_limit(addresses: &str) -> Result<()> {
    // The single To address counts too.
    if crate::tools::split_addresses(addresses).len() >= 50 {
        return Err(Error::invalid("Use at most 50 addresses, including To."));
    }
    Ok(())
}

fn account(db: &Connection, ws: &str, id: &str, from: Option<&str>, updated: Ms) -> Result<()> {
    let row = connection::get(db, ws, id)?;
    if row.connector != "mail"
        || row.state != ConnectionState::Ready
        || !connection::free(&row)
        || row.updated_at != updated
        || from.is_none()
        || row.account.as_ref().and_then(|a| a.email.as_deref()) != from
    {
        return Err(Error::conflict("Check the original email account."));
    }
    email::sender(&row)
}

// Bind the immutable fields, including the exact visible copies and file
// selection. Delivery state and receipt bookkeeping change independently.
fn digest(id: &str, text: &str, subject: Option<&str>, meta: &Value) -> String {
    crate::content_hash(&json!([
        id,
        text,
        subject,
        meta["owner_cc"],
        meta["mail_binding"],
        meta["sending_account_id"],
        meta["reply_route"],
        meta["reply_revision"],
        meta["files"],
        meta["expect"],
        meta["attachments"],
        meta["template"],
        meta["purpose"],
        meta["about"],
        meta["mail_reply"]
    ]))
}

pub(super) fn stamp(db: &Connection, t: &Thread, id: &str, i: &SendInput, meta: &mut Value) -> Result<()> {
    let Some(cc) = &i.owner_cc else { return Ok(()) };
    account(
        db,
        &t.workspace_id,
        t.connection_id.as_deref().ok_or_else(changed)?,
        meta["sending_account_id"].as_str(),
        cc.mailbox_updated_at,
    )?;
    if let Some(source) = &cc.reply_source {
        let latest = offer(db, t)?;
        if latest.source != *source
            || meta["mail_reply"]["message_id"] != latest.message_id
            || i.to.as_deref() != Some(&routing::recipient(db, t)?)
        {
            return Err(changed());
        }
    } else if !t.external_thread.starts_with("new:") || i.thread_id.is_some() {
        return Err(changed());
    }
    meta["reply_revision"] = json!(assist::review(db, t)?.0);
    meta["owner_cc"] = json!(cc);
    meta["cc_review"] = json!(digest(id, i.text.as_deref().ok_or_else(changed)?, i.subject.as_deref(), meta));
    Ok(())
}

pub(super) fn keyed(c: &Ctx, i: &SendInput, m: &Message) -> Result<()> {
    if !marked(m) && i.owner_cc.is_none() {
        return Ok(());
    }
    owner(c)?;
    let cc = i.owner_cc.as_ref().ok_or_else(changed)?;
    let (files, expect) = pinned::saved(m)?;
    if m.meta["owner_cc"]["addresses"] != cc.addresses
        || m.meta["owner_cc"]["mailbox_updated_at"] != cc.mailbox_updated_at
        || m.meta["owner_cc"]["reply_source"].as_str() != cc.reply_source.as_deref()
        || (cc.reply_source.is_some()
            && (i.thread_id.as_ref() != Some(&m.thread_id)
                || i.route.as_deref() != m.meta["reply_route"].as_str()
                || i.reply_revision.as_deref() != m.meta["reply_revision"].as_str()))
        || i.text.as_deref() != Some(&m.text)
        || i.subject != m.subject
        || (i.draft_id.is_some()
            && (cc.review.is_none()
                || cc.review.as_deref() != m.meta["cc_review"].as_str()
                || i.route.as_deref() != m.meta["reply_route"].as_str()
                || i.reply_revision.as_deref() != m.meta["reply_revision"].as_str()
                || i.files != files
                || i.expect != expect))
    {
        return Err(changed());
    }
    Ok(())
}

pub(super) fn sending(c: &Ctx, i: &SendInput) -> Result<()> {
    if let Some(cc) = &i.owner_cc {
        owner(c)?;
        if i.draft_id.is_none() || cc.review.is_none() {
            return Err(changed());
        }
    }
    Ok(())
}

/// The scheduled job carries the same review independently of the mutable
/// draft. A bare dispatch by id, even by the owner, cannot release copies.
pub(super) fn verify(db: &Connection, t: &Thread, m: &Message, review: Option<&str>) -> Result<Vec<String>> {
    let review = review.ok_or_else(changed)?;
    if !m.id.starts_with("msg_cc_")
        || t.channel != "mail"
        || t.group_chat
        || m.author != "owner"
        || m.meta["cc_review"] != review
        || digest(&m.id, &m.text, m.subject.as_deref(), &m.meta) != review
    {
        return Err(changed());
    }
    let cc = &m.meta["owner_cc"];
    account(
        db,
        &t.workspace_id,
        t.connection_id.as_deref().ok_or_else(changed)?,
        m.meta["sending_account_id"].as_str(),
        cc["mailbox_updated_at"].as_i64().ok_or_else(changed)?,
    )?;
    routing::verify(db, t, m)?;
    if let Some(source) = cc["reply_source"].as_str() {
        let latest = offer(db, t)?;
        if latest.source != source || m.meta["mail_reply"]["message_id"] != latest.message_id {
            return Err(changed());
        }
    } else if !t.external_thread.starts_with("new:") || !m.meta["mail_reply"].is_null() {
        return Err(changed());
    }
    let addresses = cc["addresses"].as_str().ok_or_else(changed)?;
    check_limit(addresses)?;
    let copies = crate::tools::split_addresses(addresses);
    if copies.is_empty() {
        return Err(changed());
    }
    for address in &copies {
        let who = ingest::normalise("mail", address);
        let person: Option<String> = db.query_row(
            "SELECT person_id FROM inbox_identities WHERE workspace_id=? AND channel='mail' AND address=?",
            params![t.workspace_id,who],
            |r| r.get(0),
        ).optional()?;
        if let Some(pid) = person {
            ingest::deny_while_held(db, Some(&pid))?;
        } else if forget::forgotten(db, &t.workspace_id, &ingest::keys_of("mail", &who).ok_or_else(changed)?)?
            .contains(&true)
        {
            return Err(member_mail::denied());
        }
    }
    Ok(copies)
}
