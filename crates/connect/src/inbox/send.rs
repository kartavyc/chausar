//! Sending: one message per key, checked by outreach at the moment it leaves, held during quiet
//! hours, inside WhatsApp's service window, and recorded with a receipt.

pub(crate) mod cc;
pub(super) mod linq;
mod sendblue;
pub use cc::OwnerCc;

use super::outgoing::pinned;
use super::rules::{self, Quiet};
use super::{Message, OutboxEvent, OutboxMachine, OutboxState, Thread};
use crate::hub::Hub;
use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{
    Actor, Code, Ctx, Error, JobCtx, JobHandler, MINUTE, Ms, NewJob, Outcome, Result, Setup, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{Arc, OnceLock};

pub const DISPATCH_JOB: &str = "inbox.dispatch";
const AGENT_MAIL_DELAY_MS: Ms = 10_000;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Template {
    pub name: String,
    #[serde(default = "en")]
    pub language: String,
    #[serde(default)]
    pub params: Vec<String>,
}
fn en() -> String {
    "en".into()
}

/// A workspace file as it has to be when it leaves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExpectFile {
    /// Exact current revision selected for a direct mail reply. Never advances silently.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    pub id: String,
    pub name: String,
    pub sha256: String,
    /// Where it was in the workspace's files; left out, the place is not checked.
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct OutFile {
    pub name: String,
    pub mime: String,
    /// File content, base64.
    pub base64: String,
}

/// The account a message leaves from.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct From {
    pub connection_id: String,
    /// Require this exact provider account on the selected connection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
}

