//! Prove the pass boundary before carrying a loop journal into another run.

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

pub(super) struct Checkpoint<'a> {
    pub(super) step: &'a Step,
    rounds: Vec<Round>,
}

pub(super) fn checkpoint<'a>(
    db: &Connection,
    previous: &Definition,
    plan: &Plan,
    changes: &[Change],
    all: &'a [Step],
    failed: &Step,
) -> Result<Option<Checkpoint<'a>>> {
    let mut loops = plan.def.nodes.iter().enumerate().filter(|(_, n)| n.kind == Kind::Each);
    let Some((scope, node)) = loops.next() else {
        return if all.iter().all(|s| s.iter.is_empty()) { Ok(None) } else { Err(no_boundary()) };
    };
    // A loop has one open pass, with no partially abandoned passes to reconstruct.
    let cfg: EachConfig = node.config().map_err(|_| no_boundary())?;
    if loops.next().is_some()
        || cfg.concurrency.unwrap_or(1) > 1
        || cfg.on_item_error == Some(OnItemError::Continue)
        || previous.settings != plan.def.settings
        || !previous.nodes.iter().map(|n| &n.id).eq(plan.def.nodes.iter().map(|n| &n.id))
        || settings_changed(changes, &node.id)
        || changes.iter().any(|c| c.field.as_deref() == Some("join"))
    {
        return Err(no_boundary());
    }
    let each = all
        .iter()
        .find(|s| s.node_id == node.id && s.iter.is_empty() && s.kind == Kind::Each)
        .ok_or_else(no_boundary)?;
    let p = each.progress.as_ref().ok_or_else(no_boundary)?;
    let open = format!("{}:{}", each.node_id, p.finished);
    let total = if cfg.until.is_some() && each.input.is_none() {
        Some(cfg.max.unwrap_or(10))
    } else if cfg.until.is_none() {
        each.input.as_ref().and_then(|v| v["items"].as_array()).and_then(|a| u32::try_from(a.len()).ok())
    } else {
        None
    };
    if each.state != StepState::Waiting
        || each.wait.as_ref().is_none_or(|w| w.kind != WaitKind::Loop || w.key != format!("loop:{}", each.id))
        || p.failed != 0
        || p.started.checked_sub(p.finished) != Some(1)
        || total != Some(p.total)
        || p.started > p.total
        || failed.iter != open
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
    if rounds.len() != p.started as usize {
        return Err(no_boundary());
    }
    for (i, r) in rounds.iter().enumerate() {
        let finished = i < p.finished as usize;
        if r.n as usize != i
            || r.error.is_some()
            || r.finished_at.is_some() != finished
            || r.result.as_deref().is_some_and(|v| serde_json::from_str::<Value>(v).is_err())
            || r.result.is_some() != finished
        {
            return Err(no_boundary());
        }
    }

    let mut journal = vec![HashMap::new(); rounds.len()];
    let prefix = format!("{}:", each.node_id);
    for s in all {
        let i = plan.find(&s.node_id).ok_or_else(no_boundary)?;
        if plan.node(i).kind != s.kind
            // Child runs may have their own unresolved work. Require review rather than starting
            // another run when a child may already have been admitted.
            || matches!(s.kind, Kind::Agent | Kind::Model | Kind::Workflow)
                && (s.state == StepState::Done || s.input.is_some())
            || s.input.as_ref().and_then(|v| v["tool"].as_str())
                .is_some_and(|tool| matches!(tool, "agents.ask" | "workflows.run"))
        {
            return Err(no_boundary());
        }
        if s.iter.is_empty() && plan.scope(i).is_none() {
            continue;
        }
        let n = s
            .iter
            .strip_prefix(&prefix)
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|n| *n < journal.len() && s.iter == format!("{prefix}{n}"))
            .ok_or_else(no_boundary)?;
        if plan.scope(i) != Some(scope) {
            return Err(no_boundary());
        }
        let seen = match s.state {
            StepState::Done if s.output.is_some() && !s.ports.is_empty() => Seen::Left(s.ports.clone()),
            StepState::Skipped if s.ports.is_empty() => Seen::Dead,
            StepState::Failed | StepState::Stopped if n == p.finished as usize => Seen::Open,
            _ => return Err(no_boundary()),
        };
        journal[n].insert(i, seen);
    }
    let (active, earlier) = journal.split_last_mut().ok_or_else(no_boundary)?;
    if earlier.iter().any(|seen| !plan.finished(Some(scope), seen, None)) {
        return Err(no_boundary());
    }
    let unfinished: HashSet<usize> =
        active.extract_if(|_, seen| *seen == Seen::Open).map(|(i, _)| i).collect();
    let runnable: HashSet<usize> = plan
        .next(Some(scope), active, None)
        .into_iter()
        .filter_map(|n| if let Next::Run(i) = n { Some(i) } else { None })
        .collect();
    if !unfinished.is_subset(&runnable) {
        return Err(no_boundary());
    }
    Ok(Some(Checkpoint { step: each, rounds }))
}

impl Checkpoint<'_> {
    pub(super) fn bind_evidence(
        &self,
        db: &Connection,
        run: &Run,
        kept: &[&Step],
        digest: &mut Sha256,
    ) -> Result<()> {
        digest.update(serde_json::to_vec(&self.rounds)?);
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
