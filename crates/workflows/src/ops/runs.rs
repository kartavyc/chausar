//! Starting runs, looking at them, and answering what they ask.

use super::agent_waits::AgentWork;
use super::library::pick;
use crate::def::{Choice, Definition, Field, Kind};
use crate::engine::flow::{Answer, Signal};
use crate::engine::origin::{self, WorkflowStartHost, WorkflowStartRoute};
use crate::engine::store::{self, Cause, Mode, Options, Run, RunError, Source, Step, Wait, WaitKind};
use crate::engine::{jobs, start};
use crate::graph::Plan;
use crate::hands::{self, Part, is_owner};
use crate::library;
use crate::machines::{RoutineState, RunMachine, RunState, StepMachine, StepState, WorkflowState};
use crate::validate::{Catalog, Severity, validate};
use chausar_kernel::rusqlite::{self, Connection, OptionalExtension, Row, params};
use chausar_kernel::{
    Actor, ById, Code, Ctx, Effect, Error, Facts, Ms, Op, Receipt, Result, Setup, db, enum_str, external,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct WorkflowStart {
    pub id: Option<String>,
    /// For the Run dialog. Check that the selected definition still matches when the run starts.
    pub expected_hash: Option<String>,
    /// Values for the start form, or whatever the chosen start would bring.
    pub input: Map<String, Value>,
    /// The live version unless set. Versions that are not live can be tried with `dry_run`.
    pub version: Option<u32>,
    /// Try changes that are not saved yet.
    pub definition: Option<Definition>,
    /// Pretend this start went off. The manual one unless set.
    pub trigger_node: Option<String>,
    /// Look things up for real, and show what would be sent or changed instead of doing it.
    pub dry_run: bool,
    /// Stop after this step.
    pub until_node: Option<String>,
    /// Begin at this step with results from `from_run` or `pins`.
    pub from_node: Option<String>,
    pub from_run: Option<String>,
    /// Use these results instead of running the steps: step id to output.
    pub pins: Map<String, Value>,
    /// Same key, same run: repeating the call never starts a second one.
    pub key: Option<String>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct WorkflowRunsQuery {
    pub workflow_id: Option<String>,
    pub routine_id: Option<String>,
    pub states: Vec<RunState>,
    /// Include trials.
    pub trials: bool,
    /// Include up to ten recent schedule skips for one workflow on its first unfiltered page.
    pub include_skips: bool,
    /// For the next page: `next` from the last one.
    pub before: Option<Ms>,
    /// Continue after this run instead of using before, including timestamp ties.
    pub before_id: Option<String>,
    pub limit: Option<u32>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowRunsPage {
    pub runs: Vec<RunRow>,
    pub next: Option<Ms>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<ScheduleSkip>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ScheduleSkip {
    pub at: Ms,
    pub reason: ScheduleSkipReason,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleSkipReason {
    Busy,
    Late,
    RateLimit,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "WorkflowRunRow")]
pub struct RunRow {
    pub id: String,
    pub workflow_id: Option<String>,
    pub routine_id: Option<String>,
    pub title: String,
    pub version: Option<u32>,
    pub state: RunState,
    pub mode: Mode,
    pub cause: Cause,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_on: Option<WorkflowStartHost>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<WorkflowStartRoute>,
    pub error: Option<RunError>,
    /// What it is waiting for, most urgent first.
    pub waits: Vec<RunWait>,
    /// Model cost in millionths of a US dollar.
    pub cost_micros: i64,
    pub started_at: Option<Ms>,
    pub finished_at: Option<Ms>,
    pub created_at: Ms,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "WorkflowRunWait")]
pub struct RunWait {
    pub step_id: String,
    pub node_id: String,
    pub kind: WaitKind,
    pub key: String,
    pub because: String,
    /// What the agent at work needs from the owner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asks: Option<String>,
    pub until: Option<Ms>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_at: Option<Ms>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowRunGet {
    pub id: String,
    /// Which rounds of loops to show, such as `each_lead:3`. Otherwise the one that failed, or the
    /// latest.
    #[serde(default)]
    pub iter: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowRunView {
    #[serde(flatten)]
    pub run: Run,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_on: Option<WorkflowStartHost>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<WorkflowStartRoute>,
    /// The original routine occurrence, including on a child workflow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routine_log: Option<crate::routines::Log>,
    pub definition: Definition,
    /// One row per step outside loops, and one per step of each loop round in `rounds`.
    pub steps: Vec<StepView>,
    /// The round shown for each loop: the loop's step id in this run to its number.
    pub rounds: Map<String, Value>,
    /// What it did outside, with the `step` that did it.
    pub receipts: Vec<Receipt>,
    /// Runs it started.
    pub children: Vec<RunRow>,
    pub waits: Vec<RunWait>,
    pub cost_micros: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "WorkflowStepView")]
pub struct StepView {
    #[serde(flatten)]
    pub step: Step,
    /// How this step is named on receipts and approvals.
    pub tag: String,
    /// Input or output was shortened. `workflows.step_get` has all of it.
    pub shortened: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowRound {
    pub n: u32,
    pub done: bool,
    pub error: Option<Error>,
    pub started_at: Ms,
    pub finished_at: Option<Ms>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowCancel {
    pub id: String,
    #[serde(default)]
    pub reason: Option<String>,
}
/// Something a workflow needs to know from a person.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowQuestion {
    pub id: String,
    pub run_id: String,
    pub workflow_id: Option<String>,
    pub routine_id: Option<String>,
    /// The workflow that asks.
    pub title: String,
    pub question: String,
    pub details: Option<String>,
    /// Buttons. With none, sending the form is the answer.
    pub choices: Vec<Choice>,
    pub fields: Vec<Field>,
    pub asked_at: Ms,
    /// After this it goes on without an answer.
    pub until: Option<Ms>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct WorkflowQuestionsQuery {
    pub run_id: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowAnswer {
    pub id: String,
    #[serde(default)]
    pub choice: Option<String>,
    #[serde(default)]
    pub values: Map<String, Value>,
    #[serde(default)]
    pub note: Option<String>,
}

// ---- starting -----------------------------------------------------------------------------------

/// Ways to leave out steps or invent what set it off. A question or a condition on the way would be
/// jumped over, so for real they are the owner's alone.
fn shortcuts(i: &WorkflowStart) -> bool {
    i.from_node.is_some()
        || i.from_run.is_some()
        || i.until_node.is_some()
        || i.trigger_node.is_some()
        || !i.pins.is_empty()
}
/// A workflow can run later under its own identity. It cannot carry a
/// direct chat's exact account selection. Check before asking for approval
/// and again in the transaction that actually starts or retries the work.
pub(crate) fn may_start(ctx: &Ctx, db: &Connection) -> Result<()> {
    chausar_kernel::hold::require_running(db, ctx.workspace()?)?;
    if matches!(ctx.actor, Actor::Agent { .. })
        && let Some(scope) = ctx.k.ext::<chausar_kernel::tool_choice::RunTool>()
        && !matches!((scope.0)(db, ctx.workspace()?, &ctx.actor), Ok(None))
    {
        return Err(Error::new(
            Code::Denied,
            "This request is limited to a chosen tool. Start the workflow separately.",
        ));
    }
    Ok(())
}

fn whole(i: &WorkflowStart) -> Result<()> {
    if i.dry_run || !shortcuts(i) {
        return Ok(());
    }
    Err(Error::new(Code::Denied, "Only the owner can run a part of a workflow for real.")
        .recovery("Run the whole of it, or try the part with dry_run."))
}
/// Start a run as whoever asks. Only the owner may run something for real that is not live.
pub async fn run(ctx: &Ctx, i: WorkflowStart, test_id: Option<String>) -> Result<Run> {
    ctx.read(|db| may_start(ctx, db))?;
    let ws = ctx.workspace()?.to_string();
    let key = i.key.as_deref().map(str::trim).filter(|k| !k.is_empty()).map(str::to_string);
    if let Some(k) = &key
        && let Some(old) = ctx.read(|c| started_with(c, &ws, i.id.as_deref(), k))?
    {
        return Ok(old);
    }
    let owner = is_owner(&ctx.actor);
    let w = i.id.as_deref().map(|id| ctx.read(|c| library::get(c, &ws, id))).transpose()?;
    if w.is_none() && i.definition.is_none() {
        return Err(Error::invalid("Say which workflow to run."));
    }
    if w.as_ref().is_some_and(|w| w.state == WorkflowState::Archived) && !i.dry_run {
        return Err(Error::conflict("This workflow was put away.").recovery("Bring it back first."));
    }
    let live = w.as_ref().and_then(|w| w.live_version);
    let version = match (&i.definition, &w) {
        (Some(_), _) => None,
        (None, Some(w)) => {
            Some(i.version.unwrap_or_else(|| if i.dry_run { w.version } else { live.unwrap_or(w.version) }))
        }
        (None, None) => None,
    };
    let is_live =
        version.is_some() && version == live && w.as_ref().is_some_and(|w| w.state == WorkflowState::Live);
    if !i.dry_run && !is_live && !owner {
        return Err(Error::conflict("Only a live workflow can run for real.")
            .recovery("Try it with dry_run, or ask the owner to publish it."));
    }
    // What a playbook wrote runs for real only once it is switched on, whoever asks (finding 69).
    if !i.dry_run
        && !is_live
        && let (Some(w), Some(v)) = (&w, version)
        && !hands::packages(&ctx.read(|c| library::hands_of(c, &w.id, v))?).is_empty()
    {
        return Err(Error::conflict("This came with a playbook and is not switched on.")
            .recovery("Switch the playbook on, or publish the workflow from its own screen, then run it."));
    }
    if !owner {
        whole(&i)?;
    }
    let def = pick(ctx, i.id.as_deref(), version, i.definition)?;
    let plan = Plan::new(def.clone());
    for id in [&i.until_node, &i.from_node, &i.trigger_node].into_iter().flatten() {
        if plan.find(id).is_none() {
            return Err(Error::not_found("step", id));
        }
    }
    if !is_live {
        ready(ctx, &def, &plan, i.until_node.as_deref(), i.from_node.as_deref()).await?;
    }
    let trigger = i.trigger_node.or_else(|| start::manual_start(&plan));
    let on =
        trigger.as_ref().and_then(|t| def.node(t)).and_then(|n| n.config.get("on")).and_then(Value::as_str);
    let by_hand = on.is_none_or(|on| on == "manual");
    // Its time may be brought forward. A message or a record that never was may not be made up.
    if !owner && !i.dry_run && !by_hand && on != Some("schedule") {
        return Err(Error::new(Code::Denied, "This workflow starts by itself, when something happens.")
            .recovery("Try it with dry_run, or ask the owner to run it."));
    }
    if let Some(r) = &i.from_run {
        let old = ctx.read(|c| store::run(c, r))?;
        if old.workspace_id != ws {
            return Err(Error::not_found("run", r));
        }
    }
    // A run that starts in the middle has the start it had before, and its place in line.
    let (input, item) = match (&i.from_run, i.input.is_empty()) {
        (Some(r), true) => {
            let old = ctx.read(|c| store::run(c, r))?;
            (old.input, old.options.item)
        }
        _ if by_hand => (start::form_input(&plan, i.input)?, None),
        _ => (Value::Object(i.input), None),
    };
    let source = match (&ctx.actor, &test_id) {
        (_, Some(_)) => Source::Test,
        (Actor::Agent { .. }, _) => Source::Agent,
        (Actor::Workflow { .. }, _) => Source::Workflow,
        _ => Source::Manual,
    };
    // Whoever gives a definition of their own wrote it; the rest start what somebody else wrote.
    let part = match (version, input.as_object().is_some_and(|i| !i.is_empty())) {
        (None, _) => Part::Wrote,
        (_, true) => Part::Gave,
        _ => Part::Started,
    };
    let starter = hands::caller(ctx, part).await;
    ctx.write(|tx| {
        may_start(ctx, tx)?;
        if let Some(k) = &key
            && let Some(old) = started_with(tx, &ws, i.id.as_deref(), k)?
        {
            return Ok(old);
        }
        let hash = store::keep(tx, &def)?;
        if let Some(expected) = i.expected_hash {
            let still_current = match (&w, version) {
                (Some(w), Some(v)) => {
                    let now = library::get(tx, &ws, &w.id)?;
                    now.state == w.state && now.live_version.unwrap_or(now.version) == v
                }
                _ => false,
            };
            if hash != expected || !still_current {
                return Err(Error::conflict("The workflow changed before it could start.")
                    .recovery("Close this window and check the live version before running it."));
            }
        }
        let mut input = input;
        // Real starts use the engine clock even if a caller sends an old example.
        // Trials and replays from the middle keep their supplied or original input.
        if !i.dry_run
            && i.from_run.is_none()
            && on == Some("schedule")
            && let Some(node) = trigger.as_ref().and_then(|id| def.node(id))
            && let Ok(crate::def::TriggerConfig::Schedule { schedule, .. }) = node.config()
        {
            let zone = schedule.zone(&chausar_kernel::base::workspace(tx, &ws)?.timezone)?;
            if let (Some(values), Value::Object(stamps)) =
                (input.as_object_mut(), crate::trigger::schedule_input(tx.now, tx.now, zone, 0))
            {
                values.extend(stamps);
            }
        }
        let mut hands = match (&i.id, version) {
            (Some(id), Some(v)) => library::hands_of(tx, id, v)?,
            _ => vec![],
        };
        hands::join(&mut hands, starter);
        start::start(
            tx,
            start::NewRun {
                workspace_id: ws.clone(),
                workflow_id: i.id.clone(),
                routine_id: None,
                version,
                hash,
                title: w.as_ref().map_or_else(|| "Trial".into(), |w| w.title.clone()),
                mode: if i.dry_run { Mode::Dry } else { Mode::Live },
                cause: Cause { source, by: tx.actor().into(), key: key.clone() },
                trigger_node: trigger,
                input,
                options: Options {
                    until_node: i.until_node,
                    from_node: i.from_node,
                    from_run: i.from_run,
                    pins: i.pins,
                    test_id,
                    item,
                    ..Options::default()
                },
                hands,
            },
        )
    })
}
fn started_with(c: &Connection, ws: &str, wf: Option<&str>, key: &str) -> Result<Option<Run>> {
    Ok(c.query_row(
        "SELECT * FROM workflow_runs WHERE workspace_id=? AND workflow_id IS ? AND routine_id IS NULL AND parent_step_id IS NULL AND cause->>'$.key'=? AND cause->>'$.source' IN ('manual','agent','workflow') ORDER BY created_at LIMIT 1",
        params![ws, wf, key],
        store::load_run,
    )
    .optional()?)
}
/// What is wrong with the part that is going to run.
async fn ready(
    ctx: &Ctx,
    def: &Definition,
    plan: &Plan,
    until: Option<&str>,
    from: Option<&str>,
) -> Result<()> {
    let mut part: Option<HashSet<usize>> = None;
    if let Some(u) = until.and_then(|u| plan.find(u)) {
        let mut p = plan.before(u);
        p.insert(u);
        part = Some(p);
    }
    if let Some(f) = from.and_then(|f| plan.find(f)) {
        let mut p = plan.after(f);
        p.insert(f);
        part = Some(match part {
            Some(old) => old.intersection(&p).copied().collect(),
            None => p,
        });
    }
    let all = validate(def, &Catalog::load(ctx).await?);
    let matters = |node: &Option<String>| match (&part, node) {
        (Some(p), Some(n)) => plan.find(n).is_none_or(|i| p.contains(&i)),
        _ => true,
    };
    let bad: Vec<_> = all.into_iter().filter(|p| p.severity == Severity::Error && matters(&p.node)).collect();
    let Some(first) = bad.first() else { return Ok(()) };
    let at = first
        .node
        .as_ref()
        .and_then(|n| def.node(n))
        .map(|n| format!("\"{}\": ", n.label()))
        .unwrap_or_default();
    Err(Error::invalid(format!("It cannot run yet. {at}{}", first.message))
        .recovery(first.fix.clone())
        .data(json!({"problems": bad})))
}

/// Whether a run belongs to what may run for real today.
fn current(tx: &Connection, r: &Run) -> Result<bool> {
    if let Some(id) = &r.workflow_id {
        let w = library::get_row(tx, id)?;
        return Ok(w.state == WorkflowState::Live && w.live_version.is_some() && w.live_version == r.version);
    }
    let Some(id) = &r.routine_id else { return Ok(false) };
    let now = crate::routines::get_row(tx, id)?;
    Ok(r.cause.source != Source::Test
        && now.state != RoutineState::Removed
        && store::hash(&crate::routines::for_source(&now.body, r.cause.source))? == r.hash)
}

// ---- looking ------------------------------------------------------------------------------------

fn row(r: &Row) -> rusqlite::Result<RunRow> {
    let error: Option<String> = r.get("error")?;
    let mut cause = db::json_col(r, "cause")?;
    let script = r.get::<_, Option<String>>("script_start")?.and_then(|v| serde_json::from_str(&v).ok());
    Ok(RunRow {
        started_on: origin::read(r)?,
        via: origin::route(&mut cause, r.get("retry")?, script),
        id: r.get("id")?,
        workflow_id: r.get("workflow_id")?,
        routine_id: r.get("routine_id")?,
        title: r.get("title")?,
        version: r.get("version")?,
        state: db::enum_col(r, "state")?,
        mode: db::enum_col(r, "mode")?,
        cause,
        error: error.and_then(|e| serde_json::from_str(&e).ok()),
        waits: vec![],
        cost_micros: r.get("cost")?,
        started_at: r.get("started_at")?,
        finished_at: r.get("finished_at")?,
        created_at: r.get("created_at")?,
    })
}
fn row_select() -> String {
    format!(
        "SELECT r.*, {}, r.options->>'$.retry_of' IS NOT NULL AS retry,
        (SELECT CASE WHEN json_valid(l.provenance) THEN l.provenance->'$.script' END
         FROM routine_log l WHERE l.run_id=r.id
            AND l.routine_id=r.routine_id AND l.source=r.cause->>'$.source' LIMIT 1) AS script_start,
        coalesce((SELECT sum(cost_micros) FROM workflow_steps s WHERE s.run_id=r.id),0) AS cost
        FROM workflow_runs r",
        origin::COLUMNS
    )
}

/// What a run waits for, those that need a person first.
pub(super) fn waits(c: &Connection, run_id: &str, work: &mut AgentWork) -> Result<Vec<RunWait>> {
    step_waits(c, run_id, work, false)
}

fn run_waits(c: &Connection, run_id: &str, state: RunState, work: &mut AgentWork) -> Result<Vec<RunWait>> {
    // Failure stops new work but a sibling may still have an unanswered receipt.
    // Expose only those checks, never a stale approval or another paused wait.
    match state {
        RunState::Running | RunState::Waiting => waits(c, run_id, work),
        RunState::Failed => step_waits(c, run_id, work, true),
        _ => Ok(vec![]),
    }
}

fn step_waits(
    c: &Connection,
    run_id: &str,
    work: &mut AgentWork,
    receipts_only: bool,
) -> Result<Vec<RunWait>> {
    let mut q = c.prepare_cached("SELECT * FROM workflow_steps WHERE run_id=? AND state='waiting' AND wait_kind<>'loop' AND (NOT ? OR wait_kind='receipt')
        ORDER BY (wait_kind IN ('person','approval','connection','receipt','check') OR json_extract(wait,'$.asks') IS NOT NULL) DESC, rowid LIMIT 50")?;
    let mut steps: Vec<Step> =
        q.query_map(params![run_id, receipts_only], store::load_step)?.collect::<rusqlite::Result<_>>()?;
    for step in &mut steps {
        work.explain(step)?;
    }
    let mut out: Vec<RunWait> = steps
        .into_iter()
        .filter_map(|s| {
            let w = s.wait?;
            Some(RunWait {
                step_id: s.id,
                node_id: s.node_id,
                kind: w.kind,
                key: w.key,
                because: w.because,
                asks: w.asks,
                until: w.until,
                reset_at: w.reset_at,
            })
        })
        .collect();
    out.sort_by_key(|w| !(person(w.kind) || w.asks.is_some()));
    Ok(out)
}
fn person(k: WaitKind) -> bool {
    matches!(
        k,
        WaitKind::Person | WaitKind::Approval | WaitKind::Connection | WaitKind::Receipt | WaitKind::Check
    )
}
/// Live runs per workflow that cannot go on without the owner.
pub fn needing_you(c: &Connection, ws: &str) -> Result<HashMap<String, u32>> {
    let mut q = c.prepare_cached(
        "SELECT r.workflow_id, count(DISTINCT r.id) FROM workflow_steps s JOIN workflow_runs r ON r.id=s.run_id
         WHERE s.workspace_id=? AND s.state='waiting' AND (s.wait_kind IN ('person','approval','connection','receipt','check') OR json_extract(s.wait,'$.asks') IS NOT NULL) AND r.workflow_id IS NOT NULL AND r.mode='live' AND (r.state IN ('running','waiting') OR (r.state='failed' AND s.wait_kind='receipt')) GROUP BY 1",
    )?;
    Ok(q.query_map([ws], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
}
/// The latest real run of every workflow.
pub fn last_runs(c: &Connection, ws: &str) -> Result<HashMap<String, RunRow>> {
    let mut q = c.prepare_cached(&format!(
        "{} WHERE r.workspace_id=? AND r.rowid IN (SELECT max(rowid) FROM workflow_runs WHERE workspace_id=?1 AND mode='live' AND parent_step_id IS NULL AND workflow_id IS NOT NULL GROUP BY workflow_id)", row_select()
    ))?;
    let rows: Vec<RunRow> = q.query_map([ws], row)?.collect::<rusqlite::Result<_>>()?;
    Ok(rows.into_iter().filter_map(|r| Some((r.workflow_id.clone()?, r))).collect())
}
fn schedule_skips(c: &Connection, ws: &str, id: &str) -> Result<Vec<ScheduleSkip>> {
    // Only fixed reasons and scheduled times leave storage, never a trigger key or payload.
    let mut q = c.prepare_cached(
        "SELECT cast(substr(f.key,4) AS INTEGER) AS due_at, f.note
         FROM workflow_triggers t JOIN workflow_fires f ON f.trigger_id=t.id
         WHERE t.workspace_id=?1 AND t.workflow_id=?2 AND t.on_kind='schedule'
         AND f.key GLOB 'at:[0-9]*' AND f.run_id IS NULL
         AND f.note IN ('late','an earlier run was still going','too many at once')
         ORDER BY due_at DESC LIMIT 10",
    )?;
    Ok(q.query_map([ws, id], |r| {
        let reason = match r.get::<_, String>(1)?.as_str() {
            "late" => ScheduleSkipReason::Late,
            "too many at once" => ScheduleSkipReason::RateLimit,
            _ => ScheduleSkipReason::Busy,
        };
        Ok(ScheduleSkip { at: r.get(0)?, reason })
    })?
    .collect::<rusqlite::Result<_>>()?)
}

fn runs(ctx: &Ctx, i: WorkflowRunsQuery) -> Result<WorkflowRunsPage> {
    let ws = ctx.workspace()?.to_string();
    let limit = i.limit.unwrap_or(50).clamp(1, 200);
    let states = serde_json::to_string(&i.states)?;
    ctx.read(|c| {
        let (at, rowid) = match i.before_id.as_deref() {
            None => (None, None),
            Some(id) => c.query_row("SELECT created_at,rowid FROM workflow_runs WHERE workspace_id=? AND id=? AND (? OR mode='live') AND parent_step_id IS NULL",
                params![ws, id, i.trials], |r| Ok((Some(r.get::<_, Ms>(0)?), Some(r.get::<_,i64>(1)?))))
                .optional()?.ok_or_else(|| Error::not_found("run", id))?,
        };
        let mut q = c.prepare_cached(&format!(
            "{} WHERE r.workspace_id=?1 AND (?2 IS NULL OR r.workflow_id=?2) AND (?3 IS NULL OR r.routine_id=?3)
             AND (?4='[]' OR r.state IN (SELECT value FROM json_each(?4))) AND (?5 OR r.mode='live') AND (?6 IS NULL OR r.created_at<?6)
             AND r.parent_step_id IS NULL AND (?8 IS NULL OR (r.created_at, r.rowid) < (?8, ?9)) ORDER BY r.created_at DESC, r.rowid DESC LIMIT ?7", row_select()
        ))?;
        let mut runs: Vec<RunRow> = q
            .query_map(params![ws, i.workflow_id, i.routine_id, states, i.trials, i.before, limit, at, rowid], row)?
            .collect::<rusqlite::Result<_>>()?;
        let mut work = AgentWork::new(ctx, c);
        for r in &mut runs {
            r.waits = run_waits(c, &r.id, r.state, &mut work)?;
        }
        let next = runs.last().filter(|_| runs.len() as u32 == limit).map(|r| r.created_at);
        let skipped = if let Some(id) = &i.workflow_id
            && i.include_skips && i.before.is_none() && i.before_id.is_none() && i.routine_id.is_none() && i.states.is_empty() {
            schedule_skips(c, &ws, id)?
        } else {
            vec![]
        };
        Ok(WorkflowRunsPage { runs, next, skipped })
    })
}
pub fn mine(c: &Connection, ws: &str, id: &str) -> Result<Run> {
    let r = store::run(c, id)?;
    if r.workspace_id == ws { Ok(r) } else { Err(Error::not_found("run", id)) }
}
/// Long texts and lists are cut for the overview.
fn cut(v: &mut Value, cut_any: &mut bool) {
    match v {
        Value::String(s) if s.len() > 4000 => {
            *s = s.chars().take(4000).collect::<String>() + "…";
            *cut_any = true;
        }
        Value::Array(a) => {
            if a.len() > 50 {
                a.truncate(50);
                *cut_any = true;
            }
            a.iter_mut().for_each(|x| cut(x, cut_any));
        }
        Value::Object(o) => o.values_mut().for_each(|x| cut(x, cut_any)),
        _ => {}
    }
}
fn shown(mut step: Step) -> StepView {
    let mut shortened = false;
    for v in [&mut step.input, &mut step.output].into_iter().flatten() {
        cut(v, &mut shortened);
    }
    StepView { tag: step.tag(), step, shortened }
}
// A stopped pass never reaches round_over, so its error lives on the run.
// The same path identifies the outer and inner passes of a nested failure.
fn pass_at(path: &str, inside: &str) -> Option<u32> {
    path.strip_prefix(inside)?.strip_prefix(':')?.split('/').next()?.parse().ok()
}

fn view(ctx: &Ctx, i: WorkflowRunGet) -> Result<WorkflowRunView> {
    let ws = ctx.workspace()?.to_string();
    ctx.read(|c| {
        let mut run = mine(c, &ws, &i.id)?;
        let definition = store::definition(c, &run.hash)?;
        let mut q = c.prepare_cached("SELECT * FROM workflow_steps WHERE run_id=? AND iter=? ORDER BY created_at, rowid")?;
        let mut steps = vec![];
        let mut work = AgentWork::new(ctx, c);
        let waits = run_waits(c, &run.id, run.state, &mut work)?;
        let attention: Option<String> = match waits.first().filter(|w| person(w.kind) || w.asks.is_some()) {
            Some(w) => Some(c.query_row("SELECT iter FROM workflow_steps WHERE run_id=? AND id=?",
                params![run.id, w.step_id], |row| row.get(0))?),
            None => None,
        };
        let mut rounds = Map::new();
        let mut todo = vec![String::new()];
        while let Some(iter) = todo.pop() {
            let here: Vec<Step> = q.query_map([&run.id, &iter], store::load_step)?.collect::<rusqlite::Result<_>>()?;
            for mut s in here {
                work.explain(&mut s)?;
                if s.kind == Kind::Each && s.progress.as_ref().is_some_and(|p| p.started > 0) {
                    let inside = if iter.is_empty() { s.node_id.clone() } else { format!("{iter}/{}", s.node_id) };
                    // Respect explicit navigation. Otherwise open the pass that needs
                    // the owner, even when a later parallel pass already finished.
                    let asked = i.iter.iter().chain(run.error.iter().map(|e| &e.iter)).chain(&attention)
                        .filter_map(|path| pass_at(path, &inside))
                        .find(|&n| s.progress.as_ref().is_some_and(|p| n < p.started));
                    let n = match asked {
                        Some(n) => Some(n),
                        None => c
                            .query_row("SELECT n FROM workflow_rounds WHERE step_id=? ORDER BY error IS NULL, CASE WHEN error IS NULL THEN -n ELSE n END LIMIT 1", [&s.id], |r| r.get(0))
                            .optional()?,
                    };
                    if let Some(n) = n {
                        rounds.insert(s.id.clone(), json!(n));
                        todo.push(format!("{inside}:{n}"));
                    }
                }
                steps.push(shown(s));
            }
        }
        let mut kids = c.prepare_cached(&format!("{} WHERE r.parent_step_id IN (SELECT id FROM workflow_steps WHERE run_id=?) ORDER BY r.created_at LIMIT 200", row_select()))?;
        let children = kids.query_map([&run.id], row)?.collect::<rusqlite::Result<_>>()?;
        let cost = c.query_row("SELECT coalesce(sum(cost_micros),0) FROM workflow_steps WHERE run_id=?", [&run.id], |r| r.get(0))?;
        let mut routine_log = crate::routines::for_run(c, &run)?;
        if let Some(log) = &mut routine_log
            && let Some(threads) = ctx.k.ext::<chausar_kernel::check_in::RoutineThreads>()
        {
            log.locate(&threads, c, &ws)?;
        }
        let script = routine_log.as_ref()
            .filter(|log| log.run_id.as_ref() == Some(&run.id) && Some(&log.routine_id) == run.routine_id.as_ref())
            .and_then(|log| log.provenance.as_ref()?.script);
        Ok(WorkflowRunView {
            started_on: origin::for_run(c, &ws, &run.id)?,
            via: origin::route(&mut run.cause, run.options.retry_of.is_some(), script),
            waits,
            receipts: external::of_run(c, &run.id)?.into_iter().map(|r| r.for_reader(ctx)).collect(),
            routine_log,
            run,
            definition,
            steps,
            rounds,
            children,
            cost_micros: cost,
        })
    })
}
fn rounds(ctx: &Ctx, step_id: &str) -> Result<Vec<WorkflowRound>> {
    let ws = ctx.workspace()?.to_string();
    ctx.read(|c| {
        let s = store::step(c, step_id)?;
        let run = mine(c, &ws, &s.run_id)?;
        let inside = if s.iter.is_empty() { s.node_id } else { format!("{}/{}", s.iter, s.node_id) };
        let failure = run.error.as_ref().and_then(|e| pass_at(&e.iter, &inside).map(|n| (n, &e.error)));
        let mut q = c.prepare_cached(
            "SELECT n, error, started_at, finished_at FROM workflow_rounds WHERE step_id=? ORDER BY n",
        )?;
        let rows = q.query_map([step_id], |r| {
            let e: Option<String> = r.get(1)?;
            let finished_at: Option<Ms> = r.get(3)?;
            let n = r.get(0)?;
            Ok(WorkflowRound {
                n,
                done: finished_at.is_some(),
                error: e
                    .and_then(|e| serde_json::from_str(&e).ok())
                    .or_else(|| failure.filter(|(pass, _)| *pass == n).map(|(_, e)| e.clone())),
                started_at: r.get(2)?,
                finished_at,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })
}

// ---- questions ----------------------------------------------------------------------------------

#[derive(Deserialize, Default)]
#[serde(default)]
struct Asked {
    details: Option<String>,
    choices: Vec<Choice>,
    fields: Vec<Field>,
}
fn asked(w: &Wait) -> Asked {
    serde_json::from_value(w.data.clone()).unwrap_or_default()
}
fn questions(ctx: &Ctx, i: WorkflowQuestionsQuery) -> Result<Vec<WorkflowQuestion>> {
    let ws = ctx.workspace()?.to_string();
    ctx.read(|c| {
        let mut q = c.prepare_cached("SELECT * FROM workflow_steps WHERE workspace_id=?1 AND state='waiting' AND wait_kind IN ('person','check') AND (?2 IS NULL OR run_id=?2) ORDER BY updated_at")?;
        let steps: Vec<Step> = q.query_map(params![ws, i.run_id], store::load_step)?.collect::<rusqlite::Result<_>>()?;
        let mut out = vec![];
        for s in steps {
            let run = store::run(c, &s.run_id)?;
            let Some(w) = s.wait else { continue };
            let a = asked(&w);
            out.push(WorkflowQuestion {
                id: s.id, run_id: run.id, workflow_id: run.workflow_id, routine_id: run.routine_id, title: run.title,
                question: w.because, details: a.details, choices: a.choices, fields: a.fields, asked_at: s.updated_at, until: w.until,
            });
        }
        Ok(out)
    })
}
fn answer(ctx: &Ctx, i: WorkflowAnswer) -> Result<Run> {
    let ws = ctx.workspace()?.to_string();
    ctx.write(|tx| {
        let s = store::step(tx, &i.id)?;
        mine(tx, &ws, &s.run_id)?;
        let Some(w) = s.wait.clone().filter(|w| {
            s.state == StepState::Waiting && matches!(w.kind, WaitKind::Person | WaitKind::Check)
        }) else {
            return Err(Error::conflict("This question has already been answered, or is no longer needed."));
        };
        let a = asked(&w);
        if !a.choices.is_empty() && !i.choice.as_ref().is_some_and(|c| a.choices.iter().any(|x| &x.id == c)) {
            return Err(Error::invalid("Choose one of the answers."));
        }
        let values = crate::shape::check_fields(&a.fields, &i.values).map_err(|bad| {
            Error::invalid(bad.iter().map(|b| b.1.as_str()).collect::<Vec<_>>().join(" "))
                .data(json!({"fields": bad.into_iter().collect::<std::collections::BTreeMap<_, _>>()}))
        })?;
        let note = i.note.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
        let answer = Answer {
            choice: i.choice.filter(|_| !a.choices.is_empty()),
            values,
            note,
            by: tx.actor().into(),
        };
        let run = s.run_id.clone();
        jobs::touch_in(tx, &run, |f| f.hear(s, Signal::Answer(answer)))?;
        store::run(tx, &run)
    })
}

async fn run_facts(ctx: Ctx, v: Value) -> Facts {
    let dry = v["dry_run"] == json!(true);
    let title = v["id"].as_str().and_then(|id| {
        let ws = ctx.workspace().ok()?.to_string();
        Some(format!("\"{}\"", ctx.read(|c| library::get(c, &ws, id)).ok()?.title))
    });
    let name = title.unwrap_or_else(|| "a workflow".into());
    let with = match v["input"].as_object().filter(|i| !i.is_empty()) {
        Some(i) => format!(" with {}", crate::expr::listed(i)),
        None => String::new(),
    };
    let summary = match dry {
        true => format!("Try {name}{with}, without sending or changing anything"),
        false => format!("Run {name}{with}"),
    };
    Facts { effect: (!dry).then_some(Effect::Act), summary: Some(summary), ..Default::default() }
}

pub fn register(s: &mut Setup) {
    s.machine::<RunMachine>();
    s.machine::<StepMachine>();
    let o = &mut s.ops;
    o.add(
        Op::write("workflows.run", "Run a workflow")
            .describe("Start a run and return it at once; follow it with workflows.run_get. With `dry_run` nothing is sent or changed and each step shows what it would do. `until_node` stops early, `from_node` begins in the middle with earlier results.")
            .facts_in(run_facts)
            .shows_or(super::yes::run)
            .ready(|ctx, v| async move {
                ctx.read(|db| may_start(&ctx, db))?;
                whole(&chausar_kernel::op::parse(v)?)
            }),
        |c: Ctx, i: WorkflowStart| async move { run(&c, i, None).await },
    );
    o.add(
        Op::read("workflows.runs", "List workflow runs")
            .describe("Runs of workflows and routines, newest first, with what each is waiting for."),
        |c: Ctx, i: WorkflowRunsQuery| async move { runs(&c, i) },
    );
    o.add(
        Op::read("workflows.run_get", "Open a run").describe(
            "One run with every step: input, output, time, cost, what it waits for and what it did outside.",
        ),
        |c: Ctx, i: WorkflowRunGet| async move { view(&c, i) },
    );
    o.add(
        Op::read("workflows.step_get", "Open a step of a run")
            .describe("One step with its whole input and output."),
        |c: Ctx, i: ById| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| {
                let mut s = store::step(db, &i.id)?;
                mine(db, &ws, &s.run_id)?;
                AgentWork::new(&c, db).explain(&mut s)?;
                Ok::<Step, Error>(s)
            })
        },
    );
    o.add(Op::read("workflows.run_rounds", "List the rounds of a loop"), |c: Ctx, i: ById| async move {
        rounds(&c, &i.id)
    });
    o.add(Op::write("workflows.run_cancel", "Stop a run").describe("Stops it and the runs it started, and takes back its questions. Anything already being sent is still recorded.").idempotent(), |c: Ctx, i: WorkflowCancel| async move {
        let ws = c.workspace()?.to_string();
        c.write(|tx| {
            let r = mine(tx, &ws, &i.id)?;
            jobs::touch_in(tx, &r.id, |f| f.cancel(i.reason.as_deref().unwrap_or("Stopped on request.")))?;
            store::run(tx, &r.id)
        })
    });
    o.add(
        Op::write("workflows.run_retry", "Continue a failed run")
            .describe("Goes on at the step that failed. Finished steps are not repeated.")
            .facts(|_| Facts { effect: Some(Effect::Act), ..Default::default() })
            .shows_or(super::yes::retry)
            .ready(|ctx, _| async move { ctx.read(|db| may_start(&ctx, db)) }),
        |c: Ctx, i: ById| async move {
            let ws = c.workspace()?.to_string();
            let by = hands::caller(&c, Part::Started).await;
            c.write(|tx| {
                may_start(&c, tx)?;
                let r = mine(tx, &ws, &i.id)?;
                if r.state != RunState::Failed {
                    return Err(Error::conflict("Only a run that failed can be continued."));
                }
                if super::current_retry::started(tx, &r)?.is_some() {
                    return Err(super::current_retry::already_started());
                }
                if !is_owner(&c.actor) && r.mode == Mode::Live && !current(tx, &r)? {
                    return Err(Error::new(
                        Code::Denied,
                        "It has been changed or switched off since this run began.",
                    )
                    .recovery(
                        "Only the owner can continue it. You can start a new run of what is live now.",
                    ));
                }
                if let Some(step) = &r.parent_step_id {
                    let parent = store::step(tx, step)?.run_id;
                    if store::run(tx, &parent)?.state == RunState::Failed {
                        return Err(Error::conflict("It belongs to another run, which stopped as well.")
                            .recovery("Continue that one; this one follows."));
                    }
                }
                if start::behind(tx, &r)? {
                    return Err(Error::conflict("Another run is working on the same issue or pull request.")
                        .recovery("Wait for it to finish, or stop it first."));
                }
                crate::routines::continuing(tx, &r)?;
                start::touched_by(tx, &r, by)?;
                jobs::touch_in(tx, &r.id, |f| f.retry())?;
                store::run(tx, &r.id)
            })
        },
    );
    o.add(
        Op::read("workflows.questions", "List open questions")
            .describe("Questions that workflows have for a person, oldest first."),
        |c: Ctx, i: WorkflowQuestionsQuery| async move { questions(&c, i) },
    );
    o.add(
        Op::write("workflows.answer", "Answer a question")
            .describe("Answer what a workflow asks, and let it go on.")
            .ui_only()
            .for_team(),
        |c: Ctx, i: WorkflowAnswer| async move { answer(&c, i) },
    );
}

/// Live runs that wait, for a check after a restart.
pub fn waiting_keys(c: &Connection) -> Result<Vec<String>> {
    let mut q = c.prepare(
        "SELECT DISTINCT wait_key FROM workflow_steps WHERE state='waiting' AND wait_kind IN (?,?,?)",
    )?;
    let kinds =
        [WaitKind::Approval, WaitKind::Receipt, WaitKind::Agent].map(|k| enum_str(&k).unwrap_or_default());
    Ok(q.query_map(kinds, |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}
