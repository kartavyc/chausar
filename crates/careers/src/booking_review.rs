//! A calendar is evidence about a reservation, never authority over the interview.
//! Keep one open review independent of the connector's short-lived comparison.
use crate::db::{self, all, opt};
use crate::machines::{NoticeEvent, NoticeMachine};
use crate::{due, interviews};
use chausar_connect::calendar::{
    Event,
    managed::{self, BookingConcern},
};
use chausar_kernel::{
    Actor, Ctx, Kernel, Result, Tx,
    approval::{ApprovalEvent, ApprovalMachine},
    enum_str, new_id,
    rusqlite::params,
};
use serde_json::json;

pub const CHECK: &str = "Check the interview with the organiser first.";

pub fn observe(tx: &Tx, ws: &str, event: &Event, concern: Option<BookingConcern>) -> Result<()> {
    let Some(id) = event.origin.strip_prefix("key:managed:careers:") else { return Ok(()) };
    let linked = opt(
        tx,
        "SELECT 1 FROM careers_interviews WHERE workspace_id=? AND id=? AND state='confirmed' AND calendar_event=? AND calendar_target IS NOT NULL",
        [ws, id, &event.id],
        |_| Ok(()),
    )?;
    if linked.is_some() {
        record(tx, ws, id, concern)?;
    }
    Ok(())
}

/// Keep the strongest outstanding evidence. Loss of access or a different
/// guest list after a cancellation says nothing about whether it is back on.
fn record(tx: &Tx, ws: &str, id: &str, observed: Option<BookingConcern>) -> Result<()> {
    use BookingConcern::*;
    let i = interviews::get(tx, id)?;
    let previous = i.calendar_review;
    let review = match (previous, observed) {
        (_, None) => None,
        (Some(Cancelled), _) => previous,
        (Some(Moved), Some(Guests | Details | Unavailable | Recheck)) => previous,
        (Some(Guests | Details), Some(Unavailable | Recheck)) => previous,
        (Some(Unavailable), Some(Recheck)) => previous,
        (_, next) => next,
    };
    if review == previous {
        return Ok(());
    }
    tx.execute(
        "UPDATE careers_interviews SET calendar_review=? WHERE workspace_id=? AND id=?",
        params![review.map(|v| enum_str(&v)).transpose()?, ws, id],
    )?;
    if review.is_some() && previous.is_none() {
        stop_notices(tx, ws, id)?;
        db::todo(
            tx,
            ws,
            Some(&i.candidate_id),
            "interview_review",
            &format!("review:{id}:{}", new_id("check")),
            &format!("Check the interview with {} before counting it.", i.company),
            json!({"interview_id":id,"company":i.company,"starts_at":i.starts_at}),
        )?;
    }
    due::tidy(tx, &i.candidate_id)?;
    db::changed(tx, ws, "careers_interviews", id, "calendar_review")
}

/// Dated notices always have their own batch. Withdraw only the pending
/// approvals for this interview, including retries and template notices.
fn stop_notices(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    let rows = all(
        tx,
        "SELECT id, approval_id FROM careers_notices WHERE workspace_id=? AND key IN (?,?) AND state IN ('waiting','asked','announced','held')",
        params![ws, format!("interview_confirm:{id}"), format!("interview_prep:{id}")],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)),
    )?;
    for (notice, approval) in rows {
        if let Some(a) = approval
            && opt(
                tx,
                "SELECT 1 FROM approvals WHERE workspace_id=? AND id=? AND tool='inbox.send' AND state='pending'",
                [ws,&a], |_| Ok(()),
            )?.is_some()
        {
            tx.advance::<ApprovalMachine>(&a, ApprovalEvent::Withdraw, Some(CHECK))?;
            tx.wake_jobs(&format!("approval:{a}"))?;
        }
        tx.advance::<NoticeMachine>(&notice, NoticeEvent::Drop, Some(CHECK))?;
    }
    Ok(())
}

pub fn attached(c: &Ctx, tx: &Tx, ws: &str, id: &str, event: &str) -> Result<()> {
    if let Some(problem) = managed::existing_concern(c, tx, ws, event)? {
        record(tx, ws, id, Some(problem))?;
    }
    Ok(())
}

/// Recover old checks when upgrading. A restored copy can predate the
/// discrepancy, so a previously clean connected booking needs a new check.
/// A normal restart does not put a resolved review back in the queue.
pub fn recover(k: &Kernel) -> Result<()> {
    if k.ops().get("calendar.booking_status").is_none() {
        return Ok(());
    }
    k.db().write_as("system:careers", |tx| {
        let restore = chausar_kernel::mark::last_put_back(tx)?.map(|m| m.noticed_at);
        for ws in db::strings(tx, "SELECT id FROM workspaces", [])? {
            let c = k.ctx(Actor::system("careers"), Some(&ws));
            let restored = restore.is_some() && restore != db::setting(tx, &ws, "calendar_put_back")?;
            let linked = all(
                tx,
                "SELECT id,calendar_event FROM careers_interviews WHERE workspace_id=? AND state='confirmed'
                    AND calendar_event IS NOT NULL AND calendar_target IS NOT NULL AND calendar_review IS NULL",
                [&ws],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )?;
            for (id, event) in linked {
                if restored {
                    record(tx, &ws, &id, Some(BookingConcern::Recheck))?;
                } else {
                    attached(&c, tx, &ws, &id, &event)?;
                }
            }
            if restored {
                db::set(tx, &ws, "calendar_put_back", &json!(restore))?;
            }
        }
        Ok(())
    })
}
