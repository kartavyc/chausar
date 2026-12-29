//! Handing one sender's direct chat to an agent, on proof that the sender agreed.
//!
//! The owner makes a code for one conversation and one agent, and gives it to the person some other
//! way. The code works once, for ten minutes, and only as a message from that same account in that
//! same chat. They must then use Reply on that exact message to confirm. Group chats are separate
//! conversations with their own agent: they are neither handed over nor lost.
//!
//! Offers live in memory as hashes. A restart ends them, which only means making a new code. The
//! result is the conversation's own `assigned_agent`, the same route `inbox.assign` sets.

mod code;
mod confirmation;
pub(super) use confirmation::confirm;
pub(super) mod telegram;

use super::*;
use crate::connection::{self, Connection as Account};
use crate::connector::Inbound;
use chausar_kernel::kernel::{OwnerDevice, OwnerDevices};
use chausar_kernel::{Actor, Code, Ctx, DAY, DONE, Done, MINUTE, NewEvent, Op, Tx};
use serde_json::json;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

const LIFETIME: Ms = 10 * MINUTE;
/// Services that vouch for the sender and keep one direct chat per account, so the conversation is
/// the sender's route. The From line of an email proves nothing.
const CHANNELS: [&str; 2] = ["telegram", "whatsapp"];

// ---------- Offers ----------

/// Also binds offers to one running kernel when a home is reopened in this process.
struct Session;
struct Offer {
    session: Arc<Session>,
    step: Step,
    thread_id: String,
    agent_id: String,
    /// The account, person, address and present agent the owner was looking at.
    stamp: String,
    issuer: Option<Issuer>,
}
enum Step {
    Code,
    Reply { connection: String, message: String },
}
struct Slot {
    workspace_id: String,
    until: Ms,
    /// Taken out when the code ends. The hash stays a day, to recognise the code if it is repeated.
    offer: Option<Offer>,
}

/// The paired device the owner used. A code does not outlive that device's owner access.
struct Issuer {
    device: String,
    grant: String,
    lookup: fn(&rusqlite::Connection, &str) -> Result<Option<OwnerDevice>>,
}
impl Issuer {
    fn of(ctx: &Ctx, db: &rusqlite::Connection) -> Result<Option<Self>> {
        if !ctx.is_paired() {
            return Ok(None);
        }
        let device = ctx.protected_device().ok_or_else(owner_only)?;
        let lookup = ctx.k.ext::<OwnerDevices>().ok_or_else(owner_only)?.0;
        let grant = lookup(db, device)?.ok_or_else(owner_only)?.grant;
        Ok(Some(Issuer { device: device.into(), grant, lookup }))
    }
    fn stands(&self, db: &rusqlite::Connection) -> bool {
        matches!((self.lookup)(db, &self.device), Ok(Some(d)) if d.grant == self.grant)
    }
}

/// By hash of the code. Lock it only for a moment, and inside a write when there is one.
static OFFERS: LazyLock<Mutex<HashMap<String, Slot>>> = LazyLock::new(Default::default);
fn offers() -> MutexGuard<'static, HashMap<String, Slot>> {
    OFFERS.lock().unwrap_or_else(|p| p.into_inner())
}

/// End whatever code this conversation has.
pub(super) fn end(ws: &str, thread_id: &str) {
    for s in offers().values_mut().filter(|s| s.workspace_id == ws) {
        if s.offer.as_ref().is_some_and(|o| o.thread_id == thread_id) {
            s.offer = None;
        }
    }
}

fn put(ws: &str, hash: String, offer: Offer, now: Ms) -> Ms {
    end(ws, &offer.thread_id);
    let until = now + LIFETIME;
    let mut all = offers();
    all.retain(|_, s| s.workspace_id != ws || s.until + DAY > now);
    all.insert(hash, Slot { workspace_id: ws.into(), until, offer: Some(offer) });
    until
}

