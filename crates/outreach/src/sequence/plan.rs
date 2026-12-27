//! When the next message goes. One timer per plan: changing anything raises the plan number, so a
//! timer set for an older plan finds it has nothing to do.

use super::store::{self, Seq, Step};
use super::{SequenceState, StepState};
use crate::{calendar, settings};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{MINUTE, Ms, NewJob, Result, Tx};
use serde_json::json;

pub const SEND_JOB: &str = "outreach.send";

/// When each message went or goes, counting from the last one that was sent. A step left out
/// still takes its time, so leaving one out never brings the next one forward.
pub fn projected(c: &Connection, s: &Seq, steps: &[Step], now: Ms) -> Result<Vec<Option<Ms>>> {
    let set = settings::load(c, &s.workspace_id)?;
    let tz = calendar::zone(c, &s.workspace_id, s.timezone.as_deref())?;
    let mut from = s.created_at;
    let mut out = vec![];
    for st in steps {
        if let Some(t) = st
            .sent_at
            .or(st.sending_at.filter(|_| matches!(st.state, StepState::Sending | StepState::Uncertain)))
        {
            from = t;
            out.push(Some(t));
            continue;
        }
        let due = match calendar::timed(st, from, now, s.created_at, last_message(c, s)?, tz, &set) {
            Some(Ok(t)) => t,
            // It will be left out: it neither takes a time nor moves the next one.
            Some(Err(_)) if matches!(st.state, StepState::Draft | StepState::Approved) => {
                out.push(None);
                continue;
            }
            Some(Err(_)) | None => calendar::due(from, st.after_days, st.working_days, tz, &set),
        };
        match st.state {
            StepState::Skipped => {
                from = due;
                out.push(None);
            }
            StepState::Draft | StepState::Approved => {
                let undo = i64::from(set.undo_minutes) * MINUTE;
                let ready = st.approved_at.filter(|_| st.state == StepState::Approved).unwrap_or(now) + undo;
                let at = due.max(ready);
                from = at;
                out.push(Some(at));
            }
            _ => out.push(None),
        }
    }
    Ok(out)
}

/// When the last message to this person left, from any sequence.
fn last_message(c: &Connection, s: &Seq) -> Result<Option<Ms>> {
    Ok(c.query_row(
        "SELECT max(coalesce(st.sent_at, st.sending_at)) FROM outreach_steps st JOIN outreach_sequences q ON q.id=st.sequence_id
         WHERE q.workspace_id=?1 AND q.match_key=?2 AND st.state IN ('sent','sending','uncertain')",
        params![s.workspace_id, s.match_key],
        |r| r.get(0),
    )?)
}

/// Leave out a message timed to the hour, and say why where the owner looks.
pub fn skip_timed(tx: &Tx, s: &Seq, st: &Step, why: &str) -> Result<()> {
    tx.advance::<super::StepMachine>(&st.id, super::StepEvent::Skip, Some(why))?;
    tx.execute("UPDATE outreach_steps SET problem=? WHERE id=?", params![why, st.id])?;
    super::announce(tx, s, "step_skipped", Some(st), Some(why))
}

/// The next message, if it is timed to the hour and its time has gone or cannot be kept: left out.
pub fn skip_stale(tx: &Tx, s: &Seq) -> Result<bool> {
    let steps = store::steps(tx, &s.id)?;
    let Some(at) = steps.iter().position(|st| matches!(st.state, StepState::Draft | StepState::Approved))
    else {
        return Ok(false);
    };
    let st = &steps[at];
    if let Some(why) = crate::condition::broken(tx, &s.workspace_id, &st.only_while)? {
        skip_timed(tx, s, st, &why)?;
        return Ok(true);
    }
    if st.at.is_none() && st.after_hours.is_none() {
        return Ok(false);
    }
    let set = settings::load(tx, &s.workspace_id)?;
    let tz = calendar::zone(tx, &s.workspace_id, s.timezone.as_deref())?;
    let from = steps[..at].iter().rev().find_map(|x| x.sent_at.or(x.sending_at)).unwrap_or(s.created_at);
    if let Some(Err(why)) = calendar::timed(st, from, tx.now, s.created_at, last_message(tx, s)?, tz, &set) {
        skip_timed(tx, s, st, &why)?;
        return Ok(true);
    }
    Ok(false)
}

/// Take back the timer, unless it is already running.
pub fn unplan(tx: &Tx, s: &Seq) -> Result<()> {
    if let Some(id) = &s.job_id {
        let state: Option<String> =
            tx.query_row("SELECT state FROM jobs WHERE id=?", [id], |r| r.get(0)).optional()?;
        if matches!(state.as_deref(), Some("queued" | "waiting")) {
            tx.cancel_job(id, "the plan changed")?;
        }
    }
    tx.execute("UPDATE outreach_sequences SET plan=plan+1, job_id=NULL, next_at=NULL WHERE id=?", [&s.id])?;
    Ok(())
}

pub fn replan(tx: &Tx, id: &str, not_before: Option<Ms>) -> Result<()> {
    let s = store::get(tx, id)?;
    unplan(tx, &s)?;
    let s = store::get(tx, id)?;
    if s.state != SequenceState::Active {
        return Ok(());
    }
    if skip_stale(tx, &s)? {
        return super::refresh(tx, id, not_before);
    }
    let steps = store::steps(tx, id)?;
    let Some(at) = steps.iter().position(|st| matches!(st.state, StepState::Draft | StepState::Approved))
    else {
        return Ok(());
    };
    if steps[at].state != StepState::Approved {
        return Ok(());
    }
    let due = projected(tx, &s, &steps, tx.now)?[at].unwrap_or(tx.now).max(not_before.unwrap_or(0));
    let job = tx.enqueue(
        NewJob::new(
            &s.workspace_id,
            SEND_JOB,
            json!({ "sequence_id": id, "step_id": steps[at].id, "plan": s.plan }),
        )
        .dedupe(format!("{SEND_JOB}:{id}:{}", s.plan))
        .at(due)
        .attempts(5),
    )?;
    tx.execute("UPDATE outreach_sequences SET job_id=?, next_at=? WHERE id=?", params![job, due, id])?;
    Ok(())
}
/// After a restart, or when sending is switched back on.
pub fn replan_all(tx: &Tx, ws: Option<&str>) -> Result<()> {
    for s in store::active(tx, ws)? {
        replan(tx, &s.id, None)?;
    }
    Ok(())
}
