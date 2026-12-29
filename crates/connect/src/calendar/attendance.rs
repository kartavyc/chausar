//! Calendar rules select occurrences for review. Only a current, exact owner
//! grant can spend money or request entry, and only at that occurrence's start.
mod rules;
mod source;

use crate::meetings::{MeetingRequest, join, owner};
use chausar_kernel::{
    ById, Code, Ctx, DONE, Done, Effect, Empty, Error, JobCtx, JobHandler, MINUTE, Ms, NewEvent, NewJob, Op,
    Outcome, Result, Setup, Tx, new_id,
    rusqlite::{Connection as Db, OptionalExtension, params},
};
use rules::{Choice, Choices};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use source::{Entry, Finding, Source};

pub(crate) use source::stamp;

const JOB: &str = "connect.meeting_attendance";
const WINDOW: Ms = 2 * MINUTE;

fn changed() -> Error {
    Error::conflict("Meeting attendance changed. Refresh the calendar and review the meeting again.")
}

fn selected(db: &Db, ws: &str, entry: &Entry) -> Result<rules::Rule> {
    rules::effective(db, ws, entry)?.filter(|r| r.choice == Choice::Attend).ok_or_else(|| {
        Error::new(Code::NotAllowedNow, "Select this meeting for attendance before reviewing it.")
    })
}

fn notify(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    tx.emit(NewEvent::new(ws, "calendar", "attendance_changed", id, json!({})))?;
    Ok(())
}

#[derive(Deserialize, JsonSchema)]
struct Selection {
    calendar_id: String,
    event_id: Option<String>,
}

#[derive(Serialize, JsonSchema)]
struct AttendanceSettings {
    choices: Choices,
    repeats: bool,
    eligible: bool,
    finding: Option<Finding>,
}

fn settings(c: &Ctx, i: Selection) -> Result<AttendanceSettings> {
    let ws = owner(c)?;
    c.read(|db| {
        let entry = i.event_id.as_deref().map(|id| Entry::read(db, ws, id)).transpose()?;
        let choices = rules::choices(db, ws, &i.calendar_id, entry.as_ref())?;
        let finding = entry
            .as_ref()
            .map(|e| grant(db, ws, &e.event.id))
            .transpose()?
            .flatten()
            .map(|g| finding(db, ws, &g, c.k.now()))
            .transpose()?;
        Ok(AttendanceSettings {
            choices,
            repeats: entry.as_ref().is_some_and(|e| e.series.is_some()),
            eligible: entry.is_some_and(|e| {
                e.conference.is_some()
                    && e.event.state == super::EventState::Scheduled
                    && e.event.start_at > c.k.now()
            }),
            finding,
        })
    })
}

#[derive(Deserialize, JsonSchema)]
struct ReviewInput {
    event_id: String,
    connection_id: String,
}

#[derive(Serialize, JsonSchema)]
struct AttendanceReview {
    review: String,
    region: String,
    title: String,
    start_at: Ms,
    end_at: Ms,
    attendees: Vec<String>,
    link: String,
}

fn prepare(c: &Ctx, db: &Db, ws: &str, i: &ReviewInput) -> Result<(Source, String, String, rules::Rule)> {
    if chausar_kernel::hold::is_held(db, ws)? {
        return Err(changed());
    }
    let src = Source::read(db, ws, &i.event_id)?;
    let rule = selected(db, ws, &src.entry)?;
    let (token, region) = src.review(c, db, &i.connection_id, &rule.revision)?;
    Ok((src, token, region, rule))
}

async fn review(c: &Ctx, i: ReviewInput) -> Result<AttendanceReview> {
    let ws = owner(c)?;
    let (src, token, region, _) = c.read(|db| prepare(c, db, ws, &i))?;
    if src.entry.event.start_at <= c.k.now() {
        return Err(changed());
    }
    let link = src.fetch(c).await.map_err(|_| changed())?;
    let event = &src.entry.event;
    c.read(|db| {
        let (_, current, _, _) = prepare(c, db, ws, &i)?;
        if current != token || event.start_at <= c.k.now() {
            return Err(changed());
        }
        if join::scheduled_taken(db, ws, &src.occurrence(ws), &link.room, event.start_at, "")? {
            return Err(Error::conflict("This calendar meeting was already requested."));
        }
        Ok(AttendanceReview {
            review: token,
            region,
            title: event.title.clone(),
            start_at: event.start_at,
            end_at: event.end_at,
            attendees: event.attendees.clone(),
            link: link.url.to_string(),
        })
    })
}

