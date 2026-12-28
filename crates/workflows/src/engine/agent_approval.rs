//! Keep an approved background question bound to its workflow step across a stop or restart.

use super::store::{Run, Step};
use chausar_kernel::approval::{self, Approval, ApprovalEvent, ApprovalMachine, ApprovalState};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Actor, NewJob, Result, Tx};
use serde_json::{Value, json};

/// A crash may leave the policy request saved while the step still looks like it is running.
/// The original request digest includes the turn's key, even if the owner edited the request.
pub(super) fn find(db: &Connection, run: &Run, step: &Step, input: &Value) -> Result<Option<Approval>> {
    let mut q = db.prepare_cached(
        "SELECT id, actor, digest FROM approvals WHERE workspace_id=?1 AND tool='agents.ask'
         AND actor->>'$.kind'='workflow' AND actor->>'$.run_id'=?2 AND actor->>'$.step'=?3
         ORDER BY created_at DESC, rowid DESC",
    )?;
    let mut rows = q.query(params![run.workspace_id, run.id, step.tag()])?;
    while let Some(row) = rows.next()? {
        let actor: String = row.get(1)?;
        let digest: String = row.get(2)?;
        if digest == approval::request_digest(&run.workspace_id, &actor, "agents.ask", input) {
            return approval::get(db, &row.get::<_, String>(0)?).map(Some);
        }
    }
    Ok(None)
}

pub(super) fn stop(tx: &Tx, a: &Approval) -> Result<()> {
    match a.state {
        ApprovalState::Pending => {
            tx.advance::<ApprovalMachine>(&a.id, ApprovalEvent::Withdraw, Some("the run stopped"))?;
        }
        ApprovalState::Done => {
            if let Some(id) = a.result.as_ref().and_then(|v| v["run_id"].as_str()) {
                stop_agent(tx, &a.workspace_id, id)?;
            }
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn stop_agent(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    tx.enqueue(
        NewJob::new(ws, "workflows.stop_agent", json!({"id": id})).dedupe(format!("stop_agent:{id}")),
    )?;
    Ok(())
}

/// The approved call may already be underway when the workflow stops. Its result still needs
/// to be recorded, then any agent work it launched can be stopped.
pub(super) fn stop_late_agent(tx: &Tx, id: &str) -> Result<()> {
    let a = approval::get(tx, id)?;
    let Actor::Workflow { run_id, step: Some(tag), .. } = &a.actor else { return Ok(()) };
    if a.tool != "agents.ask" || a.state != ApprovalState::Done {
        return Ok(());
    }
    let stopped = tx
        .prepare_cached(
            "SELECT 1 FROM workflow_runs r JOIN workflow_steps s ON s.run_id=r.id
         WHERE r.id=?1 AND r.workspace_id=?2 AND r.state='cancelled' AND s.state='stopped'
         AND s.kind IN ('agent', 'model')
         AND CASE WHEN s.iter='' THEN s.node_id ELSE s.node_id || '@' || s.iter END=?3",
        )?
        .exists(params![run_id, a.workspace_id, tag])?;
    if stopped {
        stop(tx, &a)?;
    }
    Ok(())
}
