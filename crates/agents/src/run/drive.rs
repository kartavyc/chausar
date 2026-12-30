//! Moves a run forward until it has to wait or has ended, and picks everything up after a restart.

use super::live::{self, Live};
use super::outside::{self, Ending};
use super::waits::{self, kind};
use super::{Run, RunEvent, RunMachine, RunState, flow, get, goal, many, native, turn, write};
use crate::agent::{self, AgentState};
use crate::conversation::{self, ConversationState};
use crate::mark::note;
use crate::message;
use crate::toolbox::{self, CallState};
use crate::types::*;
use chausar_kernel::{Code, Error, JobCtx, JobHandler, Kernel, NewEvent, Outcome, Result, Tx};
use futures::FutureExt;
use rusqlite::params;
use serde::Deserialize;
use serde_json::json;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;

/// A run that keeps breaking Chausar is not picked up for ever.
const MAX_RESUMES: u32 = 6;

#[derive(Deserialize)]
struct KickOf {
    id: String,
}
pub struct Kick;
#[async_trait::async_trait]
impl JobHandler for Kick {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let id = job.payload::<KickOf>()?.id;
        // The owner may select a program between queue delivery and this
        // launch. A stopped or interrupted turn still needs normal recovery.
        if job.read(|db| {
            let Some(hold) = chausar_providers::manage::ProgramHold::read(db)? else { return Ok(false) };
            let run = match get(db, &id) {
                Ok(run) if run.state == RunState::Queued => run,
                Ok(_) => return Ok(false),
                Err(e) if e.code == Code::NotFound => return Ok(false),
                Err(e) => return Err(e),
            };
            let a = agent::get(db, &run.agent_id)?;
            Ok(hold.affects(a.required_ai.as_ref().unwrap_or(&run.choice)))
        })? {
            return Ok(Outcome::Wait { key: chausar_providers::manage::PROGRAM_READY.into(), until: None });
        }
        spawn(&job.k, &id);
        Outcome::done()
    }
}

/// Drive a run in the background, unless someone already is.
pub fn spawn(k: &Kernel, id: &str) {
    let Some(live) = k.ext::<Live>() else { return };
    let Some(cancel) = live.take(id, &k.stopping()) else { return };
    let (k, id) = (k.clone(), id.to_string());
    tokio::spawn(async move {
        loop {
            let r = AssertUnwindSafe(drive(&k, &live, &id, &cancel)).catch_unwind().await;
            let broke = match r {
                Ok(Ok(())) => None,
                Ok(Err(e)) => Some(e),
                Err(_) => Some(Error::internal("the harness panicked")),
            };
            if let Some(e) = broke.filter(|_| !cancel.is_cancelled()) {
                let model_client = k.db().read(|db| {
                    let run = get(db, &id)?;
                    crate::queue::openai::private_chat(db, &run.conversation_id)
                });
                if model_client.is_ok_and(|private| !private) {
                    tracing::error!(run = %id, error = ?e, "a run broke");
                } else {
                    tracing::error!(run = %id, code = ?e.code, "a run broke");
                }
                give_up(&k, &id, e);
            }
            if live.release(&id) {
                break;
            }
        }
    });
}
fn give_up(k: &Kernel, id: &str, e: Error) {
    let r = k.db().write(|tx| {
        let run = get(tx, id)?;
        if matches!(run.state, RunState::Working | RunState::Checking | RunState::Queued | RunState::Waiting)
        {
            if let Some(failed) = native::fail_if_dispatched(tx, &run, None)? {
                return Ok(Some(failed));
            }
            native::discard_session(tx, &run)?;
            write::close_broken(tx, id, write::CRASHED)?;
            return fail(tx, &run, &e).map(Some);
        }
        Ok(None)
    });
    match r {
        Ok(Some(run)) => live::signal(k, &run, None),
        Ok(None) => {}
        Err(e) => tracing::error!(run = %id, error = ?e, "could not mark a run as failed"),
    }
}
/// End a run with an error the owner can read in the conversation.
pub fn fail(tx: &Tx, run: &Run, e: &Error) -> Result<Run> {
    tx.execute("UPDATE runs SET error=? WHERE id=?", params![serde_json::to_string(e)?, run.id])?;
    let shown = Error { detail: None, ..e.clone() };
    message::note(tx, &run.workspace_id, &run.conversation_id, vec![Part::Error { error: shown }])?;
    flow::end(tx, &run.id, RunEvent::Fail, Some(&e.message))
}