/// Use a code up. It is gone whether or not what follows allows it, and even if the transaction
/// around it fails.
fn take(ws: &str, hash: &str, now: Ms) -> Option<Offer> {
    let mut all = offers();
    let slot = all.get_mut(hash)?;
    let offer = slot.offer.take_if(|o| matches!(o.step, Step::Code))?;
    (slot.workspace_id == ws && now < slot.until).then_some(offer)
}

/// The agent and end time of the code this conversation is waiting for.
fn waiting(session: &Arc<Session>, ws: &str, thread_id: &str, now: Ms) -> Option<(String, Ms, bool)> {
    offers().values().filter(|s| s.workspace_id == ws && now < s.until).find_map(|s| {
        let o = s.offer.as_ref().filter(|o| o.thread_id == thread_id && Arc::ptr_eq(&o.session, session))?;
        Some((o.agent_id.clone(), s.until, matches!(o.step, Step::Reply { .. })))
    })
}

fn known(hash: &str) -> bool {
    offers().contains_key(hash)
}

// ---------- What may be paired ----------

struct Target {
    thread: Thread,
    account: Account,
    identity_id: String,
    address: String,
}

fn unavailable() -> Error {
    Error::new(
        Code::NotAllowedNow,
        "Pairing needs a direct Telegram or WhatsApp Business chat that this person has written in.",
    )
}
fn owner_only() -> Error {
    Error::new(Code::Denied, "Only the owner can pair a sender with an agent.")
}
fn owner(ctx: &Ctx) -> Result<()> {
    matches!(ctx.actor, Actor::Owner).then_some(()).ok_or_else(owner_only)
}

/// WhatsApp numbers were kept with and without the plus.
fn same_chat(channel: &str, a: &str, b: &str) -> bool {
    let key = |s: &str| ingest::normalise(channel, s).trim_start_matches('+').to_string();
    !key(a).is_empty() && key(a) == key(b)
}

/// The one sender this conversation belongs to, or an error when that is not certain.
fn target(db: &rusqlite::Connection, ws: &str, thread_id: &str) -> Result<Target> {
    let thread = super::thread(db, ws, thread_id)?;
    ingest::deny_while_held(db, thread.person_id.as_deref())?;
    if thread.group_chat || !CHANNELS.contains(&thread.channel.as_str()) {
        return Err(unavailable());
    }
    if chausar_kernel::hold::is_held(db, ws)? {
        return Err(unavailable());
    }
    let account = connection::get(db, ws, thread.connection_id.as_deref().ok_or_else(unavailable)?)?;
    if !connection::works(&account) || account.orphaned || account.connector != thread.channel {
        return Err(unavailable());
    }
    // They wrote in this chat, from the address it answers.
    let (identity_id, address): (String, String) = db
        .query_row(
            "SELECT i.id, i.address FROM inbox_threads t JOIN inbox_identities i ON i.id=t.reply_identity
             JOIN inbox_people p ON p.id=t.person_id AND p.workspace_id=t.workspace_id
             WHERE t.id=?1 AND t.workspace_id=?2 AND i.workspace_id=?2 AND i.person_id=t.person_id
               AND p.opted_out_at IS NULL
               AND i.channel=t.channel
               AND EXISTS(SELECT 1 FROM inbox_messages m WHERE m.thread_id=t.id AND m.workspace_id=?2
                          AND m.direction='in' AND m.identity_id=i.id)",
            params![thread.id, ws],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .ok_or_else(unavailable)?;
    let chats: i64 = db.query_row(
        "SELECT count(*) FROM inbox_threads
         WHERE workspace_id=? AND connection_id=? AND reply_identity=? AND group_chat=0",
        params![ws, account.id, identity_id],
        |r| r.get(0),
    )?;
    if chats != 1 || !same_chat(&thread.channel, &thread.external_thread, &address) {
        return Err(unavailable());
    }
    Ok(Target { thread, account, identity_id, address })
}

impl Target {
    /// Everything the owner's choice rests on. New messages may arrive meanwhile.
    fn stamp(&self, token: Option<&str>) -> String {
        let account = self.account.account.as_ref().map(|a| (&a.id, &a.email, &a.handle));
        crate::content_hash(&json!([
            self.thread.workspace_id,
            self.thread.id,
            self.thread.person_id,
            self.thread.external_thread,
            self.thread.assigned_agent,
            self.identity_id,
            self.address,
            self.account.id,
            account,
            self.account.config,
            token,
            self.account.belongs_to.as_ref().map(|b| (&b.type_, &b.id)),
        ]))
    }
}

/// `agents.get` cannot be awaited while filing. No answer counts as no.
fn agent_works(db: &rusqlite::Connection, ws: &str, id: &str) -> bool {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM agents WHERE workspace_id=? AND id=? AND state='active' AND hidden=0)",
        params![ws, id],
        |r| r.get(0),
    )
    .unwrap_or(false)
}

