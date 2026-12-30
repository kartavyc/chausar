//! What holds a run open, and how news reaches it.
//!
//! A wait is a promise that something will happen: an approval is answered, a task ends, a
//! connection is ready, a time comes, the owner replies. When it does, `met` writes the news into
//! the run's inputs and kicks it. News that arrives while the agent is mid-turn waits for the turn
//! to end, so nothing is lost in between.

use super::{OPEN, Run, RunState, Wait, flow, get};
use crate::mark::{inline, word};
use chausar_kernel::approval::{ApprovalEvent, ApprovalMachine};
use chausar_kernel::clock::{MINUTE, SECOND};
use chausar_kernel::{
    Ctx, JobCtx, JobHandler, Kernel, Ms, NewEvent, NewJob, Outcome, Result, Setup, Tx, enum_col, enum_str,
    new_id,
};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

mod approvals;
pub use approvals::on_approval;
pub(super) use approvals::private_results;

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
    pub const SAVED_ACCOUNT: &str = "saved_account";
    pub const LOCAL_FILE: &str = "local_file";
    /// A pointer to an open question, never a message that resets the unattended turn limit.
    pub const QUESTION: &str = "teammate_question";
    pub const NEWS: &str = "news";
    /// Engine-generated notices that carry no answer or instruction from another actor.
    pub(crate) const STATUS: &str = "status";
    /// A task that went well. Several are delivered together.
    pub const TASK_DONE: &str = "task_done";
    pub const RESUME: &str = "resume";
    pub const CHECK: &str = "check";
}

// Held at turn zero until the decision reaches its final state. This records the
// answer even when it is delivered directly to a tool in the current turn.
const APPROVAL_ANSWER: &str = "approval_answer";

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
    schedule(tx, run, kind, key, title, until, None)
}

pub(crate) fn on_connection(tx: &Tx, run: &Run, key: &str, title: &str, call: &str) -> Result<String> {
    // Sign-in can finish while the failed call is returning, before this wait exists.
    let call_started_at: Ms =
        tx.query_row("SELECT created_at FROM run_calls WHERE id=? AND run_id=?", [call, &run.id], |row| {
            row.get(0)
        })?;
    schedule(tx, run, WaitKind::Connection, key, title, None, Some(call_started_at))
}

fn schedule(
    tx: &Tx,
    run: &Run,
    kind: WaitKind,
    key: &str,
    title: &str,
    until: Option<Ms>,
    call_started_at: Option<Ms>,
) -> Result<String> {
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
    } else if matches!(kind, WaitKind::Connection | WaitKind::Provider) {
        let mut payload = json!({ "id": id, "key": key });
        if let Some(at) = call_started_at {
            payload["call_started_at"] = json!(at);
        }
        tx.enqueue(NewJob::new(&run.workspace_id, "agents.watch", payload).dedupe(format!("watch:{id}")))?;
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
    tell_with_origin(tx, run_id, kind, reference, text, from.map_or(Origin::Unrecorded, Origin::Person))
}

enum Origin<'a> {
    Unrecorded,
    Person(&'a Ctx),
    ApprovalAnswer,
}

