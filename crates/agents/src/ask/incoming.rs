//! Admission happens in the writer after a duplicate key has been resolved,
//! before the conversation or run exists. No second queue or counter to repair.
use crate::run::OPEN;
use chausar_kernel::{Actor, Code, Error, Kernel, Result, Tx, kernel::WorkflowSender};
use rusqlite::params;

const AGENT_LIMIT: usize = 20;
const PERSON_LIMIT: usize = 2;

pub(crate) fn admit(k: &Kernel, tx: &Tx, ws: &str, agent: &str, by: &Actor) -> Result<()> {
    let Actor::Workflow { run_id, .. } = by else { return Ok(()) };
    let Some(lookup) = k.ext::<WorkflowSender>() else { return Ok(()) };
    let Some(sender) = lookup.0(tx, ws, run_id)? else { return Ok(()) };
    // runs_agent indexes the active states for this exact agent. Other asks,
    // including ordinary routines, never consume a messaging place.
    let mut q = tx.prepare_cached(&format!(
        "SELECT actor->>'$.run_id' FROM runs INDEXED BY runs_agent
         WHERE workspace_id=?1 AND agent_id=?2 AND state IN {OPEN}
           AND kind='ask' AND actor->>'$.kind'='workflow'"
    ))?;
    let mut total = 0;
    let mut same = 0;
    for row in q.query_map(params![ws, agent], |r| r.get::<_, String>(0))? {
        let Some(author) = lookup.0(tx, ws, &row?)? else { continue };
        total += 1;
        if author == sender {
            same += 1;
        }
        if total >= AGENT_LIMIT || same >= PERSON_LIMIT {
            let full = if same >= PERSON_LIMIT {
                Error::new(Code::RateLimited, "This agent already has two open requests from this sender.")
            } else {
                Error::new(Code::RateLimited, "This agent already has twenty open message requests.")
            };
            return Err(full.recovery(
                "Check Inbox. Let an earlier request finish or stop it before retrying this step.",
            ));
        }
    }
    Ok(())
}
