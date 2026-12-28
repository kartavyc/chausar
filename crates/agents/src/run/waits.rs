//! What holds a run open, and how news reaches it.
//!
//! A wait is a promise that something will happen: an approval is answered, a task ends, a
//! connection is ready, a time comes, the owner replies. When it does, `met` writes the news into
//! the run's inputs and kicks it. News that arrives while the agent is mid-turn waits for the turn
//! to end, so nothing is lost in between.

use super::{OPEN, Run, RunState, Wait, flow, get};
use crate::mark::{inline, word};
use chausar_kernel::approval::{self, Approval, ApprovalEvent, ApprovalMachine, ApprovalState};
use chausar_kernel::clock::{MINUTE, SECOND};
use chausar_kernel::{
    Ctx, Event, JobCtx, JobHandler, Kernel, Ms, NewJob, Outcome, Result, Setup, Subscriber, Tx, enum_col,
    enum_str, new_id,
};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

chausar_kernel::machine! {
    /// One thing a run is waiting for.
    WaitMachine: "wait" on "run_waits";
    states WaitState {
        Open = "open" ("Still waiting."),
        Met = "met" final ("It happened."),
        Dropped = "dropped" final ("No longer needed."),
    }
    events WaitEvent { Meet = "meet", Drop = "drop" }
    Open: Meet => Met, Drop => Dropped;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WaitKind {
    Approval,
    Connection,
    Task,
    Time,
    /// An answer from the owner.
    Owner,
    /// The AI provider: a sign-in or a usage limit.
    Provider,
    /// A routine to run.
    Routine,
}

/// Kinds of input a run can be given. Stored as text because it is also what the agent reads.
pub mod kind {
    pub const MESSAGE: &str = "message";
    pub const LOCAL_FILE: &str = "local_file";
    /// A pointer to an open question, never a message that resets the unattended turn limit.
    pub const QUESTION: &str = "teammate_question";
    pub const NEWS: &str = "news";
    /// A task that went well. Several are delivered together.
    pub const TASK_DONE: &str = "task_done";
    pub const RESUME: &str = "resume";
    pub const CHECK: &str = "check";
}

pub fn open(c: &Connection, run: &str) -> Result<Vec<Wait>> {
    let mut q =
        c.prepare_cached("SELECT * FROM run_waits WHERE run_id=? AND state='open' ORDER BY created_at, id")?;
    let rows = q.query_map([run], |r| {
        Ok(Wait {
            id: r.get("id")?,
            kind: enum_col(r, "kind")?,
            title: r.get("title")?,
            key: r.get("key")?,
            until: r.get("until")?,
            created_at: r.get("created_at")?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Hold `run` open until `key` happens. Asking twice for the same thing is one wait.
pub fn on(tx: &Tx, run: &Run, kind: WaitKind, key: &str, title: &str, until: Option<Ms>) -> Result<String> {
    let old: Option<String> = tx
        .query_row(
            "SELECT id FROM run_waits WHERE run_id=? AND key=? AND state='open'",
            [&run.id, key],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = old {
        return Ok(id);
    }
    let id = new_id("wait");
    tx.execute(
        "INSERT INTO run_waits(id,workspace_id,run_id,kind,key,title,until,state,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7,'open',?8,?8)",
        params![id, run.workspace_id, run.id, enum_str(&kind)?, key, title, until, tx.now],
    )?;
    if let Some(at) = until {
        let timer =
            NewJob::new(&run.workspace_id, "agents.timer", json!({ "id": id })).dedupe(format!("timer:{id}"));
        // One job owns both the deadline and any earlier replacement. It checks
        // immediately in case the old client's reply arrived after the switch.
        tx.enqueue(if kind == WaitKind::Provider && run.limited.is_some() { timer } else { timer.at(at) })?;
    }
    if matches!(kind, WaitKind::Connection | WaitKind::Provider) && until.is_none() {
        tx.enqueue(
            NewJob::new(&run.workspace_id, "agents.watch", json!({ "id": id, "key": key }))
                .dedupe(format!("watch:{id}")),
        )?;
    }
    Ok(id)
}

/// Add something to what a run knows. Kicks it if it was waiting for news. False if it has ended.
pub fn tell(tx: &Tx, run_id: &str, kind: &str, reference: Option<&str>, text: &str) -> Result<bool> {
    tell_from(tx, run_id, kind, reference, text, None)
}

pub(crate) fn tell_from(
    tx: &Tx,
    run_id: &str,
    kind: &str,
    reference: Option<&str>,
    text: &str,
    from: Option<&Ctx>,
) -> Result<bool> {
    let state: Option<String> = tx
        .query_row(&format!("SELECT state FROM runs WHERE id=? AND state IN {OPEN}"), [run_id], |r| r.get(0))
        .optional()?;
    let Some(state) = state else { return Ok(false) };
    tx.execute(
        "INSERT INTO run_inputs(run_id,kind,ref,text,at) VALUES(?,?,?,?,?)",
        params![run_id, kind, reference, text, tx.now],
    )?;
    if let Some(c) = from {
        crate::queue::owner_origin::save_instruction(tx, c, run_id, Some(tx.last_insert_rowid()))?;
    }
    if (state == RunState::Waiting.as_str() || state == RunState::Blocked.as_str()) && ready(tx, run_id)? {
        flow::kick(tx, run_id)?;
    }
    Ok(true)
}
/// Whether there is news worth another turn. Finished tasks are held until the last one is in, so
/// a parent compares results once instead of being woken for each.
pub fn news(c: &Connection, run_id: &str) -> Result<bool> {
    Ok(c.query_row(
        "SELECT EXISTS(SELECT 1 FROM run_inputs WHERE run_id=?1 AND turn IS NULL AND kind<>?2)
             OR (EXISTS(SELECT 1 FROM run_inputs WHERE run_id=?1 AND turn IS NULL) AND NOT EXISTS(SELECT 1 FROM run_waits WHERE run_id=?1 AND state='open' AND kind='task'))",
        params![run_id, kind::TASK_DONE],
        |r| r.get(0),
    )?)
}
/// Whether teammates are still at work for this run, or have answered since its turn began.
pub fn teammates(c: &Connection, run_id: &str) -> Result<bool> {
    Ok(c.query_row(
        "SELECT EXISTS(SELECT 1 FROM run_waits WHERE run_id=?1 AND state='open' AND kind='task')
             OR EXISTS(SELECT 1 FROM run_inputs WHERE run_id=?1 AND turn IS NULL AND ref LIKE 'task:%')",
        [run_id],
        |r| r.get(0),
    )?)
}
/// Whether a waiting run can go on: there is news, and a provider to think about it with.
pub fn ready(c: &Connection, run_id: &str) -> Result<bool> {
    let no_provider: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM run_waits WHERE run_id=? AND state='open' AND kind='provider')",
        [run_id],
        |r| r.get(0),
    )?;
    Ok(!no_provider && news(c, run_id)?)
}

/// `key` happened. Every run waiting for it hears `text` and continues.
pub fn met(tx: &Tx, key: &str, input_kind: &str, text: &str) -> Result<usize> {
    met_from(tx, key, input_kind, text, None)
}

pub(crate) fn met_from(
    tx: &Tx,
    key: &str,
    input_kind: &str,
    text: &str,
    from: Option<&Ctx>,
) -> Result<usize> {
    let mut q = tx.prepare_cached("SELECT id, run_id FROM run_waits WHERE key=? AND state='open'")?;
    let rows: Vec<(String, String)> =
        q.query_map([key], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    for (id, run) in &rows {
        tx.advance::<WaitMachine>(id, WaitEvent::Meet, None)?;
        tell_from(tx, run, input_kind, Some(key), text, from)?;
    }
    Ok(rows.len())
}
/// Stop waiting, for the kinds given, or for everything when `kinds` is empty. A plan stays with the
/// owner whatever else they say: only its own question, another plan or the end settles it (`plan`).
/// So does the question whether something happened outside (`outside`).
pub fn drop_all(tx: &Tx, run: &str, kinds: &[WaitKind]) -> Result<()> {
    let stays = |w: &Wait| crate::plan::asked_by(&w.key).is_some() || super::outside::asked_by(&w.key);
    for w in open(tx, run)?.iter().filter(|w| kinds.is_empty() || kinds.contains(&w.kind) && !stays(w)) {
        tx.advance::<WaitMachine>(&w.id, WaitEvent::Drop, None)?;
        crate::plan::dropped(tx, run, &w.key)?;
        if w.kind == WaitKind::Owner {
            crate::own::question::withdraw(tx, run, &w.key)?;
            crate::own::question::close(tx, run, &w.key)?;
        }
    }
    Ok(())
}

/// Close pending requests when their work ends. A finished reply can still have a side proposal.
pub fn withdraw(tx: &Tx, run: &str, reason: &str) -> Result<()> {
    let mut q = tx.prepare_cached(
        "SELECT id FROM approvals WHERE state='pending' AND json_extract(actor,'$.kind')='agent' AND json_extract(actor,'$.run_id')=?1
         AND (tool<>?2 OR NOT EXISTS(SELECT 1 FROM runs WHERE id=?1 AND state='done'))",
    )?;
    let ids: Vec<String> =
        q.query_map([run, crate::side_work::OP], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    for id in ids {
        tx.advance::<ApprovalMachine>(&id, ApprovalEvent::Withdraw, Some(reason))?;
    }
    Ok(())
}
/// Wait for an answer to a request this run made. Called when the request is made and again from
/// its event, so a crash or a quick answer in between loses nothing.
pub fn on_approval(tx: &Tx, a: &Approval) -> Result<()> {
    if a.tool == crate::side_work::OP {
        return Ok(()); // The owner can answer in chat after the current reply finishes.
    }
    let Some(run_id) = a.actor.agent_id().and(a.actor.run_id()) else { return Ok(()) };
    let Ok(run) = super::get(tx, run_id) else { return Ok(()) };
    if !run.state.is_open() {
        return withdraw(tx, run_id, "The work has ended");
    }
    // The person may have answered between the call's preflight and policy asking.
    if a.tool == crate::own::question::ANSWER && a.state == ApprovalState::Pending {
        let key = format!("question:{}", a.input["id"].as_str().unwrap_or_default());
        let stale: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM approvals WHERE id=? AND state='pending')
             AND NOT EXISTS(SELECT 1 FROM run_waits WHERE workspace_id=? AND key=? AND state='open')",
            params![a.id, a.workspace_id, key],
            |r| r.get(0),
        )?;
        if stale {
            tx.advance::<ApprovalMachine>(&a.id, ApprovalEvent::Withdraw, None)?;
        }
    }
    let key = format!("approval:{}", a.id);
    if !heard(tx, run_id, &key)? {
        on(tx, &run, WaitKind::Approval, &key, &a.summary, None)?;
    }
    Ok(())
}
pub(super) fn heard(c: &Connection, run: &str, key: &str) -> Result<bool> {
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM run_inputs WHERE run_id=? AND ref=?)", [run, key], |r| {
        r.get(0)
    })?)
}

#[derive(Deserialize)]
struct TimerOf {
    id: String,
}
/// A time came: either the thing waited for, or the deadline for it.
struct Timer;
#[async_trait::async_trait]
impl JobHandler for Timer {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let id = job.payload::<TimerOf>()?.id;
        let mut local_file = false;
        let outcome = job.k.db().write(|tx| {
            let row: Option<(String, String, String, String, Ms, String)> = tx
                .query_row(
                    "SELECT run_id, kind, title, key, until, state FROM run_waits
                     WHERE id=? AND workspace_id=? AND until IS NOT NULL",
                    params![id, job.workspace()?],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
                )
                .optional()?;
            let Some((run, kind, title, key, at, state)) = row else { return Outcome::done() };
            local_file = key.strip_prefix("question:").is_some_and(crate::own::local_file::is_request);
            if state != "open" {
                if local_file && tx.now < at {
                    return Ok(Outcome::Again { at });
                }
                return Outcome::done();
            }
            if tx.now < at {
                if kind != "provider" {
                    return Ok(Outcome::Again { at });
                }
                let r = get(tx, &run)?;
                let (Some(previous), Some(provider), Some(hub)) =
                    (&r.limited, &r.choice.provider_id, job.k.ext::<chausar_providers::ProviderHub>())
                else {
                    return Ok(Outcome::Again { at });
                };
                if r.workspace_id != job.workspace()? || key != format!("provider:{provider}") {
                    return Ok(Outcome::Again { at });
                }
                if hub.verified_client(tx, &r.workspace_id, &r.choice, Some(previous), tx.now)?.is_none() {
                    return Ok(Outcome::Wait { key: format!("provider-limit:{provider}"), until: Some(at) });
                }
            }
            if local_file {
                crate::own::local_file::expire(tx, &run, &key)?;
                tx.advance::<WaitMachine>(&id, WaitEvent::Drop, None)?;
                tell(
                    tx,
                    &run,
                    kind::NEWS,
                    Some(&key),
                    "The local file request expired. No file was shared.",
                )?;
                return Outcome::done();
            }
            let text = match kind.as_str() {
                "time" => {
                    format!("The time you were waiting for has come: {}.", inline("you, earlier", &title))
                }
                "provider" => {
                    "The AI provider should be available again. Carry on from where you were.".into()
                }
                _ => format!(
                    "Still nothing after the time you allowed: {}. Decide what to do without it.",
                    inline("what you waited for", &title)
                ),
            };
            let why = if tx.now < at { "provider replaced" } else { "time" };
            tx.advance::<WaitMachine>(&id, WaitEvent::Meet, Some(why))?;
            tell(tx, &run, kind::NEWS, Some(&id), &text)?;
            Outcome::done()
        })?;
        if local_file {
            crate::own::local_file::purge_expired(&job.k);
        }
        Ok(outcome)
    }
}

