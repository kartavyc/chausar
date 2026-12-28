//! Tasks: the Work board, and how agents hand each other work.
//!
//! A task is worked on in its own conversation. When it ends, waiting callers are told and tasks
//! that needed it start by themselves.

use crate::agent::{self, AgentState};
use crate::conversation::{self, ConversationKind};
use crate::hand::Hand;
use crate::mark::{self, inline, untrusted, word};
use crate::run::flow::{self, NewRun};
use crate::run::waits::{self, WaitKind, kind};
use crate::run::{self, Run, RunKind, RunState};
use crate::types::*;
use chausar_kernel::{Actor, Code, Error, Ms, NewEvent, NewJob, Result, Tx, enum_col, json_col, new_id};
use rusqlite::{Connection, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

mod archive;
mod background;
mod board;
mod change;
pub(crate) mod chat_follow_ups;
mod chat_jobs;
mod follow_ups;
mod handoff;
pub(crate) mod handoff_files;
mod ops;
mod people;
pub(crate) mod recovery;
pub(crate) mod review;
mod routing;
mod scratchpad;
pub(crate) mod set_aside;
pub use change::{delegate, delete, update};
pub(crate) use ops::register;
pub use ops::{TaskCreate, TaskDelegate, TaskUpdate, TasksList};

chausar_kernel::machine! {
    /// A piece of work on the board.
    TaskMachine: "task" on "tasks";
    states TaskState {
        Todo = "todo" ("Ready to start."),
        Waiting = "waiting" ("Waiting for other tasks to finish."),
        Working = "working" ("Someone is on it."),
        Stuck = "stuck" ("It needs you."),
        Done = "done" ("Finished."),
        Failed = "failed" ("It did not work out."),
        Cancelled = "cancelled" ("Not needed any more."),
    }
    events TaskEvent {
        Hold = "hold", Release = "release", Start = "start", Stick = "stick", Finish = "finish", Fail = "fail", Cancel = "cancel", Reopen = "reopen",
    }
    Todo: Hold => Waiting, Start => Working, Finish => Done, Cancel => Cancelled;
    Waiting: Release => Todo, Stick => Stuck, Finish => Done, Cancel => Cancelled;
    Working: Release => Todo, Stick => Stuck, Finish => Done, Fail => Failed, Cancel => Cancelled;
    Stuck: Start => Working, Release => Todo, Finish => Done, Fail => Failed, Cancel => Cancelled;
    Done: Reopen => Todo;
    Failed: Reopen => Todo, Cancel => Cancelled;
    Cancelled: Reopen => Todo;
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Task {
    pub id: String,
    pub workspace_id: String,
    /// The task this is part of.
    pub parent_id: Option<String>,
    /// The run that asked for it, when an agent did.
    pub parent_run_id: Option<String>,
    pub title: String,
    pub brief: String,
    pub outcome: Option<String>,
    pub criteria: Vec<Criterion>,
    pub agent_id: Option<String>,
    /// The latest run working on it.
    pub run_id: Option<String>,
    pub conversation_id: Option<String>,
    pub depends_on: Vec<String>,
    /// Prerequisites in this workspace that are not done yet.
    #[serde(default)]
    pub waiting_for: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub responsibility: Option<people::Responsibility>,
    pub due_at: Option<Ms>,
    pub overdue: bool,
    /// Larger is more urgent.
    pub priority: i64,
    pub position: i64,
    pub about: Option<About>,
    pub budget: Budget,
    pub attempts: u32,
    pub evidence: Vec<Evidence>,
    pub result: Option<String>,
    /// What is in the way, when it is stuck or failed.
    pub problem: Option<String>,
    /// The current attempt must be reviewed and continued from its original run.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub review_required: bool,
    pub state: TaskState,
    pub origin: String,
    pub created_at: Ms,
    pub ended_at: Option<Ms>,
    pub updated_at: Ms,
    /// When the task was set aside on the Work board.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_aside_at: Option<Ms>,
    /// When the owner archived it. It stays as it is until the owner restores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived_at: Option<Ms>,
    /// Everyone who wrote it, changed its words or set it going.
    #[serde(skip)]
    hand: Option<Hand>,
}
impl Task {
    pub(crate) fn is_attempt(&self, run: &Run) -> bool {
        self.run_id.as_ref() == Some(&run.id) && self.agent_id.as_ref() == Some(&run.agent_id)
    }

    fn hand(&self) -> Hand {
        self.hand.clone().unwrap_or_else(|| Hand { computer_blocked: true, ..Hand::owner() })
    }
    fn hand_with_requesters(&self, c: &Connection) -> Result<Hand> {
        let mut hand = self.hand();
        for run in [self.parent_run_id.as_deref(), self.run_id.as_deref()].into_iter().flatten() {
            hand.people = crate::hand::both(hand.people, &crate::access::of_run(c, run)?);
        }
        Ok(hand)
    }

    fn requesters_can_start(&self, tx: &Tx, agent: &str, people: &[String]) -> Result<bool> {
        if self.parent_run_id.is_some() {
            for device in people {
                if !tx.member_can_write(device, &self.workspace_id)? {
                    return Ok(false);
                }
            }
        }
        crate::access::may_give(tx, &self.workspace_id, people, agent)
    }
    /// Its title in a sentence of Chausar's.
    fn called(&self) -> String {
        inline("title of the task", &self.title)
    }
}
fn load(c: &Connection, r: &Row) -> Result<Task> {
    let id: String = r.get("id")?;
    let workspace_id: String = r.get("workspace_id")?;
    let run_id: Option<String> = r.get("run_id")?;
    let state = enum_col(r, "state")?;
    let placed = set_aside::off_board(c, &id)?;
    let since = |place: set_aside::Placement| placed.filter(|p| p.0 == place).map(|p| p.1);
    let review_required = recovery::required(c, &workspace_id, &id, run_id.as_deref())?;
    let mut q = c.prepare_cached(
        "SELECT l.needs_id, t.state FROM task_links l JOIN tasks t ON t.id=l.needs_id
         WHERE l.task_id=? AND t.workspace_id=? ORDER BY l.rowid",
    )?;
    let mut rows = q.query([&id, &workspace_id])?;
    let mut depends_on = Vec::new();
    let mut waiting_for = Vec::new();
    while let Some(row) = rows.next()? {
        let prerequisite: String = row.get(0)?;
        if row.get::<_, String>(1)? != TaskState::Done.as_str() {
            waiting_for.push(prerequisite.clone());
        }
        depends_on.push(prerequisite);
    }
    Ok(Task {
        depends_on,
        waiting_for,
        responsibility: people::load(c, &id)?,
        workspace_id,
        parent_id: r.get("parent_id")?,
        parent_run_id: r.get("parent_run_id")?,
        title: r.get("title")?,
        brief: r.get("brief")?,
        outcome: r.get("outcome")?,
        criteria: json_col(r, "criteria")?,
        agent_id: r.get("agent_id")?,
        run_id,
        conversation_id: r.get("conversation_id")?,
        due_at: r.get("due_at")?,
        overdue: r.get("overdue")?,
        priority: r.get("priority")?,
        position: r.get("position")?,
        about: r.get::<_, Option<String>>("about")?.and_then(|s| serde_json::from_str(&s).ok()),
        budget: json_col(r, "budget")?,
        attempts: r.get("attempts")?,
        evidence: json_col(r, "evidence")?,
        result: r.get("result")?,
        problem: match (review_required, state) {
            (true, TaskState::Working) => None,
            (true, _) => Some(recovery::problem().message),
            (false, _) => r.get("problem")?,
        },
        state,
        origin: r.get("origin")?,
        created_at: r.get("created_at")?,
        ended_at: r.get("ended_at")?,
        updated_at: r.get("updated_at")?,
        set_aside_at: since(set_aside::Placement::SetAside),
        archived_at: since(set_aside::Placement::Archived),
        hand: r.get::<_, Option<String>>("hand")?.map(|s| serde_json::from_str(&s)).transpose()?,
        review_required,
        id,
    })
}
pub fn get(c: &Connection, id: &str) -> Result<Task> {
    let mut q = c.prepare_cached("SELECT * FROM tasks WHERE id=?")?;
    let mut rows = q.query([id])?;
    match rows.next()? {
        Some(r) => load(c, r),
        None => Err(Error::not_found("task", id)),
    }
}
pub fn in_workspace(c: &Connection, ws: &str, id: &str) -> Result<Task> {
    let t = get(c, id)?;
    if t.workspace_id == ws { Ok(t) } else { Err(Error::not_found("task", id)) }
}

/// A live question belongs to one attempt, on the team the task still belongs to.
pub(crate) fn still_delegated(db: &Connection, id: &str, child: &Run, parent: &str) -> Result<bool> {
    let t = in_workspace(db, &child.workspace_id, id)?;
    Ok(t.is_attempt(child)
        && t.parent_run_id.as_deref() == Some(parent)
        && matches!(t.state, TaskState::Working | TaskState::Stuck)
        && routing::on_team(db, &t.workspace_id, t.about.as_ref(), t.agent_id.as_deref())?)
}

fn link(tx: &Tx, ws: &str, id: &str, needs: &[String]) -> Result<()> {
    tx.execute("DELETE FROM task_links WHERE task_id=?", [id])?;
    for n in needs {
        let needed = in_workspace(tx, ws, n)?;
        // Following the new need back must never reach this task.
        let circle: bool = tx.query_row(
            "WITH RECURSIVE up(id) AS (SELECT ?1 UNION SELECT l.needs_id FROM task_links l JOIN up ON l.task_id=up.id) SELECT EXISTS(SELECT 1 FROM up WHERE id=?2)",
            [n.as_str(), id],
            |r| r.get(0),
        )?;
        if circle {
            return Err(Error::invalid("Those tasks would wait for each other for ever.")
                .recovery("Remove one of the links."));
        }
        tx.execute("INSERT OR IGNORE INTO task_links(task_id,needs_id) VALUES(?,?)", [id, n])?;
        // A finished result can be used from the archive. Anything else would never finish there.
        if needed.archived_at.is_none() || needed.state != TaskState::Done {
            set_aside::restore(tx, ws, n)?;
        }
    }
    Ok(())
}
pub(crate) fn needs_met(c: &Connection, id: &str) -> Result<bool> {
    Ok(c.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM task_links l JOIN tasks t ON t.id=l.needs_id WHERE l.task_id=? AND t.state<>'done')",
        [id],
        |r| r.get(0),
    )?)
}

