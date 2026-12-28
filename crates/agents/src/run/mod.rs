//! Runs: an agent working on something until it is done, blocked, out of budget or stopped.
//!
//! The truth is the `runs` row and its machine. A job is only a kick: it hands the run to `drive`,
//! which reads the row to decide what to do, so a repeated kick is harmless. Turns have their own
//! limit instead of holding a job slot, so a workflow waiting for an agent can never starve it.
//! At start, `drive::recover` picks up everything that was in progress.

mod check_in;
mod codex;
pub(crate) mod delays;
mod deliverables;
mod desktop_question;
pub mod drive;
pub mod flow;
pub mod goal;
pub(crate) mod helpers;
pub mod live;
pub(crate) mod model_route;
mod native;
mod notices;
pub(crate) mod outside;
mod paid_media;
pub(crate) mod removed;
mod reopen;
mod review;
mod sign_in_notices;
pub use review::FinishReview;
mod routine_follow;
pub use routine_follow::{RoutineFollow, RoutineFollowed};
mod routine_wake;
pub(crate) use routine_wake::wait as wait_for_routine;
pub use routine_wake::{RoutineCard, RoutineCardStatus};
pub mod turn;
pub mod waits;
pub mod write;

pub use flow::{NewRun, next, resume_agent, stop_agent, stop_conversation};

