//! Current obstacles only. Do not pass provider errors, instructions, approval
//! titles, client IDs or task text into another agent's view of the team.
use super::{limit, waits::WaitKind};
use chausar_kernel::kernel::AgentWait;
use chausar_kernel::{Actor, Ctx, Ms, Result, enum_col, policy};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashMap;

pub(crate) fn current(ctx: &Ctx, db: &Connection) -> Result<HashMap<String, AgentWait>> {
    let ws = ctx.workspace()?;
    let mut out = HashMap::new();
    // runs.get and tasks.get are core tools, but a particular run may have
    // been given a narrower list. Never ask for more access on inspection.
    let tools = if let Actor::Agent { agent_id, run_id } = &ctx.actor {
        let Some(tools) = db
            .query_row(
                "SELECT tools FROM runs WHERE workspace_id=? AND agent_id=? AND id=?",
                params![ws, agent_id, run_id],
                limit,
            )
            .optional()?
        else {
            return Ok(out);
        };
        tools
    } else {
        None
    };
    let may = |name| -> Result<bool> {
        Ok(crate::only::within(tools.as_deref(), name) && policy::unrestricted_read(ctx, db, name)?)
    };
    if !may("runs.get")? {
        return Ok(out);
    }

    // A provider hold takes precedence: other news cannot wake the agent
    // during it. Follow only an actual open task wait to its current attempt.
    let mut q = db.prepare_cached(
        "SELECT r.id, r.agent_id, r.actor, r.state='queued' AS queued, a.state='paused' AS paused,
                coalesce(p.kind,w.kind) AS kind, coalesce(p.until,w.until) AS until,
                coalesce(child.choice,r.choice)->>'$.limited' IS NOT NULL AS limited,
                coalesce(child.choice,r.choice)->>'$.reset_at' AS reset_at
         FROM agents a JOIN runs r INDEXED BY runs_agent ON r.agent_id=a.id AND r.workspace_id=a.workspace_id
         LEFT JOIN run_waits w ON w.run_id=r.id AND w.workspace_id=r.workspace_id AND w.state='open'
         LEFT JOIN tasks t ON ?2 AND w.kind='task' AND substr(w.key,1,5)='task:' AND t.id=substr(w.key,6) AND t.parent_run_id=r.id
              AND t.workspace_id=r.workspace_id AND t.state='working'
         LEFT JOIN runs child ON child.id=t.run_id AND child.task_id=t.id AND child.parent_run_id=r.id
              AND child.workspace_id=t.workspace_id AND child.agent_id=t.agent_id AND child.state='waiting'
         LEFT JOIN run_waits p ON p.run_id=child.id AND p.workspace_id=child.workspace_id
              AND p.kind='provider' AND p.state='open'
         WHERE a.workspace_id=?1 AND r.state IN ('waiting','queued') AND (r.state='queued' OR w.id IS NOT NULL)
         ORDER BY w.kind='provider' DESC, p.id IS NOT NULL DESC, w.created_at, w.id",
    )?;
    let mut rows = q.query(params![ws, may("tasks.get")?])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get("id")?;
        if out.contains_key(&id) {
            continue;
        }
        let queued: bool = row.get("queued")?;
        let kind = (!queued).then(|| enum_col::<WaitKind>(row, "kind")).transpose()?;
        let until: Option<Ms> = row.get("until")?;
        let limited = kind == Some(WaitKind::Provider) && until.is_some() && row.get::<_, bool>("limited")?;
        let reset_at = row.get::<_, Option<Ms>>("reset_at")?.filter(|t| limited && Some(*t) == until);
        let workflow_step = match chausar_kernel::json_col(row, "actor")? {
            Actor::Workflow { run_id, step: Some(tag), .. } => Some((run_id, tag)),
            _ => None,
        };
        let wait = AgentWait {
            run_id: id.clone(),
            agent_id: row.get("agent_id")?,
            workflow_step,
            until,
            reset_at,
            because: match kind {
                None if row.get::<_, bool>("paused")? => "This work is queued while the agent is paused.",
                None => "This work is already queued for the agent.",
                Some(WaitKind::Provider) if reset_at.is_some() => "The AI has reached its limit. This work will continue automatically when the limit resets.",
                Some(WaitKind::Provider) if limited => "The AI has reached its limit. Chausar will check again automatically.",
                Some(WaitKind::Provider) if until.is_some() => "The AI is unavailable. Chausar will check again automatically.",
                Some(WaitKind::Provider) => "The agent is waiting for AI access.",
                Some(WaitKind::Approval) => "The agent is waiting for approval.",
                Some(WaitKind::Connection) => "The agent is waiting for a connection.",
                Some(WaitKind::Task) => "The agent is waiting for another task to finish.",
                Some(WaitKind::Time) => "The agent is waiting for the scheduled time.",
                Some(WaitKind::Owner) => "The agent is waiting for an answer.",
                Some(WaitKind::Routine) => "The agent is waiting for a routine to run.",
            }.into(),
        };
        out.insert(id, wait);
    }
    Ok(out)
}