pub fn create(tx: &Tx, ws: &str, actor: &Actor, i: TaskCreate, parent_run: Option<&Run>) -> Result<Task> {
    create_inner(tx, ws, actor, i, parent_run, Launch::Ordinary)
}

#[derive(PartialEq, Eq)]
enum Launch {
    Ordinary,
    Background,
    Channel,
}

fn create_inner(
    tx: &Tx,
    ws: &str,
    actor: &Actor,
    i: TaskCreate,
    parent_run: Option<&Run>,
    launch: Launch,
) -> Result<Task> {
    if i.origin.as_deref() == Some("follow-up") {
        return Err(Error::invalid("Start a follow-up from the completed task."));
    }
    let title = brief(&needed(&i.title, "Give the task a title.")?, 140);
    if i.expected_agent_update.is_some() {
        routing::check(tx, ws, i.about.as_ref(), i.agent_id.as_deref(), i.expected_agent_update)?;
    }
    let mut hand = Hand::of(tx, actor)?;
    if launch == Launch::Background {
        // The worker can outlive the caller. Keep its tool ceiling on the task itself,
        // including when a different agent retries it later.
        let parent = parent_run.ok_or_else(routing::changed)?;
        let tools = agent::in_workspace(tx, ws, &parent.agent_id)?.profile.tools;
        if !crate::toolbox::unrestricted(&tools) {
            hand.tools = crate::only::narrow(hand.tools, Some(&tools));
        }
    }
    let agent_id = match i.agent_id.filter(|a| !a.trim().is_empty()) {
        Some(a) => Some(crate::access::find(tx, ws, &a, &hand.people())?.id),
        None => None,
    };
    routing::check(tx, ws, i.about.as_ref(), agent_id.as_deref(), None)?;
    if let Some(p) = &i.parent_id {
        in_workspace(tx, ws, p)?;
    }
    let budget =
        i.budget.unwrap_or_default().or(&Budget { cost_micros: i.budget_micros, ..Default::default() });
    let id = new_id("tsk");
    tx.execute(
        "INSERT INTO tasks(id,workspace_id,parent_id,parent_run_id,title,brief,outcome,criteria,agent_id,due_at,priority,position,about,budget,state,origin,hand,created_at,updated_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,(SELECT coalesce(max(position),0)+1 FROM tasks WHERE workspace_id=?2),?12,?13,'todo',?14,?15,?16,?16)",
        params![
            id, ws, i.parent_id, parent_run.map(|r| &r.id), title, i.brief.unwrap_or_default(), i.outcome.filter(|o| !o.trim().is_empty()),
            serde_json::to_string(&criteria(i.criteria))?, agent_id, i.due_at, i.priority.unwrap_or(0),
            i.about.map(|a| serde_json::to_string(&a)).transpose()?, serde_json::to_string(&budget)?,
            i.origin.unwrap_or_else(|| tx.actor().to_string()), serde_json::to_string(&hand)?, tx.now
        ],
    )?;
    tx.emit(NewEvent::new(ws, "tasks", "created", &id, json!({ "agent_id": agent_id, "title": title })))?;
    link(tx, ws, &id, &i.depends_on)?;
    remind(tx, ws, &id, i.due_at)?;
    if let Some(r) = parent_run.filter(|_| agent_id.is_some() && launch == Launch::Ordinary) {
        waits::on(tx, r, WaitKind::Task, &format!("task:{id}"), &title, None)?;
    }
    if !needs_met(tx, &id)? {
        tx.advance::<TaskMachine>(&id, TaskEvent::Hold, None)?;
    } else if launch != Launch::Channel && agent_id.is_some() {
        start(tx, &id)?;
    }
    get(tx, &id)
}

