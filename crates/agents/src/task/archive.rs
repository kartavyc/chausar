//! The owner archives a piece of work whose turn is over, and restores it with everything kept.
//!
//! Archiving never stops, drops or hides work that is still going: whatever is under way, or that
//! someone waits for, is refused with what to do first. While a task is archived nothing changes or
//! starts it (`set_aside::restore` is on every such path). Restoring starts nothing either.
use super::set_aside::{PlacementEvent, PlacementMachine, place};
use super::{Task, TaskEvent, TaskMachine, TaskState, get, in_workspace, recovery, remind, routing};
use crate::run::OPEN;
use chausar_kernel::{Actor, ById, Code, Ctx, Error, Ms, NewEvent, Op, Result, Setup, Tx};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

pub(super) fn archived() -> Error {
    Error::new(Code::NotAllowedNow, "This task is archived.")
        .recovery("Restore it first. Only the owner can do that.")
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TaskArchive {
    id: String,
    /// `updated_at` of the task as the owner saw it.
    expected_update: Ms,
}

// Everyone in the room loses sight of the work at once, so this is the owner's, like deleting a
// chat's history and the settings for quiet tasks. Members keep reading what is archived.
fn owner(c: &Ctx) -> Result<&str> {
    if c.actor != Actor::Owner {
        return Err(Error::new(Code::Denied, "Only the owner can archive or restore a task."));
    }
    c.workspace()
}

/// The task's own runs, the work passed on from them, and so on down. A delegated task that was
/// started again has a run without a parent, so follow the tasks as well as the runs.
fn family_is_busy(db: &Connection, t: &Task) -> Result<bool> {
    Ok(db
        .prepare_cached(&format!(
            "WITH RECURSIVE family(id) AS (
                SELECT id FROM runs WHERE workspace_id=?1 AND task_id=?2
                UNION SELECT r.id FROM family f JOIN runs r ON r.parent_run_id=f.id WHERE r.workspace_id=?1
                UNION SELECT r.id FROM family f JOIN tasks d ON d.parent_run_id=f.id
                    JOIN runs r ON r.task_id=d.id WHERE r.workspace_id=?1
             )
             SELECT EXISTS(SELECT 1 FROM runs WHERE id IN family AND state IN {OPEN})
                 OR EXISTS(SELECT 1 FROM tasks d WHERE d.workspace_id=?1 AND d.id<>?2
                           AND d.parent_run_id IN family AND d.state IN ('waiting','working'))"
        ))?
        .query_row([&t.workspace_id, &t.id], |r| r.get(0))?)
}

fn quiet(db: &Connection, t: &Task) -> Result<()> {
    if t.state == TaskState::Waiting {
        return Err(Error::new(Code::NotAllowedNow, "This task starts by itself when earlier tasks finish.")
            .recovery("Drop it first, then archive it."));
    }
    if t.state == TaskState::Working || family_is_busy(db, t)? {
        return Err(Error::new(Code::NotAllowedNow, "Work on this task is still going on.")
            .recovery("Stop it or wait until it ends, then archive the task."));
    }
    if t.state == TaskState::Done {
        return Ok(());
    }
    let (asked, needed): (bool, bool) = db.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM run_waits w JOIN runs r ON r.id=w.run_id
                        WHERE w.workspace_id=?1 AND w.key=?3 AND w.state='open' AND r.state IN {OPEN}),
                    EXISTS(SELECT 1 FROM task_links l JOIN tasks d ON d.id=l.task_id
                        WHERE l.needs_id=?2 AND d.workspace_id=?1 AND d.state='waiting')"
        ),
        params![t.workspace_id, t.id, format!("task:{}", t.id)],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if asked {
        return Err(Error::new(
            Code::NotAllowedNow,
            "An agent is still waiting for the result of this task.",
        )
        .recovery("Finish or drop the task first, then archive it."));
    }
    if needed {
        return Err(Error::new(Code::NotAllowedNow, "Another task is still waiting for this one.")
            .recovery("Finish or drop this task first, then archive it."));
    }
    Ok(())
}

fn archive(tx: &Tx, ws: &str, i: &TaskArchive) -> Result<Task> {
    let t = in_workspace(tx, ws, &i.id)?;
    // A second click, or a lost reply, finds the work already done.
    if t.archived_at.is_some() {
        return Ok(t);
    }
    if t.updated_at != i.expected_update {
        return Err(routing::changed());
    }
    recovery::before_retry(&t)?;
    quiet(tx, &t)?;
    place(tx, ws, &t.id, PlacementEvent::Archive)?;
    tx.emit(NewEvent::new(ws, "tasks", "archived", &t.id, json!({ "title": t.title })))?;
    get(tx, &t.id)
}

fn bring_back(tx: &Tx, ws: &str, id: &str) -> Result<Task> {
    let t = in_workspace(tx, ws, id)?;
    if t.archived_at.is_none() {
        return Ok(t);
    }
    tx.advance::<PlacementMachine>(id, PlacementEvent::Restore, None)?;
    match t.state {
        // Work still to do gets a full quiet period. Finished work keeps its place and its review.
        TaskState::Todo => {
            tx.execute("UPDATE tasks SET updated_at=? WHERE id=?", params![tx.now, id])?;
        }
        // What it needed was finished meanwhile. Put it back on the list, and leave starting to a person.
        TaskState::Stuck if t.run_id.is_none() && !t.depends_on.is_empty() && t.waiting_for.is_empty() => {
            tx.execute("UPDATE tasks SET problem=NULL WHERE id=?", [id])?;
            tx.advance::<TaskMachine>(id, TaskEvent::Release, Some("Everything it needed is done"))?;
        }
        _ => {}
    }
    // A reminder that came round in the archive was let go.
    if !t.overdue {
        remind(tx, ws, id, t.due_at)?;
    }
    tx.emit(NewEvent::new(ws, "tasks", "restored", id, json!({ "title": t.title })))?;
    get(tx, id)
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(Op::write("tasks.archive", "Archive a task").ui_only(), |c: Ctx, i: TaskArchive| async move {
        let ws = owner(&c)?;
        c.write(|tx| archive(tx, ws, &i))
    });
    s.ops.add(
        Op::write("tasks.restore", "Bring back an archived task").ui_only(),
        |c: Ctx, i: ById| async move {
            let ws = owner(&c)?;
            c.write(|tx| bring_back(tx, ws, &i.id))
        },
    );
}