// ---------- Messages ----------

/// The codes found in something that arrived.
#[derive(Default)]
pub(super) struct Found {
    hashes: Vec<String>,
    alone: bool,
}

/// What arrived with any pairing code hidden, before anything of it is kept.
pub(super) fn take_out(it: &Inbound) -> (Cow<'_, Inbound>, Found) {
    let mut found = Found::default();
    let mut clean = Cow::Borrowed(it);
    let mut hidden = |text: &str| {
        let seen = code::find(text, known);
        let out = (!seen.is_empty()).then(|| code::hide(text, &seen));
        found.hashes.extend(seen.into_iter().map(|s| s.hash));
        out
    };
    if let Some(v) = hidden(&it.text) {
        clean.to_mut().text = v;
    }
    if let Some(v) = it.subject.as_deref().and_then(&mut hidden) {
        clean.to_mut().subject = Some(v);
    }
    if let Some(v) = it.from_name.as_deref().and_then(&mut hidden) {
        clean.to_mut().from_name = Some(v);
    }
    for (n, a) in it.attachments.iter().enumerate() {
        if let Some(v) = hidden(&a.name) {
            clean.to_mut().attachments[n].name = v;
        }
    }
    if let Some(previews) = it.meta["slack_file_previews"].as_array() {
        for (n, preview) in previews.iter().enumerate() {
            if let Some(v) = preview.as_str().and_then(&mut hidden) {
                clean.to_mut().meta["slack_file_previews"][n] = Value::String(v);
            }
        }
    }
    // The adapters retain only IDs. An import may still include a full copy
    // of the code message, even when the outer reply has no code of its own.
    for field in ["reply_to_message", "quote", "external_reply", "quoted_message"] {
        if it.meta.get(field).is_some()
            && let Some(meta) = clean.to_mut().meta.as_object_mut()
        {
            meta.remove(field);
        }
    }
    found.alone = found.hashes.len() == 1 && code::alone(&it.text, &code::find(&it.text, known));
    (clean, found)
}

/// Words Chausar keeps, sends or shows a model never carry a code.
pub(super) fn leave_out(text: &str) -> Result<()> {
    if code::find(text, known).is_empty() {
        return Ok(());
    }
    Err(Error::invalid("Leave the pairing code out of this message.")
        .recovery("Give it to the person another way, such as in person or by phone."))
}

impl Found {
    /// Only a code, in a direct chat on a service that vouches for the sender.
    pub(super) fn is_attempt(&self, c: &Account, it: &Inbound) -> bool {
        self.alone
            && !it.group
            && it.attachments.is_empty()
            && CHANNELS.contains(&c.connector.as_str())
            && same_chat(&c.connector, &it.thread, &it.from)
    }

    pub(super) fn revoke(&self) {
        let mut all = offers();
        for h in &self.hashes {
            if let Some(s) = all.get_mut(h) {
                s.offer.take_if(|o| matches!(o.step, Step::Code));
            }
        }
    }

