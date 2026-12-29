//! A private reply cannot outlive the connection holding its draft. Only an
//! opaque receipt and the stamp of the review belong in the durable journal.
use super::*;
use crate::kernel::OwnerDevices;

/// The agent host owns the original call and the temporary draft. Binding
/// the two and opening the wait must commit together with the approval.
pub struct ReplyReview {
    pub private_call: fn(&Connection, &str, &str, &str) -> Result<bool>,
    pub bind: fn(&Tx, &Approval, &str, &Value, &Facts) -> Result<()>,
    pub load: fn(&Tx, &Approval, &str) -> Result<(Value, Facts)>,
}

/// A provider can report a step before the host has classified it. Expectations
/// alone say nothing about whether its bytes belong to the workspace.
pub fn reply_write(name: &str, input: &Value) -> bool {
    name == "files.write" && input["attach_to_reply"] == true
}

/// Only for stored receipts. The host strips all expectations from private
/// calls, including checked revisions, and keeps them on ordinary edits.
pub fn private_receipt(name: &str, input: &Value) -> bool {
    reply_write(name, input)
        && input["expect_id"].is_null()
        && input["expect_version"].as_u64().unwrap_or(0) == 0
}

pub fn private_reply(a: &Approval) -> bool {
    matches!(a.actor, Actor::Agent { .. }) && private_receipt(&a.tool, &a.input)
}

pub(super) fn private_request(k: &Kernel, tx: &Tx, a: &Ask) -> Result<bool> {
    let Actor::Agent { run_id, .. } = a.actor else { return Ok(false) };
    if !reply_write(a.tool, a.input) {
        return Ok(false);
    }
    let host = k.ext::<ReplyReview>().ok_or_else(revoked)?;
    (host.private_call)(tx, a.ws, run_id, a.tool_call.ok_or_else(revoked)?)
}

pub(super) fn receipt(facts: &Facts) -> (Value, Facts) {
    (
        json!({"attach_to_reply":true}),
        Facts { bound: facts.bound.clone(), effect: facts.effect, ..Default::default() },
    )
}

pub(super) fn reviewer(c: &Ctx, tx: &Tx) -> Result<()> {
    if c.actor == Actor::Owner
        && c.approval().is_none()
        && c.model_request().is_none()
        && !c.is_local_script()
        && match (c.authenticated_device(), c.k.ext::<OwnerDevices>()) {
            (Some(id), Some(devices)) => (devices.0)(tx, id)?.is_some(),
            _ => c.is_host_owner(),
        }
    {
        return Ok(());
    }
    Err(revoked())
}

/// Re-read under the writer lock. In particular a list fetched just before
/// Stop must never resurrect a withdrawn review from a reader snapshot.
pub(crate) fn for_review(c: &Ctx, a: &Approval) -> Result<Approval> {
    c.write(|tx| {
        reviewer(c, tx)?;
        let current = get(tx, &a.id)?;
        if current.state != ApprovalState::Pending
            || current.workspace_id != a.workspace_id
            || current.expires_at <= tx.now
            || !private_reply(&current)
        {
            return Err(revoked());
        }
        restore(&c.k, tx, current)
    })
}

pub(super) fn restore(k: &Kernel, tx: &Tx, mut a: Approval) -> Result<Approval> {
    let call = original_call(tx, &a)?.ok_or_else(revoked)?;
    let host = k.ext::<ReplyReview>().ok_or_else(revoked)?;
    let (input, facts) = (host.load)(tx, &a, &call)?;
    if !reply_write(&a.tool, &input) || a.facts.bound.is_none() || facts.bound != a.facts.bound {
        return Err(revoked());
    }
    a.input = input;
    a.facts = facts;
    Ok(a)
}

/// Check the current grant, the original authors, and the reviewed records
/// inside the write that stages the approved bytes.
pub fn check_reply_approval(c: &Ctx, tx: &Tx) -> Result<()> {
    let id = c.approval().ok_or_else(revoked)?;
    let a = get(tx, id)?;
    if !private_reply(&a)
        || a.state != ApprovalState::Approved
        || a.actor != c.actor
        || c.workspace()? != a.workspace_id
        || original_call(tx, &a)?.as_deref() != c.tool_call()
    {
        return Err(revoked());
    }
    let a = restore(&c.k, tx, a)?;
    crate::shown::hold(&c.k, tx, &a.workspace_id, &a.facts)?;
    if let Some(error) = policy_denial(c, tx, &a.tool, &a.facts, &a.agents)? {
        return Err(error);
    }
    Ok(())
}

/// Earlier engines could also have left the entire private write on a
/// card. Do not replay it or expose the old payload through history.
pub(super) fn recover(tx: &Tx) -> Result<()> {
    let mut q = tx.prepare(
        "SELECT id FROM approvals WHERE tool='files.write'
        AND actor->>'$.kind'='agent' AND json_type(input,'$.attach_to_reply')='true'
        AND input->>'$.expect_id' IS NULL AND coalesce(input->>'$.expect_version',0)=0
        AND (state IN ('pending','approved') OR json_type(input,'$.path') IS NOT NULL)",
    )?;
    let ids = q.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for id in ids {
        let a = get(tx, &id)?;
        let (input, facts) = receipt(&a.facts);
        tx.execute(
            "UPDATE approvals SET input=?,facts=? WHERE id=?",
            params![input.to_string(), serde_json::to_string(&facts)?, id],
        )?;
        match a.state {
            ApprovalState::Pending => {
                tx.advance::<ApprovalMachine>(&id, ApprovalEvent::Withdraw, None)?;
                tx.wake_jobs(&format!("approval:{id}"))?;
            }
            ApprovalState::Approved => complete(tx, &id, &Err(revoked()))?,
            _ => {}
        }
    }
    Ok(())
}
