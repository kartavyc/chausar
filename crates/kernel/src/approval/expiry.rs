//! The deadline belongs to the request. A timer can arrive early after a
//! review, or late after a restart. Neither arrival grants permission.
use super::{Approval, ApprovalEvent, ApprovalMachine, ApprovalState, get};
use crate::kernel::OwnerDevices;
use crate::{Actor, Code, Ctx, Error, JobCtx, JobHandler, MINUTE, Ms, NewEvent, Outcome, Result, Tx};
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

pub(super) const UNATTENDED: Ms = 30 * MINUTE;

pub(super) fn expire_due(tx: &Tx, a: &Approval) -> Result<bool> {
    if a.state != ApprovalState::Pending || a.expires_at > tx.now {
        return Ok(false);
    }
    tx.advance::<ApprovalMachine>(&a.id, ApprovalEvent::Expire, None)?;
    tx.wake_jobs(&format!("approval:{}", a.id))?;
    Ok(true)
}

/// Do not turn the resumed turn's repeat into a new question, or into a
/// dispatch if someone relaxed policy while it was waiting. Compare the
/// saved arguments as JSON, so reordering object keys cannot bypass this.
pub(crate) fn expired_call(
    tx: &Tx,
    ws: &str,
    actor: &Actor,
    tool: &str,
    input: &Value,
) -> Result<Option<Error>> {
    let mut q = tx.prepare_cached(
        "SELECT id, input FROM approvals WHERE workspace_id=? AND actor=? AND tool=?
         AND (state='expired' OR (state='pending' AND expires_at<=?))",
    )?;
    let mut rows = q.query(params![ws, serde_json::to_string(actor)?, tool, tx.now])?;
    while let Some(row) = rows.next()? {
        if &crate::json_col::<Value>(row, "input")? == input {
            let id: String = row.get(0)?;
            expire_due(tx, &get(tx, &id)?)?;
            return Ok(Some(Error::new(
                Code::Denied,
                "The owner review for this request has already ended.",
            )));
        }
    }
    Ok(None)
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct WatchApproval {
    id: String,
    seen: String,
    /// Compare the version displayed. Only the engine sets the new deadline.
    expires_at: Ms,
}

pub(crate) fn watch(c: &Ctx, i: WatchApproval) -> Result<bool> {
    let ws = c.workspace()?;
    c.write(|tx| {
        let current = match (c.authenticated_device(), c.k.ext::<OwnerDevices>()) {
            (Some(id), Some(devices)) => (devices.0)(tx, id)?.is_some(),
            _ => c.is_host_owner(),
        };
        if !current
            || c.actor != Actor::Owner
            || c.approval().is_some()
            || c.model_request().is_some()
            || c.is_local_script()
        {
            return Err(Error::new(Code::Denied, "Only the owner can use this."));
        }
        let a = get(tx, &i.id)?;
        if a.workspace_id != ws {
            return Err(Error::not_found("request", &i.id));
        }
        if a.state != ApprovalState::Pending
            || expire_due(tx, &a)?
            || i.seen.is_empty()
            || a.facts.bound.as_ref() != Some(&i.seen)
            || a.expires_at != i.expires_at
            || crate::hold::is_held(tx, ws)?
            || crate::base::workspace(tx, ws)?.state != crate::base::WorkspaceState::Active
        {
            return Ok(false);
        }
        // Only interactive jobs carry the original cutoff. Legacy and
        // detached requests keep their stored deadlines, even across restarts.
        let limit: Option<Ms> = tx
            .prepare_cached(
                "SELECT payload->>'$.review_until' FROM jobs WHERE dedupe=? AND workspace_id=?
                 AND kind='kernel.approval_expiry' AND state IN ('queued','running','waiting')",
            )?
            .query_row(params![format!("expiry:{}", i.id), ws], |r| r.get(0))
            .optional()?
            .flatten();
        let Some(limit) = limit else { return Ok(false) };
        let until = limit.min(tx.now + UNATTENDED);
        if until <= a.expires_at || a.expires_at < a.created_at + UNATTENDED {
            return Ok(false);
        }
        tx.execute(
            "UPDATE approvals SET expires_at=?, updated_at=? WHERE id=?",
            params![until, tx.now, i.id],
        )?;
        tx.emit(NewEvent::new(ws, "approvals", "watching", &i.id, json!({"expires_at":until})))?;
        Ok(true)
    })
}

pub(crate) struct ApprovalExpiry;
#[async_trait::async_trait]
impl JobHandler for ApprovalExpiry {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let id = job.payload::<crate::op::ById>()?.id;
        job.k.db().write(|tx| {
            let a = get(tx, &id)?;
            if job.job.workspace_id.as_deref() != Some(a.workspace_id.as_str()) {
                return Err(Error::not_found("request", &id));
            }
            if a.state == ApprovalState::Pending && !expire_due(tx, &a)? {
                return Ok(Outcome::Again { at: a.expires_at });
            }
            Outcome::done()
        })
    }
}