impl From {
    fn check(&self, conn: &crate::connection::Connection) -> Result<()> {
        if self
            .account_id
            .as_ref()
            .is_some_and(|id| id.trim().is_empty() || conn.account.as_ref().is_none_or(|a| a.id != *id))
        {
            return Err(Error::conflict("Check the original email account."));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SendInput {
    /// Compare and consume only this owner's unfinished reply with the new outbox row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mail_recovery: Option<super::mail_recovery::MailRecoveryVersion>,
    /// Host owner only. Save visible copies on an IMAP draft, then echo its review.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_cc: Option<OwnerCc>,
    /// The account to send from. A reply always leaves from the account the conversation came in
    /// on. A new message needs it when more than one account could send it.
    #[serde(default)]
    pub from: Option<From>,
    /// Pass the route from inbox.thread to require the same recipient and sending account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    /// Require the same conversation when turning an assisted reply into an outbound draft.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_revision: Option<String>,
    /// Reply in this conversation.
    #[serde(default)]
    pub thread_id: Option<String>,
    /// Reply to this exact received email in thread_id. Requires the original conversation route.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to_message_id: Option<String>,
    /// Or start one: an email address, phone number, chat id or channel id.
    #[serde(default)]
    pub to: Option<String>,
    /// Connector to send through when starting a conversation: `gmail`, `whatsapp`, `telegram`.
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub subject: Option<String>,
    /// Send a draft made earlier with inbox.draft.
    #[serde(default)]
    pub draft_id: Option<String>,
    /// WhatsApp approved template, required outside the 24-hour window.
    #[serde(default)]
    pub template: Option<Template>,
    /// Files from the workspace (file ids).
    #[serde(default)]
    pub files: Vec<String>,
    /// What each of those files has to be when it is read, as somebody agreed to it: the digest of
    /// its bytes. A file that is not that, or is not there, stops the message and nothing is sent.
    #[serde(default)]
    pub expect: Vec<ExpectFile>,
    #[serde(default)]
    pub attachments: Vec<OutFile>,
    /// What it is for, passed to outreach checks (`reply`, `follow_up`, `outreach`).
    #[serde(default)]
    pub purpose: Option<String>,
    #[serde(default)]
    pub about: Option<Value>,
    /// Same key, same message: repeating a call never sends twice.
    pub key: String,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SendResult {
    pub message: Message,
    pub state: OutboxState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scheduled_for: Option<Ms>,
}

pub(super) const EMAIL: &[&str] = &["gmail", "mail", "outlook"];

fn hub(ctx: &Ctx) -> Result<Arc<Hub>> {
    ctx.k.ext::<Hub>().ok_or_else(|| Error::internal("connect hub missing"))
}

// Inbox conversations and their preflight checks have one destination.
// Lists, including blind copies, belong to the direct mail verbs.
fn check_recipient(channel: &str, to: Option<&str>) -> Result<()> {
    if EMAIL.contains(&channel)
        && let Some(to) = to
    {
        crate::adapters::email::mailbox(to.trim())?;
    }
    Ok(())
}

/// Find or open the conversation a send belongs to.
fn place(ctx: &Ctx, i: &SendInput) -> Result<Thread> {
    let ws = ctx.workspace()?.to_string();
    if let Some(t) = &i.thread_id {
        let t = ctx.read(|c| super::thread(c, &ws, t))?;
        ctx.read(|c| super::ingest::deny_unless_owner(&ctx.actor, c, t.person_id.as_deref()))?;
        if t.channel == crate::adapters::linq::ID {
            linq::draft(ctx, &t, i)?;
        }
        if t.channel == crate::adapters::sendblue::ID
            && (i.channel.as_ref().is_some_and(|channel| channel != &t.channel)
                || i.to.as_ref().is_some_and(|to| to != &t.external_thread))
        {
            return Err(sendblue::changed());
        }
        if let Some(f) = &i.from
            && t.connection_id.as_deref() != Some(f.connection_id.as_str())
        {
            return Err(Error::invalid(
                "A reply leaves from the account the conversation came in on, which is not the one given.",
            )
            .recovery("Leave out from, or start a new conversation from the other account.")
            .data(json!({ "thread_connection_id": t.connection_id, "from": f.connection_id })));
        }
        return Ok(t);
    }
    let (Some(to), Some(channel)) = (i.to.as_deref(), i.channel.as_deref()) else {
        return Err(Error::invalid(
            "Say which conversation to reply in, or who to write to and on which channel.",
        ));
    };
    let hub = hub(ctx)?;
    check_recipient(channel, Some(to))?;
    let (_, m) = hub.connector(channel).map_err(|_| super::ingest::unknown_channel(channel))?;
    if !m.verbs.iter().any(|v| v.name == "send") {
        return Err(Error::invalid(format!("{} cannot send messages.", m.name)));
    }
    let conn = account(ctx, &m, i.from.as_ref())?;
    let conn_id = (!conn.id.starts_with("builtin_")).then(|| conn.id.clone());
    ctx.write(|tx| {
        let (person, identity, new_person) = super::ingest::identity(tx, &ws, channel, to, None)?;
        if new_person {
            tx.enqueue(NewJob::new(&ws, super::ingest::RESOLVE_JOB, json!({ "person_id": person })).dedupe(format!("resolve:{person}")))?;
        }
        super::ingest::deny_unless_owner(&ctx.actor, tx, Some(&person))?;
        let addr = super::ingest::normalise(channel, to);
        // Chats are keyed by address; a new email conversation gets its thread id after sending.
        let ext = if EMAIL.contains(&channel) { format!("new:{}", new_id("t")) } else { addr };
        if let Some(t) = tx
            .query_row(
                "SELECT * FROM inbox_threads WHERE workspace_id=? AND channel=? AND connection_id IS ? AND external_thread=?",
                params![ws, channel, conn_id, ext],
                super::load_thread,
            )
            .optional()?
        {
            return Ok(t);
        }
        let id = new_id("thr");
        tx.execute(
            "INSERT INTO inbox_threads(id,workspace_id,channel,connection_id,external_thread,subject,person_id,group_chat,state,last_message_at,unread,created_at,updated_at,reply_identity) VALUES(?,?,?,?,?,?,?,0,'open',?,0,?,?,?)",
            params![id, ws, channel, conn_id, ext, i.subject, person, tx.now, tx.now, tx.now, identity],
        )?;
        super::thread(tx, &ws, &id)
    })
}

/// Could this send go out now? The same account rules as sending, without writing anything:
/// checked before anyone is asked to approve it.
pub async fn ready(ctx: &Ctx, i: &SendInput) -> Result<()> {
    cc::sending(ctx, i)?;
    let ws = ctx.workspace()?.to_string();
    let hub = hub(ctx)?;
    // A key that already stands for another message is refused before anyone is asked.
    let existing = keyed(ctx, i)?;
    super::outgoing::check_names(i)?;
    // Everything that would leave can be read: nobody is asked to agree to what cannot go.
    let thread = match (&existing, &i.thread_id) {
        (Some(m), _) => ctx.read(|c| super::thread(c, &ws, &m.thread_id)).ok(),
        (None, Some(t)) => ctx.read(|c| super::thread(c, &ws, t)).ok(),
        _ => None,
    };
    if existing.is_none() {
        pinned::new_reply(ctx, i, thread.as_ref())?;
    }
    super::outgoing::parts_for(ctx, existing.as_ref(), i, thread.as_ref())?.load(ctx).await?;
    let thread_id = match &i.draft_id {
        Some(d) => Some(ctx.read(|c| super::message(c, &ws, d))?.thread_id),
        None => i.thread_id.clone(),
    };
    if let Some(tid) = thread_id {
        let t = ctx.read(|c| super::thread(c, &ws, &tid))?;
        ctx.read(|c| super::ingest::deny_while_held(c, t.person_id.as_deref()))?;
        if let Some(f) = &i.from
            && t.connection_id.as_deref() != Some(f.connection_id.as_str())
        {
            return Err(Error::invalid(
                "A reply leaves from the account the conversation came in on, which is not the one given.",
            ));
        }
        if t.channel == crate::adapters::linq::ID {
            crate::adapters::linq::owner(ctx)?;
        }
        if t.channel == crate::adapters::sendblue::ID && !ctx.is_host_owner() {
            return Err(crate::adapters::sendblue::owner_required());
        }
        if t.channel == crate::adapters::whatsapp_device::ID {
            return Err(crate::adapters::whatsapp_device::read_only());
        }
        if t.channel == crate::adapters::teams::ID {
            return Err(crate::adapters::teams::read_only());
        }
        if t.channel == crate::adapters::lark::ID {
            return Err(crate::adapters::lark::review_only());
        }
        let (_, m) = hub.connector(&t.channel)?;
        let conn = crate::tools::pick(ctx, &m, t.connection_id.as_deref())?;
        if let Some(f) = &i.from {
            f.check(&conn)?;
        }
        return Ok(());
    }
    let Some(channel) = i.channel.as_deref() else { return Ok(()) };
    check_recipient(channel, i.to.as_deref())?;
    let (_, m) = hub.connector(channel).map_err(|_| super::ingest::unknown_channel(channel))?;
    let conn = account(ctx, &m, i.from.as_ref())?;
    crate::belongs::check_about(ctx, &conn, i.about.as_ref()).await
}

/// A new message from an account that is a client's has to be about that client. Replies inside a
/// conversation stay as they are.
pub async fn check_new(ctx: &Ctx, i: &SendInput) -> Result<()> {
    cc::check_new(ctx, i)?;
    if i.thread_id.is_some() || i.draft_id.is_some() {
        return Ok(());
    }
    let Some(channel) = i.channel.as_deref() else { return Ok(()) };
    check_recipient(channel, i.to.as_deref())?;
    let hub = hub(ctx)?;
    let Ok((_, m)) = hub.connector(channel) else { return Ok(()) };
    if !m.needs_account() {
        return Ok(());
    }
    // Other reasons it cannot go surface where they always did.
    let Ok(conn) = account(ctx, &m, i.from.as_ref()) else {
        return account(ctx, &m, i.from.as_ref()).map(|_| ());
    };
    crate::belongs::check_about(ctx, &conn, i.about.as_ref()).await
}

/// The account a new conversation starts from: the one named, or the only one that could.
fn account(
    ctx: &Ctx,
    m: &crate::manifest::Manifest,
    from: Option<&From>,
) -> Result<crate::connection::Connection> {
    if m.id == crate::adapters::whatsapp_device::ID {
        return Err(crate::adapters::whatsapp_device::read_only());
    }
    if m.id == crate::adapters::teams::ID {
        return Err(crate::adapters::teams::read_only());
    }
    if m.id == crate::adapters::lark::ID {
        return Err(crate::adapters::lark::review_only());
    }
    if let Some(f) = from {
        let conn = crate::tools::pick(ctx, m, Some(&f.connection_id))?;
        f.check(&conn)?;
        return Ok(conn);
    }
    if !m.needs_account() {
        return crate::tools::pick(ctx, m, None);
    }
    let ws = ctx.workspace()?;
    let rows: Vec<_> = ctx
        .read(|c| crate::connection::list(c, ws, Some(&m.id)))?
        .into_iter()
        .filter(|c| crate::connection::works(c) && crate::connection::free(c))
        .collect();
    match rows.len() {
        0 => {
            // Accounts that belong to clients are never chosen for the sender.
            let theirs: Vec<Value> = ctx
                .read(|c| crate::connection::list(c, ws, Some(&m.id)))?
                .into_iter()
                .filter(|c| crate::connection::works(c) && !crate::connection::free(c))
                .map(|c| json!({ "connection_id": c.id, "account": crate::who::account_name(&c), "belongs_to": c.belongs_to }))
                .collect();
            if theirs.is_empty() {
                return Err(crate::tools::not_connected(m));
            }
            Err(Error::invalid(format!("The {} accounts here belong to clients, so none is chosen for you.", m.name))
                .recovery("Say which one with from: {connection_id}, and which record the message is about. Nothing was sent.")
                .data(json!({ "field": "from", "choices": theirs })))
        }
        1 => Ok(rows.into_iter().next().unwrap_or_else(|| unreachable!())),
        _ => {
            let choices: Vec<Value> = rows
                .iter()
                .map(|c| json!({ "connection_id": c.id, "label": c.label, "account": c.account.as_ref().and_then(|a| a.email.clone().or(a.handle.clone())).unwrap_or(c.label.clone()) }))
                .collect();
            Err(Error::invalid(format!("More than one {} account could send this. Say which one.", m.name))
                .recovery("Add from: {connection_id} with one of the choices.")
                .data(json!({ "field": "from", "choices": choices })))
        }
    }
}

/// Two ways of writing the same address, compared the one way addresses are compared
/// everywhere (`address::key_in`); a chat id is read as `channel:id`. No calling code is assumed,
/// so a national number never matches a stranger's international one.
pub(super) fn same_address(channel: &str, a: &str, b: &str) -> bool {
    let key = |s: &str| {
        chausar_kernel::address::key_in(s, None)
            .or_else(|_| chausar_kernel::address::key_in(&format!("{channel}:{}", s.trim()), None))
            .ok()
    };
    match (key(a), key(b)) {
        (Some(x), Some(y)) => x == y,
        _ => a.trim() == b.trim(),
    }
}

/// The message this call stands for when it already exists: the one made earlier with this key,
/// or the draft named. A key only ever means one message, so anything given that differs from
/// that message (conversation, recipient, account, subject, words, files) is refused rather than
/// quietly replaced by what was stored.
pub(crate) fn keyed(ctx: &Ctx, i: &SendInput) -> Result<Option<Message>> {
    let ws = ctx.workspace()?.to_string();
    let by_key = ctx.read(|c| {
        Ok(c.query_row(
            "SELECT id FROM inbox_outbox WHERE workspace_id=? AND key=?",
            params![ws, i.key],
            |r| r.get::<_, String>(0),
        )
        .optional()?)
    })?;
    let (id, replay) = match (by_key, &i.draft_id) {
        (Some(k), Some(d)) if &k != d => return Err(differs("draft")),
        (Some(k), _) => (k, i.draft_id.is_none()),
        (None, Some(d)) => (d.clone(), false),
        (None, None) => return Ok(None),
    };
    let m = ctx.read(|c| super::message(c, &ws, &id))?;
    if m.direction != super::Direction::Out {
        return Err(Error::invalid("That is a received message, not a draft."));
    }
    cc::keyed(ctx, i, &m)?;
    super::messaging::keyed(ctx, i, &m)?;
    let t = ctx.read(|c| super::thread(c, &ws, &m.thread_id))?;
    if t.channel == crate::adapters::linq::ID {
        crate::adapters::linq::owner(ctx)?;
    }
    if let Some(expected) = &i.route {
        ctx.read(|db| super::routing::check(db, &t, Some(expected)))?;
    }
    if i.thread_id.as_ref().is_some_and(|x| x != &t.id) {
        return Err(differs("conversation"));
    }
    if i.channel.as_ref().is_some_and(|c| c != &t.channel) {
        return Err(differs("channel"));
    }
    if let Some(to) = &i.to
        && !recipient(ctx, &t).is_ok_and(|r| same_address(&t.channel, &r, to))
    {
        return Err(differs("recipient"));
    }
    if i.from.as_ref().is_some_and(|f| t.connection_id.as_deref() != Some(f.connection_id.as_str())) {
        return Err(differs("account"));
    }
    if let Some(f) = i.from.as_ref().filter(|f| f.account_id.is_some()) {
        f.check(&ctx.read(|db| crate::connection::get(db, &ws, &f.connection_id))?)?;
    }
    if (replay || i.reply_to_message_id.is_some())
        && i.reply_to_message_id.as_deref() != m.meta["mail_reply"]["message_id"].as_str()
    {
        return Err(differs("original email"));
    }
    let given_text = i.text.as_deref().map(str::trim).filter(|x| !x.is_empty());
    // The words of a message with a template are the template's, however they were spaced.
    let with_template = m.meta.get("template").is_some_and(|t| !t.is_null());
    let same_words = |a: &str, b: &str| {
        a == b || (with_template && crate::wording::squash(a) == crate::wording::squash(b))
    };
    // A template-only call originally had no text. Its stored text came from the
    // account and is verified again before dispatch. Check all template inputs below.
    if ((replay && !with_template) || given_text.is_some())
        && !same_words(given_text.unwrap_or_default(), m.text.trim())
    {
        return Err(differs("text"));
    }
    if i.subject.as_ref().is_some_and(|x| Some(x) != m.subject.as_ref()) {
        return Err(differs("subject"));
    }
    let names = |v: &Value| -> Vec<String> {
        v.as_array().into_iter().flatten().filter_map(|a| a["name"].as_str().map(str::to_string)).collect()
    };
    let (had_files, expected) = pinned::saved(&m)?;
    if pinned::selected(&expected) || pinned::selected(&i.expect) {
        if (replay || !i.files.is_empty() || !i.expect.is_empty()) && i.expect != expected {
            return Err(differs("files"));
        }
        if !pinned::available(ctx, &t)
            || m.meta["reply_revision"].as_str().is_none()
            || m.meta["reply_route"].as_str().is_none()
        {
            return Err(pinned::changed());
        }
        if ((replay && i.owner_cc.is_none()) || i.reply_revision.is_some())
            && i.reply_revision.as_deref() != m.meta["reply_revision"].as_str()
        {
            return Err(differs("conversation"));
        }
        if replay && i.owner_cc.is_none() && i.route.as_deref() != m.meta["reply_route"].as_str() {
            return Err(differs("recipient"));
        }
        if matches!(m.delivery, Some(OutboxState::Draft | OutboxState::Queued | OutboxState::Failed)) {
            ctx.read(|db| super::routing::verify(db, &t, &m))?;
        }
    }
    let had_names = names(&m.meta["attachments"]);
    let given_names: Vec<String> = i.attachments.iter().map(|a| a.name.clone()).collect();
    if (replay || !i.files.is_empty()) && i.files != had_files {
        return Err(differs("files"));
    }
    if (replay || !i.attachments.is_empty()) && given_names != had_names {
        return Err(differs("attachments"));
    }
    if EMAIL.contains(&t.channel.as_str()) && !i.attachments.is_empty() {
        // Equal display names do not establish that this is the same file.
        let saved = super::outgoing::Parts::from_draft(ctx, &m)?;
        if !saved
            .attachments
            .iter()
            .zip(&i.attachments)
            .all(|(a, b)| a.mime == b.mime && a.base64 == b.base64)
        {
            return Err(differs("attachments"));
        }
    }
    if (replay || i.template.is_some()) && serde_json::to_value(&i.template)? != m.meta["template"] {
        return Err(differs("template"));
    }
    Ok(Some(m))
}

fn differs(what: &str) -> Error {
    Error::invalid(format!(
        "This key was already used for a different message (the {what} differs). Nothing was sent."
    ))
    .recovery("Use a new key for a new message, or send the earlier one exactly as it was.")
    .data(json!({ "field": "key", "differs": what }))
}

/// Make a draft (or reuse the message already made for this key).
pub fn draft(ctx: &Ctx, i: &SendInput) -> Result<Message> {
    let ws = ctx.workspace()?.to_string();
    if i.key.trim().is_empty() {
        return Err(Error::invalid("Give the message a key so it is never sent twice."));
    }
    if let Some(m) = keyed(ctx, i)? {
        return Ok(m);
    }
    if i.reply_to_message_id.is_some() && i.thread_id.is_none() {
        return Err(Error::invalid("Choose the conversation with the original email."));
    }
    let text = i.text.clone().unwrap_or_default();
    if text.trim().is_empty() && i.template.is_none() {
        return Err(Error::invalid("Write something to send."));
    }
    super::pairing::leave_out(&text)?;
    super::pairing::leave_out(i.subject.as_deref().unwrap_or_default())?;
    super::outgoing::check_names(i)?;
    for a in &i.attachments {
        use base64::Engine;
        if base64::engine::general_purpose::STANDARD.decode(&a.base64).is_err() {
            return Err(Error::invalid(format!("The attachment \"{}\" is not valid base64.", a.name)));
        }
    }
    let t = place(ctx, i)?;
    // A letter is never sent without its attachment: a channel that cannot carry files says so now.
    if (!i.files.is_empty() || !i.attachments.is_empty()) && !crate::attach::carries(ctx, &t.channel) {
        return Err(Error::new(
            Code::NotAllowedNow,
            "This channel cannot carry a file, so the message would reach them without it.",
        )
        .recovery("Send it by email, or leave the file out. Nothing was sent."));
    }
    // The id also marks these drafts if a damaged record loses its copy metadata.
    let id = new_id(if i.owner_cc.is_some() { "msg_cc" } else { "msg" });
    let mut meta = json!({ "template": i.template, "attachments": i.attachments.iter().map(|a| json!({"name": a.name, "mime": a.mime})).collect::<Vec<_>>(), "files": i.files, "expect": i.expect, "purpose": i.purpose, "about": i.about });
    if t.channel == crate::adapters::linq::ID {
        meta["purpose"] = json!("reply");
    }
    if !i.attachments.is_empty() {
        // Content is kept with the engine's files, not in the database row.
        let dir = ctx.k.home().dir(&format!("inbox/{id}"))?;
        for a in &i.attachments {
            std::fs::write(dir.join(super::outgoing::safe_name(&a.name)), &a.base64)?;
        }
    }
    ctx.write(|tx| {
        let current = super::thread(tx, &ws, &t.id)?;
        let route = super::routing::check(tx, &current, i.route.as_deref())?;
        if let Some(f) = i.from.as_ref().filter(|f| f.account_id.is_some()) {
            f.check(&crate::connection::get(tx, &ws, &f.connection_id)?)?;
            meta["sending_account_id"] = json!(f.account_id);
        }
        if current.channel == "mail" {
            let row = crate::connection::get(
                tx,
                &ws,
                current.connection_id.as_deref().ok_or_else(super::sent::changed)?,
            )?;
            meta["mail_binding"] = json!(crate::adapters::email::binding(&row));
        }
        let reply = super::mail_output::Reply::input(tx, Some(&current), i)?;
        let subject = super::outgoing::subject(Some(&current), i.subject.as_ref(), reply.as_ref());
        if let Some(reply) = reply {
            meta["mail_reply"] = serde_json::to_value(reply)?;
        }
        if let Some(expected) = i.reply_revision.as_deref() {
            super::assist::check(tx, &current, expected)?;
            meta["reply_revision"] = json!(expected);
        }
        if pinned::selected(&i.expect) {
            pinned::metadata(tx, &ws, &i.expect)?;
            meta["file_review"] = json!(pinned::review(&i.files, &i.expect));
        }
        meta["reply_route"] = json!(route);
        cc::stamp(tx, &current, &id, i, &mut meta)?;
        if let Some(expected) = &i.mail_recovery {
            super::mail_recovery::consume(ctx, tx, &current, i, expected)?;
        }
        save_draft(tx, &ws, &t.id, &id, i, subject, &meta)
    })?;
    ctx.read(|c| super::message(c, &ws, &id))
}

/// Persist the words, route, outbox key and event under the same write lock as review.
pub(super) fn save_draft(
    tx: &chausar_kernel::Tx,
    ws: &str,
    thread_id: &str,
    id: &str,
    input: &SendInput,
    subject: Option<String>,
    meta: &Value,
) -> Result<()> {
    let text = input.text.as_deref().unwrap_or_default();
    tx.execute(
            "INSERT INTO inbox_messages(id,workspace_id,thread_id,direction,author,text,subject,attachments,sent_at,received_at,meta) VALUES(?,?,?,'out',?,?,?,'[]',?,?,?)",
            params![id, ws, thread_id, tx.actor(), text, subject, tx.now, tx.now, meta.to_string()],
        )?;
    tx.execute(
            "INSERT INTO inbox_outbox(id,workspace_id,thread_id,state,key,template,created_at,updated_at) VALUES(?,?,?,'draft',?,?,?,?)",
            params![id, ws, thread_id, input.key, input.template.as_ref().map(|t| t.name.clone()), tx.now, tx.now],
        )?;
    tx.emit(chausar_kernel::NewEvent::new(ws, "inbox", "drafted", thread_id, json!({ "message_id": id })))?;
    Ok(())
}

/// The call as it is kept: a message with a template keeps the words the template says, read from
/// the account, never what the caller wrote beside it (which is refused when it differs).
pub async fn settled(ctx: &Ctx, mut i: SendInput) -> Result<SendInput> {
    // Nobody is asked, and nothing is drafted, for a letter that would go without its attachment.
    let has_files = !i.files.is_empty() || !i.attachments.is_empty();
    let pinned = pinned::selected(&i.expect);
    if (!has_files && !pinned && i.template.is_none()) || keyed(ctx, &i)?.is_some() {
        return Ok(i);
    }
    let ws = ctx.workspace()?;
    let thread = i.thread_id.as_ref().map(|id| ctx.read(|db| super::thread(db, ws, id))).transpose()?;
    let channel = thread.as_ref().map(|t| t.channel.as_str()).or(i.channel.as_deref()).unwrap_or_default();
    if has_files && !crate::attach::carries(ctx, channel) {
        return Err(Error::new(
            Code::NotAllowedNow,
            "This channel cannot carry a file, so the message would reach them without it.",
        )
        .recovery("Send it by email, or leave the file out. Nothing was sent."));
    }
    if pinned || i.template.is_some() {
        if i.owner_cc.is_none() {
            pinned::new_reply(ctx, &i, thread.as_ref())?;
        }
        let loaded = super::outgoing::Parts::from_input(ctx, &i, thread.as_ref())?.load(ctx).await?;
        if i.template.is_some() {
            i.text = Some(loaded.text);
        }
    }
    Ok(i)
}

pub async fn send(ctx: &Ctx, i: SendInput) -> Result<SendResult> {
    cc::sending(ctx, &i)?;
    let i = settled(ctx, i).await?;
    let m = draft(ctx, &i)?;
    if matches!(ctx.actor, Actor::Person { role: chausar_kernel::Role::Member, .. })
        && (m.author.starts_with("agent:") || m.author.starts_with("workflow:"))
        && ctx.read(|db| Ok(super::thread(db, ctx.workspace()?, &m.thread_id)?.channel == "mail"))?
    {
        return Err(super::member_mail::denied());
    }
    dispatch_as(
        ctx,
        &m.id,
        None,
        ctx.agent_email_grant(),
        i.owner_cc.as_ref().and_then(|cc| cc.review.as_deref()),
    )
    .await
}

/// Who a message in this conversation really reaches. Chat channels deliver to the thread's
/// chat, not to the person's first address, so that is what the facts name when they differ.
pub(crate) fn recipient(ctx: &Ctx, t: &Thread) -> Result<String> {
    ctx.read(|db| super::routing::recipient(db, t))
}

/// Send a drafted or queued message now, if every rule allows it.
pub async fn dispatch(ctx: &Ctx, id: &str) -> Result<SendResult> {
    dispatch_as(ctx, id, None, ctx.agent_email_grant(), None).await
}

async fn dispatch_as(
    ctx: &Ctx,
    id: &str,
    scheduled: Option<&Actor>,
    email_grant: Option<&chausar_kernel::policy::AgentEmailGrant>,
    cc_review: Option<&str>,
) -> Result<SendResult> {
    let result = try_dispatch(ctx, id, scheduled, email_grant, cc_review).await;
    if let Err(e) = &result
        && e.data.as_ref().is_some_and(|d| d["sendblue_hold"] == true)
    {
        let ws = ctx.workspace()?;
        ctx.write(|tx| {
            tx.execute("UPDATE inbox_outbox SET error=? WHERE workspace_id=? AND id=? AND state IN ('draft','failed')",
                params![e.message,ws,id])?;
            Ok(())
        })?;
    }
    // Otherwise the dispatcher would finish while the message still looked queued.
    // Never change a send already claimed by another worker or an uncertain receipt.
    if let Err(e) = &result
        && matches!(
            e.code,
            Code::Denied | Code::NotAllowedNow | Code::InvalidInput | Code::Conflict | Code::Missing
        )
    {
        let ws = ctx.workspace()?;
        ctx.write(|tx|{
            if tx.execute("UPDATE inbox_outbox SET scheduled_for=NULL,error=? WHERE workspace_id=? AND id=? AND state='queued'",
            params![e.message,ws,id])?==1{
                tx.advance::<OutboxMachine>(id,OutboxEvent::Discard,Some("delivery blocked"))?;
            }
            Ok(())
        })?;
    }
    result
}

async fn try_dispatch(
    ctx: &Ctx,
    id: &str,
    scheduled: Option<&Actor>,
    email_grant: Option<&chausar_kernel::policy::AgentEmailGrant>,
    cc_review: Option<&str>,
) -> Result<SendResult> {
    let ws = ctx.workspace()?.to_string();
    let hub = hub(ctx)?;
    let m = ctx.read(|c| super::message(c, &ws, id))?;
    let t = ctx.read(|c| super::thread(c, &ws, &m.thread_id))?;
    ctx.read(|c| super::ingest::deny_while_held(c, t.person_id.as_deref()))?;
    let state = m.delivery.unwrap_or(OutboxState::Draft);
    let done = |m: Message| -> Result<SendResult> {
        let state = m.delivery.unwrap_or(OutboxState::Draft);
        Ok(SendResult { scheduled_for: m.scheduled_for, message: m, state })
    };
    match state {
        OutboxState::Sending => {
            return Err(Error::new(Code::Uncertain, "We can't tell whether this message was sent.")
                .data(json!({ "message_id": m.id })));
        }
        OutboxState::Draft | OutboxState::Queued | OutboxState::Failed => {}
        OutboxState::Uncertain => {
            let r = m.receipt_id.clone().unwrap_or_default();
            if t.channel == crate::adapters::linq::ID {
                return Err(linq::uncertain().data(json!({"receipt_id":r,"message_id":m.id})));
            }
            if t.channel == crate::adapters::sendblue::ID {
                return Err(Error::new(
                    Code::Uncertain,
                    "Check the earlier Sendblue message and settle its receipt in Activity first.",
                )
                .data(json!({ "receipt_id": r, "message_id": m.id })));
            }
            return Err(Error::new(Code::Uncertain, "We can't tell whether this message was sent.")
                .recovery("Check the sent folder (inbox.check_sent), then settle it. It will not be sent again until then.")
                .data(json!({ "receipt_id": r, "message_id": m.id })));
        }
        _ => return done(m),
    }
    ctx.read(|db| super::routing::verify(db, &t, &m))?;
    // Replaying a key or naming the queued draft must neither send early nor restart
    // the countdown. Only the durable job carries the original permission to delivery.
    let dispatcher = matches!(&ctx.actor, Actor::System { name } if name == DISPATCH_JOB);
    if state == OutboxState::Queued
        && m.meta["agent_mail_run"].is_string()
        && (!dispatcher || email_grant.is_none() || m.scheduled_for.is_some_and(|at| at > ctx.k.now()))
    {
        return done(m);
    }
    let copies = if cc_review.is_some() || cc::marked(&m) {
        ctx.read(|db| cc::verify(db, &t, &m, cc_review))?
    } else {
        vec![]
    };
    let to = recipient(ctx, &t)?;
    check_recipient(&t.channel, Some(&to))?;
    let template: Option<Template> =
        m.meta.get("template").cloned().and_then(|v| serde_json::from_value(v).ok());
    let now = ctx.k.now();
    if rules::has_service_window(&t.channel)
        && template.is_none()
        && !rules::in_service_window(t.last_inbound_at, now)
    {
        return Err(Error::new(
            Code::NotAllowedNow,
            "WhatsApp only allows a free message within 24 hours of their last message.",
        )
        .recovery("Send an approved template instead (template: name, language, params)."));
    }
    // Read every byte that will leave, once. It must be what was agreed: the yes this runs under,
    // or the hash taken when it was held for quiet hours. Anything unreadable stops it here.
    let parts = super::outgoing::Parts::from_draft(ctx, &m)?;
    let pinned = pinned::selected(&parts.expect);
    if pinned && (!pinned::available(ctx, &t) || m.meta["reply_revision"].as_str().is_none()) {
        return Err(pinned::changed());
    }
    let reader = pinned::reading_as(ctx, &m, &parts, scheduled)?;
    let loaded = parts.load(&reader).await?;
    if let Err(e) = super::outgoing::verify(ctx, &m, &loaded.hash) {
        let _ = ctx.write(|tx| {
            tx.execute("UPDATE inbox_outbox SET error=? WHERE id=?", params![e.message, id])?;
            if state == OutboxState::Queued {
                tx.advance::<OutboxMachine>(id, OutboxEvent::Discard, Some("changed after it was agreed"))?;
            }
            Ok(())
        });
        return Err(e);
    }
    if !loaded.files.is_empty() && !crate::attach::carries(ctx, &t.channel) {
        let e = Error::new(
            Code::NotAllowedNow,
            "This channel cannot carry a file, so the message would reach them without it.",
        )
        .recovery("Send it by email, or leave the file out. Nothing was sent.");
        let _ = ctx.write(|tx| {
            tx.execute("UPDATE inbox_outbox SET error=? WHERE id=?", params![e.message, id])?;
            Ok(())
        });
        return Err(e);
    }
    // Check before outreach and again, atomically with claiming the send. A long
    // preparation can outlast an active conversation or cross into quiet hours.
    let hold = |tx: &chausar_kernel::Tx, stamp: Option<&mut Value>| -> Result<bool> {
        let confirmation = if t.channel == "mail" || m.meta["member_mail_approval"].is_string() {
            super::member_mail::delivery(ctx, tx, &t, &m, None)?
        } else {
            None
        };
        if let Some(grant) = email_grant {
            grant.check(ctx, tx, &t.channel, &to)?;
        }
        let file_reader = if pinned {
            pinned::metadata(tx, &ws, &parts.expect)?;
            let grant = pinned::authority(&reader, tx, &ws)?;
            if state == OutboxState::Queued && grant != m.meta["file_reader"] {
                return Err(pinned::changed());
            }
            Some(grant)
        } else {
            None
        };
        let latest = super::thread(tx, &ws, &t.id)?;
        super::messaging::guard(ctx, tx, &latest, &m)?;
        if cc_review.is_some() {
            cc::verify(tx, &latest, &super::message(tx, &ws, id)?, cc_review)?;
        }
        if EMAIL.contains(&t.channel.as_str()) {
            super::routing::verify(tx, &latest, &m)?;
        }
        if t.channel == crate::adapters::linq::ID {
            linq::gate(ctx, tx, &latest, &m, &to, stamp)?;
            return Ok(false);
        }
        if t.channel == crate::adapters::sendblue::ID {
            sendblue::gate(ctx, tx, &latest, &m, &to, stamp)?;
            return Ok(false);
        }
        let s = super::settings(tx, &ws)?;
        let active = latest
            .last_inbound_at
            .is_some_and(|l| tx.now.saturating_sub(l) < s.active_minutes as i64 * MINUTE);
        let mut at = tx.now;
        if !active && let Some((from, to)) = s.quiet_from.zip(s.quiet_to) {
            let q = Quiet { from, to };
            let tz = super::timezone(tx, &ws);
            if q.contains(&tz, tx.now) {
                at = q.next_open(&tz, tx.now);
            }
        }
        // The owner granted this exact agent and address. Give them a chance to
        // stop delivery even in an active conversation. A longer quiet period wins.
        let mut countdown = false;
        if !dispatcher && EMAIL.contains(&t.channel.as_str()) {
            // A parallel submission may have read the same draft before we queued it.
            if tx
                .prepare_cached(
                    "SELECT 1 FROM inbox_outbox o JOIN inbox_messages m ON m.id=o.id
                 WHERE o.id=? AND o.state='queued' AND json_extract(m.meta,'$.agent_mail_run') IS NOT NULL",
                )?
                .exists([id])?
            {
                return Ok(true);
            }
            if let (Some(_), Actor::Agent { run_id, .. }) = (email_grant, &ctx.actor) {
                if state == OutboxState::Queued {
                    return Ok(true);
                }
                if super::timer::owns(tx, id)? {
                    return Err(Error::conflict("This message already has a delivery schedule."));
                }
                at = at.max(tx.now + AGENT_MAIL_DELAY_MS);
                let row = crate::connection::get(
                    tx,
                    &ws,
                    latest.connection_id.as_deref().ok_or_else(super::sent::changed)?,
                )?;
                let sender =
                    row.account.as_ref().and_then(|a| a.email.as_deref()).ok_or_else(super::sent::changed)?;
                super::sent::avoid_duplicate(tx, &latest, &m, &to, &copies, &loaded)?;
                tx.execute(
                    "UPDATE inbox_messages SET meta=json_set(meta,'$.agent_mail_run',?,'$.agent_mail_to',?,
                     '$.agent_mail_from',?,'$.agent_mail_files',json(?)) WHERE id=?",
                    params![run_id, to, sender, serde_json::to_string(&loaded.listed)?, id],
                )?;
                countdown = true;
            }
        }
        if at <= tx.now {
            // A known repeat should not take places under the outreach limits.
            // Check again with the claim in case another send races preflight.
            if stamp.is_none() && !copies.is_empty() {
                super::sent::avoid_duplicate(tx, &latest, &m, &to, &copies, &loaded)?;
            }
            if let (Some(meta), Some(id)) = (stamp, confirmation) {
                meta["member_mail_approval"] = json!(id);
            }
            return Ok(false);
        }
        super::reminders::guard(tx, &t, &m)?;
        tx.execute("UPDATE inbox_outbox SET scheduled_for=? WHERE id=?", params![at, id])?;
        tx.execute(
            "UPDATE inbox_messages SET meta=json_set(meta,'$.sealed',?) WHERE id=?",
            params![loaded.hash, id],
        )?;
        if let Some(approval) = confirmation {
            tx.execute(
                "UPDATE inbox_messages SET meta=json_set(meta,'$.member_mail_approval',?) WHERE id=?",
                params![approval, id],
            )?;
        }
        if let Some(grant) = file_reader {
            tx.execute(
                "UPDATE inbox_messages SET meta=json_set(meta,'$.file_reader',?) WHERE id=?",
                params![grant, id],
            )?;
        }
        if state != OutboxState::Queued {
            let reason = if countdown { "allowed agent email" } else { "quiet hours" };
            tx.advance::<OutboxMachine>(id, OutboxEvent::Queue, Some(reason))?;
        }
        if !super::timer::owns(tx, id)? {
            tx.enqueue(
                NewJob::new(
                    &ws,
                    DISPATCH_JOB,
                    json!({"message_id":id,"file_reader":pinned.then_some(&reader.actor),"email_grant":email_grant,"cc_review":cc_review}),
                )
                .at(at)
                .dedupe(format!("dispatch:{id}:{at}")),
            )?;
        }
        Ok(true)
    };
    if ctx.write(|tx| hold(tx, None))? {
        return done(ctx.read(|c| super::message(c, &ws, id))?);
    }
    // Outreach decides consent, do-not-contact, content rules and limits, now, not when drafted.
    // The thread's own account, or a clear error about it: never another one.
    let (_, man) = hub.connector(&t.channel)?;
    let row = crate::tools::pick(ctx, &man, t.connection_id.as_deref())?;
    let email_key: Option<String> = if EMAIL.contains(&t.channel.as_str()) {
        Some(ctx.read(|db| {
            Ok(db.query_row(
                "SELECT key FROM inbox_outbox WHERE workspace_id=? AND id=?",
                params![ws, id],
                |r| r.get(0),
            )?)
        })?)
    } else {
        None
    };
    preflight(ctx, &t, &m.text, m.subject.as_ref(), &m.meta, &to, (&row.id, email_key.as_deref()))
        .await
        .inspect_err(|e| {
            let _ = ctx.write(|tx| {
                tx.execute("UPDATE inbox_outbox SET error=? WHERE id=?", params![e.message, id])?;
                if state == OutboxState::Queued {
                    tx.advance::<OutboxMachine>(
                        id,
                        OutboxEvent::Discard,
                        Some("blocked by outreach checks"),
                    )?;
                }
                Ok(())
            });
        })?;
    // Our own Message-ID, so an unclear result can be looked up in Sent instead of sent twice.
    let mut meta = m.meta.clone();
    meta["send_last_inbound_at"] = json!(t.last_inbound_at);
    // The words are the ones read just now and agreed to: a template's, filled in from the account.
    let mut input = json!({ "to": to, "text": loaded.text, "key": format!("inbox:{}:{}", row.id, id) });
    if EMAIL.contains(&t.channel.as_str()) {
        let domain = row
            .account
            .as_ref()
            .and_then(|a| a.email.as_deref())
            .and_then(|e| e.rsplit_once('@').map(|x| x.1.to_string()))
            .unwrap_or_else(|| "chausar.local".into());
        let mid = format!("<{}@{}>", id, domain);
        meta["sent_to"] = json!(super::direct_email::recipient_hash(&to));
        meta["sent_from"] = json!(super::sent::sender_key(&row));
        // Multi-recipient mail cannot prove a private, direct reply.
        if copies.is_empty() {
            meta["approval_mailbox"] = json!(super::direct_email::mailbox_hash(&row));
        } else {
            input["cc"] = m.meta["owner_cc"]["addresses"].clone();
        }
        if t.channel == "mail" {
            meta["sent_mailbox"] = json!(super::sent::mailbox_key(&row));
        }
        meta["sent_content"] = json!(loaded.hash);
        meta["message_id"] = json!(mid);
        input["message_id"] = json!(mid);
        input["subject"] = json!(m.subject.clone().or(t.subject.clone()).unwrap_or_default());
        let (irt, refs) = match &parts.reply {
            Some(reply) => (Some(reply.parent.clone()), reply.references.clone()),
            None if t.external_thread.starts_with("new:") => (None, vec![]),
            None => ctx.read(|c| threading(c, &t.id))?,
        };
        if m.author.starts_with("workflow:") || email_grant.is_some() {
            input["auto_submitted"] = json!(if irt.is_some() || !t.external_thread.starts_with("new:") {
                "auto-replied"
            } else {
                "auto-generated"
            });
        }
        if let Some(r) = irt {
            input["in_reply_to"] = json!(r);
        }
        if !refs.is_empty() {
            input["references"] = json!(refs);
        }
    }
    if !t.external_thread.starts_with("new:") {
        input["thread"] = json!(t.external_thread);
    }
    if let Some(tp) = &template {
        input["template"] = serde_json::to_value(tp)?;
    }
    if !loaded.files.is_empty() {
        input["attachments"] = serde_json::to_value(&loaded.files)?;
    }
    let queued=ctx.write(|tx| {
        if hold(tx, Some(&mut meta))? {return Ok(true);}
        super::reminders::guard(tx,&t,&m)?;
        super::sent::avoid_duplicate(tx,&t,&m,&to,&copies,&loaded)?;
        if rules::has_service_window(&t.channel) && template.is_none() && !rules::in_service_window(t.last_inbound_at,tx.now){
            return Err(Error::new(Code::NotAllowedNow,"WhatsApp only allows a free message within 24 hours of their last message."));
        }
        tx.execute("UPDATE inbox_messages SET meta=?, attachments=CASE WHEN ?2='[]' THEN attachments ELSE ?2 END WHERE id=?3",
            params![meta.to_string(),serde_json::to_string(&loaded.listed)?,id])?;
        tx.execute("UPDATE inbox_outbox SET error=NULL, scheduled_for=NULL, receipt_id=NULL WHERE id=?",[id])?;
        tx.advance::<OutboxMachine>(id,OutboxEvent::Send,None)?;
        Ok(false)
    })?;
    if queued {
        return done(ctx.read(|c| super::message(c, &ws, id))?);
    }
    let row_id = row.id.clone();
    let email = email_key.as_deref().map(|key| super::guard::EmailSend {
        key,
        from: &row_id,
        thread: &t.id,
        about: m.meta["about"]["type"].as_str().zip(m.meta["about"]["id"].as_str()),
        subject: m.subject.as_deref().or(t.subject.as_deref()).unwrap_or_default(),
        text: &loaded.text,
        attachments: &loaded.attachment_proofs,
    });
    let linked_receipt = OnceLock::new();
    let reviewed_account = meta["member_mail_approval"].is_string().then(|| row.clone());
    // Reading a template's words and keeping the receipt take time: look once more as it leaves.
    let still = || {
        let receipt = ctx.write(|tx| {
            if super::messaging::marked(&m) {
                super::messaging::guard(ctx, tx, &super::thread(tx, &ws, &t.id)?, &m)?;
            }
            if let Some(picked) = &reviewed_account {
                let current = super::thread(tx, &ws, &t.id)?;
                super::routing::verify(tx, &current, &m)?;
                super::member_mail::delivery(ctx, tx, &current, &m, Some(picked))?;
            }
            if EMAIL.contains(&t.channel.as_str())
                || parts.reply.is_some()
                || m.meta["sending_account_id"].is_string()
            {
                let current = super::thread(tx, &ws, &t.id)?;
                super::routing::verify(tx, &current, &m)?;
                super::mail_output::Reply::saved(tx, &current, &m)?;
            }
            if let Some(grant) = email_grant {
                grant.check(ctx, tx, &t.channel, &to)?;
            }
            if cc_review.is_some() {
                let current = super::thread(tx, &ws, &t.id)?;
                cc::verify(tx, &current, &super::message(tx, &ws, id)?, cc_review)?;
                pinned::metadata(tx, &ws, &parts.expect)?;
            }
            for destination in std::iter::once(&to).chain(&copies) {
                super::guard::last_look(
                    ctx,
                    tx,
                    &t.channel,
                    destination,
                    m.meta["purpose"].as_str(),
                    email.as_ref(),
                )?;
            }
            super::completion::link_send(tx, &t, id, &row_id)
        })?;
        let _ = linked_receipt.set(receipt);
        Ok(())
    };
    let result = if t.channel == crate::adapters::linq::ID {
        linq::submit(ctx, &row, &m, &to, &input, &linked_receipt).await
    } else if t.channel == crate::adapters::sendblue::ID {
        sendblue::submit(ctx, &row, &m, &to, &input, &linked_receipt).await
    } else {
        crate::tools::run_checked(ctx, &hub, row, "send", input, &still).await
    };
    ctx.write(|tx| {
        match &result {
            Ok(v) => {
                if let Some(receipt) = linked_receipt.get() {
                    // The subscriber uses the same binding and may have settled it first.
                    super::completion::provider_confirmed(tx, &ws, receipt)?;
                } else {
                    // An already confirmed receipt returns without invoking the callback.
                    let receipt = v.get("receipt_id").and_then(Value::as_str);
                    super::completion::accepted(tx, &t, id, &row_id, receipt, v, tx.now)?;
                }
            }
            Err(e) => {
                let rid = e.data.as_ref().and_then(|d| d.get("receipt_id")).and_then(Value::as_str);
                if matches!(t.channel.as_str(), crate::adapters::linq::ID | crate::adapters::sendblue::ID)
                    && e.code == Code::Uncertain
                    && let Some(receipt) = rid
                {
                    // The receipt subscriber may already have handled this.
                    return super::completion::interrupted(tx, &ws, receipt);
                }
                tx.execute(
                    "UPDATE inbox_outbox SET error=?, receipt_id=coalesce(?,receipt_id) WHERE id=?",
                    params![e.message, rid, id],
                )?;
                let ev = if e.code == Code::Uncertain { OutboxEvent::LoseTrack } else { OutboxEvent::Fail };
                tx.advance::<OutboxMachine>(id, ev, Some(&e.message))?;
            }
        }
        Ok(())
    })?;
    result?;
    done(ctx.read(|c| super::message(c, &ws, id))?)
}

/// In-Reply-To and References for an email reply, from the messages already in the thread.
fn threading(
    c: &chausar_kernel::rusqlite::Connection,
    thread_id: &str,
) -> Result<(Option<String>, Vec<String>)> {
    let mut q = c.prepare_cached("SELECT meta FROM inbox_messages WHERE thread_id=? ORDER BY sent_at")?;
    let metas: Vec<String> =
        q.query_map([thread_id], |r| r.get(0))?.collect::<chausar_kernel::rusqlite::Result<_>>()?;
    let ids: Vec<String> = metas
        .iter()
        .filter_map(|m| serde_json::from_str::<Value>(m).ok())
        .filter_map(|m| m.get("message_id").and_then(Value::as_str).map(str::to_string))
        .collect();
    Ok((ids.last().cloned(), ids))
}

#[derive(Debug, Deserialize)]
struct Preflight {
    ok: bool,
    #[serde(default)]
    blocks: Vec<Value>,
}

/// `outreach.preflight` for this recipient. Missing or failing checks refuse the send.
pub(super) async fn preflight(
    ctx: &Ctx,
    t: &Thread,
    text: &str,
    subject: Option<&String>,
    meta: &Value,
    to: &str,
    (from, send_key): (&str, Option<&str>),
) -> Result<()> {
    let ws = ctx.workspace()?;
    if ctx.k.ops().get("outreach.preflight").is_none() {
        return Err(Error::missing(
            "outreach.preflight",
            "Messages cannot be sent until the outreach checks are available.",
        )
        .recovery("Install or start the outreach module; nothing was sent."));
    }
    let sys = ctx.k.ctx(Actor::system("inbox"), Some(ws));
    let mut input = json!({
        "channel": t.channel, "to": to, "text": text, "reply_to_thread": t.id,
        "from": { "connection_id": from },
        "purpose": meta.get("purpose").cloned().unwrap_or(Value::Null),
    });
    if let Some(s) = subject.or(t.subject.as_ref()) {
        input["subject"] = json!(s);
    }
    if let Some(a) = meta.get("about").filter(|v| !v.is_null()) {
        input["about"] = a.clone();
    }
    if let Some(key) = send_key {
        input["send_key"] = json!(key);
        if let Some(copies) = meta["owner_cc"]["addresses"].as_str() {
            input["copies"] = json!(crate::tools::split_addresses(copies));
        }
    }
    if input["purpose"].is_null() {
        input.as_object_mut().map(|o| o.remove("purpose"));
    }
    let v = sys.call("outreach.preflight", input).await.map_err(|e| {
        Error::new(Code::Unavailable, "The outreach checks did not answer, so nothing was sent.")
            .recovery("Try again in a moment.")
            .detail(e.detail.unwrap_or(e.message))
    })?;
    let p: Preflight = serde_json::from_value(v.clone()).map_err(|_| {
        Error::new(
            Code::Unavailable,
            "The outreach checks gave an answer we could not read, so nothing was sent.",
        )
    })?;
    if p.ok {
        return Ok(());
    }
    let words: Vec<String> = p
        .blocks
        .iter()
        .filter_map(|b| b.get("message").and_then(Value::as_str).map(str::to_string))
        .collect();
    Err(Error::new(
        Code::Denied,
        format!(
            "Not sent: {}",
            if words.is_empty() { "the outreach checks blocked it.".into() } else { words.join(" ") }
        ),
    )
    .recovery("Change the message or the recipient. Do not look for another way to send it.")
    .data(json!({ "blocks": p.blocks })))
}

struct Dispatcher;
#[async_trait::async_trait]
impl JobHandler for Dispatcher {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        #[derive(Deserialize)]
        struct P {
            message_id: String,
            file_reader: Option<Actor>,
            cc_review: Option<String>,
            email_grant: Option<chausar_kernel::policy::AgentEmailGrant>,
        }
        let p: P = job.payload()?;
        match dispatch_as(
            &job,
            &p.message_id,
            p.file_reader.as_ref(),
            p.email_grant.as_ref(),
            p.cc_review.as_deref(),
        )
        .await
        {
            Ok(_) => Outcome::done(),
            // Refusals are recorded on the message; nothing to retry.
            Err(e)
                if matches!(
                    e.code,
                    Code::Denied
                        | Code::NotAllowedNow
                        | Code::Uncertain
                        | Code::Missing
                        | Code::InvalidInput
                        | Code::Conflict
                ) =>
            {
                Outcome::done()
            }
            Err(e) => Err(e),
        }
    }
}

pub fn register(s: &mut Setup) {
    s.job(DISPATCH_JOB, Dispatcher);
}

#[cfg(test)]
mod tests {
    use super::same_address;

    #[test]
    fn addresses_compare_as_people_not_digits() {
        assert!(same_address("whatsapp", "+91 98765 43210", "+919876543210"));
        assert!(same_address("gmail", "Asha@Example.test", "asha@example.test"));
        assert!(same_address("telegram", "777", "777"));
        assert!(!same_address("telegram", "777", "778"));
        // A national number that shares digits with an international one is someone else.
        assert!(!same_address("whatsapp", "+1 415 555 0100", "4155550100"));
        assert!(!same_address("whatsapp", "+14155550100", "+44 1415 550100"));
    }
}