    /// The first message identifies the sender. Only a separate reply can change the route.
    pub(super) fn identify(&self, tx: &Tx, c: &Account, it: &Inbound, ctx: Option<&Ctx>) -> Result<()> {
        let ws = &c.workspace_id;
        let Some(hash) = self.hashes.first() else { return Ok(()) };
        let Some(mut offer) = take(ws, hash, tx.now) else { return Ok(()) };
        let Some(ctx) = ctx else { return Ok(()) };
        if offer.check(ctx, tx, c, it)?.is_none() {
            return Ok(());
        }
        offer.step = Step::Reply { connection: c.id.clone(), message: it.external_id.clone() };
        // No message body or code goes in the event. The original deadline stays put.
        tx.emit(NewEvent::new(ws, "inbox", "pairing_identified", &offer.thread_id, json!({})))?;
        if let Some(slot) = offers().get_mut(hash) {
            slot.offer = Some(offer);
        }
        Ok(())
    }
}

// ---------- Operations ----------

#[derive(Deserialize, JsonSchema)]
struct SenderPairingThread {
    thread_id: String,
}
#[derive(Deserialize, JsonSchema)]
struct SenderPairingStart {
    thread_id: String,
    /// The conversation as the owner saw it, from `inbox.thread`.
    reply_revision: String,
    agent_id: String,
}
/// Shown once. It cannot be read again.
#[derive(Serialize, JsonSchema)]
struct SenderPairingCode {
    code: String,
    agent_id: String,
    expires_at: Ms,
}
#[derive(Serialize, JsonSchema)]
struct SenderPairingStatus {
    /// Whether this sender can be paired now.
    available: bool,
    /// The agent a live code is for.
    agent_id: Option<String>,
    expires_at: Option<Ms>,
    /// The sender must use Reply on the message containing their code.
    #[serde(skip_serializing_if = "Option::is_none")]
    awaiting_confirmation: Option<bool>,
}

fn status(ctx: &Ctx, i: &SenderPairingThread) -> Result<SenderPairingStatus> {
    owner(ctx)?;
    let ws = ctx.workspace()?;
    let available = ctx.read(|db| {
        super::thread(db, ws, &i.thread_id)?;
        Ok(target(db, ws, &i.thread_id).is_ok())
    })?;
    let session = ctx.k.ext::<Session>().ok_or_else(unavailable)?;
    let pending = waiting(&session, ws, &i.thread_id, ctx.k.now());
    let awaiting_confirmation = pending.as_ref().and_then(|(_, _, reply)| reply.then_some(true));
    let (agent_id, expires_at) = pending.map(|(id, until, _)| (id, until)).unzip();
    Ok(SenderPairingStatus { available, agent_id, expires_at, awaiting_confirmation })
}

async fn start(ctx: Ctx, i: SenderPairingStart) -> Result<SenderPairingCode> {
    owner(&ctx)?;
    assist::agent(&ctx, &i.agent_id).await?;
    let ws = ctx.workspace()?.to_string();
    let code = code::fresh();
    // In a write, so it cannot cross a message being filed.
    let expires_at = ctx.write(|tx| {
        let issuer = Issuer::of(&ctx, tx)?;
        let t = target(tx, &ws, &i.thread_id)?;
        assist::check(tx, &t.thread, &i.reply_revision)?;
        if t.thread.assigned_agent.as_deref() == Some(i.agent_id.as_str()) {
            return Err(Error::invalid("This agent already handles the conversation."));
        }
        let token = confirmation::credential(&ctx, tx, &t.account)?.ok_or_else(unavailable)?;
        let offer = Offer {
            session: ctx.k.ext::<Session>().ok_or_else(unavailable)?,
            step: Step::Code,
            stamp: t.stamp(Some(&token)),
            thread_id: t.thread.id,
            agent_id: i.agent_id.clone(),
            issuer,
        };
        Ok(put(&ws, code::hash(&code), offer, tx.now))
    })?;
    Ok(SenderPairingCode { code, agent_id: i.agent_id, expires_at })
}