#[derive(Deserialize, JsonSchema)]
struct Authorize {
    meeting: ReviewInput,
    review: String,
    notice_given: bool,
    everyone_agreed: bool,
    approve_invite: bool,
    confirm_cost: bool,
}

fn authorize(c: &Ctx, i: Authorize) -> Result<Done> {
    let ws = owner(c)?;
    if !(i.notice_given && i.everyone_agreed && i.approve_invite && i.confirm_cost) {
        return Err(Error::new(
            Code::Denied,
            "Confirm the recording notice, everyone’s consent, the exact invitation and Recall.ai charges.",
        ));
    }
    c.write(|tx| {
        let (source, token, _, rule) = prepare(c, tx, ws, &i.meeting)?;
        let event = &source.entry.event;
        if token != i.review || event.start_at <= tx.now {
            return Err(changed());
        }
        if let Some(old) = grant(tx, ws, &event.id)? {
            match finding(tx, ws, &old, tx.now)? {
                Finding::Scheduled if old.review == token => return Ok(DONE),
                Finding::Scheduled | Finding::AlreadyRequested | Finding::Requested | Finding::Unconfirmed => return Err(changed()),
                _ => {}
            }
        }
        let id = new_id("attendance");
        tx.execute(
            "INSERT INTO cal_attendance_grants(event_id,workspace_id,id,connection_id,starts_at,review,rule_revision)
             VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(event_id) DO UPDATE SET id=?3,
              connection_id=?4,starts_at=?5,review=?6,rule_revision=?7,finding=NULL",
            params![event.id, ws, id, i.meeting.connection_id, event.start_at, token, rule.revision],
        )?;
        tx.enqueue(
            NewJob::new(ws, JOB, json!({"id": id}))
                .at(event.start_at)
                .dedupe(format!("attendance:{id}"))
                .lane(format!("attendance:{ws}")),
        )?;
        notify(tx, ws, &event.id)?;
        Ok(DONE)
    })
}

struct Grant {
    id: String,
    meeting: ReviewInput,
    starts_at: Ms,
    review: String,
    recorded: Option<Finding>,
}

fn grant(db: &Db, ws: &str, event: &str) -> Result<Option<Grant>> {
    Ok(db
        .query_row(
            "SELECT * FROM cal_attendance_grants WHERE workspace_id=? AND event_id=?",
            params![ws, event],
            |r| {
                Ok(Grant {
                    id: r.get("id")?,
                    meeting: ReviewInput { event_id: event.into(), connection_id: r.get("connection_id")? },
                    starts_at: r.get("starts_at")?,
                    review: r.get("review")?,
                    recorded: r
                        .get::<_, Option<String>>("finding")?
                        .map(|_| chausar_kernel::db::enum_col(r, "finding"))
                        .transpose()?,
                })
            },
        )
        .optional()?)
}

fn receipt_outcome(db: &Db, ws: &str, g: &Grant) -> Result<Option<Finding>> {
    let receipt: Option<String> = db.query_row(
        "SELECT state FROM receipts WHERE workspace_id=? AND tool='meetings.join' AND json_extract(request,'$.grant')=?",
        params![ws, g.id],
        |r| r.get(0),
    ).optional()?;
    Ok(receipt.map(|state| match state.as_str() {
        "confirmed" => Finding::Requested,
        "sending" | "uncertain" => Finding::Unconfirmed,
        _ => g.recorded.unwrap_or(Finding::Unavailable),
    }))
}

fn finding(db: &Db, ws: &str, g: &Grant, now: Ms) -> Result<Finding> {
    Ok(receipt_outcome(db, ws, g)?.or(g.recorded).unwrap_or(if now >= g.starts_at.saturating_add(WINDOW) {
        Finding::TooLate
    } else {
        Finding::Scheduled
    }))
}

#[derive(Serialize, JsonSchema)]
struct AttendanceHistory {
    event_id: String,
    title: String,
    start_at: Ms,
    finding: Finding,
}

