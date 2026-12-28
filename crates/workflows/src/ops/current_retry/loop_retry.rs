//! Verify the recorded passes of each loop instance before copying them into a new run.

use super::{no_boundary, settings_changed};
use crate::def::{Definition, EachConfig, Kind, OnItemError};
use crate::diff::Change;
use crate::engine::store::{Run, Step, WaitKind};
use crate::graph::{Next, Plan, Seen};
use crate::machines::StepState;
use chausar_kernel::external::{self, ReceiptState};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Ms, Result};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

#[derive(Serialize)]
struct Round {
    n: u32,
    result: Option<String>,
    error: Option<String>,
    started_at: Ms,
    finished_at: Option<Ms>,
}

#[derive(Default)]
struct Pass {
    scope: Option<usize>,
    closed: bool,
    seen: HashMap<usize, Seen>,
    unfinished: HashSet<usize>,
}

pub(super) struct Checkpoint<'a> {
    loops: Vec<(&'a Step, Vec<Round>)>,
}

pub(super) fn checkpoint<'a>(
    db: &Connection,
    previous: &Definition,
    plan: &Plan,
    changes: &[Change],
    all: &'a [Step],
) -> Result<Option<Checkpoint<'a>>> {
    if !plan.def.nodes.iter().any(|n| n.kind == Kind::Each) {
        return if all.iter().all(|s| s.iter.is_empty()) { Ok(None) } else { Err(no_boundary()) };
    }
    if previous.settings != plan.def.settings
        || !previous.nodes.iter().map(|n| &n.id).eq(plan.def.nodes.iter().map(|n| &n.id))
        || changes.iter().any(|c| c.field.as_deref() == Some("join"))
    {
        return Err(no_boundary());
    }
    let mut passes = HashMap::from([(String::new(), Pass::default())]);
    let mut loops = Vec::new();
    for s in
        all.iter().filter(|s| s.kind == Kind::Each && matches!(s.state, StepState::Done | StepState::Waiting))
    {
        let i = plan.find(&s.node_id).ok_or_else(no_boundary)?;
        if settings_changed(changes, &s.node_id) {
            return Err(no_boundary());
        }
        let rounds = recorded_rounds(db, plan, i, s)?;
        for r in &rounds {
            let iter = crate::engine::store::round_iter(s, r.n);
            let pass = Pass { scope: Some(i), closed: r.finished_at.is_some(), ..Pass::default() };
            if passes.insert(iter, pass).is_some() {
                return Err(no_boundary());
            }
        }
        loops.push((s, rounds));
    }
    for s in all {
        let i = plan.find(&s.node_id).ok_or_else(no_boundary)?;
        let pass = passes.get_mut(&s.iter).ok_or_else(no_boundary)?;
        if pass.scope != plan.scope(i)
            || plan.node(i).kind != s.kind
            // A related run might have touched something beyond this journal.
            || matches!(s.kind, Kind::Agent | Kind::Model | Kind::Workflow)
                && (s.state == StepState::Done || s.input.is_some())
            || s.input.as_ref().and_then(|v| v["tool"].as_str())
                .is_some_and(|tool| matches!(tool, "agents.ask" | "workflows.run"))
        {
            return Err(no_boundary());
        }
        let seen = match s.state {
            StepState::Done if s.output.is_some() && !s.ports.is_empty() => Seen::Left(s.ports.clone()),
            StepState::Skipped if s.ports.is_empty() => Seen::Dead,
            StepState::Waiting if s.kind == Kind::Each => Seen::Open,
            StepState::Failed | StepState::Stopped if !pass.closed && s.ports.is_empty() => {
                pass.unfinished.insert(i);
                continue;
            }
            _ => return Err(no_boundary()),
        };
        pass.seen.insert(i, seen);
    }
    for pass in passes.values() {
        if pass.closed && !plan.finished(pass.scope, &pass.seen, None) {
            return Err(no_boundary());
        }
        if !pass.unfinished.is_empty() {
            let runnable = plan.next(pass.scope, &pass.seen, None);
            if !pass.unfinished.iter().all(|i| runnable.contains(&Next::Run(*i))) {
                return Err(no_boundary());
            }
        }
    }
    Ok(Some(Checkpoint { loops }))
}

