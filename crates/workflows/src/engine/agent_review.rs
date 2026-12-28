//! An ambiguous agent outcome belongs to the original agent run.

use super::store::{self, Run, Step};
use crate::def::Kind;
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Code, Error, Result};
use serde_json::{Value, json};

pub(super) fn link(id: &str, cost: i64) -> Value {
    json!({"agent_run": id, "agent_review_cost": cost})
}

pub(super) fn accounted(resume: Option<&Value>) -> Option<i64> {
    resume?.get("agent_review_cost")?.as_i64()
}

pub(super) fn linked(step: &Step) -> bool {
    accounted(step.resume.as_ref()).is_some()
}

pub(crate) struct Pending {
    pub agent_run: Option<String>,
}

pub(crate) enum Review {
    None,
    Ready,
    Pending(Pending),
}

impl Pending {
    pub fn error(&self) -> Error {
        match &self.agent_run {
            Some(_) => Error::new(Code::Uncertain, "The agent's work needs to be checked.").recovery(
                "Check what the agent did, add a note when continuing its work, and wait for it to finish.",
            ),
            None => Error::new(Code::Uncertain, "The original agent run is unavailable.")
                .recovery("Check what the agent did."),
        }
    }
}

/// Check the steps a retry would reopen, including already-started child workflows.
pub(crate) fn status(c: &Connection, run: &Run) -> Result<Review> {
    let mut q = c.prepare_cached(
        "WITH RECURSIVE retrying(id) AS (
            SELECT ?1
            UNION ALL
            SELECT child.id FROM retrying
            JOIN workflow_steps s ON s.run_id=retrying.id
            JOIN workflow_runs child ON child.parent_step_id=s.id
            WHERE s.state='failed' AND s.ports='[]' AND child.workspace_id=?2 AND child.state='failed'
        )
        SELECT s.* FROM retrying JOIN workflow_steps s ON s.run_id=retrying.id
        WHERE s.state='failed' AND s.ports='[]' AND s.kind IN ('agent','model')
        ORDER BY s.created_at, s.rowid",
    )?;
    let mut rows = q.query(params![run.id, run.workspace_id])?;
    let mut status = Review::None;
    while let Some(row) = rows.next()? {
        let step = store::load_step(row)?;
        if !requires_review(&step) {
            continue;
        }
        let agent_run = target(c, &run.workspace_id, &step)?;
        // Done is final. The agent checks the review note on runs.resume before it can get here.
        let done = if let Some(id) = &agent_run {
            c.prepare_cached(
                "SELECT 1 FROM events WHERE entity_id=? AND workspace_id=? AND topic='runs'
                 AND kind='state' AND data->>'$.to'='done'",
            )?
            .exists(params![id, run.workspace_id])?
        } else {
            false
        };
        if !done {
            return Ok(Review::Pending(Pending { agent_run }));
        }
        status = Review::Ready;
    }
    Ok(status)
}

pub(super) fn requires_review(step: &Step) -> bool {
    linked(step)
        || (matches!(step.kind, Kind::Agent | Kind::Model)
            && step.error.as_ref().is_some_and(|e| e.code == Code::Uncertain))
}

/// Older versions erased the link when closing the failed step. Recover only
/// from a keyed ask made by that exact workflow step in this workspace.
pub(super) fn target(c: &Connection, ws: &str, step: &Step) -> Result<Option<String>> {
    if let Some(id) = step.resume.as_ref().and_then(|r| r["agent_run"].as_str()) {
        return Ok(Some(id.into()));
    }
    if !c.prepare_cached("SELECT 1 FROM sqlite_schema WHERE type='table' AND name='runs'")?.exists([])? {
        return Ok(None);
    }
    let tag = step.tag();
    let prefix = format!("wf:{}:{tag}:", step.run_id);
    Ok(c.prepare_cached(
        "SELECT id FROM runs WHERE workspace_id=?1 AND kind='ask'
         AND actor->>'$.kind'='workflow' AND actor->>'$.run_id'=?2 AND actor->>'$.step'=?3
         AND substr(key,1,length(?4))=?4 ORDER BY created_at DESC, rowid DESC LIMIT 1",
    )?
    .query_row(params![ws, step.run_id, tag, prefix], |r| r.get(0))
    .optional()?)
}