async fn drive(k: &Kernel, live: &Arc<Live>, id: &str, cancel: &CancellationToken) -> Result<()> {
    loop {
        if cancel.is_cancelled() {
            return Ok(());
        }
        let run = match k.db().read(|c| get(c, id)) {
            Ok(r) => r,
            Err(e) if e.code == Code::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        if super::desktop_question::recheck(k, &run)? {
            return Ok(());
        }
        if run.state.is_open() && !k.db().read(|db| crate::access::of_run(db, id))?.is_empty() {
            let stopped = k.db().write(|tx| {
                let live = get(tx, id)?;
                if live.state.is_open() && !crate::access::run_is_allowed(tx, &live)? {
                    flow::stop(tx, id, crate::access::ACCESS_CHANGED, false)?;
                    return Ok(true);
                }
                Ok(false)
            })?;
            if stopped {
                return Ok(());
            }
        }
        match run.state {
            RunState::Queued => match k.db().write(|tx| begin(tx, &run))? {
                Some(r) => live::signal(k, &r, None),
                None => return Ok(()),
            },
            RunState::Waiting | RunState::Blocked => {
                let woken = k.db().write(|tx| {
                    // Looked at again inside the transaction, so news cannot slip in between.
                    let run = get(tx, id)?;
                    if !matches!(run.state, RunState::Waiting | RunState::Blocked) || !waits::ready(tx, id)? {
                        return Ok(None);
                    }
                    if let Some(channel) = conversation::limits::for_run(tx, &run)?
                        && !conversation::limits::may_start(tx, &channel, &run)?
                    {
                        conversation::limits::schedule(tx, &run.workspace_id, &channel)?;
                        return Ok(None);
                    }
                    // A grant can wake an untimed wait, and the plan can also
                    // change between the timer and this run getting the floor.
                    if let Some((provider, at)) = waits::quota_wait(k, tx, &run)?
                        && !super::required_ai::moved(&run, &agent::get(tx, &run.agent_id)?)
                    {
                        let title = "The AI has reached its limit. Chausar will check again automatically.";
                        waits::on(
                            tx,
                            &run,
                            waits::WaitKind::Provider,
                            &format!("provider:{provider}"),
                            title,
                            Some(at),
                        )?;
                        return Ok(None);
                    }
                    tx.advance::<RunMachine>(id, RunEvent::Resume, None)?;
                    tx.execute("UPDATE runs SET stuck=NULL, ended_at=NULL WHERE id=?", [id])?;
                    crate::task::run_resumed(tx, &run)?;
                    conversation::limits::schedule_for_run(tx, &run)?;
                    get(tx, id).map(Some)
                })?;
                match woken {
                    Some(r) => live::signal(k, &r, None),
                    None => return Ok(()),
                }
            }
            RunState::Working => {
                if let Some(approval) = &run.side_approval {
                    let Some(_permit) = permit(live, cancel).await else { return Ok(()) };
                    crate::side_work::take(k, &run, approval, cancel).await?;
                    continue;
                }
                if run.turn_open {
                    // Codex can prove that an accepted turn finished without starting another turn.
                    if super::codex::recover(k, &run).await? {
                        return Ok(());
                    }
                    let failed = k.db().write(|tx| {
                        if !super::holds(tx, id, run.turn)? {
                            return Ok(None);
                        }
                        let failed = native::fail_if_dispatched(tx, &run, None)?;
                        if failed.is_none() {
                            native::discard_session(tx, &run)?;
                            return uncertain_correction(tx, &run);
                        }
                        Ok(failed)
                    })?;
                    if let Some(r) = failed {
                        live::signal(k, &r, None);
                        return Ok(());
                    }
                    // An interrupted opening may already have reached the account.
                    // As for routine prompts, do not replay an ambiguous dispatch.
                    if super::reopen::routine(&run) || super::pool::opening(&run) {
                        let settled = k.db().write(|tx| {
                            if !super::holds(tx, id, run.turn)? {
                                return Ok(None);
                            }
                            write::close_broken(tx, id, write::CRASHED)?;
                            let current = get(tx, id)?;
                            if crate::own::question::routine::park(k, tx, &current, None)? {
                                return get(tx, id).map(Some);
                            }
                            toolbox::lose_turn(tx, id, run.turn)?;
                            fail(tx, &current, &super::reopen::uncertain()).map(Some)
                        })?;
                        if let Some(r) = settled {
                            live::signal(k, &r, None);
                        }
                        return Ok(());
                    }
                    k.db().write(|tx| {
                        if super::holds(tx, id, run.turn)? {
                            interrupted(tx, &run, "Chausar was restarted while you were working.")?;
                        }
                        Ok(())
                    })?;
                    continue;
                }
                if let Some(why) = k.db().read(|c| flow::over_limit(c, &run))? {
                    let r = k.db().write(|tx| exhaust(tx, &run, &why))?;
                    live::signal(k, &r, None);
                    return Ok(());
                }
                let Some(_permit) = permit(live, cancel).await else { return Ok(()) };
                turn::take(k, live, run, cancel).await?;
            }
            RunState::Checking => {
                let Some(_permit) = permit(live, cancel).await else { return Ok(()) };
                let r = goal::judge(k, &run, cancel).await?;
                live::signal(k, &r, None);
            }
            RunState::Done | RunState::OverBudget | RunState::Failed | RunState::Stopped => return Ok(()),
        }
    }
}
async fn permit(live: &Live, cancel: &CancellationToken) -> Option<tokio::sync::OwnedSemaphorePermit> {
    tokio::select! {
        p = live.permits.clone().acquire_owned() => p.ok(),
        _ = cancel.cancelled() => None,
    }
}

/// Give a queued run the floor, if it may have it.
fn begin(tx: &Tx, run: &Run) -> Result<Option<Run>> {
    super::model_route::apply(tx, &run.workspace_id, &run.agent_id)?;
    let run = get(tx, &run.id)?;
    if run.state != RunState::Queued {
        return Ok(None);
    }
    let a = agent::get(tx, &run.agent_id)?;
    let c = conversation::get(tx, &run.conversation_id)?;
    if a.state != AgentState::Active || c.state != ConversationState::Open {
        conversation::limits::schedule_for_run(tx, &run)?;
        return Ok(None);
    }
    let busy = if let Some(channel) = conversation::limits::for_run(tx, &run)? {
        !conversation::limits::may_start(tx, &channel, &run)?
    } else {
        tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM runs WHERE conversation_id=? AND state IN ('working','checking'))",
            [&run.conversation_id],
            |r| r.get(0),
        )? || crate::compact::deferred::takes_floor(tx, &run.conversation_id)?
    };
    if busy {
        conversation::limits::schedule_for_run(tx, &run)?;
        return Ok(None); // `flow::next` gives it the floor when the other one lets go
    }
    tx.advance::<RunMachine>(&run.id, RunEvent::Start, None)?;
    tx.execute("UPDATE runs SET started_at=coalesce(started_at,?) WHERE id=?", params![tx.now, run.id])?;
    crate::task::run_started(tx, &run)?;
    conversation::limits::schedule_for_run(tx, &run)?;
    get(tx, &run.id).map(Some)
}

