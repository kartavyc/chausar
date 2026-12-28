//! The owner can put quiet workspace tasks out of the Work board's active list. A task the owner
//! archives (`archive`) uses the same placement, and only the owner brings that one back.

use super::in_workspace;
use chausar_kernel::{
    Actor, ById, Code, Ctx, DAY, DONE, Effect, Empty, Error, JobCtx, JobHandler, Ms, NewEvent, NewJob, Op,
    Outcome, Result, Setup, Tx, base, enum_col, hold,
};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

const PREF: &str = "set_aside_quiet_tasks";
const JOB: &str = "agents.set_aside_tasks";
const AGE: Ms = 14 * DAY;
const BATCH: usize = 100;

chausar_kernel::machine! {
    PlacementMachine: "task_placement" on "task_set_aside";
    states Placement {
        OnBoard = "on_board" ("This task is on the Work board."),
        SetAside = "set_aside" ("This task was set aside."),
        Archived = "archived" ("This task was archived."),
    }
    events PlacementEvent { SetAside = "set_aside", Archive = "archive", Restore = "restore" }
    OnBoard: SetAside => SetAside, Archive => Archived;
    SetAside: Restore => OnBoard, Archive => Archived;
    Archived: Restore => OnBoard;
}

pub(super) const IS_SET_ASIDE: &str =
    "EXISTS (SELECT 1 FROM task_set_aside p WHERE p.id=t.id AND p.state='set_aside')";

pub(super) const IS_ARCHIVED: &str =
    "EXISTS (SELECT 1 FROM task_set_aside p WHERE p.id=t.id AND p.state='archived')";
pub(super) const IS_OFF_BOARD: &str =
    "EXISTS (SELECT 1 FROM task_set_aside p WHERE p.id=t.id AND p.state<>'on_board')";

/// Where a task is kept while it is off the Work board, and since when.
pub(super) fn off_board(db: &Connection, id: &str) -> Result<Option<(Placement, Ms)>> {
    Ok(db
        .prepare_cached("SELECT state,updated_at FROM task_set_aside WHERE id=? AND state<>'on_board'")?
        .query_row([id], |r| Ok((enum_col(r, "state")?, r.get("updated_at")?)))
        .optional()?)
}

/// Take a task off the board, with the first placement recorded as the board itself.
pub(super) fn place(tx: &Tx, ws: &str, id: &str, event: PlacementEvent) -> Result<()> {
    tx.execute(
        "INSERT INTO task_set_aside(id,workspace_id,state,updated_at) VALUES(?,?,'on_board',?)
         ON CONFLICT(id) DO NOTHING",
        params![id, ws, tx.now],
    )?;
    tx.advance::<PlacementMachine>(id, event, None)?;
    Ok(())
}

/// Any change to a quiet task brings it back to the board. Archived work stays as it is until the
/// owner restores it, so every way to change or start a task passes here first.
pub(super) fn restore(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    let placed = off_board(tx, id)?;
    if matches!(placed, Some((Placement::Archived, _))) {
        return Err(super::archive::archived());
    }
    if placed.is_some() {
        tx.advance::<PlacementMachine>(id, PlacementEvent::Restore, None)?;
        // A restored task gets another full quiet period.
        tx.execute("UPDATE tasks SET updated_at=? WHERE id=?", params![tx.now, id])?;
        tx.emit(NewEvent::new(ws, "tasks", "restored_to_board", id, json!({})))?;
    }
    Ok(())
}

fn enabled(w: &base::Workspace) -> bool {
    w.settings[PREF].as_bool() == Some(true)
}

pub(crate) fn schedule(tx: &Tx, ws: &str) -> Result<()> {
    if enabled(&base::workspace(tx, ws)?) {
        tx.enqueue(NewJob::new(ws, JOB, json!({})).priority(-5).dedupe(wake_key(ws)))?;
    }
    Ok(())
}

fn wake_key(ws: &str) -> String {
    format!("set-aside-tasks:{ws}")
}

