//! An attempt with an unknown outcome can only continue from a human review.

use super::{Task, TaskEvent, TaskMachine, get, tell};
use crate::run::{Run, RunState, waits::kind};
use chausar_kernel::{Actor, Code, Error, Result, Tx};
use rusqlite::{Connection, params};

// A turn-zero input records that this same run entered recovery. It is never delivered as news.
const REVIEW: &str = "task_action_review";

pub(super) fn problem() -> Error {
    Error::new(Code::Uncertain, "This task needs a review of an action that may have happened.")
        .recovery("Open the original run, check what happened, and add a note about what still needs to be done before continuing.")
}

pub(super) fn required(db: &Connection, ws: &str, task: &str, run: Option<&str>) -> Result<bool> {
    let Some(run) = run else { return Ok(false) };
    Ok(db
        .prepare_cached(
            "SELECT 1 FROM runs r WHERE r.id=?1 AND r.workspace_id=?2 AND r.task_id=?3
         AND (json_extract(r.error,'$.code')='uncertain' OR (r.state NOT IN ('done','stopped')
            AND EXISTS(SELECT 1 FROM run_inputs i WHERE i.run_id=r.id AND i.kind=?4)))",
        )?
        .exists(params![run, ws, task, REVIEW])?)
}

pub(super) fn before_retry(task: &Task) -> Result<()> {
    if task.review_required { Err(problem()) } else { Ok(()) }
}

pub(super) fn paused(tx: &Tx, task: &Task, run: &Run) -> Result<()> {
    let issue = problem();
    let (event, ended_at) = if run.state == RunState::Failed {
        (TaskEvent::Fail, Some(tx.now))
    } else {
        (TaskEvent::Stick, None)
    };
    tx.execute(
        "UPDATE tasks SET problem=?, ended_at=? WHERE id=?",
        params![issue.message, ended_at, task.id],
    )?;
    tx.advance::<TaskMachine>(&task.id, event, Some(&issue.message))?;
    // Keep the parent's wait so the result of reviewed recovery can still reach it.
    tell(
        tx,
        task,
        kind::NEWS,
        &format!(
            "{} needs review. An action may already have happened. Ask a person to check the original run {} and leave a note about what still needs to be done. Do not repeat the action or hand off this task again.",
            task.called(),
            run.id,
        ),
        false,
    )
}

pub(crate) fn review_resume(tx: &Tx, run: &Run, actor: &Actor, note: Option<&str>) -> Result<()> {
    let Some(id) = run.task_id.as_deref() else { return Ok(()) };
    let task = get(tx, id)?;
    if task.run_id.as_ref() != Some(&run.id) || !task.review_required {
        return Ok(());
    }
    if !matches!(actor, Actor::Owner | Actor::Person { .. }) || note.is_none_or(|n| n.trim().is_empty()) {
        return Err(problem());
    }
    if run.error.as_ref().is_some_and(|error| error.code == Code::Uncertain) {
        // A provider interruption can put earlier instructions back in the delivery queue.
        // Keep the records, but use the review note as the instruction for this continuation.
        tx.execute(
            "UPDATE run_inputs SET turn=?1 WHERE run_id=?2 AND turn IS NULL AND kind IN (?3,?4,?5,?6)",
            params![run.turn, run.id, kind::MESSAGE, kind::NEWS, kind::CHECK, kind::RESUME],
        )?;
    }
    if !resumed(tx, run)? {
        tx.execute(
            "INSERT INTO run_inputs(run_id,kind,text,turn,at) VALUES(?,?,'',0,?)",
            params![run.id, REVIEW, tx.now],
        )?;
    }
    Ok(())
}

pub(crate) fn resumed(db: &Connection, run: &Run) -> Result<bool> {
    Ok(run.task_id.is_some()
        && db
            .prepare_cached("SELECT 1 FROM run_inputs WHERE run_id=? AND kind=?")?
            .exists([run.id.as_str(), REVIEW])?)
}