/// A channel assignment has a task of its own and answers on the shared timeline.
pub(crate) fn start_channel_root(tx: &Tx, ws: &str, mut run: NewRun) -> Result<String> {
    let task = create_inner(
        tx,
        ws,
        &run.actor,
        TaskCreate {
            title: run.title.clone(),
            agent_id: Some(run.agent_id.clone()),
            about: Some(About { kind: "conversation".into(), id: run.conversation_id.clone() }),
            origin: Some("channel-routing".into()),
            ..Default::default()
        },
        None,
        Launch::Channel,
    )?;
    run.task_id = Some(task.id.clone());
    let id = flow::start(tx, ws, run)?;
    tx.execute(
        "UPDATE tasks SET run_id=?, conversation_id=?, attempts=1 WHERE id=?",
        params![id, task.about.as_ref().map(|about| &about.id), task.id],
    )?;
    tx.advance::<TaskMachine>(&task.id, TaskEvent::Start, None)?;
    Ok(task.id)
}
fn remind(tx: &Tx, ws: &str, id: &str, due: Option<Ms>) -> Result<()> {
    // One already past is overdue from the start.
    if let Some(at) = due {
        tx.enqueue(
            NewJob::new(ws, "agents.task_due", json!({ "id": id, "at": at }))
                .at(at)
                .dedupe(format!("due:{id}:{at}")),
        )?;
    }
    Ok(())
}