pub fn exhaust(tx: &Tx, run: &Run, why: &str) -> Result<Run> {
    let undone = flow::why(run);
    let tail =
        if undone == "no reason given" { String::new() } else { format!(" So far: {}", brief(&undone, 300)) };
    let e = Error::new(Code::BudgetExceeded, why);
    let (parts, e) = if matches!(why, flow::tools::LIMIT | flow::tools::FAMILY) {
        let next = flow::tools::recovery(why);
        (vec![Part::note(why), Part::note(next)], e.recovery(next))
    } else {
        (
            vec![Part::note(format!("{why} It stopped there.{tail} You can give it more and continue."))],
            e.recovery("Give it a higher limit to continue."),
        )
    };
    message::note(tx, &run.workspace_id, &run.conversation_id, parts)?;
    tx.execute("UPDATE runs SET error=? WHERE id=?", params![serde_json::to_string(&e)?, run.id])?;
    flow::end(tx, &run.id, RunEvent::Exhaust, Some(why))
}

/// A lost acknowledgement could hide an accepted change of instructions.
/// Neither replay the old request nor assume the correction was applied.
pub(super) fn uncertain_correction(tx: &Tx, run: &Run) -> Result<Option<Run>> {
    if !crate::queue::correction::abandon(tx, run)? {
        return Ok(None);
    }
    crate::session::drop_all(tx, &run.conversation_id, Some(&run.agent_id), None)?;
    write::close_broken(tx, &run.id, write::CRASHED)?;
    toolbox::lose_turn(tx, &run.id, run.turn)?;
    crate::permit::abandoned(tx, &run.id)?;
    let e = Error::new(Code::Uncertain, "This work was stopped.");
    flow::set_json(tx, &run.id, "error", &e)?;
    flow::end(tx, &run.id, RunEvent::Fail, Some(&e.message)).map(Some)
}

