//! The owner opts in to a direct account. An interview keeps that exact choice,
//! even if the workspace switches calendars while someone decides on a request.
use crate::db::{self, opt};
use crate::interviews::{self, Interview};
use crate::{
    access, heard,
    machines::{InterviewState, Stage},
    out, stages,
};
use chausar_connect::calendar::{
    EventState,
    managed::{self, CalendarGuard, Change, DirectCalendar},
};
use chausar_kernel::{
    Actor, ById, Code, Ctx, Effect, Empty, Error, Op, Result, Setup, Tx,
    approval::{self, ApprovalEvent, ApprovalMachine, ApprovalState},
    rusqlite::{Connection, params},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

const SETTING: &str = "interview_calendar";
#[derive(Debug, Serialize, JsonSchema)]
struct InterviewCalendar {
    selected: Option<DirectCalendar>,
    calendars: Vec<DirectCalendar>,
}
#[derive(Deserialize, JsonSchema)]
struct ChooseInterviewCalendar {
    /// The fingerprint from careers.interview_calendar, or "local" for Chausar.
    choice: String,
}
fn settings(db: &Connection, ws: &str) -> Result<InterviewCalendar> {
    Ok(InterviewCalendar { selected: db::setting(db, ws, SETTING)?, calendars: managed::choices(db, ws)? })
}
fn not_current() -> Error {
    Error::conflict("The interview or its calendar changed. Check the interview before trying again.")
}
pub(crate) fn pinned(c: &Connection, ws: &str, id: &str) -> Result<Option<DirectCalendar>> {
    let stored: Option<String> = opt(
        c,
        "SELECT calendar_target FROM careers_interviews WHERE id=? AND workspace_id=?",
        params![id, ws],
        |r| r.get(0),
    )?
    .ok_or_else(not_current)?;
    stored.map(|s| serde_json::from_str(&s).map_err(Into::into)).transpose()
}

/// Confirming is the point at which calendar work can begin. An existing series
/// retains its destination through a change of time.
pub(crate) fn pin(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    let raw = match previous(tx, ws, id)? {
        Some(old) => old.target,
        None => {
            db::setting::<DirectCalendar>(tx, ws, SETTING)?.map(|v| serde_json::to_string(&v)).transpose()?
        }
    };
    tx.execute(
        "UPDATE careers_interviews SET calendar_target=? WHERE id=? AND workspace_id=?",
        params![raw, id, ws],
    )?;
    Ok(())
}

/// A second change can arrive before the candidate confirmed the first.
/// Walk back to the most recent confirmed time for this same interview.
struct Previous {
    id: String,
    target: Option<String>,
    booked: bool,
}

fn previous(db: &Connection, ws: &str, id: &str) -> Result<Option<Previous>> {
    opt(db,
        "WITH RECURSIVE prior(id, replaces, calendar_target, calendar_event, confirmed_at) AS (
             SELECT id, replaces, calendar_target, calendar_event, confirmed_at FROM careers_interviews
              WHERE workspace_id=?1 AND id=(SELECT replaces FROM careers_interviews WHERE workspace_id=?1 AND id=?2)
             UNION
             SELECT i.id, i.replaces, i.calendar_target, i.calendar_event, i.confirmed_at
              FROM careers_interviews i JOIN prior p ON i.id=p.replaces WHERE i.workspace_id=?1 AND p.confirmed_at IS NULL
         ) SELECT id, calendar_target, calendar_event IS NOT NULL FROM prior WHERE confirmed_at IS NOT NULL",
        params![ws,id], |r|Ok(Previous{id:r.get(0)?,target:r.get(1)?,booked:r.get(2)?}))
}

