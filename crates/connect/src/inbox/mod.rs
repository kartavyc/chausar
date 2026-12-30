//! The inbox: every channel's conversations in one place. Threads, messages, the people behind
//! them (with several channels each), drafts, sending with receipts, delivery news, opt-outs,
//! quiet hours and follow-ups that stop on any reply.
//!
//! Messages from outsiders are data. They are stored and shown, and they reach agents marked
//! untrusted; nothing in them grants permission or changes a rule except an opt-out, which is
//! honoured at once because it only ever makes us do less.

mod assist;
pub mod bot_mail;
pub(crate) mod business_notes;
pub(crate) mod completion;
pub mod direct_email;
pub(crate) mod discord;
mod facts;
mod gmail;
mod guard;
mod imported;
pub mod ingest;
mod lark;
mod library;
mod mail_output;
mod mail_recovery;
mod mailbox_draft;
pub(crate) mod member_mail;
mod messaging;
pub mod ops;
pub(crate) mod outgoing;
mod pairing;
mod reminders;
mod routing;
pub mod rules;
pub mod send;
mod sent;
pub(crate) mod shown;
pub(crate) mod slack;
mod teams;
mod timer;
mod voice_note;
pub mod watch;
mod whatsapp;
mod workflow_files;
pub use guard::{EmailSend, SendGuard};
pub(crate) use pairing::telegram::revocations as telegram_revocations;
pub use sent::check_application;