fn recorded_rounds(db: &Connection, plan: &Plan, i: usize, each: &Step) -> Result<Vec<Round>> {
    let cfg: EachConfig = plan.node(i).config().map_err(|_| no_boundary())?;
    let p = each.progress.as_ref().ok_or_else(no_boundary)?;
    let total = if cfg.until.is_some() && each.input.is_none() {
        Some(cfg.max.unwrap_or(10))
    } else if cfg.until.is_none() {
        each.input.as_ref().and_then(|v| v["items"].as_array()).and_then(|a| u32::try_from(a.len()).ok())
    } else {
        None
    };
    let width = if cfg.until.is_some() { 1 } else { cfg.concurrency.unwrap_or(1).clamp(1, 20) };
    let open = p.started.checked_sub(p.finished).ok_or_else(no_boundary)?;
    if cfg.on_item_error == Some(OnItemError::Continue)
        || p.failed != 0
        || total != Some(p.total)
        || p.started > p.total
        || open > width
        || (each.state == StepState::Waiting) != (open > 0)
        || each.state == StepState::Waiting
            && each
                .wait
                .as_ref()
                .is_none_or(|w| w.kind != WaitKind::Loop || w.key != format!("loop:{}", each.id))
        || each.state == StepState::Done
            && cfg.until.is_none()
            && p.finished != p.total
            && plan.body(i).next().is_some()
    {
        return Err(no_boundary());
    }
    let mut q = db.prepare_cached(
        "SELECT n, result, error, started_at, finished_at FROM workflow_rounds WHERE step_id=? ORDER BY n",
    )?;
    let rounds = q
        .query_map([&each.id], |row| {
            Ok(Round {
                n: row.get(0)?,
                result: row.get(1)?,
                error: row.get(2)?,
                started_at: row.get(3)?,
                finished_at: row.get(4)?,
            })
        })?
        .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
    let closed = rounds.iter().filter(|r| r.finished_at.is_some()).count();
    if rounds.len() != p.started as usize
        || closed != p.finished as usize
        || rounds.iter().enumerate().any(|(i, r)| {
            r.n as usize != i
                || r.error.is_some()
                || r.finished_at.is_some() != r.result.is_some()
                || cfg.until.is_some() && r.finished_at.is_some() != (i < closed)
                || r.result.as_deref().is_some_and(|v| serde_json::from_str::<Value>(v).is_err())
        })
    {
        return Err(no_boundary());
    }
    Ok(rounds)
}

impl<'a> Checkpoint<'a> {
    pub(super) fn waiting(&self) -> impl Iterator<Item = &'a Step> + '_ {
        self.loops.iter().filter_map(|(s, _)| (s.state == StepState::Waiting).then_some(*s))
    }

    pub(super) fn bind_evidence(
        &self,
        db: &Connection,
        run: &Run,
        kept: &[&Step],
        digest: &mut Sha256,
    ) -> Result<()> {
        for (each, rounds) in &self.loops {
            digest.update(serde_json::to_vec(&(&each.id, rounds))?);
        }
        let tags: HashSet<_> = kept.iter().map(|s| s.tag()).collect();
        let mut receipts = external::of_run(db, &run.id)?;
        receipts.sort_by(|a, b| a.id.cmp(&b.id));
        for r in receipts {
            if r.workspace_id.as_deref() != Some(run.workspace_id.as_str())
                || r.state != ReceiptState::Confirmed
                || !r.step.as_ref().is_some_and(|s| tags.contains(s))
            {
                return Err(no_boundary());
            }
            digest.update(serde_json::to_vec(&(r.id, r.step, r.state, r.attempts, r.updated_at))?);
        }
        // A linked receipt from a different run cannot prove what was done in this pass.
        if db
            .prepare_cached(
                "SELECT 1 FROM receipt_calls c JOIN receipts r ON r.id=c.receipt_id
             WHERE c.run_id=?1 AND (r.run_id IS NOT c.run_id OR r.workspace_id IS NOT c.workspace_id)",
            )?
            .exists([&run.id])?
        {
            return Err(no_boundary());
        }
        Ok(())
    }
}
