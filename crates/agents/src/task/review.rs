//! A scheduled review can read a few quiet Work board entries for its agent.
//! The preliminary operation returns no task text, even in workflow history.
use super::set_aside::IS_OFF_BOARD;
use crate::{mark::untrusted, redact::safe_to_share, run, types::brief};
use chausar_kernel::check_in::{ResolveTaskReview, TASK_REVIEW_CHECK};
use chausar_kernel::{Actor, Ctx, DAY, HOUR, Ms, Op, Result, Setup, base, hold, people, policy};
use chrono::DateTime;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

pub(crate) const BINDING: &str = "ask-v1:task-review:";
const BINDINGS: &str = "ask-v1:task-review:*";
const STALE: Ms = 12 * HOUR;
const FAILED_BACKOFF: Ms = 7 * DAY;
const MAX_ITEMS: usize = 5;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Check {
    agent_id: String,
}

#[derive(Serialize, JsonSchema)]
struct Ready {
    task_review: bool,
    count: usize,
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read(TASK_REVIEW_CHECK, "Check whether open tasks need a daily review"),
        |c: Ctx, i: Check| async move {
            let Actor::Workflow { workflow_id, run_id, step: Some(step), reach: None, .. } = &c.actor else {
                return Err(people::nothing_here());
            };
            if step != "check" || run_id.strip_prefix("check:") != Some(workflow_id.as_str()) {
                return Err(people::nothing_here());
            }
            c.read(|db| {
                let count = candidates(&c, db, &i.agent_id, None)?.len();
                Ok(Ready { task_review: true, count })
            })
        },
    );
}

pub(crate) fn target(c: &Ctx, db: &Connection) -> Result<Option<String>> {
    match c.k.ext::<ResolveTaskReview>() {
        Some(resolve) => resolve.0(db, c.workspace()?, &c.actor, c.k.now()),
        None => Ok(None),
    }
}

pub(crate) fn bound(db: &Connection, id: &str) -> Result<bool> {
    Ok(db
        .prepare_cached("SELECT 1 FROM run_inputs WHERE run_id=? AND kind='news' AND ref GLOB ?")?
        .exists([id, BINDINGS])?)
}

