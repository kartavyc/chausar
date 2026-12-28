//! What can be asked of the Work board, and the reminder for a task that is due.

use super::{Task, TaskEvent, TaskMachine, TaskState, create, delegate, get, in_workspace, load, update};
use crate::run;
use crate::run::waits::{self, kind};
use crate::types::*;
use chausar_kernel::{Actor, ById, Ctx, JobCtx, JobHandler, Ms, NewEvent, Op, Outcome, Result, Setup};
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct TaskCreate {
    pub title: String,
    /// Everything someone needs to know to do it well.
    pub brief: Option<String>,
    /// What is true when it is done.
    pub outcome: Option<String>,
    pub criteria: Vec<CriterionInput>,
    /// Id or name. Without one it waits on the board for someone to take it.
    pub agent_id: Option<String>,
    pub due_at: Option<Ms>,
    /// Tasks that must finish first. Their results are passed on.
    pub depends_on: Vec<String>,
    pub budget_micros: Option<u64>,
    pub budget: Option<Budget>,
    pub priority: Option<i64>,
    pub about: Option<About>,
    pub parent_id: Option<String>,
    pub origin: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_agent_update: Option<Ms>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct TasksList {
    pub state: Option<TaskState>,
    pub agent_id: Option<String>,
    pub parent_id: Option<String>,
    /// Only tasks about this record.
    pub about: Option<About>,
    /// Leave out finished, cancelled and archived ones.
    pub open: bool,
    pub limit: Option<u32>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct TaskUpdate {
    pub id: String,
    /// Only change the attempt and assignment that the person reviewed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected: Option<super::routing::TaskSnapshot>,
    pub title: Option<String>,
    pub brief: Option<String>,
    pub outcome: Option<String>,
    pub criteria: Option<Vec<CriterionInput>>,
    pub due_at: Option<Ms>,
    pub priority: Option<i64>,
    pub position: Option<i64>,
    pub depends_on: Option<Vec<String>>,
    /// Who should do it. An empty text takes it back.
    pub agent_id: Option<String>,
    /// Move it: start, finish, stick, cancel, reopen, fail or release.
    pub event: Option<TaskEvent>,
    pub result: Option<String>,
    pub problem: Option<String>,
    /// Added to what is there.
    pub evidence: Vec<Evidence>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct TaskDelegate {
    /// An existing task to give someone. Otherwise describe a new one.
    pub id: Option<String>,
    /// Teammate's name or id.
    pub agent: String,
    pub title: String,
    pub brief: Option<String>,
    pub outcome: Option<String>,
    pub criteria: Vec<CriterionInput>,
    pub due_at: Option<Ms>,
    pub depends_on: Vec<String>,
    pub budget: Option<Budget>,
    /// In a main chat, let a new task start now and keep running after your reply.
    /// No id or dependencies. The result stays in the chat's background tasks.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub background: bool,
}

#[derive(Deserialize)]
struct DueOf {
    id: String,
    at: Ms,
}
struct Due;
#[async_trait::async_trait]
impl JobHandler for Due {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let d: DueOf = job.payload()?;
        job.k.db().write(|tx| {
            let Ok(t) = get(tx, &d.id) else { return Ok(()) };
            if t.due_at != Some(d.at)
                || t.archived_at.is_some()
                || matches!(t.state, TaskState::Done | TaskState::Cancelled)
            {
                return Ok(());
            }
            tx.execute("UPDATE tasks SET overdue=1, updated_at=? WHERE id=?", params![tx.now, t.id])?;
            tx.emit(NewEvent::new(&t.workspace_id, "tasks", "overdue", &t.id, json!({ "title": t.title, "agent_id": t.agent_id })))?;
            if let Some(r) = &t.run_id {
                waits::tell(tx, r, kind::NEWS, None, "This task is now due. Finish the most useful part and answer, or say honestly what is missing.")?;
            }
            Ok(())
        })?;
        Outcome::done()
    }
}

pub(crate) fn register(s: &mut Setup) {
    super::archive::register(s);
    super::board::register(s);
    super::chat_follow_ups::register(s);
    super::chat_jobs::register(s);
    super::people::register(s);
    super::review::register(s);
    super::routing::register(s);
    super::scratchpad::register(s);
    super::set_aside::register(s);
    s.machine::<TaskMachine>();
    s.job("agents.task_due", Due);
    let o = &mut s.ops;
    o.add(
        Op::write("tasks.create", "Create a task").describe("Put a piece of work on the board. With an agent it starts by itself, after the tasks it depends on. To hand work to a teammate and hear back, use tasks.delegate."),
        |c: Ctx, i: TaskCreate| async move {
            let ws = c.workspace()?.to_string();
            crate::run::goal::validate(&c, &i.criteria.iter().cloned().map(Criterion::from).collect::<Vec<_>>())?;
            c.write(|tx| {
                // Work an agent creates for someone belongs to what it is doing, with its limits.
                let parent = match &c.actor {
                    Actor::Agent { run_id, .. } if i.agent_id.is_some() => Some(run::get(tx, run_id)?),
                    _ => None,
                };
                create(tx, &ws, &c.actor, i, parent.as_ref())
            })
        },
    );
    o.add(Op::read("tasks.get", "Look at a task"), |c: Ctx, i: ById| async move {
        let ws = c.workspace()?.to_string();
        c.read(|db| in_workspace(db, &ws, &i.id))
    });
    o.add(Op::read("tasks.list", "List tasks").describe("The Work board: what is to do, being done, stuck and finished."), |c: Ctx, i: TasksList| async move {
        let ws = c.workspace()?.to_string();
        c.read(|db| {
            let mut q = db.prepare_cached(&format!(
                "SELECT * FROM tasks t WHERE workspace_id=?1 AND (?2 IS NULL OR state=?2) AND (?3 IS NULL OR agent_id=?3) AND (?4 IS NULL OR parent_id=?4)
                 AND (?5=0 OR (state NOT IN ('done','cancelled') AND NOT {})) AND (?6 IS NULL OR (json_extract(about,'$.type')=?6 AND json_extract(about,'$.id')=?7))
                 ORDER BY priority DESC, position, created_at LIMIT ?8",
                super::set_aside::IS_ARCHIVED,
            ))?;
            let (kind, about) = i.about.map_or((None, None), |a| (Some(a.kind), Some(a.id)));
            let mut rows = q.query(params![ws, i.state.map(TaskState::as_str), i.agent_id, i.parent_id, i.open, kind, about, i.limit.unwrap_or(200).clamp(1, 1000)])?;
            let mut out: Vec<Task> = vec![];
            while let Some(r) = rows.next()? {
                out.push(load(db, r)?);
            }
            Ok(out)
        })
    });
    o.add(
        Op::write("tasks.update", "Change a task")
            .describe("Edit a task, add evidence, give it to someone, or move it with `event`."),
        |c: Ctx, i: TaskUpdate| async move {
            let ws = c.workspace()?.to_string();
            if let Some(list) = &i.criteria {
                crate::run::goal::validate(
                    &c,
                    &list.iter().cloned().map(Criterion::from).collect::<Vec<_>>(),
                )?;
            }
            c.write(|tx| update(tx, &ws, &c.actor, i))
        },
    );
    o.add(
        Op::write("tasks.delegate", "Give work to a teammate")
            .describe("Hand a piece of work to another agent, or give them an existing task by id. Use depends_on to put tasks in order. By default you hear back, so end your turn when there is nothing else to do. Set outcome or criteria to track a checked reply. For independent work requested from a main chat, use background: true with a new task and no dependencies. You can finish without waiting. The person can follow the result in Background tasks.")
            .facts_in(super::background::facts)
            .shows(super::background::show),
        |c: Ctx, i: TaskDelegate| async move {
            let ws = c.workspace()?.to_string();
            crate::run::goal::validate(&c, &i.criteria.iter().cloned().map(Criterion::from).collect::<Vec<_>>())?;
            if i.background {
                return c.write_with_approval_result("tasks.delegate", |tx| {
                    super::background::check(&c, tx, &i)?;
                    super::change::delegate_inner(tx, &ws, &c.actor, i, super::Launch::Background)
                });
            }
            c.write(|tx| {
                let new = i.id.is_none();
                let task = delegate(tx, &ws, &c.actor, i)?;
                if new && let Some(parent) = task.parent_run_id.as_deref() {
                    super::chat_follow_ups::offer(tx, &task, &run::in_workspace(tx, &ws, parent)?, c.approval())?;
                }
                Ok(task)
            })
        },
    );
}