// Only Work tasks still on the to-do list qualify. Keep deadlines that are
// pending, open work relying on this task, and exact task/run references.
// The eligibility read and every change below share the same writer transaction.
fn sweep(tx: &Tx, ws: &str) -> Result<usize> {
    // Agents can run without the workflows module. When it is present, keep
    // tasks explicitly named by a scheduled operation for a day after it fires.
    let routines: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type='table' AND name='routines')",
        [],
        |r| r.get(0),
    )?;
    let routine_guard = if routines {
        "AND NOT EXISTS (
            SELECT 1 FROM routines s WHERE s.workspace_id=t.workspace_id
              AND substr(json_extract(s.body,'$.do.op'),1,6)='tasks.'
              AND t.id IN (json_extract(s.body,'$.do.input.id'),json_extract(s.body,'$.do.input.task_id'))
              AND ((s.state IN ('active','failing') AND s.next_at IS NOT NULL)
                   OR EXISTS (SELECT 1 FROM routine_log l WHERE l.routine_id=s.id
                                AND l.source='schedule' AND l.at>?3)))"
    } else {
        ""
    };
    let ids: Vec<String> = {
        let mut q = tx.prepare_cached(&format!(
            "SELECT t.id FROM tasks t WHERE t.workspace_id=?1 AND t.state='todo' AND t.updated_at<=?2
             AND NOT {IS_OFF_BOARD}
             AND coalesce(json_extract(t.about,'$.type'),'')<>'conversation'
             AND (t.due_at IS NULL OR t.due_at<=?3)
             AND NOT EXISTS (
               SELECT 1 FROM task_links l JOIN tasks d ON d.id=l.task_id
               WHERE l.needs_id=t.id AND d.state IN ('todo','waiting','working','stuck'))
             AND NOT EXISTS (
               SELECT 1 FROM tasks d WHERE d.parent_id=t.id AND d.origin='follow-up'
                 AND d.state IN ('todo','waiting','working','stuck'))
             AND NOT EXISTS (
               SELECT 1 FROM runs r WHERE r.workspace_id=t.workspace_id
                 AND (r.task_id=t.id OR r.id=t.parent_run_id) AND r.state IN {open})
             AND NOT EXISTS (
               SELECT 1 FROM jobs j WHERE j.workspace_id=t.workspace_id
                 AND j.state IN ('queued','running','waiting')
                 AND (t.id IN (json_extract(j.payload,'$.id'),json_extract(j.payload,'$.task_id'))
                   OR (j.kind='agents.run' AND EXISTS (
                     SELECT 1 FROM runs r WHERE r.id=json_extract(j.payload,'$.id')
                       AND r.workspace_id=t.workspace_id AND r.task_id=t.id))))
             AND NOT EXISTS (
               SELECT 1 FROM approvals a WHERE a.workspace_id=t.workspace_id
                 AND a.state IN ('pending','approved')
                 AND (t.id IN (json_extract(a.facts,'$.object_id'),
                               json_extract(a.input,'$.id'),json_extract(a.input,'$.task_id'))
                   OR EXISTS (
                     SELECT 1 FROM run_calls c JOIN runs r ON r.id=c.run_id WHERE c.approval_id=a.id
                       AND r.workspace_id=t.workspace_id AND (r.task_id=t.id OR r.id=t.parent_run_id))))
             {routine_guard}
             ORDER BY t.updated_at,t.id LIMIT ?4",
            open = crate::run::OPEN,
        ))?;
        q.query_map(params![ws, tx.now - AGE, tx.now - DAY, BATCH as i64], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?
    };
    for id in &ids {
        place(tx, ws, id, PlacementEvent::SetAside)?;
        tx.emit(NewEvent::new(ws, "tasks", "set_aside", id, json!({})))?;
    }
    Ok(ids.len())
}

#[test]
fn placement_transitions_are_sound() {
    assert!(chausar_kernel::machine::describe::<PlacementMachine>().audit().is_empty());
}

struct Sweep;
#[async_trait::async_trait]
impl JobHandler for Sweep {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let ws = job.workspace()?;
        job.k.db().write(|tx| {
            let w = base::workspace(tx, ws)?;
            let until = if !enabled(&w) {
                None
            } else if w.state == base::WorkspaceState::Active
                && !hold::is_held(tx, ws)?
                && sweep(tx, ws)? == BATCH
            {
                return Ok(Outcome::Again { at: tx.now });
            } else {
                Some(tx.now + DAY)
            };
            Ok(Outcome::Wait { key: wake_key(ws), until })
        })
    }
}

#[derive(Deserialize, Serialize, JsonSchema)]
struct SetAsideSetting {
    enabled: bool,
}

fn owner(c: &Ctx) -> Result<&str> {
    if c.actor != Actor::Owner {
        return Err(Error::new(Code::Denied, "Only the owner can manage set-aside tasks."));
    }
    c.workspace()
}

pub(super) fn register(s: &mut Setup) {
    s.machine::<PlacementMachine>();
    s.job(JOB, Sweep);
    s.ops.add(
        Op::read("tasks.set_aside_setting", "See automatic task set-aside settings").ui_only(),
        |c: Ctx, _: Empty| async move {
            let ws = owner(&c)?;
            c.read(|db| Ok(SetAsideSetting { enabled: enabled(&base::workspace(db, ws)?) }))
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "tasks.set_aside_configure", "Change automatic task set-aside settings")
            .ui_only(),
        |c: Ctx, i: SetAsideSetting| async move {
            let ws = owner(&c)?;
            c.write(|tx| {
                let w = base::workspace(tx, ws)?;
                if enabled(&w) != i.enabled {
                    tx.execute(
                        "UPDATE workspaces SET settings=json_set(settings,?,json(?)),updated_at=? WHERE id=?",
                        params![format!("$.{PREF}"), i.enabled.to_string(), tx.now, ws],
                    )?;
                    tx.emit(NewEvent::new(ws, "workspaces", "updated", ws, json!({})))?;
                    if i.enabled {
                        schedule(tx, ws)?;
                        tx.wake_jobs(&wake_key(ws))?;
                    }
                }
                Ok(i)
            })
        },
    );
    s.ops.add(
        Op::write("tasks.restore_set_aside", "Restore a task to the Work board").ui_only(),
        |c: Ctx, i: ById| async move {
            let ws = owner(&c)?;
            c.write(|tx| {
                in_workspace(tx, ws, &i.id)?;
                restore(tx, ws, &i.id)?;
                Ok(DONE)
            })
        },
    );
}
