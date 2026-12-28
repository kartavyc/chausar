//! An owner pause is distinct from the review required after a move or restore.
//! Hold changes and the run sweep share the writer with run admission.
use super::{Hold, Why, get, put, release};
use crate::{Actor, Code, Ctx, Effect, Empty, Error, Op, Result, Setup, base};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum WorkspaceInbound {
    AsConfigured,
    Refused,
}

#[derive(Serialize, JsonSchema)]
struct WorkspacePause {
    workspace_id: String,
    revision: String,
    hold: Option<Hold>,
    inbound: WorkspaceInbound,
    running_jobs: u32,
    stopped_runs: u32,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetWorkspacePaused {
    revision: String,
    paused: bool,
}

fn status(c: &Ctx, db: &Connection) -> Result<WorkspacePause> {
    let owner = matches!(c.actor, Actor::Owner) && c.approval().is_none() && c.model_request().is_none();
    let current = match c.authenticated_device() {
        Some(id) if owner => db
            .prepare_cached("SELECT 1 FROM devices WHERE id=? AND role='owner' AND revoked_at IS NULL")?
            .exists([id])?,
        _ => owner && c.is_host_owner(),
    };
    if !current {
        return Err(Error::new(Code::Denied, "Only the owner can use this."));
    }
    let ws = c.workspace()?;
    let workspace = base::workspace(db, ws)?;
    if workspace.state != base::WorkspaceState::Active {
        return Err(Error::not_found("workspace", ws));
    }
    // The event sequence also distinguishes two pauses at the same clock time.
    let seq: i64 = db.query_row(
        "SELECT coalesce(max(seq),0) FROM events WHERE entity_id=?1 AND workspace_id=?1 AND topic='holds'",
        [ws],
        |row| row.get(0),
    )?;
    let running_jobs = db.query_row(
        "SELECT count(*) FROM jobs WHERE workspace_id=? AND state='running' AND kind<>'kernel.forget_again'",
        [ws],
        |row| row.get(0),
    )?;
    let hold = get(db, ws)?;
    let inbound = if hold.as_ref().is_some_and(|h| h.why == Why::Operator) {
        WorkspaceInbound::Refused
    } else {
        WorkspaceInbound::AsConfigured
    };
    Ok(WorkspacePause {
        workspace_id: ws.into(),
        revision: format!("{ws}:{}:{seq}", workspace.updated_at),
        hold,
        inbound,
        running_jobs,
        stopped_runs: 0,
    })
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("workspaces.pause_status", "Check the workspace pause").ui_only().owner_only(),
        |c: Ctx, _: Empty| async move {
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                status(&c, &snapshot)
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "workspaces.set_paused", "Pause or resume this workspace")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: SetWorkspacePaused| async move {
            c.write(|tx| {
                let current = status(&c, tx)?;
                let ws = &current.workspace_id;
                if current.revision != i.revision {
                    return Err(Error::conflict("The workspace changed. Check its status again."));
                }
                let mut stopped_runs = 0;
                match (i.paused, current.hold.as_ref().map(|h| h.why)) {
                    (true, None | Some(Why::Operator)) => {
                        if current.hold.is_none() {
                            put(tx, ws, Why::Operator)?;
                            stop_approved_calls(tx, ws)?;
                        }
                        for module in c.k.modules() {
                            stopped_runs += module.pause_workspace(tx, ws)?;
                        }
                    }
                    (false, Some(Why::Operator)) => {
                        for module in c.k.modules() {
                            module.resume_workspace(tx, ws)?;
                        }
                        release(tx, ws)?;
                    }
                    (false, None) => return Ok(current),
                    _ => return Err(protected()),
                }
                Ok(WorkspacePause { stopped_runs, ..status(&c, tx)? })
            })
        },
    );
}

/// An approval job can already be queued, or past dispatch and still sending.
/// Block any later dispatch while preserving the actual result of an action in flight.
fn stop_approved_calls(tx: &crate::Tx, ws: &str) -> Result<()> {
    let mut q = tx.prepare(
        "SELECT id FROM approvals WHERE workspace_id=? AND state='approved'
         AND actor->>'$.kind' IN ('agent','workflow')",
    )?;
    let ids = q.query_map([ws], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for id in ids {
        tx.emit(crate::NewEvent::new(
            ws,
            "approvals",
            crate::approval::TOOL_REVOKED_WHILE_RUNNING,
            &id,
            serde_json::json!({}),
        ))?;
    }
    Ok(())
}

pub(super) fn protected() -> Error {
    Error::conflict("A move or restore needs a separate review in Settings, Data.")
}

pub fn paused(db: &Connection, ws: &str) -> Result<bool> {
    Ok(db.prepare_cached("SELECT 1 FROM holds WHERE workspace_id=? AND why='operator'")?.exists([ws])?)
}

/// Check in the same transaction as accepting the input, before saving any of it.
pub fn require_running(db: &Connection, ws: &str) -> Result<()> {
    if paused(db, ws)? {
        return Err(Error::new(Code::NotAllowedNow, "This workspace is paused. No new work was accepted.")
            .recovery("The owner can resume it in Settings, Data.")
            .data(serde_json::json!({"paused":true, "accepted":false})));
    }
    Ok(())
}

/// The ordinary work doors. Reads, device management and the operator control
/// stay available. Direct run and inbox writers also check inside admission.
pub(crate) fn guarded(spec: &crate::ToolSpec) -> bool {
    let area = spec.name.split_once('.').map_or("", |(area, _)| area);
    spec.effect.leaves_chausar()
        || spec.effect == Effect::Act
        || (matches!(spec.effect, Effect::Write | Effect::Fetch)
            && matches!(
                area,
                "agents"
                    | "conversations"
                    | "messages"
                    | "runs"
                    | "tasks"
                    | "workflows"
                    | "routines"
                    | "inbox"
            ))
}

pub(crate) enum Delivery {
    Now,
    OnWake,
    Discard,
}

/// A subscriber can be offline for the entire pause. Decide from the durable
/// sequence, not wall time or just the hold that happens to exist on delivery.
pub(crate) fn delivery(db: &Connection, ws: &str, seq: i64) -> Result<Delivery> {
    let (held, during): (Option<String>, bool) = db
        .prepare_cached(
            "SELECT (SELECT why FROM holds WHERE workspace_id=?1),
         coalesce((SELECT kind='held' AND data->>'$.why'='operator'
         FROM events WHERE entity_id=?1 AND topic='holds' AND seq<?2 ORDER BY seq DESC LIMIT 1),0)",
        )?
        .query_row(rusqlite::params![ws, seq], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(match held.as_deref() {
        _ if during => Delivery::Discard,
        Some("operator") => Delivery::Discard,
        Some(_) => Delivery::OnWake,
        None => Delivery::Now,
    })
}
