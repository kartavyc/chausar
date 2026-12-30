//! Rows of the journal and how they are read and written. No decisions here.

use crate::def::{Definition, Kind};
use crate::graph::Plan;
use crate::hands::{self, Hands};
use crate::machines::{RunState, StepState};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, Row, params};
use chausar_kernel::{Actor, Error, Ms, Reach, Result, Tx, db, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

/// One run of a workflow or routine.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "WorkflowRun")]
pub struct Run {
    pub id: String,
    pub workspace_id: String,
    pub workflow_id: Option<String>,
    pub routine_id: Option<String>,
    /// The version it is pinned to. Empty for a trial of unsaved changes.
    pub version: Option<u32>,
    #[serde(skip)]
    pub hash: String,
    pub title: String,
    pub state: RunState,
    pub mode: Mode,
    pub cause: Cause,
    pub trigger_node: Option<String>,
    /// What `{{ trigger }}` holds.
    pub input: Value,
    pub options: Options,
    /// The step that started this run, when it is a workflow inside another.
    pub parent_step_id: Option<String>,
    pub root_run_id: String,
    #[serde(skip)]
    pub depth: u32,
    /// Who else had a hand in it. Empty when all of it is the owner's.
    #[serde(default = "crate::hands::unknown")]
    pub hands: Hands,
    pub output: Option<Value>,
    pub error: Option<RunError>,
    pub started_at: Option<Ms>,
    pub finished_at: Option<Ms>,
    pub created_at: Ms,
    pub updated_at: Ms,
}
impl Run {
    /// Who is acting when a step of this run does something.
    pub fn actor(&self, step: &str, reach: Option<Reach>) -> Actor {
        let of = self.workflow_id.as_deref().or(self.routine_id.as_deref()).unwrap_or_default();
        actor(of, &self.id, step, reach)
    }
}
/// The one place where work of this crate gets its name and its limits. `reach` comes from
/// `hands::reach`, and is left out only when that says that everything is the owner's.
pub fn actor(workflow: &str, run: &str, step: &str, reach: Option<Reach>) -> Actor {
    Actor::Workflow { workflow_id: workflow.into(), run_id: run.into(), step: Some(step.into()), reach }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "WorkflowRunMode")]
pub enum Mode {
    Live,
    /// Looks things up for real, and shows what it would do instead of doing it.
    Dry,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "WorkflowRunCause")]
