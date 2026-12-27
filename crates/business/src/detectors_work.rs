//! Detectors about work rather than money flow: work done and never billed, work that has been
//! going longer than is normal for it, and requests to the owner whose moment is about to pass.
//! Runs, tasks and workflows belong to other modules; a table that is not there is skipped.

use crate::insights::{Finding, Suggestion, Worth};
use crate::money::docs::{minor, text};
use crate::money::reports::of_type;
use chausar_kernel::{Money, Ms, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

const MINUTE: Ms = 60_000;
const HOUR: Ms = 3_600_000;

pub fn all(c: &Connection, ws: &str, now: Ms, out: &mut Vec<Finding>) -> Result<()> {
    unbilled(c, ws, out)?;
    stuck(c, ws, now, out)?;
    approvals(c, ws, now, out)?;
    Ok(())
}

fn finding(kind: &str, key: String, fp: String, sev: &str, title: String, body: String) -> Finding {
    Finding {
        kind: kind.into(),
        key,
        fingerprint: fp,
        title,
        body,
        severity: sev.into(),
        evidence: vec![],
        suggestion: None,
        worth: None,
    }
}
fn step(title: &str, op: &str, input: serde_json::Value) -> Option<Suggestion> {
    Some(Suggestion { title: title.into(), op: op.into(), input })
}

/// An order whose work is done (delivered, or a deliverable of it approved) with part of its value
/// not on any invoice yet, drafts included. Drafts waiting to be issued are in the briefing.
fn unbilled(c: &Connection, ws: &str, out: &mut Vec<Finding>) -> Result<()> {
    let done: Vec<(String, String)> = {
        let mut q = c.prepare(
            "SELECT json_extract(fields,'$.order'), id FROM objects WHERE workspace_id=? AND type='deliverable'
             AND state='done' AND archived_at IS NULL AND json_extract(fields,'$.order') IS NOT NULL",
        )?;
        q.query_map([ws], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
    };
    for o in of_type(c, ws, "order", &["open", "delivered"], None)? {
        let shown: Vec<String> = done.iter().filter(|(ord, _)| *ord == o.id).map(|x| x.1.clone()).collect();
        if o.state.as_deref() != Some("delivered") && shown.is_empty() {
            continue;
        }
        let rest = minor(&o.fields, "taxable") - minor(&o.fields, "invoiced");
        if rest <= 0 {
            continue;
        }
        let cur = crate::money::docs::currency(&o);
        let amount = Money::new(rest, &cur).map(|m| m.display()).unwrap_or_else(|_| rest.to_string());
        let num = text(&o.fields, "number").unwrap_or(&o.title).to_string();
        let mut f = finding(
            "unbilled_work",
            format!("unbilled:{}", o.id),
            rest.to_string(),
            "high",
            format!("{amount} of work on order {num} is not billed"),
            "The work is done but no invoice asks for this part yet. Nobody pays what they were not asked for."
                .into(),
        );
        f.evidence = std::iter::once(o.id.clone())
            .chain(text(&o.fields, "customer").map(str::to_string))
            .chain(shown)
            .collect();
        f.suggestion = step(
            "Draft the invoice for the rest",
            "money.invoice_create",
            json!({"order": o.id, "part": {"kind": "final"}}),
        );
        f.worth = Some(Worth { minor: rest, currency: cur });
        out.push(f);
    }
    Ok(())
}

fn has_table(c: &Connection, name: &str) -> Result<bool> {
    Ok(c.query_row("SELECT 1 FROM sqlite_master WHERE type='table' AND name=?", [name], |_| Ok(()))
        .optional()?
        .is_some())
}

/// The usual time from start to finish of the last twenty finished ones, by the median, so one
/// odd run does not move it. None when there are fewer than three to go by.
fn usual(c: &Connection, sql: &str, ws: &str, of: &str) -> Result<Option<Ms>> {
    let mut q = c.prepare(sql)?;
    let mut d: Vec<Ms> = q.query_map(params![ws, of], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    if d.len() < 3 {
        return Ok(None);
    }
    d.sort_unstable();
    Ok(Some(d[d.len() / 2]))
}

/// How long is too long: three times the usual, and never under half an hour. With nothing to go
/// by, six hours.
fn limit(usual: Option<Ms>) -> Ms {
    usual.map_or(6 * HOUR, |u| (u * 3).max(30 * MINUTE))
}

fn how_long(ms: Ms) -> String {
    if ms >= 48 * HOUR {
        format!("{} days", ms / (24 * HOUR))
    } else {
        format!("{} hours", (ms / HOUR).max(1))
    }
}

struct Going {
    id: String,
    of: String,
    title: String,
    started: Ms,
    updated: Ms,
}

/// Runs, tasks and workflow runs still going after much longer than the same kind usually takes,
/// with nothing changing on them in the last quarter of an hour. Waiting for a person, a time or
/// an answer is not stuck; tasks marked stuck are already on Home.
fn stuck(c: &Connection, ws: &str, now: Ms, out: &mut Vec<Finding>) -> Result<()> {
    let kinds: [(&str, &str, &str, &str, &str); 3] = [
        (
            "runs",
            "SELECT id, agent_id, title, coalesce(started_at, created_at), updated_at FROM runs WHERE workspace_id=?
             AND state IN ('queued','working','checking','blocked') AND parent_run_id IS NULL",
            "SELECT ended_at - started_at FROM runs WHERE workspace_id=? AND agent_id=? AND state='done'
             AND started_at IS NOT NULL AND ended_at IS NOT NULL ORDER BY ended_at DESC LIMIT 20",
            "runs.stop",
            "Stop it",
        ),
        (
            "tasks",
            "SELECT id, coalesce(agent_id, ''), title, created_at, updated_at FROM tasks WHERE workspace_id=?
             AND state='working'",
            "SELECT ended_at - created_at FROM tasks WHERE workspace_id=? AND coalesce(agent_id, '')=? AND state='done'
             AND ended_at IS NOT NULL ORDER BY ended_at DESC LIMIT 20",
            "",
            "",
        ),
        (
            "workflow_runs",
            "SELECT id, coalesce(workflow_id, ''), title, coalesce(started_at, created_at), updated_at FROM workflow_runs
             WHERE workspace_id=? AND state IN ('queued','running') AND parent_step_id IS NULL",
            "SELECT finished_at - started_at FROM workflow_runs WHERE workspace_id=? AND coalesce(workflow_id, '')=?
             AND state='done' AND started_at IS NOT NULL AND finished_at IS NOT NULL ORDER BY finished_at DESC LIMIT 20",
            "workflows.run_cancel",
            "Stop it",
        ),
    ];
    for (table, going, done, stop, stop_title) in kinds {
        if !has_table(c, table)? {
            continue;
        }
        let list: Vec<Going> = {
            let mut q = c.prepare(going)?;
            q.query_map([ws], |r| {
                Ok(Going {
                    id: r.get(0)?,
                    of: r.get(1)?,
                    title: r.get(2)?,
                    started: r.get(3)?,
                    updated: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?
        };
        for g in list {
            let age = now - g.started;
            let usual = usual(c, done, ws, &g.of)?;
            if age <= limit(usual) || now - g.updated < 15 * MINUTE {
                continue;
            }
            let normal = match usual {
                Some(u) => format!("Work like this usually takes about {}.", how_long(u)),
                None => "There is no earlier work like it to compare with, and six hours is long.".into(),
            };
            let mut f = finding(
                "stuck_work",
                format!("stuck:{}", g.id),
                // A new alarm only when it has gone on for another such stretch.
                (age / limit(usual)).to_string(),
                "medium",
                format!("{} has been going for {}", g.title, how_long(age)),
                format!("{normal} It may be stuck, and it may be using money while it is."),
            );
            f.evidence = vec![g.id.clone()];
            f.suggestion = if stop.is_empty() {
                step("Open the task", "tasks.get", json!({"id": g.id}))
            } else {
                step(stop_title, stop, json!({"id": g.id}))
            };
            out.push(f);
        }
    }
    Ok(())
}

/// A request to the owner that will expire within a day, after waiting at least as long as it has
/// left. Its moment is about to pass: when it expires, what it asked for does not happen.
fn approvals(c: &Connection, ws: &str, now: Ms, out: &mut Vec<Finding>) -> Result<()> {
    let mut q = c.prepare(
        "SELECT id, CASE WHEN tool GLOB 'browser.*' THEN title ELSE summary END, created_at, expires_at
         FROM approvals WHERE workspace_id=? AND state='pending'
         AND expires_at > ? AND expires_at <= ?",
    )?;
    let rows: Vec<(String, String, Ms, Ms)> = q
        .query_map(params![ws, now, now + 24 * HOUR], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, summary, created, expires) in rows {
        let left = expires - now;
        if now - created < left {
            continue;
        }
        let mut f = finding(
            "approval_expiring",
            format!("approval:{id}"),
            "expiring".into(),
            if left < 4 * HOUR { "high" } else { "medium" },
            format!("Answer within {}: {}", how_long(left), crate::says::cut(&summary)),
            format!(
                "This has waited {} for your answer. When it runs out, it does not happen.",
                how_long(now - created)
            ),
        );
        f.evidence = vec![id.clone()];
        f.suggestion = step("Look at it", "approvals.get", json!({"id": id}));
        out.push(f);
    }
    Ok(())
}
