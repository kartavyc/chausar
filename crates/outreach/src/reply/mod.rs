//! What comes back. Every incoming message is noted once, then dealt with by a job: `classify`
//! says what it is, `matching` which sequence it answers, `handle` what follows, and `intent` asks
//! an agent what a person meant. The text itself stays in the inbox.

pub mod classify;
pub mod handle;
pub mod intent;
pub mod matching;
pub mod ops;

use crate::address::Address;
use crate::sequence::store;
use crate::sequence::{self, Ended, StepState, edit};
use chausar_kernel::forget::GONE;
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{
    Actor, Code, Ctx, Error, Event, HOUR, JobCtx, JobHandler, Kernel, MINUTE, Ms, NewEvent, NewJob, Outcome,
    Result, Setup, Subscriber, Tx, enum_col, enum_str, json_col, machine,
};
use classify::{Letter, ReplyKind, Verdict};
use serde::Deserialize;
use serde_json::{Value, json};

/// Name of our place in the event log, so a send can tell whether something is still on its way to us.
pub const CURSOR: &str = "outreach.incoming";
pub const REPLY_JOB: &str = "outreach.reply";
const DELIVERY_JOB: &str = "outreach.delivery";
const READ_JOB: &str = "outreach.read_reply";

machine! {
    /// One incoming message.
    ReplyMachine: "outreach_reply" on "outreach_replies";
    states ReplyState {
        New = "new" ("Just arrived."),
        Unclear = "unclear" ("It may belong to more than one sequence. Say which."),
        Done = "done" final ("Dealt with."),
    }
    events ReplyEvent { Handle = "handle", Confuse = "confuse", Resolve = "resolve" }
    New: Handle => Done, Confuse => Unclear;
    Unclear: Resolve => Done;
}

/// An incoming message as the inbox describes it.
#[derive(Debug, Clone)]
pub struct Incoming {
    pub id: String,
    pub thread_id: Option<String>,
    pub channel: String,
    pub address: String,
    pub subject: Option<String>,
    /// As much of it as we have, for a first look. Not kept.
    pub text: String,
    /// Mail headers and flags that say who or what wrote it.
    pub headers: Value,
    pub received_at: Ms,
}

/// The same message, as noted.
#[derive(Debug, Clone)]
pub struct Row {
    pub id: String,
    pub workspace_id: String,
    pub state: ReplyState,
    pub thread_id: Option<String>,
    pub channel: String,
    pub address: String,
    pub match_key: Option<String>,
    pub subject: Option<String>,
    pub headers: Value,
    pub kind: ReplyKind,
    pub why: String,
    pub sequence_id: Option<String>,
    pub candidates: Vec<String>,
    pub received_at: Ms,
}
pub fn get(c: &Connection, ws: &str, id: &str) -> Result<Row> {
    find(c, ws, id)?.ok_or_else(|| Error::not_found("reply", id))
}
/// Nothing when whoever wrote it has been forgotten.
pub fn find(c: &Connection, ws: &str, id: &str) -> Result<Option<Row>> {
    Ok(c.query_row("SELECT * FROM outreach_replies WHERE id=? AND workspace_id=?", [id, ws], |r| {
        Ok(Row {
            id: r.get("id")?,
            workspace_id: r.get("workspace_id")?,
            state: enum_col(r, "state")?,
            thread_id: r.get("thread_id")?,
            channel: r.get("channel")?,
            address: r.get("address")?,
            match_key: r.get("match_key")?,
            subject: r.get("subject")?,
            headers: json_col(r, "data")?,
            kind: enum_col(r, "kind")?,
            why: r.get("why")?,
            sequence_id: r.get("sequence_id")?,
            candidates: json_col(r, "candidates")?,
            received_at: r.get("received_at")?,
        })
    })
    .optional()?)
}