fn tell_with_origin(
    tx: &Tx,
    run_id: &str,
    kind: &str,
    reference: Option<&str>,
    text: &str,
    origin: Origin<'_>,
) -> Result<bool> {
    let state: Option<String> = tx
        .query_row(&format!("SELECT state FROM runs WHERE id=? AND state IN {OPEN}"), [run_id], |r| r.get(0))
        .optional()?;
    let Some(state) = state else { return Ok(false) };
    let published = matches!(origin, Origin::ApprovalAnswer)
        && tx.execute(
            "UPDATE run_inputs SET kind=?1,text=?2,turn=NULL,at=?3 WHERE run_id=?4 AND ref=?5 AND kind=?6",
            params![kind, text, tx.now, run_id, reference, APPROVAL_ANSWER],
        )? > 0;
    if !published {
        tx.execute(
            "INSERT INTO run_inputs(run_id,kind,ref,text,at) VALUES(?,?,?,?,?)",
            params![run_id, kind, reference, text, tx.now],
        )?;
        if let Origin::Person(c) = origin {
            crate::queue::owner_origin::save_instruction(tx, c, run_id, Some(tx.last_insert_rowid()))?;
        }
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
        if key.starts_with("approval:") || key.starts_with("connection:") {
            super::write::settled_wait(tx, run, id)?;
        }
        tell_from(tx, run, input_kind, Some(key), text, from)?;
    }
    Ok(rows.len())
}
/// The owner chose one AI for every agent here, another one, or none again. Work held for an account
/// tries once more: it may have been waiting for one it no longer uses.
pub(crate) fn ai_changed(tx: &Tx, ws: &str) -> Result<()> {
    let mut q = tx.prepare_cached(
        "SELECT w.id, w.run_id, w.key FROM run_waits w JOIN runs r ON r.id=w.run_id
         WHERE r.workspace_id=? AND w.state='open' AND w.kind='provider'",
    )?;
    let rows: Vec<(String, String, String)> =
        q.query_map([ws], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
    for (id, run, key) in rows {
        tx.advance::<WaitMachine>(&id, WaitEvent::Meet, Some("AI changed"))?;
        let text = "The owner changed which AI does the work. Carry on from where you were.";
        tell(tx, &run, kind::STATUS, Some(&key), text)?;
    }
    Ok(())
}
/// Stop waiting, for the kinds given, or for everything when `kinds` is empty. A plan stays with the
/// owner whatever else they say: only its own question, another plan or the end settles it (`plan`).
/// So does the question whether something happened outside (`outside`).
pub fn drop_all(tx: &Tx, run: &str, kinds: &[WaitKind]) -> Result<()> {
    let stays = |w: &Wait| crate::plan::asked_by(&w.key).is_some() || super::outside::asked_by(&w.key);
    for w in open(tx, run)?.iter().filter(|w| kinds.is_empty() || kinds.contains(&w.kind) && !stays(w)) {
        tx.advance::<WaitMachine>(&w.id, WaitEvent::Drop, None)?;
        if matches!(w.kind, WaitKind::Approval | WaitKind::Connection) {
            super::write::settled_wait(tx, run, &w.id)?;
        }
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
pub(super) fn heard(c: &Connection, run: &str, key: &str) -> Result<bool> {
    Ok(c.query_row(
        "SELECT EXISTS(SELECT 1 FROM run_inputs WHERE run_id=? AND ref=? AND kind<>?)",
        [run, key, APPROVAL_ANSWER],
        |r| r.get(0),
    )?)
}

/// Only a real limit, on the account that reported it, can extend a wait.
pub(super) fn quota_wait<'a>(k: &Kernel, tx: &Tx, run: &'a Run) -> Result<Option<(&'a str, Ms)>> {
    let (Some(client), Some(id)) = (&run.limited, &run.choice.provider_id) else { return Ok(None) };
    let Some(hub) = k.ext::<chausar_providers::ProviderHub>() else { return Ok(None) };
    Ok(hub.quota_recheck_at(tx, &run.workspace_id, id, client, tx.now)?.map(|at| (id.as_str(), at)))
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
        // Read outside the write transaction. A stop, replacement or grant
        // change during this check still wins in the normal timer path below.
        if let Some(hub) = job.k.ext::<chausar_providers::ProviderHub>() {
            let workspace = job.workspace()?;
            let pending = job.k.db().read(|db| {
                let row: Option<(String, String, Ms)> = db
                    .query_row(
                        "SELECT run_id, key, until FROM run_waits WHERE id=? AND workspace_id=?
                     AND kind='provider' AND state='open' AND until<=?",
                        params![id, workspace, job.k.now()],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .optional()?;
                let Some((run, key, due)) = row else { return Ok(None) };
                let r = get(db, &run)?;
                let (Some(client), Some(provider)) = (r.limited, r.choice.provider_id) else {
                    return Ok(None);
                };
                Ok((r.workspace_id == workspace
                    && r.state == RunState::Waiting
                    && key == format!("provider:{provider}"))
                .then_some((provider, client, due)))
            })?;
            if let Some((provider, client, due)) = pending {
                hub.refresh_due_plan(&job.k, workspace, &provider, &client, due).await;
            }
        }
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
            } else if kind == "provider" {
                let r = get(tx, &run)?;
                if r.workspace_id == job.workspace()?
                    && let Some((provider, next)) = quota_wait(&job.k, tx, &r)?
                    && key == format!("provider:{provider}")
                {
                    // Keep the same timer and wait. No resume input or failed turn
                    // is warranted while another plan window is still full.
                    tx.execute(
                        "UPDATE run_waits SET until=?, updated_at=? WHERE id=?",
                        params![next, tx.now, id],
                    )?;
                    tx.emit(NewEvent::new(
                        &r.workspace_id,
                        "runs",
                        "waiting",
                        &run,
                        json!({ "until": next }),
                    ))?;
                    return Ok(Outcome::Wait {
                        key: format!("provider-limit:{provider}"),
                        until: Some(next),
                    });
                }
            }
            if key.strip_prefix("question:").is_some_and(crate::own::saved_account::is_request) {
                crate::own::saved_account::expire(tx, &run, &key)?;
                tx.advance::<WaitMachine>(&id, WaitEvent::Drop, None)?;
                tell(
                    tx,
                    &run,
                    kind::STATUS,
                    Some(&key),
                    "The saved account request expired. No account was selected.",
                )?;
                return Outcome::done();
            }
            if local_file {
                crate::own::local_file::expire(tx, &run, &key)?;
                tx.advance::<WaitMachine>(&id, WaitEvent::Drop, None)?;
                tell(
                    tx,
                    &run,
                    kind::STATUS,
                    Some(&key),
                    "The local file request expired. No file was shared.",
                )?;
                return Outcome::done();
            }
            let (input_kind, text) = match kind.as_str() {
                "time" => (
                    kind::STATUS,
                    format!("The time you were waiting for has come: {}.", inline("you, earlier", &title)),
                ),
                "provider" => (
                    kind::STATUS,
                    "The AI provider should be available again. Carry on from where you were.".into(),
                ),
                _ => (
                    kind::NEWS,
                    format!(
                        "Still nothing after the time you allowed: {}. Decide what to do without it.",
                        inline("what you waited for", &title)
                    ),
                ),
            };
            let why = if tx.now < at { "provider replaced" } else { "time" };
            tx.advance::<WaitMachine>(&id, WaitEvent::Meet, Some(why))?;
            tell(tx, &run, input_kind, Some(&id), &text)?;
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
    call_started_at: Option<Ms>,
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

/// Turns the kernel's `wake_jobs(key)` into news for a run. Check connection readiness even
/// on the first pass, since sign-in may already have finished.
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
        let created_at: Option<Ms> = job.read(|c| {
            Ok(c.query_row(
                "SELECT created_at FROM run_waits WHERE id=? AND key=? AND state='open'",
                params![w.id, w.key],
                |r| r.get(0),
            )
            .optional()?)
        })?;
        let Some(created_at) = created_at else { return Outcome::done() };
        // A connection can finish before the watcher first sleeps, or while its check is in flight.
        // Recheck after that short window, then occasionally to recover from a missed wake.
        let again = if slept { 5 * MINUTE } else { 2 * SECOND };
        let text = if let Some(target) = w.key.strip_prefix("connection:") {
            let (service, wanted) =
                target.split_once(':').map_or((target, None), |(name, id)| (name, Some(id)));
            let wake = format!("connection:{service}");
            if job.k.ops().get("connections.list").is_some() {
                if !connected(&job, service, wanted, w.call_started_at.unwrap_or(created_at)).await {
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
                if w.key.starts_with("connection:") {
                    super::write::settled_wait(tx, &run, &w.id)?;
                }
                tell(tx, &run, kind::STATUS, Some(&w.key), &text)?;
            }
            Ok(())
        })?;
        Outcome::done()
    }
}

pub(crate) fn register(s: &mut Setup) {
    s.job("agents.timer", Timer);
    s.job("agents.watch", Watch);
    approvals::register(s);
}