pub struct Cause {
    pub source: Source,
    /// `owner`, `agent:...`, `workflow:...` or `system:...`.
    pub by: String,
    /// The event, time or delivery behind it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "WorkflowRunSource")]
pub enum Source {
    Manual,
    Agent,
    Schedule,
    Webhook,
    Object,
    Message,
    Event,
    Workflow,
    Routine,
    Test,
}
/// Options for trials, partial runs and separate retry attempts.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
#[schemars(rename = "WorkflowRunOptions")]
pub struct Options {
    /// Stop after this step.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until_node: Option<String>,
    /// Start at this step, taking everything before it from `pins` or from `from_run`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_node: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_run: Option<String>,
    /// Use these results instead of running the steps: step id to output.
    #[serde(skip_serializing_if = "Map::is_empty")]
    pub pins: Map<String, Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub test_id: Option<String>,
    /// The failed run whose completed results this new attempt carries forward.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_of: Option<String>,
    /// The review that started this attempt, for a repeated confirmation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_review: Option<String>,
    /// The issue or pull request a signed delivery is about. Live runs of one workflow for the
    /// same item go one at a time, oldest first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    /// A signed delivery carrying a reference from a still unresolved write.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub github_receipt: Option<(String, u32)>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "WorkflowRunError")]
pub struct RunError {
    /// The step that failed, and its round when inside a loop.
    pub node_id: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub iter: String,
    #[serde(flatten)]
    pub error: Error,
}

/// One step in the journal.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "WorkflowStep")]
pub struct Step {
    pub id: String,
    pub run_id: String,
    pub node_id: String,
    /// Empty outside loops, else like `each_lead:3`, or `outer:1/inner:0`.
    pub iter: String,
    pub kind: Kind,
    pub state: StepState,
    pub attempt: u32,
    /// Counts every time it was put back to work, so a late timer or answer is recognised.
    #[serde(skip)]
    pub turn: u32,
    #[serde(skip)]
    pub job_id: Option<String>,
    pub input: Option<Value>,
    pub output: Option<Value>,
    /// The ways it left by.
    pub ports: Vec<String>,
    pub error: Option<Error>,
    pub wait: Option<Wait>,
    /// How far a loop has come.
    pub progress: Option<Progress>,
    /// In a dry run: what it would have done.
    pub preview: Option<Preview>,
    #[serde(skip)]
    pub resume: Option<Value>,
    /// Its result was given, not worked out.
    pub pinned: bool,
    /// Model cost in millionths of a US dollar.
    pub cost_micros: Option<i64>,
    pub started_at: Option<Ms>,
    pub finished_at: Option<Ms>,
    pub created_at: Ms,
    pub updated_at: Ms,
}
impl Step {
    /// How the step is named on receipts and requests.
    pub fn tag(&self) -> String {
        if self.iter.is_empty() { self.node_id.clone() } else { format!("{}@{}", self.node_id, self.iter) }
    }
}

/// The full address of one pass of this loop instance.
pub fn round_iter(each: &Step, n: u32) -> String {
    let mine = format!("{}:{n}", each.node_id);
    if each.iter.is_empty() { mine } else { format!("{}/{mine}", each.iter) }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "WorkflowWait")]
pub struct Wait {
    pub kind: WaitKind,
    /// `approval:...`, `connection:gmail`, `receipt:...`, `agent_run:...`.
    pub key: String,
    /// When it stops waiting by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Ms>,
    /// Read only. A provider-confirmed reset, never a workflow timer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_at: Option<Ms>,
    /// One sentence for the owner.
    #[serde(default)]
    pub because: String,
    /// What the agent at work is waiting for itself, when only the owner can put it right.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asks: Option<String>,
    /// What the waiting step needs to pick up again.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub data: Value,
}
impl Wait {
    pub fn new(kind: WaitKind, key: impl Into<String>, because: impl Into<String>) -> Wait {
        Wait {
            kind,
            key: key.into(),
            until: None,
            reset_at: None,
            because: because.into(),
            asks: None,
            data: Value::Null,
        }
    }
    pub fn until(mut self, t: Ms) -> Wait {
        self.until = Some(t);
        self
    }
    pub fn data(mut self, v: Value) -> Wait {
        self.data = v;
        self
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "WorkflowWaitKind")]
pub enum WaitKind {
    Time,
    Event,
    /// A question for a person.
    Person,
    /// The owner has to allow it.
    Approval,
    /// An app has to be connected or signed in again.
    Connection,
    /// Someone has to check whether an outside action happened.
    Receipt,
    /// Chausar stopped in the middle and cannot tell whether the step was done.
    Check,
    /// A pause before trying again.
    Retry,
    /// An agent is working on it.
    Agent,
    /// Another workflow is running.
    Workflow,
    /// The steps inside a loop are running.
    Loop,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "WorkflowLoopProgress")]
pub struct Progress {
    /// Rounds to do. For "until" loops, the most there can be.
    pub total: u32,
    pub started: u32,
    pub finished: u32,
    pub failed: u32,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "WorkflowPreview")]
pub struct Preview {
    pub tool: String,
    pub title: String,
    pub effect: chausar_kernel::Effect,
    /// What would have happened, in one sentence.
    pub summary: String,
}