fn cancel(ctx: &Ctx, i: &SenderPairingThread) -> Result<Done> {
    owner(ctx)?;
    let ws = ctx.workspace()?;
    ctx.write(|tx| {
        super::thread(tx, ws, &i.thread_id)?;
        end(ws, &i.thread_id);
        Ok(DONE)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(Session));
    telegram::register(s);
    s.ops.add(
        Op::read("inbox.pairing", "Check sender pairing").ui_only().owner_only(),
        |c: Ctx, i: SenderPairingThread| async move { status(&c, &i) },
    );
    s.ops.add(
        Op::write("inbox.pair_start", "Make a sender pairing code")
            .ui_only()
            .owner_only()
            .describe("The sender must send the code and then reply to that message to confirm the new agent. Group chats keep their agent."),
        start,
    );
    s.ops.add(
        Op::write("inbox.pair_cancel", "Cancel a sender pairing code").ui_only().owner_only(),
        |c: Ctx, i: SenderPairingThread| async move { cancel(&c, &i) },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(thread: &str) -> Offer {
        Offer {
            session: Arc::new(Session),
            step: Step::Code,
            thread_id: thread.into(),
            agent_id: "new".into(),
            stamp: String::new(),
            issuer: None,
        }
    }
    /// Offers are shared by the whole process, so every test has its own workspace.
    fn made(ws: &str, thread: &str) -> String {
        let hash = code::hash(&code::fresh());
        put(ws, hash.clone(), offer(thread), 1000);
        hash
    }

    #[test]
    fn a_code_works_once_in_its_workspace_and_time() {
        let once = made("pair_once", "a");
        let session = offers()[&once].offer.as_ref().unwrap().session.clone();
        assert_eq!(waiting(&session, "pair_once", "a", 1001), Some(("new".into(), 1000 + LIFETIME, false)));
        assert!(take("pair_once", &once, 1001).is_some());
        assert!(take("pair_once", &once, 1001).is_none(), "used");
        assert!(known(&once), "still recognised, so it is hidden when repeated");

        let elsewhere = made("pair_here", "a");
        assert!(take("pair_there", &elsewhere, 1001).is_none(), "another workspace");
        assert!(take("pair_here", &elsewhere, 1001).is_none(), "and trying it there ended it");

        let late = made("pair_late", "a");
        let session = offers()[&late].offer.as_ref().unwrap().session.clone();
        assert!(waiting(&session, "pair_late", "a", 1000 + LIFETIME).is_none());
        assert!(take("pair_late", &late, 1000 + LIFETIME).is_none(), "out of time");
    }

    #[test]
    fn a_new_code_replaces_only_the_same_conversations_code() {
        let (first, other) = (made("pair_again", "a"), made("pair_again", "b"));
        let second = made("pair_again", "a");
        assert!(take("pair_again", &first, 1001).is_none());
        assert!(take("pair_again", &second, 1001).is_some());
        end("pair_again", "b");
        assert!(take("pair_again", &other, 1001).is_none(), "cancelled");
    }

    #[test]
    fn a_code_is_hidden_wherever_it_arrives_and_only_a_lone_direct_one_counts() {
        let code = code::fresh();
        let item = |text: String| Inbound {
            text,
            thread: "7".into(),
            from: "7".into(),
            subject: Some(format!("Re {code}")),
            from_name: Some(code.clone()),
            attachments: vec![Attachment { name: format!("{code}.png"), ..Default::default() }],
            ..Default::default()
        };
        let loud = item(format!("it is {code}"));
        let (clean, found) = take_out(&loud);
        assert!(!serde_json::to_string(&*clean).unwrap().contains(&code[8..]));
        assert_eq!((found.hashes.len(), found.alone), (4, false));

        let quiet = Inbound { subject: None, from_name: None, attachments: vec![], ..item(code.clone()) };
        assert!(take_out(&quiet).1.alone);
        let plain = Inbound { text: "Chausar will help this week".into(), ..Default::default() };
        assert!(matches!(take_out(&plain), (Cow::Borrowed(_), f) if f.hashes.is_empty()));
        assert!(leave_out(&loud.text).is_err());
        assert!(leave_out(&plain.text).is_ok());
    }
}