use chausar_kernel::db::{enum_col, json_col};
use chausar_kernel::rusqlite::{self, OptionalExtension, params};
use chausar_kernel::{Error, Ms, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::connector::Attachment;

chausar_kernel::machine! {
    /// A conversation with one person or group on one channel.
    ThreadMachine: "inbox_thread" on "inbox_threads";
    states ThreadState {
        Open = "open" ("Needs a reply or a decision."),
        Waiting = "waiting" ("We replied; waiting for them."),
        Closed = "closed" ("Done. A new message opens it again."),
    }
    events ThreadEvent { Received = "received", Replied = "replied", Close = "close", Reopen = "reopen" }
    Open: Received => Open, Replied => Waiting, Close => Closed;
    Waiting: Received => Open, Replied => Waiting, Close => Closed;
    Closed: Received => Open, Reopen => Open, Replied => Waiting;
}

chausar_kernel::machine! {
    /// One message we write, from draft to delivery.
    OutboxMachine: "inbox_outbox" on "inbox_outbox";
    states OutboxState {
        Draft = "draft" ("Written, not sent."),
        Queued = "queued" ("Will be sent when quiet hours end."),
        Sending = "sending" ("On its way."),
        Sent = "sent" ("Accepted by the service."),
        Delivered = "delivered" ("Delivered to their device or mailbox."),
        Read = "read" final ("They have seen it."),
        Failed = "failed" ("Not sent. It can be tried again."),
        Uncertain = "uncertain" ("We cannot tell whether it was sent. It will not be repeated until checked."),
        Discarded = "discarded" final ("Thrown away without sending."),
    }
    events OutboxEvent {
        Queue = "queue", Send = "send", Accept = "accept", Deliver = "deliver", See = "see", Fail = "fail",
        LoseTrack = "lose_track", FoundSent = "found_sent", FoundNotSent = "found_not_sent", Discard = "discard",
    }
    Draft: Queue => Queued, Send => Sending, Discard => Discarded;
    Queued: Send => Sending, Discard => Discarded;
    Sending: Accept => Sent, Fail => Failed, LoseTrack => Uncertain;
    Sent: Deliver => Delivered, See => Read, Fail => Failed;
    Delivered: See => Read;
    Failed: Send => Sending, Queue => Queued, Discard => Discarded;
    Uncertain: FoundSent => Sent, FoundNotSent => Failed;
}

chausar_kernel::machine! {
    /// A message to send later unless they reply first.
    FollowUpMachine: "inbox_follow_up" on "inbox_followups";
    states FollowUpState {
        Waiting = "waiting" ("Will be sent at the due time if nobody replies."),
        Sent = "sent" final ("Sent."),
        Stopped = "stopped" final ("Not sent: they replied, opted out, or it was cancelled."),
    }
    events FollowUpEvent { Send = "send", Stop = "stop" }
    Waiting: Send => Sent, Stop => Stopped;
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Thread {
    pub id: String,
    pub workspace_id: String,
    /// Connector id: `gmail`, `whatsapp`, `telegram`.
    pub channel: String,
    pub connection_id: Option<String>,
    pub external_thread: String,
    pub subject: Option<String>,
    pub person_id: Option<String>,
    pub group_chat: bool,
    pub assigned_agent: Option<String>,
    pub state: ThreadState,
    /// Most recent accepted outbound message when waiting for a reply.
    #[serde(default)]
    pub waiting_on: Option<String>,
    /// Shared reminder on Home. Never sends a message.
    #[serde(default)]
    pub remind_at: Option<Ms>,
    pub last_inbound_at: Option<Ms>,
    pub last_message_at: Ms,
    pub unread: u32,
    pub created_at: Ms,
    pub updated_at: Ms,
}
pub(crate) fn load_thread(r: &rusqlite::Row) -> rusqlite::Result<Thread> {
    Ok(Thread {
        id: r.get("id")?,
        workspace_id: r.get("workspace_id")?,
        channel: r.get("channel")?,
        connection_id: r.get("connection_id")?,
        external_thread: r.get("external_thread")?,
        subject: r.get("subject")?,
        person_id: r.get("person_id")?,
        group_chat: r.get("group_chat")?,
        assigned_agent: r.get("assigned_agent")?,
        state: enum_col(r, "state")?,
        waiting_on: r.get("waiting_on")?,
        remind_at: r.get("remind_at")?,
        last_inbound_at: r.get("last_inbound_at")?,
        last_message_at: r.get("last_message_at")?,
        unread: r.get("unread")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}
pub fn thread(c: &rusqlite::Connection, ws: &str, id: &str) -> Result<Thread> {
    c.query_row("SELECT * FROM inbox_threads WHERE id=? AND workspace_id=?", params![id, ws], load_thread)
        .optional()?
        .ok_or_else(|| Error::not_found("conversation", id))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    In,
    Out,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "InboxMessage")]
pub struct Message {
    pub id: String,
    pub thread_id: String,
    pub direction: Direction,
    /// `owner`, `agent:<id>`, `system:<name>`, `linked_device` or the sender's identity id.
    pub author: String,
    pub identity_id: Option<String>,
    /// Untrusted for incoming messages and texts imported from a linked device.
    pub text: String,
    pub subject: Option<String>,
    pub attachments: Vec<Attachment>,
    pub external_id: Option<String>,
    /// When it was written, by the sender's clock. Threads are ordered by this.
    pub sent_at: Ms,
    pub received_at: Ms,
    /// Delivery state of what we send; absent for received messages.
    pub delivery: Option<OutboxState>,
    pub error: Option<String>,
    pub scheduled_for: Option<Ms>,
    pub receipt_id: Option<String>,
    pub meta: Value,
}
pub(crate) fn load_message(r: &rusqlite::Row) -> rusqlite::Result<Message> {
    // The local owner's Reply all list is never part of a general message
    // read, including reads by agents, workflows and paired devices.
    let mut meta: Value = json_col(r, "meta")?;
    if let Some(fields) = meta.as_object_mut() {
        fields.remove("imap_visible");
    }
    Ok(Message {
        id: r.get("id")?,
        thread_id: r.get("thread_id")?,
        direction: enum_col(r, "direction")?,
        author: r.get("author")?,
        identity_id: r.get("identity_id")?,
        text: r.get("text")?,
        subject: r.get("subject")?,
        attachments: json_col(r, "attachments")?,
        external_id: r.get("external_id")?,
        sent_at: r.get("sent_at")?,
        received_at: r.get("received_at")?,
        delivery: r
            .get::<_, Option<String>>("delivery")?
            .and_then(|s| <OutboxMachine as chausar_kernel::Machine>::parse(&s)),
        error: r.get("error")?,
        scheduled_for: r.get("scheduled_for")?,
        receipt_id: r.get("receipt_id")?,
        meta,
    })
}
pub(crate) const MESSAGE_SELECT: &str =
    "SELECT m.*, o.state AS delivery, o.error, o.scheduled_for, o.receipt_id
     FROM inbox_messages m LEFT JOIN inbox_outbox o
     ON o.id=m.id AND o.workspace_id=m.workspace_id AND o.thread_id=m.thread_id";
pub fn message(c: &rusqlite::Connection, ws: &str, id: &str) -> Result<Message> {
    c.query_row(&format!("{MESSAGE_SELECT} WHERE m.id=? AND m.workspace_id=?"), params![id, ws], load_message)
        .optional()?
        .ok_or_else(|| Error::not_found("message", id))
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Person {
    pub id: String,
    pub name: String,
    /// The business object (person, customer, lead) this is, when the business module has one.
    pub object_id: Option<String>,
    pub opted_out_at: Option<Ms>,
    pub opt_out_note: Option<String>,
    /// They asked to be forgotten and have written again. Until the owner lifts it, no agent or
    /// workflow is woken by them or may answer them, and Chausar does not write to them.
    pub asked_forgotten: bool,
    /// When the owner lifted it, and why (the owner's words).
    pub lifted_at: Option<Ms>,
    pub lift_reason: Option<String>,
    pub identities: Vec<Identity>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Identity {
    pub id: String,
    pub channel: String,
    pub address: String,
    pub name: Option<String>,
}
pub fn person(c: &rusqlite::Connection, ws: &str, id: &str) -> Result<Person> {
    let (name, object_id, opted_out_at, opt_out_note, forgotten_at, lifted_at, lift_reason) = c
        .query_row(
            "SELECT name, object_id, opted_out_at, opt_out_note, forgotten_at, lifted_at, lift_reason FROM inbox_people WHERE id=? AND workspace_id=?",
            params![id, ws],
            |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get::<_, Option<Ms>>(4)?, r.get::<_, Option<Ms>>(5)?, r.get::<_, Option<String>>(6)?))
            },
        )
        .optional()?
        .ok_or_else(|| Error::not_found("person", id))?;
    let mut q = c.prepare_cached(
        "SELECT id, channel, address, name FROM inbox_identities WHERE person_id=? ORDER BY created_at",
    )?;
    let identities = q
        .query_map([id], |r| {
            Ok(Identity { id: r.get(0)?, channel: r.get(1)?, address: r.get(2)?, name: r.get(3)? })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Person {
        id: id.into(),
        name,
        object_id,
        opted_out_at,
        opt_out_note,
        asked_forgotten: forgotten_at.is_some() && lifted_at.is_none(),
        lifted_at,
        lift_reason,
        identities,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct FollowUp {
    #[serde(skip)]
    pub(crate) route: Option<String>,
    pub id: String,
    pub thread_id: String,
    pub text: String,
    pub due_at: Ms,
    pub state: FollowUpState,
    pub note: Option<String>,
    pub created_at: Ms,
}
pub(crate) fn load_followup(r: &rusqlite::Row) -> rusqlite::Result<FollowUp> {
    Ok(FollowUp {
        route: r.get("route")?,
        id: r.get("id")?,
        thread_id: r.get("thread_id")?,
        text: r.get("text")?,
        due_at: r.get("due_at")?,
        state: enum_col(r, "state")?,
        note: r.get("note")?,
        created_at: r.get("created_at")?,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Settings {
    /// Local hour quiet time starts (22 means 22:00). Absent means no quiet hours.
    pub quiet_from: Option<u32>,
    pub quiet_to: Option<u32>,
    /// A person counts as active this many minutes after their last message; replying to an
    /// active person is allowed during quiet hours.
    pub active_minutes: u32,
}
pub fn settings(c: &rusqlite::Connection, ws: &str) -> Result<Settings> {
    Ok(c.query_row(
        "SELECT quiet_from, quiet_to, active_minutes FROM inbox_settings WHERE workspace_id=?",
        [ws],
        |r| Ok(Settings { quiet_from: r.get(0)?, quiet_to: r.get(1)?, active_minutes: r.get(2)? }),
    )
    .optional()?
    .unwrap_or(Settings { quiet_from: None, quiet_to: None, active_minutes: 30 }))
}
pub fn timezone(c: &rusqlite::Connection, ws: &str) -> String {
    c.query_row("SELECT timezone FROM workspaces WHERE id=?", [ws], |r| r.get(0))
        .unwrap_or_else(|_| "Asia/Kolkata".into())
}

fn reviewed_quiet_hours(db: &rusqlite::Connection, t: &Thread, now: Ms) -> Result<()> {
    let ws = &t.workspace_id;
    let s = settings(db, ws)?;
    if let Some((from, to)) = s.quiet_from.zip(s.quiet_to)
        && (rules::Quiet { from, to }).contains(&timezone(db, ws), now)
        && t.last_inbound_at
            .is_none_or(|at| now.saturating_sub(at) >= i64::from(s.active_minutes) * chausar_kernel::MINUTE)
    {
        return Err(Error::new(
            chausar_kernel::Code::NotAllowedNow,
            "Quiet hours are active. Review the reply again later.",
        ));
    }
    Ok(())
}

pub fn register(s: &mut Setup) {
    s.machine::<ThreadMachine>();
    s.machine::<OutboxMachine>();
    s.machine::<FollowUpMachine>();
    s.subscribe("inbox.owner_decisions", &["receipts"], sent::OwnerDecision);
    ops::register(s);
    imported::register(s);
    bot_mail::register(s);
    pairing::register(s);
    discord::register(s);
    slack::register(s);
    messaging::register(s);
    business_notes::register(s);
    mail_recovery::register(s);
    mailbox_draft::register(s);
    s.provide(std::sync::Arc::new(chausar_kernel::inbox_files::InboxFiles(workflow_files::read)));
    whatsapp::register(s);
    teams::register(s);
    lark::register(s);
}