fn history(c: &Ctx) -> Result<Vec<AttendanceHistory>> {
    let ws = owner(c)?;
    c.read(|db| {
        let mut q = db.prepare(
            "SELECT e.id,e.title FROM cal_attendance_grants g JOIN cal_events e ON g.event_id=e.id
             WHERE g.workspace_id=? ORDER BY g.starts_at DESC LIMIT 50",
        )?;
        q.query_map([ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .map(|row| {
                let (event_id, title) = row?;
                let grant = grant(db, ws, &event_id)?.ok_or_else(changed)?;
                let finding = finding(db, ws, &grant, c.k.now())?;
                Ok(AttendanceHistory { event_id, title, start_at: grant.starts_at, finding })
            })
            .collect()
    })
}

struct Attendance;

#[async_trait::async_trait]
impl JobHandler for Attendance {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let ById { id } = job.payload()?;
        let ws = job.workspace()?;
        let current = |db: &Db| -> Result<Option<Grant>> {
            let event = db
                .query_row(
                    "SELECT event_id FROM cal_attendance_grants WHERE workspace_id=? AND id=?",
                    params![ws, id],
                    |r| r.get::<_, String>(0),
                )
                .optional()?;
            event.map(|e| grant(db, ws, &e)).transpose().map(Option::flatten)
        };
        let Some(g) = job.read(current)? else { return Outcome::done() };
        if g.recorded.is_some() || job.read(|db| receipt_outcome(db, ws, &g))?.is_some() {
            return Outcome::done();
        }
        if job.k.now() < g.starts_at {
            return Ok(Outcome::Again { at: g.starts_at });
        }
        let still_approved = |db: &Db| -> Result<Source> {
            let Some(active) = current(db)?.filter(|g| g.recorded.is_none()) else {
                return Err(changed());
            };
            let (src, review, _, _) = prepare(&job, db, ws, &active.meeting)?;
            let now = job.k.now();
            if job.cancel.is_cancelled()
                || review != g.review
                || now < g.starts_at
                || now >= g.starts_at.saturating_add(WINDOW)
                || now >= src.entry.event.end_at
            {
                return Err(changed());
            }
            Ok(src)
        };
        let result = match job.read(still_approved) {
            Ok(src) => match src.fetch(&job).await {
                Ok(link) => {
                    let occurrence = src.occurrence(ws);
                    if job
                        .read(|db| join::scheduled_taken(db, ws, &occurrence, &link.room, g.starts_at, ""))?
                    {
                        Finding::AlreadyRequested
                    } else {
                        let meeting = MeetingRequest {
                            connection_id: g.meeting.connection_id.clone(),
                            link: link.url.to_string(),
                            live_captions: false,
                            chat_mentions: false,
                        };
                        match join::scheduled(&job, &meeting, &occurrence, g.starts_at, &g.id, |db| {
                            still_approved(db).map(|_| ())
                        })
                        .await
                        {
                            Ok(_) => Finding::Requested,
                            Err(_) => Finding::Unavailable,
                        }
                    }
                }
                Err(finding) => finding,
            },
            Err(_) if job.k.now() >= g.starts_at.saturating_add(WINDOW) => Finding::TooLate,
            Err(_) => Finding::Changed,
        };
        job.write(|tx| {
            tx.execute(
                "UPDATE cal_attendance_grants SET finding=? WHERE id=? AND workspace_id=? AND finding IS NULL",
                params![chausar_kernel::db::enum_str(&result)?, g.id, ws],
            )?;
            notify(tx, ws, &g.meeting.event_id)
        })?;
        Outcome::done()
    }
}

pub(super) fn register(s: &mut Setup) {
    s.job(JOB, Attendance);
    s.ops.add(
        Op::read("calendar.attendance_settings", "See meeting attendance choices").ui_only(),
        |c: Ctx, i: Selection| async move { settings(&c, i) },
    );
    s.ops.add(
        Op::read("calendar.attendance_history", "See scheduled meeting attendance").ui_only(),
        |c: Ctx, _: Empty| async move { history(&c) },
    );
    s.ops.add(
        Op::write("calendar.attendance_rule", "Choose which calendar meetings to attend").ui_only(),
        |c: Ctx, i: rules::SetRule| async move { rules::save(&c, i) },
    );
    s.ops.add(
        Op::new(Effect::Fetch, "calendar.attendance_review", "Review one calendar meeting for attendance")
            .ui_only(),
        |c: Ctx, i: ReviewInput| async move { review(&c, i).await },
    );
    s.ops.add(
        Op::new(Effect::Spend, "calendar.attendance_authorize", "Approve one automatic meeting visit")
            .ui_only(),
        |c: Ctx, i: Authorize| async move { authorize(&c, i) },
    );
}