fn candidates(c: &Ctx, db: &Connection, agent: &str, current: Option<&str>) -> Result<Vec<String>> {
    let ws = c.workspace()?;
    let now = c.k.now();
    let workspace = base::workspace(db, ws)?;
    if workspace.state != base::WorkspaceState::Active
        || hold::is_held(db, ws)?
        || !policy::unrestricted_read(c, db, TASK_REVIEW_CHECK)?
        || !policy::unrestricted_read(c, db, "tasks.list")?
        || !policy::unrestricted_read(c, db, "tasks.get")?
    {
        return Ok(vec![]);
    }
    let available: bool = db.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM agents WHERE workspace_id=?1 AND id=?2 AND state='active' AND hidden=0)
               AND NOT EXISTS(SELECT 1 FROM runs r WHERE r.workspace_id=?1 AND r.agent_id=?2
                 AND r.id<>coalesce(?3,'') AND (r.state IN {open} OR (
                   r.state='failed' AND r.created_at>?4
                   AND EXISTS(SELECT 1 FROM run_inputs i WHERE i.run_id=r.id AND i.ref GLOB ?5))))",
            open = run::OPEN,
        ),
        params![ws, agent, current, now - FAILED_BACKOFF, BINDINGS],
        |row| row.get(0),
    )?;
    if !available {
        return Ok(vec![]);
    }
    let last: Option<Ms> = db
        .prepare_cached(
            "SELECT r.created_at FROM runs r WHERE r.workspace_id=?1 AND r.agent_id=?2
         AND r.id<>coalesce(?3,'') AND r.created_at>?4
         AND EXISTS(SELECT 1 FROM run_inputs i WHERE i.run_id=r.id AND i.ref GLOB ?5)
         ORDER BY r.created_at DESC LIMIT 1",
        )?
        .query_row(params![ws, agent, current, now - 2 * DAY, BINDINGS], |r| r.get(0))
        .optional()?;
    let zone = workspace.timezone.parse::<chrono_tz::Tz>().unwrap_or(chrono_tz::UTC);
    let day = |ms| DateTime::from_timestamp_millis(ms).map(|at| at.with_timezone(&zone).date_naive());
    if last.is_some_and(|last| day(last) >= day(now)) {
        return Ok(vec![]);
    }
    // The workspace pads and device notebooks are separate from the Work board.
    // No chat, personal assignment, other agent's work or private record is a review input.
    let mut q = db.prepare_cached(&format!(
        "SELECT t.title, t.brief FROM tasks t WHERE t.workspace_id=?1 AND t.updated_at<=?3
          AND t.state IN ('todo','waiting','stuck') AND NOT {IS_OFF_BOARD}
          AND t.agent_id=?2
          AND t.parent_id IS NULL AND t.parent_run_id IS NULL AND t.conversation_id IS NULL AND t.about IS NULL
          AND t.hand->>'$.by.kind'='owner' AND coalesce(json_array_length(t.hand,'$.people'),0)=0
          AND NOT EXISTS(SELECT 1 FROM json_each(t.agent_access_history) WHERE value<>?2)
          AND NOT EXISTS(SELECT 1 FROM task_people p WHERE p.task_id=t.id AND p.person_key IS NOT NULL)
          AND NOT EXISTS(SELECT 1 FROM tasks f WHERE f.parent_id=t.id AND f.origin='follow-up'
                         AND f.state IN ('todo','waiting','working','stuck'))
          AND NOT EXISTS(SELECT 1 FROM routines r WHERE r.workspace_id=t.workspace_id
                         AND r.body->>'$.schedule.at' IS NOT NULL
                         AND substr(r.body->>'$.do.op',1,6)='tasks.'
                         AND t.id IN (r.body->>'$.do.input.id',r.body->>'$.do.input.task_id')
                         AND ((r.state IN ('active','failing') AND r.next_at IS NOT NULL)
                           OR EXISTS(SELECT 1 FROM routine_log l WHERE l.routine_id=r.id
                                     AND l.source='schedule' AND l.outcome='started' AND l.at>?4)))
          ORDER BY t.updated_at, t.id LIMIT 50"
    ))?;
    let rows = q.query_map(params![ws, agent, now - STALE, now - DAY], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (title, notes) = row?;
        if !safe_to_share(&title) || !safe_to_share(&notes) {
            continue;
        }
        let title = brief(&title, 140);
        let notes = brief(&notes, 220);
        out.push(if notes.is_empty() { title } else { format!("{title}: {notes}") });
        if out.len() == MAX_ITEMS {
            break;
        }
    }
    Ok(out)
}

pub(crate) fn prompt(c: &Ctx, db: &Connection, run: &run::Run) -> Result<Option<String>> {
    if c.cancel.is_cancelled()
        || !policy::unrestricted_read(c, db, TASK_REVIEW_CHECK)?
        || !policy::unrestricted_read(c, db, "tasks.list")?
        || !policy::unrestricted_read(c, db, "tasks.get")?
    {
        return Ok(None);
    }
    let c = c.clone().with_actor(run.actor.clone());
    if target(&c, db)?.as_deref() != Some(run.agent_id.as_str())
        || !crate::access::of_run(db, &run.id)?.is_empty()
        || run.tools.as_deref() != Some(&[])
    {
        return Ok(None);
    }
    let items = candidates(&c, db, &run.agent_id, Some(&run.id))?;
    if items.is_empty() {
        return Ok(None);
    }
    let language = if base::workspace(db, &run.workspace_id)?.language == "hi" { "Hindi" } else { "English" };
    let notes = untrusted("open task notes", &serde_json::to_string(&items)?);
    Ok(Some(format!(
        "Review these stale open tasks. Give one short reminder with a concrete next step, or ask one question in your reply if an owner decision is needed. Answer in {language}. If nothing needs attention, reply with only [SILENT].\n\n{notes}"
    )))
}

pub(crate) fn quiet(tx: &chausar_kernel::Tx, run: &run::Run) -> Result<run::Run> {
    run::flow::set_json(tx, &run.id, "data", &json!({"routine_outcome":"quiet"}))?;
    run::flow::end(tx, &run.id, run::RunEvent::Finish, None)
}
