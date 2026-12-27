//! A deadline is a separate wake, even while paused or when no more ticks fit.
//! Eligibility is checked in the same transaction as each start and finish.
use super::{
    LogOutcome, Routine, RoutineAction, RoutineBody, RoutineSave, get, get_row, history::Provenance,
};
use crate::engine::{
    flow::Flow,
    store::{Run, Source},
};
use crate::hands;
use crate::machines::{RoutineEvent, RoutineMachine, RoutineState, RunState};
use chausar_kernel::event::NewEvent;
use chausar_kernel::job::{JobCtx, JobHandler, Outcome};
use chausar_kernel::rusqlite::{Connection, OptionalExtension};
use chausar_kernel::{Code, Ctx, Error, Ms, NewJob, Result, Tx, base};
use serde::Deserialize;
use serde_json::json;

impl RoutineBody {
    pub(crate) fn validate_end(&self, now: Ms) -> Result<()> {
        if let Some(end) = self.ends_at {
            if self.schedule.at.is_some() {
                return Err(Error::invalid("A one-time routine cannot have a separate deadline."));
            }
            if end <= now || end > 253_402_300_799_999 {
                return Err(Error::invalid("Choose a deadline in the future."));
            }
        }
        Ok(())
    }

    pub(crate) fn deadline_line(&self) -> Option<chausar_kernel::shown::Shown> {
        let end = crate::engine::data::iso(self.ends_at?, chrono_tz::UTC);
        Some(if matches!(self.action, RoutineAction::Agent { .. }) {
            chausar_kernel::shown::Shown::new(
                "Deadline",
                format!("Stop at {end} or when the agent reports success."),
            )
        } else {
            chausar_kernel::shown::Shown::new("Deadline", format!("Stop checking at {end}."))
        })
    }
}

pub(crate) fn owner(ctx: &Ctx) -> Result<()> {
    if !hands::is_owner(&ctx.actor) || ctx.approval().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner can do this directly."));
    }
    Ok(())
}

// Check before asking for approval and under the writer lock. A full replacement,
// including a switch to a one-time schedule, must not silently lift a limit.
pub(crate) fn authorise(ctx: &Ctx, db: &Connection, input: &RoutineSave) -> Result<()> {
    input.body.validate_end(ctx.k.now())?;
    let Some(id) = &input.id else { return Ok(()) };
    let old = get(db, ctx.workspace()?, id)?;
    let Some(end) = old.body.ends_at else { return Ok(()) };
    let reopening = old.state == RoutineState::Finished || end <= ctx.k.now();
    if reopening || input.body.ends_at.is_none_or(|new| new > end) {
        owner(ctx)?;
        if input.expected.is_none() || !hands::package(input.origin.as_deref()).is_empty() {
            return Err(super::changed());
        }
        old.check_revision(input.expected.as_deref())?;
        if reopening && input.body.ends_at.is_some_and(|new| new <= end) {
            return Err(Error::conflict("Choose a later deadline or remove it to restart this routine."));
        }
    }
    Ok(())
}

pub(crate) fn check_start(r: &Routine, now: Ms) -> Result<()> {
    if r.body.ends_at.is_some_and(|end| now >= end || r.state == RoutineState::Finished) {
        return Err(Error::conflict("This routine has ended."));
    }
    Ok(())
}

fn cancel_wake(tx: &Tx, key: String) -> Result<()> {
    if let Some(id) = tx
        .query_row("SELECT id FROM jobs WHERE dedupe=? AND state IN ('queued','waiting')", [key], |row| {
            row.get::<_, String>(0)
        })
        .optional()?
    {
        tx.cancel_job(&id, "routine schedule changed")?;
    }
    Ok(())
}

pub(super) fn cancel_tick(tx: &Tx, r: &Routine) -> Result<()> {
    if let Some(at) = r.next_at {
        cancel_wake(tx, format!("routine:{}:{at}", r.id))?;
    }
    Ok(())
}

fn key(id: &str, at: Ms) -> String {
    format!("routine-end:{id}:{at}")
}

pub(super) fn disarm(tx: &Tx, r: &Routine) -> Result<()> {
    if let Some(end) = r.body.ends_at {
        cancel_wake(tx, key(&r.id, end))?;
    }
    Ok(())
}

pub(crate) fn arm(tx: &Tx, ws: &str, id: &str, end: Option<Ms>) -> Result<()> {
    if let Some(at) = end {
        tx.enqueue(
            NewJob::new(ws, "routines.cutoff", json!({"id":id,"at":at}))
                .at(at)
                .dedupe(key(id, at))
                .attempts(10),
        )?;
    }
    Ok(())
}

fn cancel_runs(tx: &Tx, r: &Routine) -> Result<()> {
    let mut q = tx.prepare_cached(
        "SELECT id FROM workflow_runs WHERE routine_id=? AND workspace_id=?
        AND state IN ('queued','running','waiting')",
    )?;
    let ids = q
        .query_map([&r.id, &r.workspace_id], |row| row.get::<_, String>(0))?
        .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
    for id in ids {
        // Includes outstanding approvals, linked agents and waiting child workflows.
        Flow::open(tx, &id)?.cancel("This routine has ended.")?;
    }
    Ok(())
}

