//! What would start in a workspace that arrived asleep: live workflows and how they start,
//! routines and their next time, runs under way. They go on as shown when it is switched on.
//! A file brings no queued work, so switching on lines up the next times again.

use chausar_kernel::hold::{Keep, Otherwise, Waking, WakingKind};
use chausar_kernel::rusqlite::{self, Connection};
use chausar_kernel::{NewJob, Result, Tx};
use serde_json::json;

fn how(on: &str) -> &'static str {
    match on {
        "schedule" => "It runs on a schedule.",
        "webhook" => "It runs when its web address is called from outside.",
        "event" => "It runs when something happens in Chausar.",
        _ => "It runs when its trigger fires.",
    }
}

pub(super) fn pause(tx: &Tx, ws: &str) -> Result<u32> {
    let mut q = tx.prepare(
        "SELECT id FROM workflow_runs WHERE workspace_id=? AND state IN ('queued','running','waiting')
         ORDER BY depth",
    )?;
    let ids = q.query_map([ws], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for id in &ids {
        // The ordinary cancellation path also stops child steps and withdraws pending approvals.
        crate::engine::flow::Flow::open(tx, id)?.cancel("Workspace paused")?;
    }
    Ok(ids.len() as u32)
}

pub fn waking(c: &Connection, ws: &str) -> Result<Vec<Waking>> {
    let mut out = vec![];
    let mut q = c.prepare(
        "SELECT w.id, w.title, coalesce(t.on_kind,''), t.next_at FROM workflows w
         LEFT JOIN workflow_triggers t ON t.workflow_id=w.id AND t.enabled=1
         WHERE w.workspace_id=? AND w.state='live' ORDER BY w.title, t.next_at",
    )?;
    for r in q.query_map([ws], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get(3)?))
    })? {
        let (id, title, on, next_at) = r?;
        if out.iter().any(|w: &Waking| w.id == format!("workflows:workflow:{id}")) {
            continue;
        }
        out.push(Waking {
            id: format!("workflows:workflow:{id}"),
            kind: WakingKind::Workflow,
            title: format!("{title} is live"),
            detail: how(&on).into(),
            next_at,
            otherwise: Otherwise::AsShown,
        });
    }
    let mut q = c.prepare(
        "SELECT id, title, next_at FROM routines WHERE workspace_id=? AND state IN ('active','failing') ORDER BY next_at",
    )?;
    for r in q.query_map([ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get(2)?)))? {
        let (id, title, next_at) = r?;
        out.push(Waking {
            id: format!("workflows:routine:{id}"),
            kind: WakingKind::Routine,
            title,
            detail: "Work that starts by itself at its time.".into(),
            next_at,
            otherwise: Otherwise::AsShown,
        });
    }
    let mut q = c.prepare(
        "SELECT id, title FROM workflow_runs WHERE workspace_id=? AND state IN ('queued','running','waiting') ORDER BY created_at",
    )?;
    for r in q.query_map([ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (id, title) = r?;
        out.push(Waking {
            id: format!("workflows:run:{id}"),
            kind: WakingKind::Workflow,
            title: format!("Run under way: {title}"),
            detail: "It goes on by itself from where it was.".into(),
            next_at: None,
            otherwise: Otherwise::AsShown,
        });
    }
    Ok(out)
}

pub fn wake(tx: &Tx, ws: &str, _keep: &Keep) -> Result<()> {
    // Only routines with an explicit deadline need a second job. Older
    // workspaces may contain bodies the newer editor cannot deserialize.
    let dated = {
        let mut q = tx.prepare(
            "SELECT id FROM routines WHERE workspace_id=? AND state NOT IN ('removed','finished')
             AND json_extract(body, '$.ends_at') IS NOT NULL",
        )?;
        q.query_map([ws], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?
    };
    for id in dated {
        let r = crate::routines::get(tx, ws, &id)?;
        if !crate::routines::deadline::expire(tx, &r)? {
            crate::routines::deadline::arm(tx, ws, &r.id, r.body.ends_at)?;
        }
    }
    let routines: Vec<(String, i64)> = {
        let mut q = tx.prepare("SELECT id, next_at FROM routines WHERE workspace_id=? AND state IN ('active','failing') AND next_at IS NOT NULL")?;
        q.query_map([ws], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
    };
    for (id, t) in routines {
        tx.enqueue(
            NewJob::new(ws, "routines.tick", json!({"id": id, "at": t}))
                .at(t)
                .dedupe(format!("routine:{id}:{t}"))
                .attempts(10),
        )?;
    }
    let triggers: Vec<(String, i64)> = {
        let mut q = tx.prepare("SELECT id, next_at FROM workflow_triggers WHERE workspace_id=? AND enabled=1 AND next_at IS NOT NULL")?;
        q.query_map([ws], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
    };
    for (id, t) in triggers {
        tx.enqueue(
            NewJob::new(ws, "workflows.tick", json!({"id": id, "at": t}))
                .at(t)
                .dedupe(format!("tick:{id}:{t}"))
                .attempts(10),
        )?;
    }
    Ok(())
}