/// A turn broke off. Put everything in order so the next turn continues instead of starting over:
/// what was asked is asked again, and the agent is told what it already finished.
pub fn interrupted(tx: &Tx, run: &Run, why: &str) -> Result<()> {
    if crate::queue::correction::abandon(tx, run)? {
        crate::session::drop_all(tx, &run.conversation_id, Some(&run.agent_id), None)?;
    }
    write::close_broken(tx, &run.id, why)?;
    let calls = toolbox::lose_turn(tx, &run.id, run.turn)?;
    let said: Vec<String> = {
        let mut q = tx.prepare_cached(
            "SELECT text FROM messages WHERE run_id=? AND turn=? AND text<>'' ORDER BY seq",
        )?;
        q.query_map(params![run.id, run.turn], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    tx.execute(
        "UPDATE run_inputs SET turn=NULL WHERE run_id=? AND turn=? AND kind<>?",
        params![run.id, run.turn, kind::RESUME],
    )?;
    let unseen = crate::plan::unseen(tx, run)?;
    // Provider step IDs cannot identify host calls. Give the host's specific
    // instructions when available. Otherwise even a completed observation
    // before the first word needs a reason to resume, but is not a receipt.
    let observed_tool = calls.is_empty()
        && tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM messages m JOIN message_parts p ON p.message_id=m.id
         WHERE m.run_id=? AND m.turn=? AND p.body->>'$.type'='tool')",
            params![run.id, run.turn],
            |r| r.get::<_, bool>(0),
        )?;
    if !calls.is_empty() || !said.is_empty() || observed_tool || unseen {
        let mut t = format!("{why} Continue where you left off; what you were asked is repeated here.");
        if observed_tool {
            t += "\nA tool was reported. Check what happened before repeating any work.";
        }
        let endings =
            calls.iter().map(|c| Ok((c, outside::ending(tx, run, c)?))).collect::<Result<Vec<_>>>()?;
        let list = |wanted: &dyn Fn(CallState, Ending) -> bool| -> Vec<String> {
            endings
                .iter()
                .filter(|(c, e)| wanted(c.state, *e))
                .map(|(c, _)| format!("- {} {}", c.name, brief(&c.input.to_string(), 160)))
                .collect()
        };
        let done = list(&|s, e| {
            s == CallState::Done
                || s == CallState::Asked && e == Ending::Unrecorded
                || matches!(e, Ending::Happened | Ending::Partly)
        });
        if !done.is_empty() {
            t += &format!("\nAlready finished, do not repeat:\n{}", note("you", &done.join("\n")));
        }
        let open = list(&|_, e| e == Ending::Open);
        if !open.is_empty() {
            t += &format!(
                "\nCut off after it was sent, and nobody knows whether it happened. The owner has been asked. Do not do it again or another way. Carry on with what does not depend on it, then end your turn; you will be told:\n{}",
                note("you", &open.join("\n"))
            );
        }
        let not = list(&|s, e| s == CallState::Lost && e == Ending::DidNot);
        if !not.is_empty() {
            t += &format!(
                "\nCut off before it happened. Do it if it is still wanted:\n{}",
                note("you", &not.join("\n"))
            );
        }
        let lost = list(&|s, e| s == CallState::Lost && e == Ending::Unrecorded);
        if !lost.is_empty() {
            t += &format!(
                "\nCut off in the middle. Check whether these happened before doing them again:\n{}",
                note("you", &lost.join("\n"))
            );
        }
        if !said.is_empty() {
            t += &format!("\nYou had already said:\n{}", note("you", &brief(&said.join(" "), 1500)));
        }
        if unseen {
            t += "\nThe owner was not asked about your plan yet. Show it again with runs.plan.";
        }
        tx.execute(
            "INSERT INTO run_inputs(run_id,kind,ref,text,at) VALUES(?,?,NULL,?,?)",
            params![run.id, kind::RESUME, t, tx.now],
        )?;
    }
    tx.execute("UPDATE runs SET turn_open=0, updated_at=? WHERE id=?", params![tx.now, run.id])?;
    Ok(())
}

/// Cut off the old turn. Start a new one from the recorded inputs if it is safe to continue.
pub fn cut(tx: &Tx, run: &Run, why: &str) -> Result<()> {
    if native::fail_if_dispatched(tx, run, None)?.is_some() {
        return Ok(());
    }
    native::discard_session(tx, run)?;
    interrupted(tx, run, why)?;
    tx.execute("UPDATE runs SET turn=turn+1 WHERE id=?", [&run.id])?;
    turn_interrupted(tx, run)?;
    flow::kick(tx, &run.id)
}