#[derive(Deserialize)]
struct WatchOf {
    id: String,
    key: String,
}
/// What a run waits for when no AI was chosen for it and none is the default.
const NO_AI_CHOSEN: &str = "provider:default";
/// Whether the run behind this wait would find an AI if it tried now.
fn could_think(job: &JobCtx, wait: &str) -> Result<bool> {
    let Some(hub) = job.k.ext::<chausar_providers::ProviderHub>() else { return Ok(false) };
    let run = job.read(|c| {
        let id: String = c.query_row("SELECT run_id FROM run_waits WHERE id=?", [wait], |r| r.get(0))?;
        get(c, &id)
    })?;
    Ok(super::removed::account(&job.k, &hub, &run).is_ok())
}
// All workspaces wake on the service key. A wake is only a hint. Ask the connection
// module in the job's own workspace and never carry mailbox names or secrets into a run.
async fn connected(job: &JobCtx, service: &str, wanted: Option<&str>, since: Ms) -> bool {
    let Ok(ws) = job.workspace() else { return false };
    let Ok(rows) = job.call("connections.list", json!({"connector":service})).await else { return false };
    rows.as_array().is_some_and(|rows| {
        rows.iter().any(|r| {
            r["workspace_id"] == ws
                && r["connector"] == service
                && r["state"] == "ready"
                && r["account"].is_object()
                && r["orphaned"] == false
                && r["last_ok_at"].as_i64().is_some_and(|ok| ok >= since)
                && match wanted {
                    Some(id) => r["id"] == id,
                    None => r["belongs_to"].is_null(),
                }
        })
    })
}

