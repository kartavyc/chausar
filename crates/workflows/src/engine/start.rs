//! Starting runs, finding room for them, and what happens when one ends.

use super::flow::Flow;
use super::store::{self, Cause, Mode, Options, Run, Source, Step};
use crate::def::TriggerConfig;
use crate::graph::Plan;
use crate::hands::{self, Hand, Hands};
use crate::machines::RunState;
use chausar_kernel::event::NewEvent;
use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{Code, Error, NewJob, Result, Tx, enum_str, new_id};
use serde_json::{Map, Value, json};

/// Runs of one workflow that may work at once when it sets no limit of its own.
const AT_ONCE: u32 = 20;
/// Runs of one workflow that may wait for room. More than this means something is looping.
const IN_LINE: u32 = 1000;
/// Whether run `q` has to let another run about the same issue or pull request go first. A run that
/// waits, for an approval or anything else, still has its turn. One that failed has given it up.
const BEHIND: &str = "(EXISTS(SELECT 1 FROM receipts r
     WHERE r.id=q.options->>'$.github_receipt[0]' AND r.workspace_id=q.workspace_id
     AND r.attempts=q.options->>'$.github_receipt[1]' AND r.state IN ('sending','uncertain'))
     OR EXISTS(SELECT 1 FROM workflow_runs o WHERE o.workflow_id=q.workflow_id AND o.id<>q.id
     AND o.parent_step_id IS NULL AND o.mode='live' AND o.state IN ('queued','running','waiting')
     AND o.options->>'$.item'=q.options->>'$.item'
     AND (o.state<>'queued' OR (o.created_at,o.rowid)<(q.created_at,q.rowid))))";
/// How deep workflows may start workflows.
const DEPTH: u32 = 8;

pub struct NewRun {
    pub workspace_id: String,
    pub workflow_id: Option<String>,
    pub routine_id: Option<String>,
    pub version: Option<u32>,
    pub hash: String,
    pub title: String,
    pub mode: Mode,
    pub cause: Cause,
    pub trigger_node: Option<String>,
    pub input: Value,
    pub options: Options,
    /// Everyone but the owner who wrote it, gave it its input or starts it.
    pub hands: Hands,
}

pub fn start(tx: &Tx, n: NewRun) -> Result<Run> {
    start_under(tx, n, None, &[], &[])
}

pub fn start_retry(tx: &Tx, n: NewRun, kept: &[Step], loops: &[Step]) -> Result<Run> {
    start_under(tx, n, None, kept, loops)
}

fn start_under(
    tx: &Tx,
    n: NewRun,
    parent: Option<(&Run, &str)>,
    kept: &[Step],
    loops: &[Step],
) -> Result<Run> {
    chausar_kernel::hold::require_running(tx, &n.workspace_id)?;
    crate::step_ai::start(tx, &n)?;
    let id = new_id("wfr");
    let (root, depth) = parent.map_or_else(|| (id.clone(), 0), |(r, _)| (r.root_run_id.clone(), r.depth + 1));
    tx.execute(
        "INSERT INTO workflow_runs(id,workspace_id,workflow_id,routine_id,version,hash,title,state,mode,cause,trigger_node,input,options,parent_step_id,root_run_id,depth,created_at,updated_at,hands)
         VALUES(?1,?2,?3,?4,?5,?6,?7,'queued',?8,?9,?10,?11,?12,?13,?14,?15,?16,?16,?17)",
        params![
            id, n.workspace_id, n.workflow_id, n.routine_id, n.version, n.hash, n.title, enum_str(&n.mode)?,
            serde_json::to_string(&n.cause)?, n.trigger_node, n.input.to_string(), serde_json::to_string(&n.options)?,
            parent.map(|p| p.1), root, depth, tx.now, serde_json::to_string(&n.hands)?
        ],
    )?;
    tx.emit(NewEvent::new(
        &n.workspace_id,
        "workflow_runs",
        "created",
        &id,
        json!({"workflow_id": n.workflow_id, "routine_id": n.routine_id, "title": n.title, "source": n.cause.source}),
    ))?;
    let mut flow = Flow::open(tx, &id)?;
    flow.keep_results(kept)?;
    for each in loops {
        flow.keep_loop(each)?;
    }
    if room(tx, &flow.run, &flow.plan)? {
        flow.begin()?;
    }
    store::run(tx, &id)
}

