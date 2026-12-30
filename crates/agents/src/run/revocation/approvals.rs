use crate::agent::{Agent, ManagementMode};
use crate::toolbox::{REVOKED, profile_allows};
use chausar_kernel::approval::{
    self, ApprovalEvent, ApprovalMachine, RecoverCommittedApproval, TOOL_DISPATCHED,
    TOOL_REVOKED_WHILE_RUNNING,
};
use chausar_kernel::{Code, Error, Kernel, NewEvent, Result, Tx};
use rusqlite::params;
use serde_json::json;

pub(super) fn revoke_native(tx: &Tx, run: &crate::run::Run) -> Result<()> {
    crate::permit::abandoned(tx, &run.id)?;
    // An approved native request still has to be validated before it can release the program.
    // The validator has no side effects. Fail it even if it has already started.
    let mut query = tx.prepare_cached(
        "SELECT id FROM approvals WHERE workspace_id=?1 AND tool=?2 AND state='approved'
         AND actor->>'$.kind'='agent' AND actor->>'$.run_id'=?3",
    )?;
    let ids = query
        .query_map(params![run.workspace_id, crate::permit::OP, run.id], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for id in ids {
        fail(tx, &id, Error::new(Code::Denied, REVOKED))?;
        tx.wake_jobs(&format!("approval:{id}"))?;
    }
    Ok(())
}

pub(super) fn revoke(tx: &Tx, before: &Agent, after: &Agent, native_restricted: bool) -> Result<()> {
    // The settings edit and dispatch use the same database writer. Once dispatched, leave the
    // approval open for the handler's actual outcome and fence any further action durably.
    let mut query = tx.prepare_cached(
        "SELECT a.id, a.tool, a.state, EXISTS (
            SELECT 1 FROM events e WHERE e.workspace_id=a.workspace_id AND e.entity_id=a.id
            AND e.topic='approvals' AND e.kind IN (?3,?4)
         ) FROM approvals a
         WHERE a.workspace_id=?1 AND a.actor->>'$.kind'='agent' AND a.actor->>'$.agent_id'=?2
         AND a.state IN ('pending','approved')",
    )?;
    let requests: Vec<(String, String, String, bool)> = query
        .query_map(
            params![after.workspace_id, after.id, TOOL_DISPATCHED, TOOL_REVOKED_WHILE_RUNNING],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )?
        .collect::<rusqlite::Result<_>>()?;
    for (id, tool, state, dispatched) in requests {
        let revoked = if tool == crate::permit::OP {
            native_restricted
        } else if profile_allows(&before.profile.tools, &tool) && !profile_allows(&after.profile.tools, &tool)
        {
            true
        } else if before.profile.management.mode > after.profile.management.mode
            && crate::agent::management::managed(&tool)
        {
            // Keep self edits, and keep direct chat requests when only check-ins were disabled.
            let request = approval::get(tx, &id)?;
            let own = tool == "agents.update" && request.input["id"].as_str() == Some(after.id.as_str());
            !own && (after.profile.management.mode == ManagementMode::Off
                || !tx
                    .prepare_cached(
                        "SELECT 1 FROM runs WHERE workspace_id=? AND agent_id=? AND id=? AND kind='chat'",
                    )?
                    .exists(params![after.workspace_id, after.id, request.actor.run_id()])?)
        } else {
            false
        };
        if !revoked {
            continue;
        }
        revoke_request(tx, &after.workspace_id, &id, &state, dispatched)?;
    }
    Ok(())
}

/// The same dispatch fence applies even if a script's turn has already ended or delegated work.
pub(crate) fn revoke_script_approvals(tx: &Tx, roots: &[String]) -> Result<()> {
    let mut query = tx.prepare_cached(
        "SELECT a.id, a.workspace_id, a.state, EXISTS (
            SELECT 1 FROM events e WHERE e.workspace_id=a.workspace_id AND e.entity_id=a.id
            AND e.topic='approvals' AND e.kind IN (?2,?3)
         ) FROM approvals a JOIN runs r ON r.id=a.actor->>'$.run_id' AND r.workspace_id=a.workspace_id
         WHERE a.actor->>'$.kind'='agent' AND a.state IN ('pending','approved')
         AND r.root_run_id IN (SELECT value FROM json_each(?1))",
    )?;
    let requests: Vec<(String, String, String, bool)> = query
        .query_map(
            params![serde_json::to_string(roots)?, TOOL_DISPATCHED, TOOL_REVOKED_WHILE_RUNNING],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?
        .collect::<rusqlite::Result<_>>()?;
    for (id, ws, state, dispatched) in requests {
        revoke_request(tx, &ws, &id, &state, dispatched)?;
    }
    Ok(())
}

fn revoke_request(tx: &Tx, ws: &str, id: &str, state: &str, dispatched: bool) -> Result<()> {
    if state == "pending" {
        tx.advance::<ApprovalMachine>(id, ApprovalEvent::Withdraw, Some(REVOKED))?;
    } else if dispatched {
        tx.emit(NewEvent::new(ws, "approvals", TOOL_REVOKED_WHILE_RUNNING, id, json!({})))?;
    } else {
        fail(tx, id, Error::new(Code::Denied, REVOKED))?;
    }
    tx.wake_jobs(&format!("approval:{id}"))?;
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
            .query_map([TOOL_REVOKED_WHILE_RUNNING], |row| row.get::<_, String>(0))?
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