/// Turns the kernel's `wake_jobs(key)` into news for a run. Sleeps first, wakes second; waking
/// early only means the agent tries again and is told the same thing.
struct Watch;
#[async_trait::async_trait]
impl JobHandler for Watch {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let w: WatchOf = job.payload()?;
        let slept: bool = job.k.db().write(|tx| {
            let n = tx.execute(
                "INSERT OR IGNORE INTO job_steps(job_id,name,output,at) VALUES(?,'slept','true',?)",
                params![job.job.id, tx.now],
            )?;
            Ok(n == 0)
        })?;
        let since: Option<Ms> = job.read(|c| {
            Ok(c.query_row(
                "SELECT created_at FROM run_waits WHERE id=? AND key=? AND state='open'",
                params![w.id, w.key],
                |r| r.get(0),
            )
            .optional()?)
        })?;
        let Some(since) = since else { return Outcome::done() };
        // A connection can finish before the watcher first sleeps, or while its check is in flight.
        // Recheck after that short window, then occasionally to recover from a missed wake.
        let again = if slept { 5 * MINUTE } else { 2 * SECOND };
        let text = if let Some(target) = w.key.strip_prefix("connection:") {
            let (service, wanted) =
                target.split_once(':').map_or((target, None), |(name, id)| (name, Some(id)));
            let wake = format!("connection:{service}");
            if job.k.ops().get("connections.list").is_some() {
                if !connected(&job, service, wanted, since).await {
                    return Ok(Outcome::Wait { key: wake, until: Some(job.k.now() + again) });
                }
            } else if !slept {
                // A standalone agent runtime may only have its own wake signal.
                return Ok(Outcome::Wait { key: wake, until: None });
            }
            let what = word(service);
            match wanted {
                Some(id) => format!(
                    "{what} is connected now. Continue only with connection_id {}. Do not switch accounts or repeat an action with an unknown outcome.",
                    word(id)
                ),
                None => format!(
                    "{what} is connected now. Carry on with what needed it. Ask before choosing between accounts. Do not repeat an action with an unknown outcome."
                ),
            }
        } else {
            if w.key == NO_AI_CHOSEN {
                if !could_think(&job, &w.id)? {
                    return Ok(Outcome::Wait { key: w.key, until: Some(job.k.now() + again) });
                }
            } else if !slept {
                return Ok(Outcome::Wait { key: w.key, until: None });
            }
            "You are connected again. Carry on from where you were.".to_string()
        };
        job.k.db().write(|tx| {
            // Only the exact wait we checked may finish. A disconnect, stop or newer request
            // must never cause us to settle a different wait with the same service key.
            let run: Option<String> = tx
                .query_row(
                    "SELECT run_id FROM run_waits WHERE id=? AND workspace_id=? AND key=? AND state='open'",
                    params![w.id, job.workspace()?, w.key],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(run) = run {
                tx.advance::<WaitMachine>(&w.id, WaitEvent::Meet, None)?;
                tell(tx, &run, kind::NEWS, Some(&w.key), &text)?;
            }
            Ok(())
        })?;
        Outcome::done()
    }
}