pub(super) fn turn_interrupted(tx: &Tx, run: &Run) -> Result<()> {
    tx.emit(NewEvent::new(&run.workspace_id, "runs", "interrupted", &run.id, json!({ "turn": run.turn })))?;
    Ok(())
}

/// Pick up after a stop or crash, and cancel work in memory when its run is stopped.
pub fn recover(k: &Kernel) -> Result<()> {
    if let Some(live) = k.ext::<Live>() {
        live.codex.group(k)?;
    }
    let open = k.db().read(|c| many(c, &format!("state IN {} ORDER BY created_at", super::OPEN), []))?;
    for run in open {
        if run.state == RunState::Blocked && run.desktop_question.is_none() {
            continue;
        }
        k.db().write(|tx| {
            let run = match get(tx, &run.id) {
                Ok(run) => run,
                Err(e) if e.code == Code::NotFound => return Ok(()),
                Err(e) => return Err(e),
            };
            if super::desktop_question::stop_if_revoked(k, tx, &run)? {
                return Ok(());
            }
            match run.state {
                RunState::Working | RunState::Checking => {
                    crate::permit::abandoned(tx, &run.id)?;
                    if run.resumes >= MAX_RESUMES {
                        if native::fail_if_dispatched(tx, &run, None)?.is_some() {
                            return Ok(());
                        }
                        native::discard_session(tx, &run)?;
                        write::close_broken(tx, &run.id, write::CRASHED)?;
                        fail(
                            tx,
                            &run,
                            &Error::new(
                                Code::Internal,
                                "This work was cut off too many times, so it was not started again.",
                            )
                            .recovery("Try it again when Chausar is steady."),
                        )?;
                        return Ok(());
                    }
                    if run.turn_open {
                        native::discard_session(tx, &run)?;
                        tx.execute("UPDATE runs SET resumes=resumes+1 WHERE id=?", [&run.id])?;
                    }
                    flow::kick(tx, &run.id)?;
                }
                RunState::Waiting if waits::ready(tx, &run.id)? => flow::kick(tx, &run.id)?,
                RunState::Queued => flow::next(tx, &run.conversation_id)?,
                _ => {}
            }
            Ok(())
        })?;
    }
    // A capacity wait can live entirely in the message queue, with no run or job yet.
    let queued_channels: Vec<String> = k.db().read(|db| {
        let mut q = db.prepare(
            "SELECT DISTINCT coalesce(c.channel_id,c.id) FROM queued_messages m
             JOIN conversations c ON c.id=m.conversation_id AND c.workspace_id=m.workspace_id
             WHERE m.state='waiting' AND c.state='open' AND c.kind='group' AND c.parent_id IS NULL
               AND c.origin<>'history_import'",
        )?;
        Ok(q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    })?;
    for channel in queued_channels {
        k.db().write(|tx| flow::next(tx, &channel))?;
    }
    let (k, mut events) = (k.clone(), k.db().watch());
    let Some(live) = k.ext::<Live>() else { return Ok(()) };
    tokio::spawn(async move {
        let stopping = k.stopping();
        let watch_grants = k.ext::<chausar_server::desktop_questions::Check>().is_some();
        let mut grants = tokio::time::interval(std::time::Duration::from_secs(1));
        grants.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            let e = tokio::select! {
                e = events.recv() => e,
                _ = stopping.cancelled() => return,
                _ = grants.tick(), if watch_grants => {
                    if let Err(error) = super::desktop_question::cancel_revoked(&k) {
                        tracing::warn!(?error, "could not recheck desktop page questions");
                    }
                    continue;
                }
            };
            match e {
                Ok(e) if e.topic == "runs" && e.data["to"] == RunState::Stopped.as_str() => {
                    live.cancel(&e.entity_id)
                }
                Ok(e) if e.topic == "runs" && e.kind == "interrupted" => {
                    live.cut(&e.entity_id, e.data["turn"].as_u64().unwrap_or_default())
                }
                Ok(_) => {}
                // Too many events at once to have seen them all: look at each run being driven.
                Err(RecvError::Lagged(_)) => {
                    for id in live.driving() {
                        match k.db().read(|c| get(c, &id)) {
                            Ok(r) if r.state == RunState::Failed => live.cut(&id, r.turn.into()),
                            Ok(r) if r.state != RunState::Stopped => {}
                            _ => live.cancel(&id),
                        }
                    }
                }
                Err(RecvError::Closed) => return,
            }
        }
    });
    Ok(())
}