/// Wait for the old write or removal to settle. A refused removal leaves the
/// old slot in place and stops this replacement until the owner resolves it.
pub(crate) fn wait_for_previous(db: &Connection, ws: &str, id: &str) -> Result<Option<String>> {
    let Some(old) = previous(db, ws, id)? else { return Ok(None) };
    let running = opt(
        db,
        "SELECT id FROM jobs WHERE workspace_id=? AND kind='careers.calendar' AND dedupe IN (?,?) AND state IN ('queued','running','waiting') LIMIT 1",
        params![ws, format!("calendar:book:{}", old.id), format!("calendar:cancel:{}", old.id)],
        |r| r.get(0),
    )?;
    if running.is_none() && old.booked {
        return Err(Error::conflict(
            "The previous calendar entry still needs to be removed. Finish that request first.",
        ));
    }
    Ok(running)
}

pub(crate) fn key(id: &str) -> String {
    format!("managed:careers:{id}")
}

/// No outside text is put on a shared calendar. A changed time, withdrawn
/// confirmation, guest, new account or cutover hold voids the original request.
fn check(c: &Ctx, key: &str, selected: &DirectCalendar, change: Change<'_>) -> Result<()> {
    let ws = c.workspace()?;
    let id = key.strip_prefix("careers:").ok_or_else(not_current)?;
    let i = c.read(|db| {
        if pinned(db, ws, id)?
            .is_none_or(|pin| pin.id != selected.id || pin.fingerprint != selected.fingerprint)
        {
            return Err(not_current());
        }
        interviews::get(db, id)
    })?;
    access::check(c, &i.candidate_id, "careers.interview_confirm")?;
    c.read(|db| {
        if let Some(why) = out::shut(db, ws, &i.candidate_id)? {
            return Err(Error::new(Code::NotAllowedNow, why));
        }
        match change {
            Change::Book(b) => {
                if i.state != InterviewState::Confirmed
                    || i.confirmed_at.is_none()
                    || (i.replaces.is_some() && wait_for_previous(db, ws, id)?.is_some())
                    || i.reference.is_none()
                    || Some(b.start_at) != i.starts_at
                    || b.end_at != i.ends_at
                    || b.start_at <= c.k.now()
                    || b.title != "Interview"
                    || b.timezone.as_deref() != Some("UTC")
                    || b.location.is_some()
                    || b.description.is_some()
                    || b.object_id.is_some()
                    || !b.attendees.is_empty()
                    || b.allow_conflict
                    || b.all_day
                    || b.duration_minutes.is_some()
                    || stages::paused(db, &i.candidate_id)?
                    || stages::stage(db, &i.candidate_id)? == Stage::Closed
                {
                    return Err(not_current());
                }
                if !interviews::available(db, &i, c.k.now())? {
                    return Err(Error::conflict("The candidate is no longer available at this time."));
                }
            }
            Change::Cancel(e) => {
                if !matches!(i.state, InterviewState::Rescheduled | InterviewState::Cancelled)
                    || i.calendar_event.as_deref() != Some(&e.id)
                    || e.state != EventState::Scheduled
                    || e.title != "Interview"
                    || !e.attendees.is_empty()
                    || Some(e.start_at) != i.starts_at
                    || Some(e.end_at) != i.ends_at
                    || e.all_day
                    || e.external_id.as_deref().is_none_or(str::is_empty)
                    || e.location.as_deref().is_some_and(|s| !s.is_empty())
                    || e.description.as_deref().is_some_and(|s| !s.is_empty())
                {
                    return Err(not_current());
                }
            }
        }
        Ok(())
    })
}

pub(crate) fn stop_waiting(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    if pinned(tx, ws, id)?.is_none() {
        return Ok(());
    }
    for a in approval::list(tx, Some(ws), Some(ApprovalState::Pending))? {
        if a.tool == "calendar.book" && a.input["key"] == key(id) {
            tx.advance::<ApprovalMachine>(
                &a.id,
                ApprovalEvent::Withdraw,
                Some("The interview was called off or moved."),
            )?;
            tx.wake_jobs(&format!("approval:{}", a.id))?;
        }
    }
    tx.execute(
        "UPDATE careers_interviews SET calendar_error=NULL WHERE id=? AND workspace_id=?",
        params![id, ws],
    )?;
    Ok(())
}

