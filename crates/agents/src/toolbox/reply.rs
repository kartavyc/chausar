//! Match an owner's answer to a single admitted host receipt. The approval
//! and wait are visible together, even if answered before Toolbox::finish.
use super::{CallEvent, CallMachine, REVOKED, call_digest, run, waits};
use chausar_files::store::reply;
use chausar_kernel::approval::{Approval, ReplyReview};
use chausar_kernel::{Actor, Code, Error, Facts, Result, Setup, Tx};
use rusqlite::params;
use serde_json::Value;
use std::sync::Arc;

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(ReplyReview { private_call: reply::private_call, bind, load }));
}

fn denied() -> Error {
    Error::new(Code::Denied, REVOKED)
}

fn bind(tx: &Tx, a: &Approval, call: &str, input: &Value, facts: &Facts) -> Result<()> {
    let Actor::Agent { run_id, agent_id } = &a.actor else { return Err(denied()) };
    let digest = call_digest(&a.tool, input);
    if tx.execute(
        "UPDATE run_calls SET approval_id=?1 WHERE id=?2 AND workspace_id=?3 AND run_id=?4
         AND state='started' AND name='files.write' AND effect='write' AND NOT replay
         AND digest=?5 AND approval_id IS NULL AND EXISTS (
           SELECT 1 FROM runs WHERE id=?4 AND workspace_id=?3 AND agent_id=?6
             AND turn=run_calls.turn AND turn_open AND state='working')",
        params![a.id, call, a.workspace_id, run_id, digest, agent_id],
    )? != 1
    {
        return Err(denied());
    }
    reply::bind_review(tx, call, &a.id, &digest, input, facts)?;
    tx.advance::<CallMachine>(call, CallEvent::Ask, None)?;
    waits::on_approval(tx, a)
}

fn load(tx: &Tx, a: &Approval, call: &str) -> Result<(Value, Facts)> {
    let Actor::Agent { run_id, agent_id } = &a.actor else { return Err(denied()) };
    let run = run::in_workspace(tx, &a.workspace_id, run_id)?;
    let agent = crate::agent::in_workspace(tx, &a.workspace_id, agent_id)?;
    if run.agent_id != *agent_id
        || !crate::access::run_is_allowed(tx, &run)?
        || crate::access::limited(tx, &a.workspace_id, &crate::access::of_run(tx, run_id)?)?
        || agent.state != crate::agent::AgentState::Active
        || agent.hidden
        || !crate::only::within(run.tools.as_deref(), &a.tool)
        || !super::profile_allows(&agent.profile.tools, &a.tool)
    {
        return Err(denied());
    }
    let (input, facts, digest) = reply::load_review(tx, call, a)?;
    if digest != call_digest(&a.tool, &input) {
        return Err(denied());
    }
    Ok((input, facts))
}