/// Put an agent on a task, in a conversation of its own.
pub fn start(tx: &Tx, id: &str) -> Result<()> {
    start_attempt(tx, id, None)
}

fn start_attempt(tx: &Tx, id: &str, retry_parent: Option<&str>) -> Result<()> {
    let t = get(tx, id)?;
    recovery::before_retry(&t)?;
    let agent_id = t.agent_id.clone().ok_or_else(|| Error::invalid("Choose who should do it first."))?;
    let hand = t.hand_with_requesters(tx)?;
    if !t.requesters_can_start(tx, &agent_id, &hand.people())? {
        return Err(chausar_kernel::people::nothing_here());
    }
    routing::check(tx, &t.workspace_id, t.about.as_ref(), Some(&agent_id), None)?;
    set_aside::restore(tx, &t.workspace_id, id)?;
    // Changing who owns a stuck task does not waive its prerequisites.
    if !needs_met(tx, id)? {
        if t.state == TaskState::Todo {
            tx.advance::<TaskMachine>(id, TaskEvent::Hold, None)?;
            tx.execute("UPDATE tasks SET run_id=NULL WHERE id=?", [id])?;
        }
        return Ok(());
    }
    if t.state == TaskState::Stuck
        && let Some(previous) = &t.run_id
    {
        flow::stop(tx, previous, "The task was put back", false)?;
        recovery::before_retry(&get(tx, id)?)?;
    }
    if agent::get(tx, &agent_id)?.state == AgentState::Archived {
        return Err(Error::new(Code::NotAllowedNow, "That agent is archived.")
            .recovery("Give the task to someone else."));
    }
    // A different agent starts with a clean thread, even if someone added them to
    // the previous attempt's chat or returned the task to the board in between.
    let retry = t.run_id.as_deref().is_some_and(|id| {
        run::in_workspace(tx, &t.workspace_id, id)
            .is_ok_and(|r| r.agent_id == agent_id && r.task_id.as_deref() == Some(&t.id))
    });
    let conversation = match t
        .conversation_id
        .clone()
        .filter(|c| retry && conversation::get(tx, c).is_ok_and(|c| c.agent_ids.contains(&agent_id)))
    {
        Some(c) => c,
        None => conversation::insert(
            tx,
            &t.workspace_id,
            conversation::New {
                title: t.title.clone(),
                kind: ConversationKind::Work,
                agent_ids: std::slice::from_ref(&agent_id),
                about: Some(About { kind: "task".into(), id: t.id.clone() }),
                parent: None,
                origin: "task".into(),
            },
        )?,
    };
    let goal = (t.outcome.is_some() || !t.criteria.is_empty()).then(|| Goal {
        outcome: t.outcome.clone().unwrap_or_else(|| t.title.clone()),
        criteria: t.criteria.clone(),
    });
    let actor: Actor = match (&t.parent_run_id, &hand.by) {
        (Some(r), _) => Actor::Agent { agent_id: run::get(tx, r)?.agent_id, run_id: r.clone() },
        (None, Sender::Owner) => Actor::Owner,
        (None, _) => Actor::system("tasks"),
    };
    // Automatic retries still spend the original family's budget after the reply finishes.
    let parent = t
        .parent_run_id
        .clone()
        .filter(|r| retry_parent == Some(r.as_str()) || run::get(tx, r).is_ok_and(|r| r.state.is_open()));
    let again = if retry && t.attempts > 0 {
        format!(
            " This is attempt {}. What went wrong before:\n{}",
            t.attempts + 1,
            untrusted("the last attempt", t.problem.as_deref().unwrap_or("unknown"))
        )
    } else {
        String::new()
    };
    let mut n = NewRun::new(&conversation, &agent_id, RunKind::Task, &t.title, &actor).input(
        kind::NEWS,
        Some(t.id.clone()),
        match hand.by {
            Sender::Owner => format!("You have a task: {}.{again}", t.title),
            _ => {
                format!("You have a task, written by {}: {}.{again}", mark::name_of(tx, &hand.by), t.called())
            }
        },
    );
    (n.goal, n.budget, n.task_id, n.parent_run_id) = (goal, t.budget.clone(), Some(t.id.clone()), parent);
    n.hand = Some(hand);
    let run = flow::start(tx, &t.workspace_id, n)?;
    tx.execute("UPDATE tasks SET run_id=?, conversation_id=?, attempts=attempts+1, problem=NULL, ended_at=NULL WHERE id=?", params![run, conversation, id])?;
    tx.advance::<TaskMachine>(id, TaskEvent::Start, None)?;
    flow::next(tx, &conversation)
}

