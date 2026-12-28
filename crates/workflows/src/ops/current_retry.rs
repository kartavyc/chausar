//! A reviewed continuation under a different published version, with its own run journal.

mod loop_retry;

use super::runs;
use crate::def::{Definition, Kind};
use crate::diff::{self, Change};
use crate::engine::start::{self, NewRun};
use crate::engine::store::{self, Cause, Mode, Options, Run, Step};
use crate::graph::Plan;
use crate::hands;
use crate::library;
use crate::machines::{RunState, StepState, WorkflowState};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Actor, ById, Code, Ctx, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Serialize, JsonSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum WorkflowCurrentRetryReview {
    Ready {
        fingerprint: String,
        from_version: u32,
        version: u32,
        /// Step in the original run, including its pass (node@loop:n) inside a loop.
        failed_step: String,
        /// Steps whose recorded results will carry forward, including their passes.
        kept_steps: Vec<String>,
        changes: Vec<Change>,
    },
    Started {
        run_id: String,
    },
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WorkflowCurrentRetry {
    pub id: String,
    /// The fingerprint returned by `workflows.run_retry_review`.
    pub fingerprint: String,
}

struct Candidate {
    review: WorkflowCurrentRetryReview,
    kept: Vec<Step>,
    loops: Vec<Step>,
    new: NewRun,
}

fn owner(actor: &Actor) -> Result<()> {
    if !hands::is_owner(actor) {
        return Err(Error::new(Code::Denied, "Only the owner can retry with published settings."));
    }
    Ok(())
}

pub(super) fn started(db: &Connection, run: &Run) -> Result<Option<Run>> {
    if run.workflow_id.is_none() || run.parent_step_id.is_some() || run.mode != Mode::Live {
        return Ok(None);
    }
    Ok(db.query_row(
        "SELECT * FROM workflow_runs WHERE workspace_id=? AND workflow_id=? AND options->>'$.retry_of'=? LIMIT 1",
        params![run.workspace_id, run.workflow_id, run.id],
        store::load_run,
    ).optional()?)
}

pub(super) fn already_started() -> Error {
    Error::conflict("This run already has a new attempt.")
        .recovery("Open the new attempt to see how it went.")
}

fn no_boundary() -> Error {
    Error::conflict("The new settings cannot safely continue this run.")
        .recovery("Review the original run and continue it from where it stopped.")
}

fn same_path(old: &Definition, new: &Definition) -> bool {
    let nodes =
        |d: &Definition| d.nodes.iter().map(|n| (n.id.clone(), n.kind, n.paused)).collect::<HashSet<_>>();
    // Incoming order is significant for some inputs. Compare normalized ports without reordering edges.
    let lines = |d: &Definition| {
        d.edges
            .iter()
            .map(|e| (e.from.clone(), e.port().to_owned(), e.to.clone(), e.data_type))
            .collect::<Vec<_>>()
    };
    old.inputs == new.inputs && nodes(old) == nodes(new) && lines(old) == lines(new)
}

fn settings_changed(changes: &[Change], node: &str) -> bool {
    changes
        .iter()
        .any(|c| c.node.as_deref() == Some(node) && !matches!(c.field.as_deref(), Some("title" | "note")))
}

fn check_prior_work(db: &Connection, run: &Run) -> Result<()> {
    // A failed root can still be recording a parallel step or a child workflow.
    let unsettled: bool = db.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM workflow_runs w WHERE w.root_run_id=?1 AND w.workspace_id=?2
                AND w.state IN ('queued','running','waiting')
            UNION ALL
            SELECT 1 FROM workflow_runs w JOIN workflow_steps s ON s.run_id=w.id
                WHERE w.root_run_id=?1 AND w.workspace_id=?2 AND s.state IN ('ready','running','waiting')
                    AND NOT (w.id=?1 AND s.state='waiting' AND s.kind='each' AND s.wait_kind IS 'loop')
            UNION ALL
            SELECT 1 FROM workflow_runs w JOIN approvals a ON a.actor->>'$.run_id'=w.id
                WHERE w.root_run_id=?1 AND w.workspace_id=?2 AND a.workspace_id=?2
                    AND a.actor->>'$.kind'='workflow' AND a.state IN ('pending','approved')
            UNION ALL
            SELECT 1 FROM workflow_runs w JOIN receipts r ON r.run_id=w.id
                WHERE w.root_run_id=?1 AND w.workspace_id=?2 AND r.state IN ('sending','uncertain')
            UNION ALL
            SELECT 1 FROM workflow_runs w JOIN receipt_calls a ON a.run_id=w.id AND a.workspace_id=w.workspace_id
                JOIN receipts r ON r.id=a.receipt_id
                WHERE w.root_run_id=?1 AND w.workspace_id=?2 AND r.state IN ('sending','uncertain')
        )",
        params![run.id, run.workspace_id], |r| r.get(0),
    )?;
    if unsettled {
        return Err(Error::conflict("Work from the earlier run still needs to settle."));
    }
    if db
        .prepare_cached(
            "SELECT 1 FROM workflow_runs w JOIN workflow_steps s ON s.run_id=w.id
            WHERE w.root_run_id=?1 AND w.workspace_id=?2 AND s.kind='human' AND s.state='done' LIMIT 1",
        )?
        .exists(params![run.id, run.workspace_id])?
    {
        return Err(Error::conflict("A person already answered a question in this run."));
    }
    Ok(())
}

