//! What would start in a workspace that arrived asleep: snapshots on a schedule and alerts. Both
//! stay inside Chausar, so they go on as shown; a file brings no queued work, so switching on lines
//! up the next snapshots again. Shared links arrive switched off (the server module lists them).

use chausar_kernel::hold::{Keep, Otherwise, Waking, WakingKind};
use chausar_kernel::rusqlite::{self, Connection};
use chausar_kernel::{NewJob, Result, Tx};
use serde_json::json;

pub fn waking(c: &Connection, ws: &str) -> Result<Vec<Waking>> {
    let mut out = vec![];
    let mut q = c.prepare(
        "SELECT id, title, next_snapshot_at FROM dashboards
         WHERE workspace_id=? AND schedule IS NOT NULL AND archived_at IS NULL ORDER BY next_snapshot_at",
    )?;
    for r in q.query_map([ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get(2)?)))? {
        let (id, title, next_at) = r?;
        out.push(Waking {
            id: format!("dashboards:schedule:{id}"),
            kind: WakingKind::Schedule,
            title: format!("Snapshots of {title}"),
            detail: "Taken on a schedule and kept in Chausar.".into(),
            next_at,
            otherwise: Otherwise::AsShown,
        });
    }
    let alerts: i64 =
        c.query_row("SELECT count(*) FROM dashboard_alerts WHERE workspace_id=? AND enabled=1", [ws], |r| {
            r.get(0)
        })?;
    if alerts > 0 {
        out.push(Waking {
            id: "dashboards:alerts:all".into(),
            kind: WakingKind::Schedule,
            title: if alerts == 1 {
                "1 dashboard alert".into()
            } else {
                format!("{alerts} dashboard alerts")
            },
            detail: "They raise a note in Chausar when a number crosses its line.".into(),
            next_at: None,
            otherwise: Otherwise::AsShown,
        });
    }
    Ok(out)
}

pub fn wake(tx: &Tx, ws: &str, _keep: &Keep) -> Result<()> {
    let due: Vec<(String, i64)> = {
        let mut q = tx.prepare(
            "SELECT id, next_snapshot_at FROM dashboards WHERE workspace_id=? AND schedule IS NOT NULL AND next_snapshot_at IS NOT NULL AND archived_at IS NULL",
        )?;
        q.query_map([ws], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
    };
    for (id, at) in due {
        tx.enqueue(
            NewJob::new(ws, super::SNAPSHOT_JOB, json!({"id": id}))
                .dedupe(format!("{}:{id}", super::SNAPSHOT_JOB))
                .at(at),
        )?;
    }
    Ok(())
}