fn opt(r: &Row, name: &str) -> chausar_kernel::rusqlite::Result<Option<Value>> {
    Ok(r.get::<_, Option<String>>(name)?.and_then(|s| serde_json::from_str(&s).ok()))
}
fn typed<T: serde::de::DeserializeOwned>(r: &Row, name: &str) -> chausar_kernel::rusqlite::Result<Option<T>> {
    Ok(opt(r, name)?.and_then(|v| serde_json::from_value(v).ok()))
}
pub fn load_run(r: &Row) -> chausar_kernel::rusqlite::Result<Run> {
    Ok(Run {
        id: r.get("id")?,
        workspace_id: r.get("workspace_id")?,
        workflow_id: r.get("workflow_id")?,
        routine_id: r.get("routine_id")?,
        version: r.get("version")?,
        hash: r.get("hash")?,
        title: r.get("title")?,
        state: db::enum_col(r, "state")?,
        mode: db::enum_col(r, "mode")?,
        cause: db::json_col(r, "cause")?,
        trigger_node: r.get("trigger_node")?,
        input: db::json_col(r, "input")?,
        options: db::json_col(r, "options")?,
        parent_step_id: r.get("parent_step_id")?,
        root_run_id: r.get("root_run_id")?,
        depth: r.get("depth")?,
        hands: hands::read(r.get("hands")?),
        output: opt(r, "output")?,
        error: typed(r, "error")?,
        started_at: r.get("started_at")?,
        finished_at: r.get("finished_at")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}
pub fn load_step(r: &Row) -> chausar_kernel::rusqlite::Result<Step> {
    Ok(Step {
        id: r.get("id")?,
        run_id: r.get("run_id")?,
        node_id: r.get("node_id")?,
        iter: r.get("iter")?,
        kind: db::enum_col(r, "kind")?,
        state: db::enum_col(r, "state")?,
        attempt: r.get("attempt")?,
        turn: r.get("turn")?,
        job_id: r.get("job_id")?,
        input: opt(r, "input")?,
        output: opt(r, "output")?,
        ports: db::json_col(r, "ports")?,
        error: typed(r, "error")?,
        wait: typed(r, "wait")?,
        progress: typed(r, "progress")?,
        preview: typed(r, "preview")?,
        resume: opt(r, "resume")?,
        pinned: r.get("pinned")?,
        cost_micros: r.get("cost_micros")?,
        started_at: r.get("started_at")?,
        finished_at: r.get("finished_at")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}
pub fn run(c: &Connection, id: &str) -> Result<Run> {
    c.prepare_cached("SELECT * FROM workflow_runs WHERE id=?")?
        .query_row([id], load_run)
        .optional()?
        .ok_or_else(|| Error::not_found("run", id))
}
pub fn step(c: &Connection, id: &str) -> Result<Step> {
    c.prepare_cached("SELECT * FROM workflow_steps WHERE id=?")?
        .query_row([id], load_step)
        .optional()?
        .ok_or_else(|| Error::not_found("step", id))
}
/// The receipt may arrive before its wait is recorded, or be settled before
/// the workflow has recorded the answer. A retry must not race either handoff.
pub fn receipt_pending(c: &Connection, run: &Run) -> Result<bool> {
    Ok(c.prepare_cached(
        "SELECT 1 FROM workflow_steps WHERE run_id=?1 AND workspace_id=?2 AND state='waiting' AND wait_kind='receipt'
         UNION ALL
         SELECT 1 FROM receipts WHERE run_id=?1 AND workspace_id=?2 AND state IN ('sending','uncertain')
         LIMIT 1",
    )?.exists(params![run.id, run.workspace_id])?)
}

pub fn steps(c: &Connection, run_id: &str) -> Result<Vec<Step>> {
    let mut q = c.prepare_cached("SELECT * FROM workflow_steps WHERE run_id=? ORDER BY created_at, rowid")?;
    Ok(q.query_map([run_id], load_step)?.collect::<chausar_kernel::rusqlite::Result<_>>()?)
}
/// Steps still ready, running or waiting in one round and everything nested in it.
pub fn open_steps(c: &Connection, run_id: &str, iter: &str) -> Result<Vec<Step>> {
    let mut q = c.prepare_cached(
        "SELECT * FROM workflow_steps WHERE run_id=?1 AND state IN ('ready','running','waiting') AND (?2='' OR iter=?2 OR substr(iter,1,length(?2)+1)=?2||'/')",
    )?;
    Ok(q.query_map([run_id, iter], load_step)?.collect::<chausar_kernel::rusqlite::Result<_>>()?)
}

/// The name of a definition: its content.
pub fn hash(def: &Definition) -> Result<String> {
    Ok(hex::encode(Sha256::digest(serde_json::to_string(def)?.as_bytes())))
}
/// Store a definition by its content and return its name.
pub fn keep(tx: &Tx, def: &Definition) -> Result<String> {
    if def.edges.iter().any(|e| e.data_type.is_some()) {
        let plan = Plan::new(def.clone());
        if let Some(issue) = crate::data_ports::issues(&plan).first() {
            return Err(issue.error());
        }
    }
    let body = serde_json::to_string(def)?;
    let hash = hash(def)?;
    tx.execute(
        "INSERT OR IGNORE INTO workflow_definitions(hash,body,created_at) VALUES(?,?,?)",
        params![hash, body, tx.now],
    )?;
    Ok(hash)
}
pub fn definition(c: &Connection, hash: &str) -> Result<Definition> {
    let body: String = c
        .query_row("SELECT body FROM workflow_definitions WHERE hash=?", [hash], |r| r.get(0))
        .optional()?
        .ok_or_else(|| Error::internal(format!("definition {hash} is gone")))?;
    Ok(serde_json::from_str(&body)?)
}
/// The worked-out structure of a stored definition. Named by content, so it can never be stale.
pub fn plan(c: &Connection, hash: &str) -> Result<Arc<Plan>> {
    static PLANS: LazyLock<Mutex<HashMap<String, Arc<Plan>>>> = LazyLock::new(Mutex::default);
    let lock = || PLANS.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(p) = lock().get(hash) {
        return Ok(p.clone());
    }
    let p = Arc::new(Plan::new(definition(c, hash)?));
    let mut all = lock();
    if all.len() >= 256 {
        all.clear();
    }
    all.insert(hash.into(), p.clone());
    Ok(p)
}

pub struct NewStep<'a> {
    pub node_id: &'a str,
    pub iter: &'a str,
    pub kind: Kind,
    pub inline: bool,
}
pub fn add_step(tx: &Tx, run: &Run, n: NewStep) -> Result<Step> {
    let id = new_id("wfs");
    tx.prepare_cached(
        "INSERT INTO workflow_steps(id,workspace_id,run_id,node_id,iter,kind,state,inline,attempt,turn,ports,pinned,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,'ready',?7,0,0,'[]',0,?8,?8)",
    )?
    .execute(params![id, run.workspace_id, run.id, n.node_id, n.iter, n.kind.as_str(), n.inline, tx.now])?;
    step(tx, &id)
}
/// Write back everything but the state, which only the machine may change.
pub fn put_step(tx: &Tx, s: &Step) -> Result<()> {
    let text = |v: &Option<Value>| v.as_ref().map(Value::to_string);
    let json = |v: Option<String>| v;
    tx.prepare_cached(
        "UPDATE workflow_steps SET attempt=?, turn=?, job_id=?, input=?, output=?, ports=?, error=?, wait=?, wait_key=?, wait_kind=?, wait_until=?, progress=?, preview=?, resume=?, pinned=?, cost_micros=?, started_at=?, finished_at=?, updated_at=? WHERE id=?",
    )?
    .execute(params![
        s.attempt,
        s.turn,
        s.job_id,
        text(&s.input),
        text(&s.output),
        serde_json::to_string(&s.ports)?,
        json(s.error.as_ref().map(serde_json::to_string).transpose()?),
        json(s.wait.as_ref().map(serde_json::to_string).transpose()?),
        s.wait.as_ref().map(|w| &w.key),
        s.wait.as_ref().map(|w| chausar_kernel::enum_str(&w.kind)).transpose()?,
        s.wait.as_ref().and_then(|w| w.until),
        json(s.progress.as_ref().map(serde_json::to_string).transpose()?),
        json(s.preview.as_ref().map(serde_json::to_string).transpose()?),
        text(&s.resume),
        s.pinned,
        s.cost_micros,
        s.started_at,
        s.finished_at,
        tx.now,
        s.id
    ])?;
    Ok(())
}
