//! A local reminder, pinned to a confirmed email send. No polling, prompts,
//! approval answers or sends of its own. Match while filing a new delivery.
use super::*;
use crate::adapters::email;
use crate::connection::{self, Connection, ConnectionState};
use crate::connector::Inbound;
use chausar_kernel::{
    Actor, Code, Ctx, JobCtx, JobHandler, NewEvent, NewJob, Op, Outcome, Tx, external, new_id,
};
use rusqlite::Connection as Db;
use serde_json::json;

pub(super) mod imap;

const EXPIRE: &str = "inbox.reply_deadline";

chausar_kernel::machine! {
    /// A single dated email reminder. A missed deadline stays on Home.
    ReplyWatchMachine: "inbox_reply_watch" on "inbox_reply_watches";
    states ReplyWatchState {
        Watching = "watching" ("Waiting for a direct reply."),
        Due = "due" ("The deadline passed without a match."),
        Changed = "changed" ("The original send or account changed."),
        Matched = "matched" final ("A direct reply cleared this reminder."),
        Stopped = "stopped" final ("The owner removed this reminder."),
        Replaced = "replaced" final ("The conversation was closed or another reply was sent."),
    }
    events WatchEvent { Match = "match", Stop = "stop", Replace = "replace", Expire = "expire", Change = "change" }
    Watching: Match => Matched, Stop => Stopped, Replace => Replaced, Expire => Due, Change => Changed;
    Due: Stop => Stopped, Replace => Replaced;
    Changed: Stop => Stopped, Replace => Replaced;
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ReplyWatchKind {
    Reply,
    Approval,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ReplyWatch {
    pub id: String,
    pub message_id: String,
    pub kind: ReplyWatchKind,
    pub state: ReplyWatchState,
    pub deadline: Ms,
    pub created_at: Ms,
    pub updated_at: Ms,
    pub matched_id: Option<String>,
    #[serde(skip)]
    binding: String,
}

fn load(r: &rusqlite::Row) -> rusqlite::Result<ReplyWatch> {
    Ok(ReplyWatch {
        id: r.get("id")?,
        message_id: r.get("message_id")?,
        kind: enum_col(r, "kind")?,
        state: enum_col(r, "state")?,
        deadline: r.get("deadline")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
        matched_id: r.get("matched_id")?,
        binding: r.get("binding")?,
    })
}

pub(super) fn current(db: &Db, ws: &str, thread_id: &str) -> Result<Option<ReplyWatch>> {
    Ok(db
        .query_row(
            "SELECT * FROM inbox_reply_watches WHERE workspace_id=? AND thread_id=?
         AND state IN ('watching','due','changed')",
            params![ws, thread_id],
            load,
        )
        .optional()?)
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct WatchOffer {
    pub mailbox: String,
    pub recipient: String,
    pub subject: String,
    pub version: String,
}

fn changed() -> Error {
    Error::conflict("This email or reminder changed. Review the thread again.")
}

fn supported(channel: &str) -> bool {
    matches!(channel, "gmail" | "mail")
}

struct Original {
    offer: WatchOffer,
    binding: String,
    rfc: String,
    sent_at: Ms,
}

fn original(db: &Db, t: &Thread) -> Result<Original> {
    let ws = &t.workspace_id;
    let id = t.waiting_on.as_deref().ok_or_else(changed)?;
    reminders::require_waiting(db, t, id)?;
    let cid = t.connection_id.as_deref().ok_or_else(changed)?;
    let row = connection::get(db, ws, cid)?;
    let p = person(db, ws, t.person_id.as_deref().ok_or_else(changed)?)?;
    if t.group_chat
        || !supported(&t.channel)
        || t.external_thread.starts_with("new:")
        || t.external_thread.is_empty()
        || row.connector != t.channel
        || row.state != ConnectionState::Ready
        || row.orphaned
        || p.asked_forgotten
        || p.opted_out_at.is_some()
    {
        return Err(changed());
    }
    email::sender(&row)?;
    let mailbox = row.account.as_ref().and_then(|a| a.email.clone()).ok_or_else(changed)?;
    let recipient = routing::recipient(db, t)?;
    email::mailbox(&recipient)?;
    let m = message(db, ws, id)?;
    let subject =
        m.subject.as_deref().or(t.subject.as_deref()).filter(|s| !s.trim().is_empty()).ok_or_else(changed)?;
    let route = m.meta["reply_route"].as_str().ok_or_else(changed)?;
    routing::check(db, t, Some(route))?;
    let receipt = external::get(db, m.receipt_id.as_deref().ok_or_else(changed)?)?;
    let req = &receipt.request;
    let answer = receipt.response.as_ref().ok_or_else(changed)?;
    let rfc = format!("<{id}@{}>", mailbox.rsplit_once('@').ok_or_else(changed)?.1);
    let tool = format!("{}.send", t.channel);
    // A confirmed IMAP Sent lookup can report only the exact Message-ID.
    let same_thread = answer["thread"] == t.external_thread
        || (t.channel == "mail" && answer["thread"] == rfc && req["thread"] == t.external_thread);
    if m.direction != Direction::Out
        || m.thread_id != t.id
        || m.meta["message_id"] != rfc
        || recipient.eq_ignore_ascii_case(&mailbox)
        || receipt.workspace_id.as_deref() != Some(ws)
        || receipt.state != external::ReceiptState::Confirmed
        || receipt.tool != tool
        || receipt.key != format!("{tool}:inbox:{cid}:{id}")
        || receipt.attempts == 0
        || req["connection_id"] != cid
        || req["mailbox"] != email::binding(&row)
        || req["message_id"] != rfc
        || req["to"] != recipient
        || req["subject"] != subject
        || req["text"] != m.text.trim()
        || !req["cc"].is_null()
        || !req["bcc"].is_null()
        || (!req["thread"].is_null() && req["thread"] != t.external_thread)
        || !same_thread
        || m.external_id.as_deref().is_none_or(str::is_empty)
        || answer["id"].as_str() != m.external_id.as_deref()
        || (t.channel == "mail" && answer["id"] != rfc)
    {
        return Err(changed());
    }
    let binding = crate::content_hash(&json!([
        route,
        t.external_thread,
        t.subject,
        row.created_at,
        row.updated_at,
        row.scopes,
        row.config,
        receipt,
        m.id,
        m.text,
        m.subject,
        m.sent_at,
        m.meta
    ]));
    let last: Option<String> = db.query_row(
        "SELECT id FROM inbox_reply_watches WHERE thread_id=? ORDER BY created_at DESC,rowid DESC LIMIT 1",
        [&t.id], |r| r.get(0),
    ).optional()?;
    let version = crate::content_hash(&json!([binding, t.remind_at, t.last_inbound_at, last]));
    Ok(Original {
        offer: WatchOffer { mailbox, recipient, subject: subject.into(), version },
        binding,
        rfc,
        sent_at: m.sent_at,
    })
}

pub(super) fn view(db: &Db, t: &Thread, owner: bool) -> Result<(Vec<ReplyWatch>, Option<WatchOffer>)> {
    if !supported(&t.channel) {
        return Ok((vec![], None));
    }
    let mut q = db.prepare_cached(
        "SELECT * FROM inbox_reply_watches WHERE workspace_id=? AND thread_id=?
        ORDER BY created_at DESC,rowid DESC LIMIT 50",
    )?;
    let mut history =
        q.query_map(params![t.workspace_id, t.id], load)?.collect::<rusqlite::Result<Vec<_>>>()?;
    // Reflect a disconnected or swapped account immediately, even if no new
    // message ever arrives. This preview never changes a record.
    let current = history.iter_mut().find(|w| {
        matches!(w.state, ReplyWatchState::Watching | ReplyWatchState::Due | ReplyWatchState::Changed)
    });
    let offer = if let Some(w) = current {
        if w.state == ReplyWatchState::Watching
            && (!pinned(t, w) || !original(db, t).is_ok_and(|o| o.binding == w.binding))
        {
            w.state = ReplyWatchState::Changed;
        }
        None
    } else if owner {
        original(db, t).ok().map(|o| o.offer)
    } else {
        None
    };
    Ok((history, offer))
}

#[derive(Deserialize, JsonSchema)]
struct StartReplyWatch {
    thread_id: String,
    waiting_on: String,
    version: String,
    deadline: Ms,
    kind: ReplyWatchKind,
}

#[derive(Deserialize, JsonSchema)]
struct StopReplyWatch {
    thread_id: String,
    id: String,
}

fn owner(ctx: &Ctx) -> Result<&str> {
    if !matches!(ctx.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can change an email watch."));
    }
    ctx.workspace()
}

fn start(tx: &Tx, ws: &str, i: StartReplyWatch) -> Result<ReplyWatch> {
    let t = thread(tx, ws, &i.thread_id)?;
    reminders::require_waiting(tx, &t, &i.waiting_on)?;
    reminders::future(tx.now, i.deadline)?;
    let o = original(tx, &t).map_err(|_| changed())?;
    if o.sent_at > tx.now || o.offer.version != i.version || current(tx, ws, &t.id)?.is_some() {
        return Err(changed());
    }
    let id = new_id("rwatch");
    let kind = chausar_kernel::db::enum_str(&i.kind)?;
    tx.execute(
        "INSERT INTO inbox_reply_watches(id,workspace_id,thread_id,message_id,binding,kind,deadline,state,created_at,updated_at)
         VALUES(?,?,?,?,?,?,?,'watching',?,?)",
        params![id, ws, t.id, i.waiting_on, o.binding, kind, i.deadline, tx.now, tx.now],
    )?;
    reminder(tx, ws, &t.id, Some(i.deadline))?;
    tx.enqueue(
        NewJob::new(ws, EXPIRE, json!({"thread_id":t.id,"id":id}))
            .dedupe(format!("reply_deadline:{id}"))
            .at(i.deadline),
    )?;
    current(tx, ws, &t.id)?.ok_or_else(changed)
}

pub(super) fn register(s: &mut Setup) {
    s.machine::<ReplyWatchMachine>();
    s.job(EXPIRE, Deadline);
    s.ops.add(
        Op::write("inbox.watch_reply", "Watch for a direct email reply").ui_only(),
        |ctx: Ctx, i: StartReplyWatch| async move {
            let ws = owner(&ctx)?;
            ctx.write(|tx| start(tx, ws, i))
        },
    );
    s.ops.add(
        Op::write("inbox.stop_reply_watch", "Stop watching and remove this reminder").ui_only(),
        |ctx: Ctx, i: StopReplyWatch| async move {
            let ws = owner(&ctx)?;
            ctx.write(|tx| {
                let t = thread(tx, ws, &i.thread_id)?;
                let w = current(tx, ws, &t.id)?.filter(|w| w.id == i.id).ok_or_else(changed)?;
                finish(tx, ws, &w.id, WatchEvent::Stop)?;
                if pinned(&t, &w) {
                    reminder(tx, ws, &t.id, None)?;
                }
                Ok(chausar_kernel::DONE)
            })
        },
    );
}

fn reminder(tx: &Tx, ws: &str, id: &str, at: Option<Ms>) -> Result<()> {
    tx.execute(
        "UPDATE inbox_threads SET remind_at=?,updated_at=? WHERE id=? AND workspace_id=?",
        params![at, tx.now, id, ws],
    )?;
    tx.emit(NewEvent::new(ws, "inbox", "reminder_changed", id, json!({"at":at})))?;
    Ok(())
}

struct Deadline;
#[async_trait::async_trait]
impl JobHandler for Deadline {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let i: StopReplyWatch = job.payload()?;
        let ws = job.workspace()?;
        job.write(|tx| {
            if let Some(w) = current(tx, ws, &i.thread_id)?
                && w.id == i.id
                && w.state == ReplyWatchState::Watching
            {
                if tx.now < w.deadline {
                    return Ok(Outcome::Again { at: w.deadline });
                }
                tx.advance::<ReplyWatchMachine>(&w.id, WatchEvent::Expire, None)?;
            }
            Outcome::done()
        })
    }
}

// A claimed deadline checks the watch id and state under the same write lock.
// A queued one should disappear from the list of upcoming work immediately.
fn finish(tx: &Tx, ws: &str, id: &str, ev: WatchEvent) -> Result<()> {
    tx.advance::<ReplyWatchMachine>(id, ev, None)?;
    let job: Option<String> = tx
        .query_row(
            "SELECT id FROM jobs WHERE workspace_id=? AND kind=? AND dedupe=? AND state='queued'",
            params![ws, EXPIRE, format!("reply_deadline:{id}")],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(job) = job {
        tx.cancel_job(&job, "Reply watch ended.")?;
    }
    Ok(())
}

fn pinned(t: &Thread, w: &ReplyWatch) -> bool {
    t.waiting_on.as_ref() == Some(&w.message_id) && t.remind_at == Some(w.deadline)
}

pub(super) fn replace(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    if let Some(w) = current(tx, ws, id)? {
        finish(tx, ws, &w.id, WatchEvent::Replace)?;
    }
    Ok(())
}

// A false result allows normal receipt handling. An unmatched watch, even
// past its deadline, protects its reminder from generic thread clearing.
pub(super) fn keep_reminder(
    tx: &Tx,
    c: &Connection,
    id: &str,
    item: Option<&Inbound>,
    incoming: &str,
) -> Result<bool> {
    if !supported(&c.connector) {
        return Ok(false);
    }
    let ws = &c.workspace_id;
    let Some(w) = current(tx, ws, id)? else { return Ok(false) };
    if w.state != ReplyWatchState::Watching {
        return Ok(true);
    }
    if tx.now >= w.deadline {
        tx.advance::<ReplyWatchMachine>(&w.id, WatchEvent::Expire, None)?;
        return Ok(true);
    }
    let Some(it) = item else { return Ok(true) };
    let t = thread(tx, ws, id)?;
    let Some(o) = original(tx, &t).ok().filter(|o| o.binding == w.binding && pinned(&t, &w)) else {
        finish(tx, ws, &w.id, WatchEvent::Change)?;
        return Ok(true);
    };
    if !matches_reply(c, &t, &o, &w, it, tx.now) {
        return Ok(true);
    }
    // The same RFC message can be imported again under a new provider ID.
    let rfc = it.meta["message_id"].as_str();
    let replay: bool = if c.connector == "mail" {
        imap::replayed(tx, c, incoming, rfc)?
    } else {
        tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM inbox_messages WHERE thread_id=? AND workspace_id=? AND id<>?
             AND json_extract(meta,'$.message_id')=?)",
            params![id, ws, incoming, rfc],
            |r| r.get(0),
        )?
    };
    if replay {
        return Ok(true);
    }
    tx.execute("UPDATE inbox_reply_watches SET matched_id=? WHERE id=?", params![incoming, w.id])?;
    finish(tx, ws, &w.id, WatchEvent::Match)?;
    Ok(false)
}

fn subject(mut s: &str) -> &str {
    s = s.trim();
    while s.get(..3).is_some_and(|p| p.eq_ignore_ascii_case("re:")) {
        s = s[3..].trim_start();
    }
    s
}

fn matches_reply(c: &Connection, t: &Thread, o: &Original, w: &ReplyWatch, it: &Inbound, now: Ms) -> bool {
    let text = it.text.trim().to_lowercase();
    let body = text.trim_end_matches(['.', '!', '।']);
    let from = it.from.to_lowercase();
    let topic = subject(&o.offer.subject);
    let received = if c.connector == "mail" {
        it.meta["imap_received_at"].as_i64()
    } else {
        (it.meta["gmail_direct"] == true).then_some(it.sent_at)
    };
    let Some(received) = received else { return false };
    let written = it.meta["written_at"].as_i64().unwrap_or_default();
    if c.state != ConnectionState::Ready
        || c.orphaned
        || t.connection_id.as_ref() != Some(&c.id)
        || c.account.as_ref().and_then(|a| a.email.as_ref()) != Some(&o.offer.mailbox)
        || it.group
        || it.ours
        || (it.thread != t.external_thread && !(c.connector == "mail" && imap::only_parent(it)))
        || it.meta["delivery_failure"] == true
        || !it.meta["x_autoreply"].is_null()
        || !it.meta["precedence"].is_null()
        || it.meta["auto_submitted"].as_str().is_some_and(|s| !s.eq_ignore_ascii_case("no"))
        || !from.eq_ignore_ascii_case(&o.offer.recipient)
        || ingest::is_bounce(it)
        || ["noreply", "no-reply", "no_reply", "do-not-reply", "donotreply"]
            .iter()
            .any(|p| from.starts_with(p))
        || it.meta["in_reply_to"] != o.rfc
        || it.meta["message_id"] == o.rfc
        || it.meta["message_id"].as_str().is_none_or(str::is_empty)
        || it.meta["references"]
            .as_array()
            .is_none_or(|ids| !ids.is_empty() && ids.last() != Some(&json!(o.rfc)))
        || topic.is_empty()
        || it.subject.as_deref().map(subject) != Some(topic)
        || received <= o.sent_at
        || received <= w.created_at
        || received > now
        || received >= w.deadline
        || written < w.created_at / 1000 * 1000
        || written > received
        || rules::own_words(&text).trim().is_empty()
        || text.starts_with('>')
        || rules::is_opt_out(&text)
        || [
            "forwarded message",
            "original message",
            "out of office",
            "automatic reply",
            "auto-reply",
            "automated response",
            "delivery status notification",
        ]
        .iter()
        .any(|s| text.contains(s))
    {
        return false;
    }
    match w.kind {
        ReplyWatchKind::Reply => true,
        // Never search for an affirmative substring. Quoted text, instructions,
        // refusals, conditions, other MIME parts and bare "yes" are ambiguous.
        ReplyWatchKind::Approval => {
            it.meta["plain_only"] == true
                && it.attachments.is_empty()
                && matches!(
                    body,
                    "approved"
                        | "i approve"
                        | "i approve this"
                        | "मंज़ूर है"
                        | "मंजूर है"
                        | "स्वीकृत है"
                        | "मैं मंज़ूरी देता हूँ"
                        | "मैं मंज़ूरी देती हूँ"
                )
        }
    }
}
