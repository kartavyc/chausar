use crate::agent::Agent;
use crate::toolbox::{REVOKED, profile_allows};
use chausar_kernel::approval::{self, ApprovalEvent, ApprovalMachine, RecoverCommittedApproval};
use chausar_kernel::{Code, Error, Kernel, NewEvent, Result, Tx};
use rusqlite::params;
use serde_json::json;

const CLAIMED: &str = "tool_approval_revoked_while_running";

pub(super) fn revoke(tx: &Tx, before: &Agent, after: &Agent, native_restricted: bool) -> Result<()> {
    // The settings edit, an owner's answer and a job claim all use the same database writer.
    // A claimed job may already have acted. Let its handler record the actual outcome.
    let mut query = tx.prepare_cached(
        "SELECT a.id, a.tool, a.state, EXISTS (
            SELECT 1 FROM jobs j WHERE j.dedupe='approved:'||a.id AND j.kind='kernel.approved_call'
            AND j.state='running'
         ) FROM approvals a
         WHERE a.workspace_id=?1 AND a.actor->>'$.kind'='agent' AND a.actor->>'$.agent_id'=?2
         AND a.state IN ('pending','approved')",
    )?;
    let requests: Vec<(String, String, String, bool)> = query
        .query_map(params![after.workspace_id, after.id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (id, tool, state, claimed) in requests {
        let revoked = if tool == crate::permit::OP {
            native_restricted
        } else {
            profile_allows(&before.profile.tools, &tool) && !profile_allows(&after.profile.tools, &tool)
        };
        if !revoked {
            continue;
        }
        if state == "pending" {
            tx.advance::<ApprovalMachine>(&id, ApprovalEvent::Withdraw, Some(REVOKED))?;
        } else if claimed {
            tx.emit(NewEvent::new(&after.workspace_id, "approvals", CLAIMED, &id, json!({})))?;
        } else {
            fail(tx, &id, Error::new(Code::Denied, REVOKED))?;
        }
        tx.wake_jobs(&format!("approval:{id}"))?;
    }
    Ok(())
}

pub(super) fn recover(k: &Kernel) -> Result<()> {
    k.db().write(|tx| {
        let mut query = tx.prepare_cached(
            "SELECT a.id FROM approvals a WHERE a.state='approved' AND EXISTS (
               SELECT 1 FROM events e WHERE e.workspace_id=a.workspace_id AND e.entity_id=a.id
               AND e.topic='approvals' AND e.kind=?
             )",
        )?;
        let ids = query
            .query_map([CLAIMED], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let committed = k.ext::<RecoverCommittedApproval>();
        for id in ids {
            let request = approval::get(tx, &id)?;
            if let Some(proof) = committed.as_ref().filter(|proof| proof.0 == request.tool)
                && (proof.1)(tx, &request)?.is_some()
            {
                // The kernel will settle from its durable result without dispatching the tool.
                continue;
            }
            fail(tx, &id, Error::new(Code::Uncertain, "This work was stopped."))?;
            tx.wake_jobs(&format!("approval:{id}"))?;
        }
        Ok(())
    })
}

fn fail(tx: &Tx, id: &str, error: Error) -> Result<()> {
    tx.execute("UPDATE approvals SET result=? WHERE id=?", params![serde_json::to_string(&error)?, id])?;
    tx.advance::<ApprovalMachine>(id, ApprovalEvent::Fail, Some(&error.message))?;
    Ok(())
}
