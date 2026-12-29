//! What a chat that waits for a routine is told about it. Reads only: waiting for a routine changes
//! neither when it runs nor where it reports.
use super::get_row;
use crate::engine::store::{self, Run};
use crate::machines::{RoutineState, RunState};
use chausar_kernel::check_in::{Occurrence, OccurrenceState, RoutineWatch, WatchedRoutine};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Code, Result};
use serde_json::Value;

fn routine(db: &Connection, ws: &str, id: &str) -> Result<Option<WatchedRoutine>> {
    let r = match get_row(db, id) {
        Ok(r) if r.workspace_id == ws => r,
        Ok(_) => return Ok(None),
        Err(e) if e.code == Code::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mark =
        db.query_row("SELECT coalesce(max(id),0) FROM routine_log WHERE routine_id=?", [id], |r| r.get(0))?;
    Ok(Some(WatchedRoutine {
        mark,
        over: matches!(r.state, RoutineState::Removed | RoutineState::Finished),
        paused: r.state == RoutineState::Paused,
        next_at: r.next_at,
        title: r.title,
    }))
}

fn follow(
    db: &Connection,
    ws: &str,
    routine: &str,
    asked_by: &str,
    after: Option<i64>,
    seen: &[String],
) -> Result<Option<String>> {
    // Under way or asked for by this very work, newest first. Then what started later, oldest first.
    let mut q = db.prepare_cached(
        "WITH mine(id, row, now, later) AS (
           SELECT w.id, w.rowid,
             w.state IN ('queued','running','waiting')
               OR EXISTS(SELECT 1 FROM routine_log l WHERE l.run_id=w.id AND l.routine_id=w.routine_id
                         AND l.provenance->>'$.caller_run_id'=?3),
             EXISTS(SELECT 1 FROM routine_log l WHERE l.run_id=w.id AND l.routine_id=w.routine_id AND l.id>?4)
           FROM workflow_runs w
           WHERE w.workspace_id=?1 AND w.routine_id=?2 AND w.cause->>'$.source'<>'test'
         )
         SELECT id FROM mine WHERE now OR later ORDER BY now DESC, iif(now, -row, row)",
    )?;
    let ids = q.query_map(params![ws, routine, asked_by, after.unwrap_or(i64::MAX)], |r| r.get(0))?;
    for id in ids {
        let id: String = id?;
        if !seen.contains(&id) {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

/// What an occurrence came to say: the report of a routine with an end, or else its plain words.
pub(super) fn report(run: &Run) -> Option<&str> {
    let out = run.output.as_ref()?;
    if out["nothing_new"] == true {
        return None;
    }
    if run.input.get("routine_hash").is_some()
        && let Some(report) = out.pointer("/data/report").and_then(Value::as_str)
    {
        return Some(report);
    }
    out.get("text").and_then(Value::as_str)
}

fn occurrence(db: &Connection, ws: &str, routine: &str, id: &str) -> Result<Option<Occurrence>> {
    let found: bool = db
        .query_row(
            "SELECT 1 FROM workflow_runs WHERE id=? AND workspace_id=? AND routine_id=?",
            [id, ws, routine],
            |_| Ok(true),
        )
        .optional()?
        .unwrap_or_default();
    if !found {
        return Ok(None);
    }
    let run = store::run(db, id)?;
    let (state, said) = match run.state {
        RunState::Queued | RunState::Running => (OccurrenceState::Running, None),
        RunState::Waiting => (OccurrenceState::Held, None),
        RunState::Done => (OccurrenceState::Done, report(&run).map(crate::engine::perform::brief)),
        RunState::Failed => (OccurrenceState::Failed, run.error.as_ref().map(|e| e.error.message.clone())),
        RunState::Cancelled => (OccurrenceState::Stopped, None),
    };
    Ok(Some(Occurrence { state, said }))
}

fn question(
    db: &Connection,
    ws: &str,
    actor: &chausar_kernel::Actor,
    agent: &str,
    key: &str,
) -> Result<bool> {
    let chausar_kernel::Actor::Workflow { workflow_id, run_id, step: Some(tag), .. } = actor else {
        return Ok(false);
    };
    let Some(turn) = key
        .strip_prefix(&format!("wf:{run_id}:{tag}:"))
        .and_then(|k| k.strip_suffix(":0"))
        .and_then(|k| k.parse::<u32>().ok())
    else {
        return Ok(false);
    };
    if tag != "work" || super::active(db, ws, workflow_id, true)?.is_none_or(|active| active.id != *run_id) {
        return Ok(false);
    }
    let Some(step) = db
        .query_row(
            "SELECT * FROM workflow_steps WHERE workspace_id=? AND run_id=? AND kind='agent'
         AND node_id='work' AND iter='' AND state IN ('running','waiting','ready')",
            params![ws, run_id],
            store::load_step,
        )
        .optional()?
    else {
        return Ok(false);
    };
    // The agent may have started while dispatch is still committing. Once a
    // link exists it must match exactly, including after an approval or retry.
    Ok(match step.wait {
        Some(wait) if wait.kind == store::WaitKind::Agent => wait.key == format!("agent_run:{agent}"),
        Some(wait) => wait.kind == store::WaitKind::Approval && turn.checked_add(1) == Some(step.turn),
        None => match step.resume.as_ref().and_then(|r| r["agent_run"].as_str()) {
            Some(link) => link == agent,
            None => turn == step.turn && step.state == crate::machines::StepState::Running,
        },
    })
}

pub(super) const WATCH: RoutineWatch = RoutineWatch { routine, follow, occurrence, question };