/// Note it and put it in line. True while it still has to be dealt with.
pub fn record(tx: &Tx, ws: &str, m: &Incoming) -> Result<bool> {
    let key = Address::parse(&m.address, Some(&m.channel)).ok().map(|a| a.key());
    // A first look at once, so a bounce or an out-of-office note never counts as them writing to us.
    let first = classify::classify(&Letter {
        from: &m.address,
        subject: m.subject.as_deref().unwrap_or_default(),
        text: &m.text,
        headers: &m.headers,
    });
    let new = tx.execute(
        "INSERT OR IGNORE INTO outreach_replies(id,workspace_id,state,thread_id,channel,address,match_key,subject,data,kind,why,candidates,received_at,created_at,updated_at) VALUES(?,?,'new',?,?,?,?,?,?,?,?,'[]',?,?,?)",
        params![m.id, ws, m.thread_id, m.channel, m.address, key, m.subject, m.headers.to_string(), enum_str(&first.kind)?, first.why, m.received_at, tx.now, tx.now],
    )?;
    if new > 0 {
        tx.enqueue(
            NewJob::new(ws, REPLY_JOB, json!({ "id": m.id }))
                .dedupe(format!("{REPLY_JOB}:{}", m.id))
                .attempts(6),
        )?;
        return Ok(true);
    }
    Ok(get(tx, ws, &m.id)?.state == ReplyState::New)
}

/// The text of one message, from the inbox. `None` when the inbox no longer has it.
pub(crate) async fn fetch(c: &Ctx, r: &Row) -> Result<Option<String>> {
    let Some(thread) = &r.thread_id else { return Ok(None) };
    let c = c.k.ctx(Actor::system("outreach"), Some(&r.workspace_id)).with_cancel(c.cancel.clone());
    let v = match c.call("inbox.thread", json!({ "id": thread })).await {
        Err(e) if e.code == chausar_kernel::Code::NotFound => return Ok(None),
        v => v?,
    };
    Ok(v["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|m| m["id"] == r.id.as_str())
        .and_then(|m| m["text"].as_str())
        .map(Into::into))
}

#[derive(Deserialize)]
struct One {
    id: String,
}

/// Deals with one incoming message.
struct Handler;
#[async_trait::async_trait]
impl JobHandler for Handler {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let p: One = job.payload()?;
        let ws = job.workspace()?.to_string();
        let Some(r) = job.read(|c| find(c, &ws, &p.id))?.filter(|r| r.state == ReplyState::New) else {
            return Outcome::done();
        };
        let text = fetch(&job, &r).await?;
        let v = match &text {
            Some(t) => classify::classify(&Letter {
                from: &r.address,
                subject: r.subject.as_deref().unwrap_or_default(),
                text: t,
                headers: &r.headers,
            }),
            None => first_look(&r),
        };
        job.write(|tx| handle::arrived(tx, &ws, &r.id, &v, text.as_deref().unwrap_or_default()))?;
        Outcome::done()
    }
    /// The inbox would not give us the text. What was plain from the first lines still counts.
    async fn gave_up(&self, k: &Kernel, job: &chausar_kernel::job::Job, error: &Error) {
        let (Some(ws), Ok(p)) = (&job.workspace_id, serde_json::from_value::<One>(job.payload.clone()))
        else {
            return;
        };
        let done = k.db().write(|tx| {
            let Some(r) = find(tx, ws, &p.id)? else { return Ok(()) };
            handle::arrived(tx, ws, &r.id, &first_look(&r), "")
        });
        if let Err(e) = done {
            tracing::error!(error = ?e, first = ?error, reply = %p.id, "a reply could not be dealt with");
        }
    }
}
fn first_look(r: &Row) -> Verdict {
    Verdict { kind: r.kind, why: r.why.clone(), dead: false, left: false }
}

/// News about a message of ours: it came back, or turned out to have arrived.
struct Delivery;
#[derive(Deserialize)]
struct News {
    message_id: String,
    failed: bool,
}
#[async_trait::async_trait]
impl JobHandler for Delivery {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let p: News = job.payload()?;
        let ws = job.workspace()?.to_string();
        let again = job.write(|tx| {
            let Some((s, st)) = store::by_message(tx, &ws, &p.message_id)? else { return Ok(false) };
            match st.state {
                // Its own answer has not been written down yet.
                StepState::Sending => Ok(true),
                StepState::Sent | StepState::Uncertain if p.failed => {
                    handle::came_back(tx, &s, &st, false, "The service says it could not be delivered.")
                        .map(|_| false)
                }
                StepState::Uncertain => {
                    edit::settle(tx, &s, &st, true, "the service confirmed it").map(|_| false)
                }
                _ => Ok(false),
            }
        })?;
        if again { Ok(Outcome::Again { at: job.k.now() + MINUTE / 2 }) } else { Outcome::done() }
    }
}

