//! An address in a message is a filter, never evidence of who sent it.
use super::direct_email::{SenderAuthentication, mailbox_hash};
use crate::adapters::email;
use crate::connection::{self, Connection, ConnectionState};
use chausar_kernel::address::BotMail;
use chausar_kernel::rusqlite::Connection as Db;
use chausar_kernel::{Actor, Code, Ctx, Error, Event, Kernel, Op, Result, Role, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Arc;

/// An adapter must explicitly support this exact account. When it supplies a
/// local envelope lookup, a missing or different delivery never falls back to
/// visible headers. The arguments are the current mailbox and provider message ID.
/// Never use MIME Bcc, Delivered-To, forwarded headers or IMAP ENVELOPE here.
type Envelope = dyn Fn(&Connection, &str) -> Option<Vec<String>> + Send + Sync;
pub struct BotMailProvider {
    pub supports: fn(&Connection) -> bool,
    pub envelope: Option<Box<Envelope>>,
}

#[derive(Deserialize, JsonSchema)]
struct BotMailMailbox {
    connection_id: String,
    account_id: String,
}
#[derive(Serialize, JsonSchema)]
struct BotMailStatus {
    available: bool,
}

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(BotMail { binding, accepts }));
    s.ops.add(
        Op::read("inbox.bot_mail_status", "Check sender verification for agent mail").ui_only().owner_only(),
        |c: Ctx, i: BotMailMailbox| async move {
            if !matches!(c.actor, Actor::Owner | Actor::Person { role: Role::Owner, .. }) {
                return Err(Error::new(Code::Denied, "Only the owner can check sender verification."));
            }
            let ws = c.workspace()?;
            let available = c.read(|db| binding(&c.k, db, ws, &i.connection_id, &i.account_id))?.is_some();
            Ok(BotMailStatus { available })
        },
    );
}

// Bot delivery checks use fingerprints only. Never expose the owner's reply list here.
// Exact spelling matters here, including dots and +tags ignored by consent keys.
fn fingerprint(address: &str) -> String {
    crate::content_hash(&json!(address.to_lowercase()))
}

pub(crate) fn visible(m: &mail_parser::Message<'_>) -> Option<Vec<String>> {
    Some(visible_addresses(m)?.iter().map(|address| fingerprint(address)).collect())
}

pub(crate) fn visible_addresses(m: &mail_parser::Message<'_>) -> Option<Vec<String>> {
    let headers = m.headers();
    let count = |name: &str| headers.iter().filter(|h| h.raw_name().eq_ignore_ascii_case(name)).count();
    let from = m.from()?;
    if count("From") != 1
        || from.has_groups()
        || from.mailboxes().count() != 1
        || count("To") > 1
        || count("Cc") > 1
        || headers.iter().any(|h| h.raw_name().to_ascii_lowercase().starts_with("resent-"))
    {
        return None;
    }
    email::mailbox(from.first()?.address()?).ok()?;
    let mut visible = Vec::new();
    for list in [m.to(), m.cc()].into_iter().flatten() {
        for mailbox in list.mailboxes() {
            if visible.len() >= 200 {
                return None;
            }
            let address = mailbox.address()?;
            email::mailbox(address).ok()?;
            visible.push(address.to_owned());
        }
    }
    Some(visible)
}

fn binding(k: &Kernel, db: &Db, ws: &str, id: &str, account: &str) -> Result<Option<String>> {
    let row = match connection::get(db, ws, id) {
        Err(e) if e.code == Code::NotFound => return Ok(None),
        other => other?,
    };
    Ok((row.state == ConnectionState::Ready
        && !row.orphaned
        && row.account.as_ref().is_some_and(|a| a.id == account)
        && mailbox_hash(&row).is_some()
        && email::sender(&row).is_ok()
        && k.ext::<SenderAuthentication>().is_some()
        && k.ext::<BotMailProvider>().is_some_and(|p| (p.supports)(&row)))
    .then(|| email::binding(&row)))
}

fn accepts(k: &Kernel, db: &Db, e: &Event, address: &str, expected: &str) -> Result<bool> {
    let field = |key: &str| e.data[key].as_str().unwrap_or_default();
    let Some(ws) = e.workspace_id.as_deref() else { return Ok(false) };
    let Some(provider) = k.ext::<BotMailProvider>() else { return Ok(false) };
    let Some(auth) = k.ext::<SenderAuthentication>() else { return Ok(false) };
    let row = connection::get(db, ws, field("connection_id"))?;
    let Some(mailbox) = mailbox_hash(&row) else { return Ok(false) };
    let thread = super::thread(db, ws, &e.entity_id)?;
    let message = super::message(db, ws, field("message_id"))?;
    let external = field("external_id");
    let from = field("from");
    if row.connector != field("channel")
        || email::binding(&row) != expected
        || thread.group_chat
        || thread.channel != row.connector
        || thread.connection_id.as_ref() != Some(&row.id)
        || super::routing::check(db, &thread, Some(field("reply_route"))).is_err()
        || message.direction != super::Direction::In
        || message.thread_id != thread.id
        || message.meta["approval_mailbox"] != mailbox
        || (row.connector == "mail" && !crate::adapters::mail::folders::current_arrival(db, &row, &message)?)
        || !super::routing::recipient(db, &thread).is_ok_and(|to| to.eq_ignore_ascii_case(from))
        || message.meta["automatic"] != false
        || message.meta["visible_recipients"].as_array().is_none()
        || external.is_empty()
        || message.external_id.as_deref() != Some(external)
        || email::mailbox(from).is_err()
        || from.eq_ignore_ascii_case(address)
    {
        return Ok(false);
    }
    let Some(person_id) = &thread.person_id else { return Ok(false) };
    let person = super::person(db, ws, person_id)?;
    if person.asked_forgotten
        || person.opted_out_at.is_some()
        || !person.identities.iter().any(|i| {
            i.channel == row.connector
                && i.id == message.author
                && message.identity_id.as_ref() == Some(&i.id)
                && i.address.eq_ignore_ascii_case(from)
        })
        || !(auth.0)(ws, &row.connector, &row.id, external)
            .is_some_and(|sender| sender.eq_ignore_ascii_case(from))
    {
        return Ok(false);
    }
    Ok(match &provider.envelope {
        Some(lookup) => {
            lookup(&row, external).is_some_and(|list| list.iter().any(|a| a.eq_ignore_ascii_case(address)))
        }
        None => {
            let wanted = fingerprint(address);
            message.meta["visible_recipients"]
                .as_array()
                .is_some_and(|list| list.iter().any(|v| v == &wanted))
        }
    })
}