use crate::hand::GoalBy;
use crate::plan::PlanGate;
use crate::types::*;
use chausar_kernel::{Actor, Autonomy, ById, Code, Ctx, Error, Ms, Op, Result, Setup, enum_col, json_col};
use chausar_providers::Choice;
use rusqlite::{Connection, OptionalExtension, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

chausar_kernel::machine! {
    /// One piece of work by one agent.
    RunMachine: "run" on "runs";
    states RunState {
        Queued = "queued" ("Waiting for its turn."),
        Working = "working" ("Working on it."),
        Waiting = "waiting" ("Waiting for an answer, a sign-in, a teammate or a time. It continues by itself."),
        Checking = "checking" ("Checking the result against what was asked."),
        Done = "done" final ("Finished."),
        Blocked = "blocked" ("It could not get further by itself. It says what is missing."),
        OverBudget = "over_budget" ("Stopped at the limit you set. Give it more to continue."),
        Failed = "failed" ("Stopped by an error. It can be tried again."),
        Stopped = "stopped" final ("Stopped on request."),
    }
    events RunEvent {
        Start = "start", Wait = "wait", Resume = "resume", Check = "check", SendBack = "send_back", Finish = "finish",
        Block = "block", Exhaust = "exhaust", Fail = "fail", Retry = "retry", Stop = "stop",
    }
    Queued: Start => Working, Fail => Failed, Stop => Stopped;
    Working: Wait => Waiting, Check => Checking, Finish => Done, Block => Blocked, Exhaust => OverBudget, Fail => Failed, Stop => Stopped;
    Waiting: Resume => Working, Fail => Failed, Stop => Stopped;
    Checking: SendBack => Working, Finish => Done, Block => Blocked, Exhaust => OverBudget, Fail => Failed, Stop => Stopped;
    Blocked: Resume => Working, Stop => Stopped;
    OverBudget: Retry => Queued, Stop => Stopped;
    Failed: Retry => Queued, Stop => Stopped;
}
impl RunState {
    /// Still has the floor in its conversation.
    pub fn is_open(self) -> bool {
        matches!(
            self,
            RunState::Queued | RunState::Working | RunState::Checking | RunState::Waiting | RunState::Blocked
        )
    }
}
pub const OPEN: &str = "('queued','working','checking','waiting','blocked')";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RunKind {
    /// Answering someone in a conversation.
    Chat,
    /// Working on a task.
    Task,
    /// One piece of thinking for another part of Chausar.
    Ask,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Wait {
    pub id: String,
    pub kind: waits::WaitKind,
    /// What it is waiting for, in words.
    pub title: String,
    /// The approval, task, connector or question.
    pub key: String,
    /// Gives up or continues at this time.
    pub until: Option<Ms>,
    pub created_at: Ms,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Run {
    pub id: String,
    pub workspace_id: String,
    pub conversation_id: String,
    pub agent_id: String,
    /// The run that asked for this one.
    pub parent_run_id: Option<String>,
    pub root_run_id: String,
    pub task_id: Option<String>,
    pub depth: u32,
    pub kind: RunKind,
    pub title: String,
    pub state: RunState,
    pub goal: Option<Goal>,
    /// Result of checking the goal.
    pub report: Option<Report>,
    pub plan: Vec<PlanStep>,
    /// An optional local warning on runs.get. Never changes completion, goals or permissions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finish_review: Option<FinishReview>,
    /// Where its plan stands, when nothing may change before the owner's yes to it (`plan`).
    pub plan_gate: Option<PlanGate>,
    pub turn: u32,
    /// Times the result was checked against the goal.
    pub checks: u32,
    pub budget: Budget,
    pub used: Used,
    /// What it was asked to run on. `tried` lists providers that failed on the way.
    pub choice: Choice,
    #[serde(skip)]
    pub(crate) backups: Option<Vec<Choice>>,
    #[serde(skip)]
    pub(crate) agent_choice: Option<Choice>,
    #[serde(skip)]
    pub(crate) check_in: Option<check_in::Mode>,
    #[serde(skip)]
    pub(crate) limited: Option<String>,
    #[serde(skip)]
    pub(crate) reopen: Option<String>,
    pub tried: Vec<String>,
    /// The tightest autonomy of everyone who passed this work along.
    pub autonomy: Autonomy,
    /// The only tools it may use, of those its agent has. Left out: all of them. Empty: none.
    pub tools: Option<Vec<String>>,
    pub waiting: Vec<Wait>,
    pub output_schema: Option<Value>,
    pub result: Option<String>,
    pub data: Option<Value>,
    /// What the agent says is in its way.
    pub stuck: Option<String>,
    pub error: Option<Error>,
    pub actor: Actor,
    #[serde(skip)]
    pub(crate) side_approval: Option<String>,
    #[serde(skip)]
    pub(crate) desktop_question: Option<String>,
    pub created_at: Ms,
    pub started_at: Option<Ms>,
    pub ended_at: Option<Ms>,
    pub updated_at: Ms,
    #[serde(skip)]
    pub(crate) goal_by: GoalBy,
    #[serde(skip)]
    pub(crate) computer_blocked: bool,
    #[serde(skip)]
    pub(crate) turn_open: bool,
    #[serde(skip)]
    pub(crate) resumes: u32,
    #[serde(skip)]
    pub(crate) failures: u32,
}

/// Whether this turn is still the run's. Once it was stopped, or cut off because someone was
/// forgotten, nothing it still brings is let in: not its words, its results or its session.
pub fn holds(c: &Connection, run: &str, turn: u32) -> Result<bool> {
    Ok(c.query_row(
        "SELECT EXISTS(SELECT 1 FROM runs WHERE id=? AND turn=? AND turn_open=1 AND state='working')",
        params![run, turn],
        |r| r.get(0),
    )?)
}

fn opt<T: DeserializeOwned>(r: &Row, name: &str) -> rusqlite::Result<Option<T>> {
    Ok(r.get::<_, Option<String>>(name)?.and_then(|s| serde_json::from_str(&s).ok()))
}
/// Unlike other columns, one that cannot be read does not count as missing: that would lift the limit.
fn limit(r: &Row) -> rusqlite::Result<Option<Vec<String>>> {
    Ok(r.get::<_, Option<String>>("tools")?.map(|s| serde_json::from_str(&s).unwrap_or_default()))
}
fn load(r: &Row) -> rusqlite::Result<Run> {
    let saved: check_in::Saved = json_col(r, "choice")?;
    let kind = enum_col(r, "kind")?;
    Ok(Run {
        id: r.get("id")?,
        workspace_id: r.get("workspace_id")?,
        conversation_id: r.get("conversation_id")?,
        agent_id: r.get("agent_id")?,
        parent_run_id: r.get("parent_run_id")?,
        root_run_id: r.get("root_run_id")?,
        task_id: r.get("task_id")?,
        depth: r.get("depth")?,
        kind,
        title: r.get("title")?,
        state: enum_col(r, "state")?,
        goal: opt(r, "goal")?,
        report: opt(r, "report")?,
        plan: json_col(r, "plan")?,
        finish_review: None,
        plan_gate: None, // worked out in `told`
        turn: r.get("turn")?,
        checks: r.get("checks")?,
        budget: json_col(r, "budget")?,
        used: json_col(r, "used")?,
        choice: saved.choice,
        backups: saved.backups,
        agent_choice: saved.agent_choice,
        check_in: saved.check_in,
        limited: saved.limited,
        reopen: saved.reopen,
        tried: json_col(r, "tried")?,
        autonomy: enum_col(r, "autonomy")?,
        tools: limit(r)?,
        waiting: vec![],
        output_schema: opt(r, "output_schema")?,
        result: r.get("result")?,
        data: opt(r, "data")?,
        stuck: r.get("stuck")?,
        error: opt(r, "error")?,
        actor: json_col(r, "actor")?,
        side_approval: crate::side_work::approval_key(kind, r.get("key")?),
        desktop_question: r
            .get::<_, Option<String>>("key")?
            .filter(|key| kind == RunKind::Ask && chausar_server::desktop_questions::reserved_key(key)),
        created_at: r.get("created_at")?,
        started_at: r.get("started_at")?,
        ended_at: r.get("ended_at")?,
        updated_at: r.get("updated_at")?,
        goal_by: opt(r, "goal_by")?.unwrap_or_default(),
        computer_blocked: r.get("computer_blocked")?,
        turn_open: r.get("turn_open")?,
        resumes: r.get("resumes")?,
        failures: r.get("failures")?,
    })
}
/// What is worked out, not kept in the row.
fn told(c: &Connection, run: &mut Run) -> Result<()> {
    run.waiting = waits::open(c, &run.id)?;
    run.plan_gate = crate::plan::stands(c, run)?;
    Ok(())
}
pub fn get(c: &Connection, id: &str) -> Result<Run> {
    let mut run = c
        .prepare_cached("SELECT * FROM runs WHERE id=?")?
        .query_row([id], load)
        .optional()?
        .ok_or_else(|| Error::not_found("run", id))?;
    told(c, &mut run)?;
    Ok(run)
}
pub fn in_workspace(c: &Connection, ws: &str, id: &str) -> Result<Run> {
    let r = get(c, id)?;
    if r.workspace_id == ws { Ok(r) } else { Err(Error::not_found("run", id)) }
}
pub(crate) fn many(c: &Connection, filter: &str, p: impl rusqlite::Params) -> Result<Vec<Run>> {
    let mut q = c.prepare_cached(&format!("SELECT * FROM runs WHERE {filter}"))?;
    let mut out = q.query_map(p, load)?.collect::<rusqlite::Result<Vec<_>>>()?;
    for r in &mut out {
        told(c, r)?;
    }
    Ok(out)
}
/// The run an agent is calling from.
pub fn current(c: &Ctx) -> Result<Run> {
    match &c.actor {
        Actor::Agent { run_id, .. } => c.read(|db| get(db, run_id)),
        _ => Err(Error::invalid("Only an agent that is working can do this.")),
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct RunsList {
    pub conversation_id: Option<String>,
    pub agent_id: Option<String>,
    pub task_id: Option<String>,
    pub parent_run_id: Option<String>,
    pub state: Option<RunState>,
    /// Only runs still in progress or waiting.
    pub open: bool,
    /// Continue after this run in newest-first order, including timestamp ties.
    pub before_id: Option<String>,
    pub limit: Option<u32>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct RunsStop {
    /// One run and everything it started.
    pub id: Option<String>,
    /// Everything in a conversation.
    pub conversation_id: Option<String>,
    /// When stopping a whole chat or workspace, require this exact set of active runs.
    pub expected_run_ids: Option<Vec<String>>,
    /// Everything one agent is doing.
    pub agent_id: Option<String>,
    /// Everything in this workspace.
    pub all: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RunsStopped {
    pub stopped: u32,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RunSteer {
    pub id: String,
    pub text: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RunResume {
    pub id: String,
    /// Anything it should know before it continues.
    #[serde(default)]
    pub note: Option<String>,
    /// New limits. They replace the old ones where given.
    #[serde(default)]
    pub budget: Option<Budget>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct RunGoal {
    /// Leave out when an agent sets it for its own run.
    pub id: Option<String>,
    pub outcome: String,
    pub criteria: Vec<CriterionInput>,
}
/// One tool call in a run.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RunCall {
    pub id: String,
    pub run_id: String,
    pub turn: u32,
    pub name: String,
    pub title: String,
    pub effect: chausar_kernel::Effect,
    pub state: crate::toolbox::CallState,
    pub input: Value,
    pub output: Option<Value>,
    pub approval_id: Option<String>,
    pub created_at: Ms,
    pub updated_at: Ms,
}

pub(crate) fn register(s: &mut Setup) {
    s.provide(std::sync::Arc::new(chausar_kernel::check_in::ValidateCheckIn(check_in::validate)));
    s.machine::<RunMachine>();
    s.machine::<waits::WaitMachine>();
    s.provide(std::sync::Arc::new(chausar_kernel::kernel::AgentWaits(delays::current)));
    waits::register(s);
    outside::register(s);
    helpers::register(s);
    routine_wake::register(s);
    routine_follow::register(s);
    notices::register(s);
    paid_media::register(s);
    s.job("agents.run", drive::Kick);
    s.provide(std::sync::Arc::new(live::Live::default()));
    s.ops.export::<live::DeltaSignal>();
    s.ops.export::<live::PartSignal>();
    s.ops.export::<live::RunSignal>();
    let o = &mut s.ops;
    o.add(
        Op::read("runs.get", "Look at one run").describe("One piece of work: its state, what it is waiting for, what it used, and whether its goal was met."),
        |c: Ctx, i: ById| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| {
                let mut run = in_workspace(db, &ws, &i.id)?;
                if matches!(c.actor, Actor::Owner | Actor::Person { .. }) && run.state == RunState::Done && run.kind == RunKind::Chat {
                    run.finish_review = review::check(db, &ws, &i.id)?;
                }
                Ok(run)
            })
        },
    );
    o.add(
        Op::read("runs.list", "List what agents are doing")
            .describe("What agents are doing or did, newest first."),
        |c: Ctx, i: RunsList| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| {
                let at = match i.before_id.as_deref() {
                    None => None,
                    Some(id) => Some(
                        db.query_row(
                            "SELECT created_at FROM runs WHERE workspace_id=? AND id=?",
                            params![ws, id],
                            |r| r.get::<_, Ms>(0),
                        )
                        .optional()?
                        .ok_or_else(|| Error::not_found("run", id))?,
                    ),
                };
                let mut q = db.prepare_cached(&format!(
                    "SELECT * FROM runs WHERE workspace_id=?1 AND (?2 IS NULL OR conversation_id=?2)
                 AND (?3 IS NULL OR agent_id=?3) AND (?4 IS NULL OR task_id=?4)
                 AND (?5 IS NULL OR parent_run_id=?5) AND (?6 IS NULL OR state=?6)
                 AND (?7=0 OR state IN {OPEN}) AND (?8 IS NULL OR (created_at,id)<(?8,?9))
                 ORDER BY created_at DESC,id DESC"
                ))?;
                let mut rows = q.query(params![
                    ws,
                    i.conversation_id,
                    i.agent_id,
                    i.task_id,
                    i.parent_run_id,
                    i.state.map(RunState::as_str),
                    i.open,
                    at,
                    i.before_id
                ])?;
                let limit = i.limit.unwrap_or(100).clamp(1, 500) as usize;
                let mut runs = Vec::new();
                while let Some(row) = rows.next()? {
                    let chat: String = row.get("conversation_id")?;
                    if c.k.reader_can_see(db, &c.actor, &chat)? {
                        let mut run = load(row)?;
                        told(db, &mut run)?;
                        runs.push(run);
                        if runs.len() == limit {
                            break;
                        }
                    }
                }
                Ok(runs)
            })
        },
    );
    o.add(
        Op::read("runs.calls", "What a run did")
            .describe("Every tool a run used, oldest first, with inputs and results."),
        |c: Ctx, i: ById| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| {
                in_workspace(db, &ws, &i.id)?;
                crate::toolbox::calls(db, &i.id)
            })
        },
    );
    o.add(
        Op::write("runs.stop", "Stop work").describe("Stop a run and everything it started, everything in a conversation, everything an agent is doing, or all of it."),
        |c: Ctx, i: RunsStop| async move {
            let ws = c.workspace()?.to_string();
            let stopped = c.write(|tx| {
                let open = |f: &str, v: &str| many(tx, &format!("workspace_id=?1 AND {f}=?2 AND state IN {OPEN}"), params![ws, v]);
                let runs = if let Some(id) = &i.id {
                    vec![in_workspace(tx, &ws, id)?]
                } else if let Some(id) = &i.conversation_id {
                    open("conversation_id", id)?
                } else if let Some(id) = &i.agent_id {
                    open("agent_id", id)?
                } else if i.all {
                    open("workspace_id", &ws)?
                } else {
                    return Err(Error::invalid("Say what to stop."));
                };
                let runs = for_reader(&c, tx, runs)?;
                // A delayed Stop must never catch the next reply. Compare before stopping
                // any group member, while the transaction still owns the floor.
                if let Some(mut expected) = i.expected_run_ids {
                    let mut active = runs.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
                    expected.sort();
                    active.sort();
                    if i.all && i.id.is_none() && i.agent_id.is_none() && i.conversation_id.is_none() {
                        if active != expected {
                            return Err(Error::conflict("The active work changed. Review what is running before stopping."));
                        }
                    } else if i.conversation_id.is_none() || i.id.is_some() || i.agent_id.is_some() || i.all || active != expected {
                        return Err(Error::conflict("The work in this chat changed. Check the latest reply before stopping."));
                    }
                }
                flow::stop_all(tx, runs, "Stopped by you", true)
            })?;
            for r in &stopped {
                live::signal(&c.k, r, None);
            }
            Ok(RunsStopped { stopped: stopped.len() as u32 })
        },
    );
    o.add(
        Op::write("runs.steer", "Tell a working agent something")
            .describe("Add information or a correction to work in progress without stopping it."),
        |c: Ctx, i: RunSteer| async move {
            let ws = c.workspace()?.to_string();
            let run = c.read(|db| in_workspace(db, &ws, &i.id))?;
            if !run.state.is_open() {
                return Err(Error::new(Code::NotAllowedNow, "That work has already ended.")
                    .recovery("Send a message instead."));
            }
            let sent = crate::queue::send_to(
                &c,
                crate::queue::MessageSend {
                    conversation_id: run.conversation_id,
                    text: i.text,
                    mode: Some(crate::queue::SendMode::Steer),
                    to: vec![run.agent_id],
                    ..Default::default()
                },
                Some(&run.id),
            )
            .await?;
            Ok(sent)
        },
    );
    o.add(
        Op::write("runs.resume", "Continue stopped work")
            .describe(
                "Continue a run that is blocked, failed or over its limit, with a note or a bigger budget.",
            )
            .ui_only()
            .for_team(),
        |c: Ctx, i: RunResume| async move {
            let ws = c.workspace()?.to_string();
            if i.budget.is_some() && matches!(c.actor, Actor::Person { .. }) {
                return Err(Error::new(Code::Denied, "Only the owner can change what this work may use.")
                    .recovery("Continue it without new limits, or ask the owner."));
            }
            let run = c.write(|tx| {
                // A failed ask released its place. Continuing a waiting or
                // blocked one keeps the place it already holds.
                let before = in_workspace(tx, &ws, &i.id)?;
                crate::task::recovery::review_resume(tx, &before, &c.actor, i.note.as_deref())?;
                if before.kind == RunKind::Ask
                    && matches!(before.state, RunState::Failed | RunState::OverBudget)
                {
                    crate::ask::incoming::admit(&c.k, tx, &ws, &before.agent_id, &before.actor)?;
                }
                flow::resume(tx, &ws, &c, i)
            })?;
            live::signal(&c.k, &run, None);
            Ok(run)
        },
    );
    o.add(
        Op::write("runs.goal", "Set what this work must achieve")
            .describe("Write down the outcome and how anyone can tell it worked, before starting real work. The result is checked against it by someone else, so make each criterion something that can be seen. Once set, you can add criteria but not weaken them."),
        |c: Ctx, i: RunGoal| async move { goal::set(&c, i) },
    );
}

pub(crate) fn for_reader(c: &Ctx, db: &Connection, runs: Vec<Run>) -> Result<Vec<Run>> {
    let mut visible = Vec::with_capacity(runs.len());
    for run in runs {
        if c.k.reader_can_see(db, &c.actor, &run.conversation_id)? {
            visible.push(run);
        }
    }
    Ok(visible)
}