/// Asks an agent what a person meant, once the sequence has already stopped.
struct Reader;
#[async_trait::async_trait]
impl JobHandler for Reader {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let p: One = job.payload()?;
        let ws = job.workspace()?.to_string();
        let Some((r, s)) = job.read(|c| {
            let Some(r) = find(c, &ws, &p.id)? else { return Ok(None) };
            let s = r.sequence_id.as_deref().map(|s| store::find(c, s)).transpose()?.flatten();
            Ok(s.map(|s| (r, s)))
        })?
        else {
            return Outcome::done();
        };
        let Some(text) = fetch(&job, &r).await? else { return Outcome::done() };
        let c = job.k.ctx(Actor::system("outreach"), Some(&ws)).with_cancel(job.cancel.clone());
        let (key, about) = (intent::key(&r.id), intent::about(&r.id));
        let own = classify::own_words(&text);
        let read = match intent::read(&c, &own, &intent::of(&s), Some(&key), Some(&about)).await {
            Ok(r) => r,
            Err(e) => {
                let nobody = matches!(e.code, Code::Missing | Code::AuthRequired);
                let provider = e.data.as_ref().and_then(|d| d["provider"].as_str()).filter(|_| nobody);
                let Some(p) = provider else { return Err(e) };
                // No AI provider can be asked yet. It is read once the owner has put that right.
                let until = Some(job.k.now() + HOUR);
                return Ok(Outcome::Wait { key: format!("provider:{p}"), until });
            }
        };
        job.write(|tx| handle::understood(tx, &r, &s, &read, &text))?;
        Outcome::done()
    }
    async fn gave_up(&self, _: &Kernel, job: &chausar_kernel::job::Job, error: &Error) {
        // The sequence has stopped and the reply is in the inbox, so nothing is lost but the hint.
        tracing::info!(?error, job = %job.id, "no agent could say what a reply meant");
    }
}
pub(crate) fn read_later(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    tx.enqueue(
        NewJob::new(ws, READ_JOB, json!({ "id": id })).dedupe(format!("{READ_JOB}:{id}")).attempts(3),
    )?;
    Ok(())
}

