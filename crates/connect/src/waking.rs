//! What would start in a workspace that arrived asleep. Accounts need signing in again (their keys
//! stay with the engine they were made on). Programs on this computer that agents may run are
//! switched off unless the owner keeps them, and so are messages someone else queued to send and
//! servers set up from an offer. One whose offer is not here (any more) is off whatever is kept.
//! Follow-ups go on as shown; a file brings no queued work, so switching on lines them up again.

use crate::inbox::ops::FOLLOW_UP_JOB;
use crate::inbox::{OutboxEvent, OutboxMachine};
use chausar_kernel::hold::{Keep, Otherwise, Waking, WakingKind};
use chausar_kernel::rusqlite::{self, Connection, params};
use chausar_kernel::{NewJob, Result, Tx};
use serde_json::json;

fn w(
    id: String,
    kind: WakingKind,
    title: String,
    detail: &str,
    next_at: Option<i64>,
    otherwise: Otherwise,
) -> Waking {
    Waking { id, kind, title, detail: detail.into(), next_at, otherwise }
}

pub fn waking(c: &Connection, ws: &str) -> Result<Vec<Waking>> {
    let mut out = vec![];
    let mut q = c.prepare(
        "SELECT id, label, connector, coalesce(account,'') FROM connections WHERE workspace_id=? AND state<>'removed' AND method<>'none' ORDER BY label",
    )?;
    for r in q.query_map([ws], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?))
    })? {
        let (id, label, connector, account) = r?;
        let who = if account.is_empty() { connector } else { account };
        out.push(w(
            format!("connect:connection:{id}"),
            WakingKind::Connection,
            format!("{label} ({who})"),
            "Its sign-in stayed on the other engine. Nothing is read or sent until you sign in again.",
            None,
            Otherwise::AsShown,
        ));
    }
    let mut q = c.prepare(
        "SELECT id, title, json_extract(transport,'$.kind'), offer_id IS NOT NULL FROM mcp_servers WHERE workspace_id=? AND state<>'removed' AND enabled=1 ORDER BY title",
    )?;
    let cut_off = crate::mcp::offers::cut_off(c, ws)?;
    for r in q.query_map([ws], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, bool>(3)?,
        ))
    })? {
        let (id, title, kind, offered) = r?;
        // It cannot start, so it is not among what would.
        if cut_off.contains(&id) {
            continue;
        }
        if kind.as_deref() == Some("stdio") {
            out.push(w(
                format!("connect:program:{id}"),
                WakingKind::Program,
                title,
                "A program on this computer that agents may start as a tool.",
                None,
                Otherwise::Off,
            ));
        } else {
            out.push(w(
                format!("connect:tool:{id}"),
                WakingKind::Connection,
                title,
                "A tool on the internet that agents may use.",
                None,
                if offered { Otherwise::Off } else { Otherwise::AsShown },
            ));
        }
    }
    let mut q = c.prepare(
        "SELECT o.id, coalesce(t.subject,''), o.scheduled_for FROM inbox_outbox o LEFT JOIN inbox_threads t ON t.id=o.thread_id
         WHERE o.workspace_id=? AND o.state='queued' ORDER BY o.scheduled_for",
    )?;
    for r in q.query_map([ws], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<i64>>(2)?))
    })? {
        let (id, subject, at) = r?;
        out.push(w(
            format!("connect:outbox:{id}"),
            WakingKind::Message,
            format!("A message waiting to be sent: {subject}"),
            "Someone sent it on the other engine; it leaves when quiet hours end.",
            at,
            Otherwise::Off,
        ));
    }
    let mut q = c.prepare(
        "SELECT f.id, coalesce(t.subject,''), f.due_at FROM inbox_followups f LEFT JOIN inbox_threads t ON t.id=f.thread_id
         WHERE f.workspace_id=? AND f.state='waiting' ORDER BY f.due_at",
    )?;
    for r in
        q.query_map([ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))?
    {
        let (id, subject, due) = r?;
        out.push(w(
            format!("connect:followup:{id}"),
            WakingKind::Message,
            format!("A follow-up: {subject}"),
            "Sent at its time if nobody replies, after the usual checks.",
            Some(due),
            Otherwise::AsShown,
        ));
    }
    Ok(out)
}

pub fn wake(tx: &Tx, ws: &str, keep: &Keep) -> Result<()> {
    tx.execute("UPDATE inbox_business_notes SET binding='' WHERE workspace_id=?", [ws])?;
    crate::mcp::choice::renew_after_move(tx, ws)?;
    tx.execute("UPDATE mcp_servers SET event_epoch=event_epoch+1 WHERE workspace_id=?", [ws])?;
    let programs: Vec<String> = {
        let mut q = tx.prepare("SELECT id FROM mcp_servers WHERE workspace_id=? AND state<>'removed' AND enabled=1 AND json_extract(transport,'$.kind')='stdio'")?;
        q.query_map([ws], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    for id in programs.iter().filter(|id| !keep.keeps(&format!("connect:program:{id}"))) {
        tx.execute("UPDATE mcp_servers SET enabled=0, updated_at=? WHERE id=?", params![tx.now, id])?;
    }
    let cut_off = crate::mcp::offers::cut_off(tx, ws)?;
    let offered: Vec<String> = {
        let mut q = tx.prepare("SELECT id FROM mcp_servers WHERE workspace_id=? AND state<>'removed' AND enabled=1 AND offer_id IS NOT NULL AND json_extract(transport,'$.kind')<>'stdio'")?;
        q.query_map([ws], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    let off = offered.iter().filter(|id| !keep.keeps(&format!("connect:tool:{id}"))).chain(&cut_off);
    for id in off {
        tx.execute("UPDATE mcp_servers SET enabled=0, updated_at=? WHERE id=?", params![tx.now, id])?;
    }
    let queued: Vec<String> = {
        let mut q = tx.prepare("SELECT id FROM inbox_outbox WHERE workspace_id=? AND state='queued'")?;
        q.query_map([ws], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    for id in &queued {
        if keep.keeps(&format!("connect:outbox:{id}")) {
            tx.enqueue(
                NewJob::new(ws, crate::inbox::send::DISPATCH_JOB, json!({ "message_id": id }))
                    .dedupe(format!("dispatch:{id}")),
            )?;
        } else {
            tx.advance::<OutboxMachine>(id, OutboxEvent::Discard, Some("It arrived from another engine."))?;
        }
    }
    let due: Vec<(String, i64)> = {
        let mut q =
            tx.prepare("SELECT id, due_at FROM inbox_followups WHERE workspace_id=? AND state='waiting'")?;
        q.query_map([ws], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
    };
    for (id, due) in due {
        tx.enqueue(
            NewJob::new(ws, FOLLOW_UP_JOB, json!({ "id": id })).at(due).dedupe(format!("followup:{id}")),
        )?;
    }
    Ok(())
}