fn can_restart(s: &Step) -> bool {
    if s.error.as_ref().is_some_and(|e| e.code == Code::Uncertain) {
        return false;
    }
    // A background step without prepared input never reached its tool or provider. Once it did,
    // even a failed tool might have written something before returning its error.
    s.started_at.is_none()
        || s.input.is_none() && !crate::engine::flow::inline(s.kind)
        || s.kind == Kind::Each && s.progress.is_none()
        || matches!(
            s.kind,
            Kind::Condition | Kind::Switch | Kind::Transform | Kind::End | Kind::Wait | Kind::Human
        )
}

/// A loop with unfinished work cannot hand its result to successors in the enclosing pass.
/// Other instances of the same loop have their own inputs and results.
fn mark_downstream<'a>(
    plan: &Plan,
    s: &'a Step,
    downstream: &mut HashMap<&'a str, HashSet<usize>>,
) -> Result<()> {
    let mut i = plan.find(&s.node_id).ok_or_else(no_boundary)?;
    let mut iter = s.iter.as_str();
    loop {
        downstream.entry(iter).or_default().extend(plan.after_in_scope(i));
        let Some(scope) = plan.scope(i) else { return Ok(()) };
        i = scope;
        iter = iter.rsplit_once('/').map_or("", |(outer, _)| outer);
    }
}

fn follows_unfinished(plan: &Plan, s: &Step, downstream: &HashMap<&str, HashSet<usize>>) -> bool {
    let Some(mut i) = plan.find(&s.node_id) else { return true };
    let mut iter = s.iter.as_str();
    loop {
        if downstream.get(iter).is_some_and(|d| d.contains(&i)) {
            return true;
        }
        let Some(scope) = plan.scope(i) else { return false };
        i = scope;
        iter = iter.rsplit_once('/').map_or("", |(outer, _)| outer);
    }
}