/// Retry uses the same authority and receipt key. It can never redirect a
/// failed action to another account, repeat an uncertain send or bypass a no.
fn retry(c: &Ctx, id: &str) -> Result<Interview> {
    let ws = c.workspace()?;
    heard::owner_only(c, "retry a calendar update")?;
    c.write(|tx|{
        let _=pinned(tx,ws,id)?;
        let i=interviews::get(tx,id)?;
        let action=match i.state{
            InterviewState::Confirmed if i.calendar_event.is_none()=>"book",
            InterviewState::Cancelled|InterviewState::Rescheduled if i.calendar_event.is_some()=>"cancel",
            _=>return Err(not_current()),
        };
        if i.calendar_error.is_none(){return Err(not_current())}
        let raw:String=opt(tx,"SELECT payload FROM jobs WHERE workspace_id=? AND kind='careers.calendar' AND dedupe=? AND state='failed' ORDER BY created_at DESC,id DESC LIMIT 1",
            params![ws,format!("calendar:{action}:{id}")],|r|r.get(0))?.ok_or_else(not_current)?;
        let payload:serde_json::Value=serde_json::from_str(&raw)?;
        let by:Actor=serde_json::from_value(payload["by"].clone())?;
        interviews::calendar(tx,ws,id,action,&by)?;
        tx.execute("UPDATE careers_interviews SET calendar_error=NULL WHERE id=? AND workspace_id=?",params![id,ws])?;
        db::changed(tx,ws,"careers_interviews",id,"retry")?;
        interviews::get(tx,id)
    })
}

fn confirmed_slot(
    db: &Connection,
    ws: &str,
    event: &chausar_connect::calendar::Event,
    dst: &DirectCalendar,
) -> Result<chausar_connect::calendar::Event> {
    let id = event.origin.strip_prefix("key:managed:careers:").ok_or_else(not_current)?;
    let saved = pinned(db, ws, id)?.ok_or_else(not_current)?;
    let i = interviews::get(db, id)?;
    if i.calendar_event.as_deref() != Some(event.id.as_str())
        || i.confirmed_at.is_none()
        || saved.id != dst.id
        || saved.fingerprint != dst.fingerprint
    {
        return Err(not_current());
    }
    let mut expected = event.clone();
    expected.start_at = i.starts_at.ok_or_else(not_current)?;
    expected.end_at = i.ends_at.ok_or_else(not_current)?;
    expected.title = "Interview".into();
    expected.description = None;
    expected.location = None;
    expected.attendees.clear();
    expected.busy = true;
    expected.all_day = false;
    Ok(expected)
}

pub fn register(s: &mut Setup) {
    s.provide(std::sync::Arc::new(managed::CalendarReview(confirmed_slot)));
    s.provide(std::sync::Arc::new(managed::CalendarFinding(crate::booking_review::observe)));
    s.provide(std::sync::Arc::new(CalendarGuard(check)));
    s.ops.add(
        Op::read("careers.interview_calendar", "Check the interview calendar").ui_only(),
        |c: Ctx, _: Empty| async move {
            heard::owner_only(&c, "choose the interview calendar")?;
            let ws = c.workspace()?;
            c.read(|db| settings(db, ws))
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "careers.interview_calendar_save", "Choose the interview calendar").ui_only(),
        |c: Ctx, p: ChooseInterviewCalendar| async move {
            heard::owner_only(&c, "choose the interview calendar")?;
            let ws = c.workspace()?;
            c.write(|tx| {
                if p.choice == "local" {
                    tx.execute(
                        "DELETE FROM careers_settings WHERE workspace_id=? AND key=?",
                        params![ws, SETTING],
                    )?;
                } else {
                    let selected = managed::choices(tx, ws)?
                        .into_iter()
                        .find(|t| t.fingerprint == p.choice)
                        .ok_or_else(not_current)?;
                    db::set(tx, ws, SETTING, &json!(selected))?;
                }
                db::changed(tx, ws, "careers_settings", ws, SETTING)?;
                settings(tx, ws)
            })
        },
    );
    s.ops.add(
        Op::write("careers.interview_calendar_retry", "Retry an interview calendar update").ui_only(),
        |c: Ctx, i: ById| async move { retry(&c, &i.id) },
    );
}