/// Someone else has a hand in a run that is there already.
pub fn touched_by(tx: &Tx, run: &Run, more: impl IntoIterator<Item = Hand>) -> Result<()> {
    let mut all = run.hands.clone();
    hands::join(&mut all, more);
    tx.execute("UPDATE workflow_runs SET hands=? WHERE id=?", params![serde_json::to_string(&all)?, run.id])?;
    Ok(())
}

/// Whether a run may start now. Trials, children and routines do not compete for places.
fn room(tx: &Tx, run: &Run, plan: &Plan) -> Result<bool> {
    let Some(wf) = run.workflow_id.as_ref().filter(|_| counted(run)) else { return Ok(true) };
    let (working, open, queued): (u32, u32, u32) = tx.query_row(
        "SELECT coalesce(sum(state='running'),0), coalesce(sum(state IN ('running','waiting')),0), coalesce(sum(state='queued'),0)
         FROM workflow_runs WHERE workflow_id=? AND parent_step_id IS NULL AND mode='live' AND state IN ('queued','running','waiting')",
        [wf],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    if queued > IN_LINE {
        return Err(Error::new(Code::RateLimited, format!("\"{}\" already has {IN_LINE} runs waiting to start.", run.title))
            .recovery("Something may be setting it off again and again. Pause it, check its Start step, then clear the runs in line."));
    }
    if behind(tx, run)? {
        return Ok(false);
    }
    Ok(match plan.def.settings.max_running.filter(|m| *m > 0) {
        Some(m) => open < m,
        None => working < AT_ONCE,
    })
}
/// Whether another run about the same issue or pull request has to go first.
pub fn behind(tx: &Tx, run: &Run) -> Result<bool> {
    if run.options.item.is_none() {
        return Ok(false);
    }
    Ok(tx.query_row(&format!("SELECT {BEHIND} FROM workflow_runs q WHERE q.id=?"), [&run.id], |r| r.get(0))?)
}
fn counted(run: &Run) -> bool {
    run.parent_step_id.is_none() && run.mode == Mode::Live
}
/// Whether the workflow is full right now, for triggers that would rather skip than queue.
pub fn busy(tx: &Tx, workflow_id: &str, plan: &Plan, single: bool) -> Result<bool> {
    let open: u32 = tx.query_row(
        "SELECT count(*) FROM workflow_runs WHERE workflow_id=? AND parent_step_id IS NULL AND mode='live' AND state IN ('queued','running','waiting')",
        [workflow_id],
        |r| r.get(0),
    )?;
    let capacity =
        if single { 1 } else { plan.def.settings.max_running.filter(|m| *m > 0).unwrap_or(AT_ONCE) };
    Ok(open >= capacity)
}
/// Start runs that were waiting for a place, oldest first. A run held back by its own issue or pull
/// request does not hold up the others.
pub fn admit(tx: &Tx, workflow_id: &str) -> Result<()> {
    for _ in 0..AT_ONCE {
        let next: Option<String> = tx
            .query_row(
                &format!("SELECT q.id FROM workflow_runs q WHERE q.workflow_id=? AND q.state='queued' AND NOT {BEHIND} ORDER BY q.created_at, q.rowid LIMIT 1"),
                [workflow_id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(id) = next else { break };
        let mut flow = Flow::open(tx, &id)?;
        if crate::hooks::confirmed_while_queued(tx, &flow.run)? {
            flow.cancel("GitHub confirmed this workflow made the change.")?;
            continue;
        }
        if !room(tx, &flow.run, &flow.plan)? {
            break;
        }
        flow.begin()?;
    }
    Ok(())
}

/// A run stopped moving: tell whoever waits for it. Through jobs, so nothing here can reach back
/// into the transaction that ended it.
pub fn ended(tx: &Tx, run_id: &str) -> Result<()> {
    let run = store::run(tx, run_id)?;
    let ws = &run.workspace_id;
    if let Some(step) = &run.parent_step_id {
        tx.enqueue(
            NewJob::new(ws, "workflows.child", json!({"step_id": step, "run_id": run.id})).attempts(10),
        )?;
    }
    if let Some(wf) = run.workflow_id.as_ref().filter(|_| counted(&run)) {
        let line: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM workflow_runs WHERE workflow_id=? AND state='queued')",
            [wf],
            |r| r.get(0),
        )?;
        if line {
            tx.enqueue(NewJob::new(ws, "workflows.admit", json!({"id": wf})).attempts(10))?;
        }
    }
    if run.routine_id.is_some() {
        crate::routines::deadline::reported(tx, &run)?;
        tx.enqueue(NewJob::new(ws, "routines.ended", json!({"id": run.id})).attempts(10))?;
    }
    if run.options.test_id.is_some() {
        tx.enqueue(NewJob::new(ws, "workflows.judge", json!({"id": run.id})).attempts(10))?;
    }
    Ok(())
}

/// The start to use when someone asks for a run directly.
pub fn manual_start(plan: &Plan) -> Option<String> {
    let manual = |i: &usize| matches!(plan.node(*i).config(), Ok(TriggerConfig::Manual {}));
    let i = plan.triggers().find(manual).or_else(|| plan.triggers().next())?;
    Some(plan.node(i).id.clone())
}
/// Check the values of the start form.
pub fn form_input(plan: &Plan, input: Map<String, Value>) -> Result<Value> {
    if plan.def.inputs.is_empty() {
        return Ok(Value::Object(input));
    }
    let mut clean = crate::shape::check_fields(&plan.def.inputs, &input).map_err(|bad| {
        Error::invalid(bad.iter().map(|b| b.1.as_str()).collect::<Vec<_>>().join(" "))
            .recovery("Correct these and start it again.")
            .data(json!({"fields": bad.into_iter().collect::<std::collections::BTreeMap<_, _>>()}))
    })?;
    // Values without a field of their own still arrive: a workflow or agent may pass more.
    for (k, v) in input {
        clean.entry(k).or_insert(v);
    }
    Ok(Value::Object(clean))
}

pub enum Child {
    Waiting(Box<Run>),
    Finished(Value),
}
/// Run another workflow for a step: carry on with the one it already started, if any.
pub fn child(
    tx: &Tx,
    parent: &Run,
    step: &Step,
    workflow_id: &str,
    input: Map<String, Value>,
) -> Result<Child> {
    let old: Option<String> = tx
        .query_row(
            "SELECT id FROM workflow_runs WHERE parent_step_id=? AND state<>'cancelled' ORDER BY created_at DESC, rowid DESC LIMIT 1",
            [&step.id],
            |r| r.get(0),
        )
        .optional()?;
    let run = match old {
        Some(id) => {
            // Whoever continued this run continues that one too.
            touched_by(tx, &store::run(tx, &id)?, hands::onward(&parent.hands))?;
            let mut flow = Flow::open(tx, &id)?;
            if flow.run.state == RunState::Failed {
                flow.retry()?;
            }
            store::run(tx, &id)?
        }
        None => {
            if parent.depth + 1 > DEPTH {
                return Err(Error::conflict(format!(
                    "Workflows may start each other {DEPTH} deep, and this would go further."
                ))
                .recovery("Check whether a workflow ends up starting itself."));
            }
            let w = crate::library::get_row(tx, workflow_id)?;
            if w.workspace_id != parent.workspace_id {
                return Err(Error::not_found("workflow", workflow_id));
            }
            let version = match parent.mode {
                Mode::Live => w.live_version.ok_or_else(|| {
                    Error::conflict(format!("\"{}\" is not live yet.", w.title))
                        .recovery("Publish it, then continue this run.")
                })?,
                Mode::Dry => w.version,
            };
            let hash = crate::library::hash_of(tx, &w.id, version)?;
            let plan = store::plan(tx, &hash)?;
            let mut hands = crate::library::hands_of(tx, &w.id, version)?;
            hands::join(&mut hands, hands::onward(&parent.hands));
            let new = NewRun {
                workspace_id: w.workspace_id.clone(),
                workflow_id: Some(w.id.clone()),
                routine_id: None,
                version: Some(version),
                hash,
                title: w.title.clone(),
                mode: parent.mode,
                cause: Cause {
                    source: if parent.routine_id.is_some() { Source::Routine } else { Source::Workflow },
                    by: match &parent.routine_id {
                        Some(id) => format!("routine:{id}"),
                        None => format!("workflow:{}", parent.workflow_id.as_deref().unwrap_or(&parent.id)),
                    },
                    key: Some(parent.id.clone()),
                },
                trigger_node: manual_start(&plan),
                input: form_input(&plan, input)?,
                options: Options::default(),
                hands,
            };
            start_under(tx, new, Some((parent, &step.id)), &[], &[])?
        }
    };
    Ok(match run.state {
        RunState::Done => Child::Finished(run.output.unwrap_or(Value::Null)),
        _ => Child::Waiting(Box::new(run)),
    })
}