/// What the one doing it needs to know, beyond the goal.
pub fn for_agent(c: &Connection, id: &str) -> Result<Vec<String>> {
    let t = match get(c, id) {
        Ok(t) => t,
        Err(_) => return Ok(vec![]),
    };
    let mut out = vec![];
    if !t.brief.is_empty() {
        let by = t.hand().by;
        out.push(match by {
            Sender::Chausar => mark::said(c, &by, &t.brief),
            _ => mark::asked(c, &by, &t.brief)
                .map_or_else(|| t.brief.clone(), |s| format!("[From Chausar] {s}")),
        });
    }
    if let Some(a) = &t.about {
        out.push(format!("[From Chausar] It is about the {} with id {}.", word(&a.kind), word(&a.id)));
    }
    for n in &t.depends_on {
        let d = get(c, n)?;
        if let Some(r) = &d.result {
            out.push(format!(
                "[From Chausar] Result of {}, which came before this:\n{}",
                d.called(),
                untrusted("a teammate", &cut(r, 6000))
            ));
        }
    }
    if let Some(at) = t.due_at {
        let left = at - t.updated_at;
        out.push(if left > 0 {
            format!("[From Chausar] It is due in about {}.", span(left))
        } else {
            "[From Chausar] It is overdue.".into()
        });
    }
    Ok(out)
}
fn cut(t: &str, max: usize) -> String {
    if t.chars().count() <= max { t.into() } else { t.chars().take(max).collect::<String>() + " [cut]" }
}
fn span(ms: Ms) -> String {
    let m = ms / 60_000;
    match m {
        0..=119 => format!("{m} minutes"),
        120..=2879 => format!("{} hours", m / 60),
        _ => format!("{} days", m / 1440),
    }
}

