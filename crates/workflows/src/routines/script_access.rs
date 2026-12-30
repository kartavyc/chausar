//! Pin the agent and its access at the start of the check, including when the routine uses a name.
use super::{Routine, RoutineAction, script};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Error, Kernel, Result, Tx};
use chausar_server::script_access::{Binding, Policy, changed};
use serde_json::Value;

pub(super) fn target(k: &Kernel, db: &Connection, r: &Routine) -> Result<Option<Binding>> {
    let RoutineAction::Agent { agent_id, .. } = &r.body.action else { return Ok(None) };
    let resolve = k
        .ext::<chausar_server::RoutineScriptAgent>()
        .ok_or_else(|| Error::internal("routine script agent resolver is not registered"))?;
    let agent = (resolve.0)(db, &r.workspace_id, agent_id.as_deref())?;
    Policy::read(db)?.binding(&agent).map(Some)
}

// Only the engine supplies these fields on a routine occurrence. A reviewed script must still
// have the same approval when its queued request reaches agents.ask and when its turn opens.
pub(super) fn queued(k: &Kernel, tx: &Tx, ws: &str, id: &str, agent: &str) -> Result<Option<Binding>> {
    let (routine, saved, approval): (String, Option<String>, Option<String>) = tx.query_row(
        "SELECT routine_id, input->>'$.script_access', input->>'$.script_approval'
         FROM workflow_runs WHERE workspace_id=? AND id=? AND routine_id IS NOT NULL",
        [ws, id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    if let Some(saved) = saved {
        if let Some(expected) = approval {
            let r = super::get(tx, ws, &routine)?;
            script::check_queued(k, tx, &r, &expected)?;
        }
        return Ok(Some(serde_json::from_str(&saved)?));
    }
    // Requests queued before this preference existed had no binding. Only the original
    // unchanged default can cover them, never a later off/on cycle.
    if tx.prepare_cached(
        "SELECT 1 FROM routine_log WHERE routine_id=? AND run_id=? AND provenance->>'$.script' IS NOT NULL",
    )?.exists(params![routine, id])? {
        return Policy::original_binding(tx, agent).map(Some);
    }
    Ok(None)
}

pub(super) fn pin(
    input: &mut serde_json::Map<String, Value>,
    request: Option<&Binding>,
    decision: Option<&script::Decision>,
) -> Result<Option<String>> {
    let checked = decision.and_then(|d| d.binding.as_ref());
    if request.is_some() && checked.is_some() && request != checked {
        return Err(changed());
    }
    let Some(binding) = request.or(checked) else { return Ok(None) };
    input.insert("script_access".into(), serde_json::to_value(binding)?);
    if let Some(d) = decision {
        input.insert("script_approval".into(), Value::String(d.approval.fingerprint()?));
    }
    Ok(Some(binding.agent.clone()))
}