fn candidate(db: &Connection, old: &Run) -> Result<Candidate> {
    let (Some(wf), Some(from_version), Some(trigger), Some(failure)) =
        (&old.workflow_id, old.version, &old.trigger_node, &old.error)
    else {
        return Err(no_boundary());
    };
    if old.state != RunState::Failed
        || old.mode != Mode::Live
        || old.parent_step_id.is_some()
        || old.root_run_id != old.id
        || old.routine_id.is_some()
        || old.options.from_node.is_some()
        || old.options.from_run.is_some()
        || old.options.until_node.is_some()
        || old.options.test_id.is_some()
        || !old.options.pins.is_empty()
    {
        return Err(no_boundary());
    }
    let w = library::get(db, &old.workspace_id, wf)?;
    let Some(version) = w.live_version.filter(|v| w.state == WorkflowState::Live && *v != from_version)
    else {
        return Err(Error::conflict("Publish different settings before starting a new attempt."));
    };
    let hash = library::hash_of(db, wf, version)?;
    let previous = store::definition(db, &old.hash)?;
    let plan = store::plan(db, &hash)?;
    let next = &plan.def;
    let changes = diff::diff(&previous, next);
    if !changes.iter().any(|c| !matches!(c.field.as_deref(), Some("title" | "note"))) {
        return Err(Error::conflict("Publish different settings before starting a new attempt."));
    }
    if !same_path(&previous, next) || settings_changed(&changes, trigger) {
        return Err(no_boundary());
    }
    let all = store::steps(db, &old.id)?;
    let failed = all
        .iter()
        .find(|s| {
            Some(s.node_id.as_str()) == failure.node_id.as_deref()
                && s.iter == failure.iter
                && s.state == StepState::Failed
                && s.ports.is_empty()
                && s.error.is_some()
        })
        .ok_or_else(no_boundary)?;
    check_prior_work(db, old)?;
    let checkpoint = loop_retry::checkpoint(db, &previous, &plan, &changes, &all)?;
    let loops: Vec<_> = checkpoint.iter().flat_map(|c| c.waiting()).collect();
    let waiting: HashSet<_> = loops.iter().map(|s| s.id.as_str()).collect();
    let mut kept = Vec::new();
    let mut retained = Vec::new();
    let mut downstream = HashMap::<&str, HashSet<usize>>::new();
    for s in &all {
        if waiting.contains(s.id.as_str()) {
            continue;
        }
        match s.state {
            StepState::Done if s.kind != Kind::Trigger => {
                kept.push(s);
                retained.push(s);
            }
            StepState::Skipped if checkpoint.is_some() && s.kind != Kind::Trigger => retained.push(s),
            StepState::Done | StepState::Skipped => {}
            StepState::Failed | StepState::Stopped if s.ports.is_empty() && can_restart(s) => {
                mark_downstream(&plan, s, &mut downstream)?;
            }
            _ => return Err(no_boundary()),
        }
    }
    if loops
        .iter()
        .chain(&kept)
        .any(|s| follows_unfinished(&plan, s, &downstream) || settings_changed(&changes, &s.node_id))
    {
        return Err(no_boundary());
    }
    if checkpoint.is_some() {
        // An unchanged wait on an independent branch can continue with the time it had left.
        retained.extend(all.iter().filter(|s| {
            s.kind == Kind::Wait
                && s.state == StepState::Stopped
                && s.resume.as_ref().is_some_and(|r| r["until"].is_i64())
                && !settings_changed(&changes, &s.node_id)
                && !follows_unfinished(&plan, s, &downstream)
        }));
    }
    let mut hands = library::hands_of(db, wf, version)?;
    hands::join(&mut hands, old.hands.clone());
    let mut digest = Sha256::new();
    digest.update(serde_json::to_vec(&(old, &old.hash, version, &hash, &hands))?);
    for s in &all {
        digest.update(serde_json::to_vec(&(s, s.turn, &s.resume))?);
    }
    if let Some(c) = &checkpoint {
        c.bind_evidence(db, old, &kept, &mut digest)?;
    }
    let fingerprint = hex::encode(digest.finalize());
    let review = WorkflowCurrentRetryReview::Ready {
        fingerprint: fingerprint.clone(),
        from_version,
        version,
        failed_step: failed.tag(),
        kept_steps: kept.iter().map(|s| s.tag()).collect(),
        changes,
    };
    let new = NewRun {
        workspace_id: old.workspace_id.clone(),
        workflow_id: Some(wf.clone()),
        routine_id: None,
        version: Some(version),
        hash,
        title: w.title,
        mode: Mode::Live,
        // Preserve how the original input entered the workflow, without reusing its delivery key.
        cause: Cause { key: None, ..old.cause.clone() },
        trigger_node: Some(trigger.clone()),
        input: old.input.clone(),
        hands,
        options: Options {
            retry_of: Some(old.id.clone()),
            retry_review: Some(fingerprint),
            item: old.options.item.clone(),
            ..Options::default()
        },
    };
    Ok(Candidate {
        review,
        kept: retained.into_iter().cloned().collect(),
        loops: loops.into_iter().cloned().collect(),
        new,
    })
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("workflows.run_retry_review", "Review a retry with published settings")
            .describe("Shows the published settings and the results that would carry forward to a separate attempt.")
            .ui_only().owner_only(),
        |ctx: Ctx, i: ById| async move {
            owner(&ctx.actor)?;
            let ws = ctx.workspace()?;
            ctx.read(|db| {
                let old = runs::mine(db, ws, &i.id)?;
                if let Some(run) = started(db, &old)? {
                    return Ok(WorkflowCurrentRetryReview::Started { run_id: run.id });
                }
                Ok(candidate(db, &old)?.review)
            })
        },
    );
    s.ops.add(
        Op::write("workflows.run_retry_current", "Retry with published settings")
            .describe("Starts one separate live attempt using the reviewed published version and the original inputs. Completed steps are carried forward and unfinished steps use normal permissions.")
            .ui_only().owner_only().idempotent(),
        |ctx: Ctx, i: WorkflowCurrentRetry| async move {
            owner(&ctx.actor)?;
            let ws = ctx.workspace()?;
            ctx.write(|tx| {
                let old = runs::mine(tx, ws, &i.id)?;
                if let Some(run) = started(tx, &old)? {
                    if run.options.retry_review.as_deref() == Some(i.fingerprint.as_str()) {
                        return Ok(run);
                    }
                    return Err(already_started());
                }
                let c = candidate(tx, &old)?;
                if c.new.options.retry_review.as_deref() != Some(i.fingerprint.as_str()) {
                    return Err(Error::conflict("The workflow or earlier run changed during review.")
                        .recovery("Review the current settings again before starting an attempt."));
                }
                start::start_retry(tx, c.new, &c.kept, &c.loops)
            })
        },
    );
}
