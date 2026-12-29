//! How work started and where, relative to the connected Chausar server.
//! A run can wait in the queue on one server and start on another.
use super::store::{Cause, Source};
use crate::routines::RoutineScriptStart;
use chausar_kernel::rusqlite::{self, Connection, Row, params};
use chausar_kernel::{Ms, Result, Tx, mark};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WorkflowStartHost {
    ThisServer,
    AnotherServer,
}

// Keep the engine lineage private. Only a mark specific to this start travels
// with a workspace. No device name, address or reusable identifier is needed.
fn stamp(lineage: &str, workspace: &str, id: &str, at: Ms) -> String {
    hex::encode(Sha256::digest(format!("{lineage}\0{workspace}\0{id}\0{at}")))
}

pub(crate) fn started(tx: &Tx, workspace: &str, id: &str) -> Result<()> {
    let mark = mark::lineage(tx)?.map(|line| stamp(&line, workspace, id, tx.now));
    tx.execute(
        "UPDATE workflow_runs SET started_at=?1, cause=json_set(cause,'$.start_mark',?2)
         WHERE id=?3 AND workspace_id=?4",
        params![tx.now, mark, id, workspace],
    )?;
    Ok(())
}

// Transitions stay on the original server during a workspace transfer. A
// database restore can copy them too, but starts a new line of history.
pub(crate) const COLUMNS: &str = "r.id AS start_id, r.workspace_id AS start_workspace,
    r.started_at AS start_time, CAST(r.cause->>'$.start_mark' AS TEXT) AS start_mark,
    (SELECT value FROM settings WHERE key='engine.lineage') AS lineage,
    EXISTS(SELECT 1 FROM settings WHERE key='engine.put_back.last') AS restored,
    EXISTS(SELECT 1 FROM transitions t WHERE t.entity_id=r.id AND t.workspace_id=r.workspace_id
        AND t.machine='workflow run' AND t.event='start' AND t.from_state='queued'
        AND t.to_state='running' AND t.at=r.started_at) AS local_start";

pub(crate) fn read(r: &Row) -> rusqlite::Result<Option<WorkflowStartHost>> {
    let Some(at) = r.get::<_, Option<Ms>>("start_time")? else { return Ok(None) };
    let local: bool = r.get("local_start")?;
    let Some(saved) = r.get::<_, Option<String>>("start_mark")? else {
        // For old runs the transition alone is evidence only on an unrestored server.
        return Ok((local && !r.get::<_, bool>("restored")?).then_some(WorkflowStartHost::ThisServer));
    };
    let Some(lineage) = r.get::<_, Option<String>>("lineage")? else { return Ok(None) };
    if !lineage.starts_with("lin_") || saved.len() != 64 || !saved.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(None);
    }
    let workspace: String = r.get("start_workspace")?;
    let id: String = r.get("start_id")?;
    Ok(match (local, saved == stamp(&lineage, &workspace, &id, at)) {
        (true, true) => Some(WorkflowStartHost::ThisServer),
        (false, false) => Some(WorkflowStartHost::AnotherServer),
        _ => None,
    })
}

pub(crate) fn for_run(db: &Connection, ws: &str, id: &str) -> Result<Option<WorkflowStartHost>> {
    Ok(db
        .prepare_cached(&format!("SELECT {COLUMNS} FROM workflow_runs r WHERE r.workspace_id=? AND r.id=?"))?
        .query_row([ws, id], read)?)
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WorkflowStartRoute {
    ScriptRequest,
    ScheduledScript,
    Webhook,
    AgentWebhook,
    Retry,
}

// Keep the engine's cause for policy and retries. Only the delivery namespace
// belongs in history. Its suffix can contain a sender's private field.
pub(crate) fn route(
    cause: &mut Cause,
    retry: bool,
    script: Option<RoutineScriptStart>,
) -> Option<WorkflowStartRoute> {
    use WorkflowStartRoute::*;
    let delivery = if cause.source == Source::Webhook { cause.key.take() } else { None };
    if retry {
        return Some(Retry);
    }
    match (cause.source, cause.by.as_str(), script) {
        (Source::Manual, "owner", Some(RoutineScriptStart::Request)) => Some(ScriptRequest),
        (Source::Schedule, "system:routines", Some(RoutineScriptStart::Check)) => Some(ScheduledScript),
        (Source::Webhook, "system:workflows", _) => {
            let key = delivery?;
            if key.starts_with("agent-call:") {
                Some(AgentWebhook)
            } else {
                key.starts_with("call:").then_some(Webhook)
            }
        }
        _ => None,
    }
}