struct Listener;
#[async_trait::async_trait]
impl Subscriber for Listener {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        let Some(ws) = e.workspace_id.as_deref() else { return Ok(()) };
        let d = &e.data;
        let s = |key: &str| d[key].as_str().map(str::to_string);
        match (e.topic.as_str(), e.kind.as_str()) {
            // Nobody in a group is answering a message of ours to one person.
            ("inbox", "received") if d["group"] != true => {
                let (Some(id), Some(address), Some(channel)) = (s("message_id"), s("from"), s("channel"))
                else {
                    return Ok(());
                };
                // Whoever wrote it was forgotten before we came to it.
                if address.contains(GONE) {
                    return Ok(());
                }
                let keep = [
                    "in_reply_to",
                    "references",
                    "auto_submitted",
                    "precedence",
                    "x_autoreply",
                    "delivery_failure",
                ];
                let headers: serde_json::Map<String, Value> =
                    keep.iter().map(|k| (k.to_string(), d[*k].clone())).collect();
                let m = Incoming {
                    id,
                    thread_id: s("thread_id"),
                    channel,
                    address,
                    subject: s("subject"),
                    text: s("preview").unwrap_or_default(),
                    headers: Value::Object(headers),
                    received_at: e.at,
                };
                k.db().write(|tx| record(tx, ws, &m).map(|_| ()))
            }
            ("inbox", "delivery") => {
                let failed = d["delivery_failure"] == true;
                let arrived = matches!(d["status"].as_str(), Some("sent" | "delivered" | "read"));
                let Some(id) = s("message_id").filter(|_| failed || arrived) else { return Ok(()) };
                news(k, ws, &id, failed)
            }
            // Somebody looked in the sent folder, or settled it there.
            ("inbox_outbox", "state") if d["from"] == "uncertain" => settled(k, ws, &e.entity_id, d),
            ("objects", "archived") => k.db().write(|tx| {
                about(tx, ws, &e.entity_id, "archived", "The record this is about was archived.")
            }),
            ("objects", "state") => {
                let Some(to) = s("to") else { return Ok(()) };
                let why = format!("The record this is about is now {}.", to.replace('_', " "));
                k.db().write(|tx| about(tx, ws, &e.entity_id, &format!("state:{to}"), &why))
            }
            ("objects", "merged") => {
                let Some(into) = s("into") else { return Ok(()) };
                k.db().write(|tx| merged(tx, ws, &e.entity_id, &into))
            }
            _ => Ok(()),
        }
    }
}
fn news(k: &Kernel, ws: &str, id: &str, failed: bool) -> Result<()> {
    k.db().write(|tx| {
        // Most messages are not ours.
        if store::by_message(tx, ws, id)?.is_some() {
            tx.enqueue(
                NewJob::new(ws, DELIVERY_JOB, json!({ "message_id": id, "failed": failed }))
                    .dedupe(format!("{DELIVERY_JOB}:{id}:{failed}"))
                    .attempts(6),
            )?;
        }
        Ok(())
    })
}
fn settled(k: &Kernel, ws: &str, id: &str, d: &Value) -> Result<()> {
    let sent = match d["to"].as_str() {
        Some("sent" | "delivered" | "read") => true,
        Some("failed" | "discarded" | "draft") => false,
        _ => return Ok(()),
    };
    k.db().write(|tx| match store::by_message(tx, ws, id)? {
        Some((s, st)) if st.state == StepState::Uncertain => {
            edit::settle(tx, &s, &st, sent, "checked in the sent folder")
        }
        _ => Ok(()),
    })
}
/// The record reached something named in `stop_on`.
fn about(tx: &Tx, ws: &str, id: &str, what: &str, why: &str) -> Result<()> {
    for s in store::live_about(tx, ws, id)? {
        if s.stop_on.iter().any(|r| r == what) {
            sequence::end(tx, &s.id, Ended::Rule, why)?;
        }
    }
    Ok(())
}
/// Two records turned out to be one. What was sent about either counts for the one that is left,
/// so merging never earns a second first message.
fn merged(tx: &Tx, ws: &str, from: &str, into: &str) -> Result<()> {
    let end = format!(":{from}");
    let new = format!(":{into}");
    tx.execute(
        "INSERT OR IGNORE INTO outreach_firsts(workspace_id,first_key,match_key,sequence_id,at) SELECT workspace_id, substr(first_key,1,length(first_key)-length(?2))||?3, match_key, sequence_id, at FROM outreach_firsts WHERE workspace_id=?1 AND substr(first_key,-length(?2))=?2",
        params![ws, end, new],
    )?;
    let mut q = tx.prepare("UPDATE outreach_sequences SET about_id=?3, first_key=substr(first_key,1,length(first_key)-length(?4))||?5 WHERE workspace_id=?1 AND about_id=?2 RETURNING id")?;
    let ids: Vec<String> = q
        .query_map(params![ws, from, into, end, new], |r| r.get(0))?
        .collect::<chausar_kernel::rusqlite::Result<_>>()?;
    for id in ids {
        sequence::touch(tx, &store::get(tx, &id)?)?;
    }
    Ok(())
}

/// Said once a message has been dealt with, for playbooks and screens.
pub(crate) fn tell(tx: &Tx, r: &Row, kind: &str, s: Option<&store::Seq>, more: Value) -> Result<()> {
    let mut data = json!({
        "message_id": r.id, "thread_id": r.thread_id, "reply": r.kind, "sequence_id": s.map(|s| &s.id),
        "about": s.and_then(|s| s.about.clone()), "purpose": s.map(|s| &s.purpose)
    });
    if let (Some(d), Value::Object(more)) = (data.as_object_mut(), more) {
        d.extend(more);
    }
    tx.emit(NewEvent::new(&r.workspace_id, "outreach", kind, s.map_or(&r.id, |s| &s.id), data))?;
    Ok(())
}

pub fn register(s: &mut Setup) {
    s.machine::<ReplyMachine>();
    s.job(REPLY_JOB, Handler);
    s.job(DELIVERY_JOB, Delivery);
    s.job(READ_JOB, Reader);
    s.subscribe(CURSOR, &["inbox", "inbox_outbox", "objects"], Listener);
    ops::register(s);
}
