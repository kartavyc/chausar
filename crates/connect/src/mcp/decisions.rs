//! Retire outstanding decisions in the transaction that removes their installation.

use super::{McpServer, get, list};
use chausar_kernel::approval::{
    Approval, ApprovalEvent, ApprovalMachine, BindSource, TOOL_DISPATCHED, TOOL_REVOKED_WHILE_RUNNING,
};
use chausar_kernel::rusqlite::{self, params};
use chausar_kernel::{Code, Error, Facts, NewEvent, Result, Setup, Tx};
use serde_json::{Value, json};
use std::sync::Arc;

const LIBRARY: &[&str] = &["mcp.test", "mcp.resources", "mcp.read_resource", "mcp.prompts", "mcp.get_prompt"];

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(BindSource { bind: bind_source, legacy_matches }));
}

fn bind_source(
    db: &rusqlite::Connection,
    workspace: &str,
    name: &str,
    input: &Value,
    facts: &Facts,
) -> Result<Option<String>> {
    let wrapped = name == "tools.call";
    let (name, input) =
        if wrapped { (input["name"].as_str().unwrap_or_default(), &input["input"]) } else { (name, input) };
    if LIBRARY.contains(&name) {
        let id = input["id"].as_str().unwrap_or_default();
        let server = get(db, workspace, id)?;
        server.ensure_policy()?;
        return Ok(Some(server.id));
    }
    if !name.strip_prefix("mcp.").is_some_and(|name| name.contains('.')) {
        return Ok(None);
    }
    // Discovery and review may have yielded to removal or reinstallation. Match the facts of a
    // direct call to the live catalogue before it can write a new approval.
    let server = if let Some(id) = &facts.approval_source {
        get(db, workspace, id)?
    } else if wrapped {
        list(db, workspace)?
            .into_iter()
            .find(|s| s.tools.iter().any(|t| t.tool == name))
            .ok_or_else(|| Error::not_found("tool", name))?
    } else {
        return Err(Error::not_found("tool", name));
    };
    if !server.available()
        || !server.tools.iter().any(|t| t.tool == name && (wrapped || t.access_id == facts.object_id))
    {
        return Err(Error::not_found("tool", name));
    }
    // The generic tools.call preview cannot bind the nested actions. A direct
    // request for the batch goes through its own review and permission checks.
    if wrapped && server.tools.iter().any(|t| t.tool == name && t.name == super::email::BATCH) {
        return Err(super::email::batch::invalid());
    }
    Ok(Some(server.id))
}

fn legacy_matches(db: &rusqlite::Connection, req: &Approval, source: &str, asked_at: i64) -> Result<bool> {
    // A request made under a reusable name cannot approve a later installation of that name.
    Ok(!db
        .prepare_cached(
            "SELECT 1 FROM events WHERE workspace_id=? AND entity_id=? AND topic='mcp_servers'
         AND kind='created' AND seq>?",
        )?
        .exists(params![req.workspace_id, source, asked_at])?)
}

pub(super) fn dismiss(tx: &Tx, server: &McpServer) -> Result<()> {
    let mut query = tx.prepare_cached(
        "WITH candidates AS (
           SELECT a.id, a.state, a.facts, asked.data->>'$.source_id' AS source_id, asked.seq,
                  CASE WHEN a.tool='tools.call' THEN a.input->>'$.name' ELSE a.tool END AS name,
                  CASE WHEN a.tool='tools.call' THEN a.input->>'$.input.id' ELSE a.input->>'$.id' END AS target
           FROM approvals a LEFT JOIN events asked ON asked.entity_id=a.id AND asked.workspace_id=a.workspace_id
                AND asked.topic='approvals' AND asked.kind='created'
           WHERE a.workspace_id=?1 AND a.state IN ('pending','approved')
             AND (substr(a.tool,1,4)='mcp.' OR a.tool='tools.call')
         )
         SELECT a.id, a.state,
                EXISTS (SELECT 1 FROM jobs j WHERE j.workspace_id=?1 AND j.kind='kernel.approved_call'
                        AND j.dedupe='approved:'||a.id AND (j.attempts>0 OR j.state='running'))
                  OR EXISTS (SELECT 1 FROM events e WHERE e.workspace_id=?1 AND e.entity_id=a.id
                             AND e.topic='approvals' AND e.kind=?6),
                EXISTS (SELECT 1 FROM events e WHERE e.workspace_id=?1 AND e.entity_id=a.id
                        AND e.topic='approvals' AND e.kind=?7)
         FROM candidates a
         WHERE a.source_id=?2 OR (a.source_id IS NULL AND (
           (a.target=?2 AND a.name IN (SELECT value FROM json_each(?4))) OR
           (substr(a.name,1,length(?3))=?3 AND (
             a.facts->>'$.object_id' IN (SELECT value FROM json_each(?5)) OR
             EXISTS (SELECT 1 FROM events installed WHERE installed.workspace_id=?1
                     AND installed.topic='mcp_servers' AND installed.kind='created'
                     AND installed.entity_id=?2 AND installed.seq<a.seq)
           ))
         ))",
    )?;
    // Legacy decisions lack an installation ID. Use the unchanged tool access ID or the
    // namespace, bounded by the installation event so name reuse cannot absorb older requests.
    let access: Vec<_> = server
        .tools
        .iter()
        .chain(&server.withheld)
        .chain(&server.not_offered)
        .filter_map(|t| t.access_id.as_deref())
        .collect();
    let decisions = query
        .query_map(
            params![
                server.workspace_id,
                server.id,
                format!("mcp.{}.", server.name),
                serde_json::to_string(LIBRARY)?,
                serde_json::to_string(&access)?,
                TOOL_DISPATCHED,
                TOOL_REVOKED_WHILE_RUNNING,
            ],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, bool>(2)?,
                    r.get::<_, bool>(3)?,
                ))
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, state, claimed, revoked) in decisions {
        if state == "pending" {
            tx.advance::<ApprovalMachine>(&id, ApprovalEvent::Withdraw, None)?;
        } else if !claimed {
            let error = Error::new(Code::Denied, "This piece of work may not use that tool.");
            tx.execute(
                "UPDATE approvals SET result=? WHERE id=?",
                params![serde_json::to_string(&error)?, id],
            )?;
            tx.advance::<ApprovalMachine>(&id, ApprovalEvent::Fail, Some(&error.message))?;
        } else if !revoked {
            // A claimed job owns the outcome. Fence any further dispatch while allowing the
            // handler or receipt recovery to report what actually happened.
            tx.emit(NewEvent::new(
                &server.workspace_id,
                "approvals",
                TOOL_REVOKED_WHILE_RUNNING,
                &id,
                json!({}),
            ))?;
        }
        tx.wake_jobs(&format!("approval:{id}"))?;
    }
    Ok(())
}
