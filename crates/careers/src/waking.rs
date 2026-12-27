//! What would start in a workspace that arrived asleep: job sources read on a schedule, clocks
//! that run out, and applications someone agreed to send. An agreement made on another engine no
//! longer counts unless the owner keeps it. Candidates' pages arrive switched off (the server
//! module lists them). A file brings no queued work, so switching on winds the clock again.

use crate::machines::{ApplicationEvent, ApplicationMachine, NoticeEvent, NoticeMachine};
use chausar_kernel::hold::{Keep, Otherwise, Waking, WakingKind};
use chausar_kernel::rusqlite::{self, Connection};
use chausar_kernel::{NewJob, Result, Tx};

const NOTICES: &str = "careers:notices:all";

pub fn waking(c: &Connection, ws: &str) -> Result<Vec<Waking>> {
    let mut out = vec![];
    let mut q = c.prepare(
        "SELECT id, platform, slug, next_at FROM careers_sources WHERE workspace_id=? AND state IN ('active','failing') ORDER BY next_at",
    )?;
    for r in q.query_map([ws], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get(3)?))
    })? {
        let (id, platform, slug, next_at) = r?;
        out.push(Waking {
            id: format!("careers:source:{id}"),
            kind: WakingKind::Schedule,
            title: format!("Job listings from {slug} on {platform}"),
            detail: "Read on a schedule.".into(),
            next_at,
            otherwise: Otherwise::AsShown,
        });
    }
    let running: i64 = c.query_row(
        "SELECT count(*) FROM careers_clocks WHERE workspace_id=? AND state='running'",
        [ws],
        |r| r.get(0),
    )?;
    if running > 0 {
        out.push(Waking {
            id: "careers:clocks:all".into(),
            kind: WakingKind::Schedule,
            title: "Careers timers".into(),
            detail: "Reminders and follow-ups for candidates run on their timers.".into(),
            next_at: None,
            otherwise: Otherwise::AsShown,
        });
    }
    let mut q = c.prepare(
        "SELECT a.id, coalesce(c.name,''), a.route FROM careers_applications a LEFT JOIN careers_candidates c ON c.id=a.candidate_id
         WHERE a.workspace_id=? AND a.state='approved' ORDER BY a.approved_at",
    )?;
    for r in
        q.query_map([ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?
    {
        let (id, name, route) = r?;
        out.push(Waking {
            id: format!("careers:application:{id}"),
            kind: WakingKind::Message,
            title: format!("An application for {name}, agreed to be sent"),
            detail: format!("Agreed on the other engine; it would go by {route}."),
            next_at: None,
            otherwise: Otherwise::Void,
        });
    }
    // Written down on the other engine, which may have sent them since the copy was made.
    let waiting: i64 = c.query_row(
        "SELECT count(*) FROM careers_notices WHERE workspace_id=? AND state IN ('waiting','announced')",
        [ws],
        |r| r.get(0),
    )?;
    if waiting > 0 {
        out.push(Waking {
            id: NOTICES.into(),
            kind: WakingKind::Message,
            title: if waiting == 1 {
                "1 message to a candidate".into()
            } else {
                format!("{waiting} messages to candidates")
            },
            detail: "They wait for their time of day. The other engine may have sent them already.".into(),
            next_at: None,
            otherwise: Otherwise::Void,
        });
    }
    Ok(out)
}

pub fn wake(tx: &Tx, ws: &str, keep: &Keep) -> Result<()> {
    let agreed: Vec<String> = {
        let mut q =
            tx.prepare("SELECT id FROM careers_applications WHERE workspace_id=? AND state='approved'")?;
        q.query_map([ws], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    for id in agreed.iter().filter(|id| !keep.keeps(&format!("careers:application:{id}"))) {
        tx.advance::<ApplicationMachine>(
            id,
            ApplicationEvent::Change,
            Some("It arrived from another engine; it needs a new yes here."),
        )?;
        tx.execute(
            "UPDATE careers_applications SET approved=NULL, approved_at=NULL, approved_how=NULL, approved_by=NULL WHERE id=?",
            [id],
        )?;
    }
    let mut q = tx.prepare(
        "SELECT id, batch IS NOT NULL FROM careers_notices WHERE workspace_id=? AND state IN ('waiting','announced')",
    )?;
    let waiting: Vec<(String, bool)> =
        q.query_map([ws], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    drop(q);
    for (id, on_its_way) in waiting {
        if !keep.keeps(NOTICES) {
            tx.advance::<NoticeMachine>(&id, NoticeEvent::Drop, Some("it was waiting on the other engine"))?;
        } else if on_its_way {
            // It was being sent when the copy was made, so whether it arrived is not known here.
            tx.advance::<NoticeMachine>(
                &id,
                NoticeEvent::Hold,
                Some("it may have been sent on the other engine"),
            )?;
            tx.execute("UPDATE careers_notices SET batch=NULL, problem='It may have been sent on the other engine.' WHERE id=?", [&id])?;
        }
    }
    tx.enqueue(
        NewJob::new(ws, "careers.clock", serde_json::json!({}))
            .dedupe(format!("careers.clock:{ws}"))
            .attempts(1000),
    )?;
    Ok(())
}