pub(crate) fn finish(tx: &Tx, r: &Routine, who: Provenance) -> Result<Routine> {
    let Some(end) = r.body.ends_at else {
        return Err(Error::invalid("Only a repeating routine with a deadline can finish early."));
    };
    if r.state == RoutineState::Removed {
        return Err(Error::not_found("routine", &r.id));
    }
    if r.state == RoutineState::Finished {
        return Ok(r.clone());
    }
    let cutoff = tx.now >= end;
    let outcome = if cutoff { LogOutcome::Cutoff } else { LogOutcome::Completed };
    let at = if cutoff { end } else { tx.now };
    let tz = base::workspace(tx, &r.workspace_id)?.timezone;
    if cutoff && let Some(next) = r.next_at.filter(|t| *t < end) {
        let (times, n) = r.body.schedule.between(&tz, r.anchor, next - 1, end - 1, 1)?;
        if let Some(last) = times.last() {
            Provenance::scheduled(r, &tz, crate::def::CatchUp::Skip, n)?.log(
                tx,
                r,
                *last,
                LogOutcome::Missed,
                None,
                None,
            )?;
        }
    }
    let cause = if cutoff { Provenance::scheduled(r, &tz, r.body.catch_up, 0)? } else { who };
    tx.advance::<RoutineMachine>(
        &r.id,
        RoutineEvent::Finish,
        Some(if cutoff { "cutoff" } else { "completed" }),
    )?;
    tx.execute("UPDATE routines SET next_at=NULL WHERE id=?", [&r.id])?;
    cancel_tick(tx, r)?;
    disarm(tx, r)?;
    cancel_runs(tx, r)?;
    cause.log(tx, r, at, outcome, None, None)?;
    if cutoff && r.state != RoutineState::Paused {
        tx.emit(NewEvent::new(
            &r.workspace_id,
            "routines",
            "cutoff",
            &r.id,
            json!({"title":r.title,"ends_at":end}),
        ))?;
    }
    get_row(tx, &r.id)
}

// Recover before any leased agent or workflow job can race an overdue wake.
// Asleep workspaces are handled by their own wake transaction.
pub(crate) fn recover(tx: &Tx) -> Result<()> {
    let mut q = tx.prepare_cached(
        "SELECT id FROM routines WHERE state IN ('active','failing','paused')
        AND body->>'$.ends_at' IS NOT NULL AND workspace_id NOT IN (SELECT workspace_id FROM holds)",
    )?;
    let ids = q
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
    for id in ids {
        let r = get_row(tx, &id)?;
        if !expire(tx, &r)? {
            arm(tx, &r.workspace_id, &id, r.body.ends_at)?;
        }
    }
    Ok(())
}

pub(crate) fn expire(tx: &Tx, r: &Routine) -> Result<bool> {
    if r.body.ends_at.is_some_and(|end| tx.now >= end)
        && !matches!(r.state, RoutineState::Finished | RoutineState::Removed)
    {
        finish(tx, r, Provenance::default())?;
        return Ok(true);
    }
    Ok(false)
}

// Only a typed answer from the direct scheduled agent ends the watch. Neither
// text, manual tests, operation output nor a previous version can signal success.
pub(crate) fn reported(tx: &Tx, run: &Run) -> Result<()> {
    if run.state != RunState::Done
        || run.cause.source != Source::Schedule
        || run.input.get("routine_hash").is_none()
        || run.output.as_ref().and_then(|v| v.pointer("/data/complete")).and_then(|v| v.as_bool())
            != Some(true)
    {
        return Ok(());
    }
    let Some(id) = &run.routine_id else { return Ok(()) };
    let r = get(tx, &run.workspace_id, id)?;
    if matches!(r.state, RoutineState::Active | RoutineState::Failing)
        && matches!(r.body.action, RoutineAction::Agent { .. })
        && r.body.ends_at.is_some()
        && run.input["routine_hash"] == r.hash
    {
        let by = run.output.as_ref().and_then(|v| v["run_id"].as_str()).map(String::from);
        finish(
            tx,
            &r,
            Provenance {
                by: "system:routines".into(),
                caller_run_id: by,
                ends_at: r.body.ends_at,
                ..Default::default()
            },
        )?;
    }
    Ok(())
}

#[derive(Deserialize)]
struct Cutoff {
    id: String,
    at: Ms,
}
pub(super) struct CutoffJob;
#[async_trait::async_trait]
impl JobHandler for CutoffJob {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let p: Cutoff = job.payload()?;
        job.k.db().write_as("system:routines", |tx| {
            let r = match get(tx, job.workspace()?, &p.id) {
                Ok(r) if r.body.ends_at == Some(p.at) => r,
                Ok(_) => return Outcome::done(),
                Err(e) if e.code == Code::NotFound => return Outcome::done(),
                Err(e) => return Err(e),
            };
            if tx.now < p.at {
                return Ok(Outcome::Again { at: p.at });
            }
            expire(tx, &r)?;
            Outcome::done()
        })
    }
}
