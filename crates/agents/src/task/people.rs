//! The person accountable for following up, distinct from an agent doing work.
//! No authority to read, write or start an agent comes from this assignment.
use super::{
    Task, TaskCreate, TaskState, create, get, in_workspace,
    routing::{TaskSnapshot, changed},
};
use chausar_kernel::kernel::{TaskPeople, TaskPerson};
use chausar_kernel::{Actor, Ctx, Empty, Ms, NewEvent, Op, Result, Role, Setup, Tx};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Responsibility {
    pub person_key: Option<String>,
    pub revision: String,
}

pub(super) fn load(db: &Connection, id: &str) -> Result<Option<Responsibility>> {
    let mut q = db.prepare_cached("SELECT person_key,revision FROM task_people WHERE task_id=?")?;
    Ok(q.query_row([id], |r| Ok(Responsibility { person_key: r.get(0)?, revision: r.get(1)? })).optional()?)
}

#[derive(Deserialize, JsonSchema)]
struct ResponsiblePerson {
    key: String,
    name: String,
}

#[derive(Deserialize, JsonSchema)]
struct GiveTask {
    id: String,
    expected: TaskSnapshot,
    /// Clear only when explicitly requested.
    choice: ResponsibilityChange,
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
enum ResponsibilityChange {
    Assign { person: ResponsiblePerson },
    Clear,
}

#[derive(Deserialize, JsonSchema)]
struct NewPersonTask {
    task: TaskCreate,
    person: ResponsiblePerson,
}

fn roster(c: &Ctx, db: &Connection, ws: &str) -> Result<Vec<TaskPerson>> {
    match c.k.ext::<TaskPeople>() {
        Some(f) => f.0(db, ws, &c.actor),
        None => Ok(Vec::new()),
    }
}

pub(super) fn me(c: &Ctx, db: &Connection, ws: &str) -> Result<Option<String>> {
    Ok(roster(c, db, ws)?.into_iter().find(|p| p.mine).map(|p| p.key))
}

fn give(c: &Ctx, tx: &Tx, task: Task, to: Option<ResponsiblePerson>) -> Result<Task> {
    let ws = &task.workspace_id;
    if matches!(task.state, TaskState::Done | TaskState::Cancelled) {
        return Err(changed());
    }
    let team = roster(c, tx, ws)?;
    let who = team.iter().find(|p| p.mine).ok_or_else(changed)?;
    let current = task.responsibility.as_ref().and_then(|r| r.person_key.as_deref());
    let target = to
        .map(|r| team.iter().find(|p| p.key == r.key && p.name == r.name).ok_or_else(changed))
        .transpose()?;
    let next = target.map(|p| p.key.as_str());
    match &c.actor {
        Actor::Owner => {}
        Actor::Person { device_id, role: Role::Member }
            if tx.member_can_write(device_id, ws)?
                && (current == Some(who.key.as_str())
                    || current.is_none() && next == Some(who.key.as_str())) => {}
        _ => return Err(changed()),
    }
    if current == next {
        return Ok(task);
    }
    super::set_aside::restore(tx, ws, &task.id)?;
    // A revision is a comparison value, not a record id that other members
    // should be able to look up in the event log.
    let revision = uuid::Uuid::now_v7().simple().to_string();
    tx.execute(
        "INSERT INTO task_people(task_id,person_key,from_key,revision,assigned_at) VALUES(?,?,?,?,?)
         ON CONFLICT(task_id) DO UPDATE SET person_key=excluded.person_key,from_key=excluded.from_key,
            revision=excluded.revision,assigned_at=excluded.assigned_at",
        params![task.id, next, who.key, revision, tx.now],
    )?;
    tx.execute("UPDATE tasks SET updated_at=? WHERE id=?", params![tx.now, task.id])?;
    let event = if next.is_some() { "assigned_person" } else { "unassigned_person" };
    tx.emit(NewEvent::new(ws, "tasks", event, &task.id, json!({})))?;
    get(tx, &task.id)
}

#[derive(Serialize, JsonSchema)]
struct AssignmentAlert {
    revision: String,
    at: Ms,
}

pub(super) fn register(s: &mut Setup) {
    let ops = &mut s.ops;
    ops.add(
        Op::read("tasks.people", "Who can take responsibility for work here").ui_only(),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?;
            c.read(|db| roster(&c, db, ws))
        },
    );
    ops.add(
        Op::read("tasks.assigned", "New assignments for me").ui_only(),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?;
            c.read(|db| {
                let Some(key) = me(&c, db, ws)? else { return Ok(vec![]) };
                let mut q = db.prepare_cached(
                    "SELECT a.revision,a.assigned_at FROM task_people a JOIN tasks t ON t.id=a.task_id
                       WHERE a.person_key=? AND t.workspace_id=? AND a.person_key<>a.from_key
                       AND NOT EXISTS (SELECT 1 FROM task_set_aside p WHERE p.id=t.id AND p.state='archived')
                       AND t.state NOT IN ('done','cancelled') ORDER BY a.assigned_at DESC,a.revision DESC LIMIT 50"
                )?;
                let rows = q.query_map(params![key,ws], |r| {
                    Ok(AssignmentAlert {revision: r.get(0)?, at: r.get(1)?})
                })?;
                Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
            })
        },
    );
    ops.add(
        Op::write("tasks.assign_person", "Change who is responsible for a task").ui_only().for_team(),
        |c: Ctx, i: GiveTask| async move {
            let ws = c.workspace()?;
            c.write(|tx| {
                let task = in_workspace(tx, ws, &i.id)?;
                i.expected.check(&task)?;
                give(
                    &c,
                    tx,
                    task,
                    match i.choice {
                        ResponsibilityChange::Assign { person } => Some(person),
                        ResponsibilityChange::Clear => None,
                    },
                )
            })
        },
    );
    ops.add(
        Op::write("tasks.create_for_person", "Create a task with a person responsible").ui_only().for_team(),
        |c: Ctx, i: NewPersonTask| async move {
            let ws = c.workspace()?;
            crate::run::goal::validate(
                &c,
                &i.task.criteria.iter().cloned().map(crate::types::Criterion::from).collect::<Vec<_>>(),
            )?;
            c.write(|tx| {
                let task = create(tx, ws, &c.actor, i.task, None)?;
                give(&c, tx, task, Some(i.person))
            })
        },
    );
}