pub fn run_started(tx: &Tx, run: &Run) -> Result<()> {
    let Some(id) = &run.task_id else { return Ok(()) };
    if get(tx, id).is_ok_and(|t| t.state == TaskState::Stuck && t.is_attempt(run)) {
        tx.advance::<TaskMachine>(id, TaskEvent::Start, None)?;
    }
    Ok(())
}
/// A run the owner told to continue, or that heard what it was waiting for.
pub fn run_resumed(tx: &Tx, run: &Run) -> Result<()> {
    // The previous attempt may still have a Retry button in another window.
    // It must not run after reassignment, closure, or a newer attempt.
    if let Some(id) = &run.task_id {
        let t = get(tx, id)?;
        if !t.is_attempt(run) || !matches!(t.state, TaskState::Working | TaskState::Stuck | TaskState::Failed)
        {
            return Err(routing::changed());
        }
        if t.archived_at.is_some() {
            return Err(archive::archived());
        }
        if matches!(run.state, RunState::Failed | RunState::OverBudget | RunState::Blocked) {
            routing::check(tx, &t.workspace_id, t.about.as_ref(), Some(&run.agent_id), None)?;
        }
        if t.state == TaskState::Failed {
            tx.advance::<TaskMachine>(id, TaskEvent::Reopen, None)?;
            tx.advance::<TaskMachine>(id, TaskEvent::Start, None)?;
            tx.execute("UPDATE tasks SET problem=NULL, ended_at=NULL WHERE id=?", [id])?;
        }
    }
    run_started(tx, run)
}
/// A run ended: so did its task, one way or another.
pub fn run_ended(tx: &Tx, run: &Run) -> Result<()> {
    let Some(t) = run.task_id.as_deref().and_then(|id| get(tx, id).ok()) else { return Ok(()) };
    if !t.is_attempt(run) || t.state != TaskState::Working {
        return Ok(());
    }
    let why = flow::why(run);
    if t.review_required && matches!(run.state, RunState::Failed | RunState::Blocked | RunState::OverBudget) {
        return recovery::paused(tx, &t, run);
    }
    let channel_root = run.kind == RunKind::Chat && t.origin == "channel-routing";
    match run.state {
        RunState::Done => {
            let proof: Vec<Evidence> = run
                .report
                .iter()
                .flat_map(|r| &r.findings)
                .map(|f| Evidence {
                    kind: "run".into(),
                    reference: Some(run.id.clone()),
                    text: format!("{}: {}", f.criterion, f.evidence),
                })
                .collect();
            finish(tx, &t, run.result.clone(), proof)?;
            chat_follow_ups::deliver(tx, &t, run)
        }
        RunState::Blocked | RunState::OverBudget => {
            tx.execute(
                "UPDATE tasks SET problem=?, result=coalesce(?,result) WHERE id=?",
                params![why, run.result, t.id],
            )?;
            tx.advance::<TaskMachine>(&t.id, TaskEvent::Stick, Some(&why))?;
            tell(
                tx,
                &t,
                kind::NEWS,
                &format!(
                    "{} is stuck:\n{}\nYou can help with tasks.update or agents.message, give it to someone else with tasks.delegate, or tell the owner.",
                    t.called(),
                    untrusted("a teammate", &why)
                ),
                false,
            )
        }
        RunState::Failed => {
            tx.execute("UPDATE tasks SET problem=? WHERE id=?", params![why, t.id])?;
            // One more try by itself for trouble that may have passed.
            if t.attempts < 2
                && !channel_root
                && routing::on_team(tx, &t.workspace_id, t.about.as_ref(), Some(&run.agent_id))?
                && run.error.as_ref().is_some_and(|e| e.code.is_transient() || e.code == Code::Internal)
                // At the family limit, record the failure instead of rolling it back on retry.
                && run.parent_run_id.as_deref().is_none_or(|id| {
                    run::get(tx, id).is_ok_and(|parent| flow::may_spawn(tx, &parent).is_ok())
                })
            {
                tx.advance::<TaskMachine>(&t.id, TaskEvent::Release, Some("Trying once more"))?;
                return start_attempt(tx, &t.id, run.parent_run_id.as_deref());
            }
            fail(tx, &t, &why)
        }
        RunState::Stopped => {
            if t.parent_run_id.is_some() || channel_root {
                tx.advance::<TaskMachine>(&t.id, TaskEvent::Cancel, Some("Stopped"))?;
                tx.execute("UPDATE tasks SET ended_at=? WHERE id=?", params![tx.now, t.id])?;
                tell(
                    tx,
                    &t,
                    kind::NEWS,
                    &format!("{} was stopped before it was finished.", t.called()),
                    true,
                )?;
                return unmeetable(tx, &t);
            }
            tx.advance::<TaskMachine>(&t.id, TaskEvent::Release, Some("Stopped"))?;
            Ok(())
        }
        _ => Ok(()),
    }
}
fn fail(tx: &Tx, t: &Task, why: &str) -> Result<()> {
    tx.execute("UPDATE tasks SET ended_at=?, problem=? WHERE id=?", params![tx.now, why, t.id])?;
    tx.advance::<TaskMachine>(&t.id, TaskEvent::Fail, Some(why))?;
    tell(
        tx,
        t,
        kind::NEWS,
        &format!(
            "{} failed:\n{}\nTry it again or give it to someone else with tasks.delegate and its id {}, do it yourself, or report honestly that it is missing.",
            t.called(),
            untrusted("a teammate", why),
            t.id
        ),
        true,
    )?;
    unmeetable(tx, t)
}
fn tell(tx: &Tx, t: &Task, input: &str, text: &str, over: bool) -> Result<()> {
    let key = format!("task:{}", t.id);
    if over {
        waits::met(tx, &key, input, text)?;
    } else if let Some(r) = &t.parent_run_id
        // Like completion, a problem should only wake a run waiting for this task.
        && waits::open(tx, r)?.iter().any(|w| w.kind == WaitKind::Task && w.key == key)
    {
        waits::tell(tx, r, input, Some(&key), text)?;
    }
    Ok(())
}
fn finish(tx: &Tx, t: &Task, result: Option<String>, proof: Vec<Evidence>) -> Result<()> {
    let mut all = t.evidence.clone();
    all.extend(proof);
    tx.execute(
        "UPDATE tasks SET result=coalesce(?,result), evidence=?, problem=NULL, ended_at=? WHERE id=?",
        params![result, serde_json::to_string(&all)?, tx.now, t.id],
    )?;
    tx.advance::<TaskMachine>(&t.id, TaskEvent::Finish, None)?;
    let t = get(tx, &t.id)?;
    let body = untrusted("a teammate", &cut(t.result.as_deref().unwrap_or("(no result given)"), 8000));
    tell(tx, &t, kind::TASK_DONE, &format!("{} is done. Result:\n{body}", t.called()), true)?;
    for d in dependents(tx, &t.id)? {
        // Finishing this never starts archived work. Restoring it notices what is done by then.
        if d.archived_at.is_none()
            && matches!(d.state, TaskState::Waiting | TaskState::Stuck)
            && d.run_id.is_none()
            && needs_met(tx, &d.id)?
        {
            if d.agent_id.is_some()
                && !routing::on_team(tx, &d.workspace_id, d.about.as_ref(), d.agent_id.as_deref())?
            {
                if d.state == TaskState::Waiting {
                    tx.advance::<TaskMachine>(&d.id, TaskEvent::Stick, None)?;
                }
                tx.execute(
                    "UPDATE tasks SET problem=? WHERE id=?",
                    params!["Choose an active agent in the original chat.", d.id],
                )?;
                continue;
            }
            if let Some(a) = &d.agent_id
                && !d.requesters_can_start(tx, a, &d.hand_with_requesters(tx)?.people())?
            {
                if d.state == TaskState::Waiting {
                    tx.advance::<TaskMachine>(&d.id, TaskEvent::Stick, None)?;
                }
                tx.execute(
                    "UPDATE tasks SET problem=? WHERE id=?",
                    params![crate::access::ACCESS_CHANGED, d.id],
                )?;
                continue;
            }
            tx.execute("UPDATE tasks SET problem=NULL WHERE id=?", [&d.id])?;
            tx.advance::<TaskMachine>(&d.id, TaskEvent::Release, Some("Everything it needed is done"))?;
            if d.agent_id.is_some() {
                start(tx, &d.id)?;
            }
        }
    }
    Ok(())
}
fn dependents(tx: &Tx, id: &str) -> Result<Vec<Task>> {
    let mut q = tx.prepare_cached("SELECT task_id FROM task_links WHERE needs_id=?")?;
    let ids: Vec<String> = q.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    ids.iter().map(|i| get(tx, i)).collect()
}
/// Tasks that needed this one cannot start. Say so instead of leaving them waiting for ever.
fn unmeetable(tx: &Tx, t: &Task) -> Result<()> {
    for d in dependents(tx, &t.id)?.into_iter().filter(|d| d.state == TaskState::Waiting) {
        let why = format!("It needs \"{}\", which did not finish.", t.title);
        tx.execute("UPDATE tasks SET problem=? WHERE id=?", params![why, d.id])?;
        tx.advance::<TaskMachine>(&d.id, TaskEvent::Stick, Some(&why))?;
        tell(tx, &d, kind::NEWS, &format!("{} cannot start. {}", d.called(), inline("why", &why)), true)?;
        unmeetable(tx, &d)?;
    }
    Ok(())
}