const PRIVATE_READ: &str =
    "The earlier selection is no longer available. Only list again in a new private request from the owner.";

fn private_notice(a: &Approval) -> Option<&'static str> {
    match (a.tool.as_str(), a.state) {
        (crate::agent::profile_proposal::OP, ApprovalState::Done) => {
            Some("The owner saved the profile changes. Do not repeat the proposal.")
        }
        (crate::agent::profile_proposal::OP, _) => {
            Some("The profile proposal was not saved. Do not repeat the proposal.")
        }
        (crate::toolbox::FOLLOW_UPS, ApprovalState::Done) => Some(PRIVATE_READ),
        (crate::toolbox::CHANGE_FOLLOW_UP, ApprovalState::Done) => {
            Some("The owner approved the change and it was made. Do not repeat it.")
        }
        (crate::toolbox::FOLLOW_UPS | crate::toolbox::CHANGE_FOLLOW_UP, _) => {
            Some("The private request was not completed. Do not try it again.")
        }
        _ => None,
    }
}

/// Only the approval reference travels across turns. Resolve it in memory,
/// after opening the turn, including for news requeued by crash recovery.
pub(super) fn private_results(
    ctx: &chausar_kernel::Ctx,
    tx: &Tx,
    inputs: &mut [crate::context::Told],
) -> Result<()> {
    for input in inputs.iter_mut().filter(|i| i.kind == kind::NEWS) {
        let Some(id) = input.reference.as_deref().and_then(|key| key.strip_prefix("approval:")) else {
            continue;
        };
        let Ok(a) = approval::get(tx, id) else {
            // Older versions may have put the page itself in the queue.
            input.text = "The original review is unavailable. Do not repeat the action.".into();
            continue;
        };
        let Some(notice) = private_notice(&a) else { continue };
        // Rows written before this check could include a private note even
        // when a read was declined or a change produced no result.
        if input.text != notice {
            tx.execute("UPDATE run_inputs SET text=? WHERE id=?", params![notice, input.id])?;
            input.text = notice.into();
        }
        if a.tool != crate::toolbox::FOLLOW_UPS || a.state != ApprovalState::Done {
            continue;
        }
        input.text =
            match ctx.k.ext::<approval::RecheckFollowUps>().and_then(|check| check.0(ctx, tx, &a).ok()) {
                Some(value) => {
                    let result = crate::toolbox::shown(&a.tool, &value);
                    format!("The owner approved the read. Do not do it again. Result:\n{result}")
                }
                None => PRIVATE_READ.into(),
            };
    }
    Ok(())
}

/// Requests hold the run that made them, and answers go back to it.
struct Approvals;
#[async_trait::async_trait]
impl Subscriber for Approvals {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        let a = match k.db().read(|c| approval::get(c, &e.entity_id)) {
            Ok(a) => a,
            Err(_) => return Ok(()),
        };
        // A program's own request is answered inside the turn that is waiting for it.
        if a.tool == crate::permit::OP {
            return Ok(());
        }
        if e.kind != "state" {
            return k.db().write(|tx| on_approval(tx, &a));
        }
        if a.tool == crate::side_work::OP {
            return match a.state {
                ApprovalState::Approved | ApprovalState::Pending => Ok(()),
                _ => k.db().write(|tx| crate::toolbox::settle_asked(tx, &a)),
            };
        }
        k.db().write(|tx| {
            let note = a.answer_note.as_deref().filter(|n| !n.trim().is_empty()).map(|n| format!(" They added: \"{n}\"")).unwrap_or_default();
            // Worked out from what the agent asked and from records, so it can hold anyone's words.
            let asked = inline("your request", &a.summary);
            let text = match a.state {
                ApprovalState::Pending | ApprovalState::Approved => return Ok(()),
                _ if let Some(notice) = private_notice(&a) => notice.into(),
                ApprovalState::Done => {
                    let result = crate::toolbox::shown(&a.tool, a.result.as_ref().unwrap_or(&Value::Null));
                    format!("The owner said yes and it has been done: {asked}.{note} Do not do it again. Result:\n{result}")
                }
                ApprovalState::Failed => {
                    let why = a.result.as_ref().and_then(|r| r["message"].as_str()).unwrap_or("it did not work");
                    let why = inline("the error", why);
                    let uncertain = a.result.as_ref().is_some_and(|r| r["code"] == json!("uncertain"));
                    if uncertain {
                        format!("The owner said yes to: {asked}. We could not confirm whether it happened ({why}). Do not repeat it. Check, or tell the owner what is unclear.")
                    } else {
                        format!("The owner said yes to: {asked}, but it failed: {why}{note}")
                    }
                }
                ApprovalState::Declined => format!("The owner said no to: {asked}.{note} Do not look for another way to do the same thing. Carry on without it, or adjust if they said how."),
                ApprovalState::Expired => format!("Nobody answered in time about: {asked}. It was not done."),
                ApprovalState::Withdrawn => format!("The request was withdrawn: {asked}. It was not done."),
            };
            crate::toolbox::settle_asked(tx, &a)?;
            met(tx, &format!("approval:{}", a.id), kind::NEWS, &text)?;
            Ok(())
        })
    }
}

pub(crate) fn register(s: &mut Setup) {
    s.job("agents.timer", Timer);
    s.job("agents.watch", Watch);
    s.subscribe("agents.approvals", &["approvals"], Approvals);
}
