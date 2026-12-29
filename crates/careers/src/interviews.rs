//! Interviews. A time is offered only from what the candidate said they can do. An interview counts
//! only with a dated reference, and calling it off takes the credit back.

pub(crate) mod preparation;

use crate::db::{all, opt, strings, todo};
use crate::documents::{approval, said_yes};
use crate::evidence;
use crate::heard;
use crate::machines::*;
use crate::opportunities::{self, Fit};
use crate::think::{self, Question};
use crate::{access, booking, due, flags, messages, out, stages, text, time};
use chausar_connect::calendar::managed::BookingConcern;
use chausar_kernel::approval::{self as approvals, ApprovalState};
use chausar_kernel::rusqlite::{self, Connection, Row, params};
use chausar_kernel::{
    Actor, ById, Code, Ctx, Error, HOUR, JobCtx, JobHandler, MINUTE, Machine, Ms, NewEvent, NewJob, Op,
    Outcome, Result, Setup, Tx, enum_col, enum_str, json_col, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "InterviewSlot")]
pub struct Slot {
    pub starts_at: Ms,
    pub ends_at: Ms,
}
/// What proves the time: an email, a calendar invitation, a message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Reference {
    /// Such as `email`, `invitation` or `message`.
    pub source: String,
    /// Its id or a link to it.
    pub id: String,
    /// When it was written.
    pub dated: Ms,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HowItWent {
    Offer,
    Rejected,
    NextRound,
    Withdrawn,
    Unknown,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Interview {
    pub id: String,
    pub candidate_id: String,
    pub opportunity_id: String,
    pub company: String,
    pub title: String,
    pub round: i64,
    pub state: InterviewState,
    /// Times the employer suggested that the candidate can do.
    pub slots: Vec<Slot>,
    pub starts_at: Option<Ms>,
    pub ends_at: Option<Ms>,
    pub place: Option<String>,
    pub reference: Option<Reference>,
    pub confirmed_at: Option<Ms>,
    pub calendar_event: Option<String>,
    pub calendar_name: Option<String>,
    pub calendar_error: Option<String>,
    /// A conflict about the booking, separate from the candidate's original confirmation.
    pub calendar_review: Option<BookingConcern>,
    /// The interview this one replaced.
    pub replaces: Option<String>,
    pub outcome: Option<String>,
    /// Proof of the outcome. Without it the outcome is the candidate's word.
    pub outcome_evidence: Option<Reference>,
    pub cancel_reason: Option<String>,
    /// Counts towards the candidate's total.
    pub counts: bool,
}
const SELECT: &str = "SELECT i.*, o.company AS company, o.title AS title FROM careers_interviews i
    JOIN careers_candidates c ON c.id=i.candidate_id AND c.workspace_id=i.workspace_id
    JOIN careers_opportunities o ON o.id=i.opportunity_id AND o.workspace_id=i.workspace_id AND o.candidate_id=i.candidate_id";
fn row(r: &Row) -> rusqlite::Result<Interview> {
    let held = |k: &str| -> rusqlite::Result<Option<Reference>> {
        Ok(r.get::<_, Option<String>>(k)?.and_then(|s| serde_json::from_str(&s).ok()))
    };
    let state: InterviewState = enum_col(r, "state")?;
    let reference = held("evidence")?;
    let calendar_review =
        if state == InterviewState::Confirmed && r.get::<_, Option<String>>("calendar_review")?.is_some() {
            Some(enum_col(r, "calendar_review")?)
        } else {
            None
        };
    Ok(Interview {
        id: r.get("id")?,
        candidate_id: r.get("candidate_id")?,
        opportunity_id: r.get("opportunity_id")?,
        company: r.get("company")?,
        title: r.get("title")?,
        round: r.get("round")?,
        state,
        slots: json_col(r, "slots")?,
        starts_at: r.get("starts_at")?,
        ends_at: r.get("ends_at")?,
        place: r.get("place")?,
        confirmed_at: r.get("confirmed_at")?,
        calendar_event: r.get("calendar_event")?,
        calendar_name: r
            .get::<_, Option<String>>("calendar_target")?
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|t| t["name"].as_str().map(str::to_string)),
        calendar_error: r.get("calendar_error")?,
        replaces: r.get("replaces")?,
        outcome: r.get("outcome")?,
        outcome_evidence: held("outcome_evidence")?,
        cancel_reason: r.get("cancel_reason")?,
        calendar_review,
        counts: calendar_review.is_none()
            && reference.is_some()
            && matches!(
                state,
                InterviewState::Scheduled
                    | InterviewState::Confirmed
                    | InterviewState::Attended
                    | InterviewState::Finished
            ),
        reference,
    })
}
pub fn get(c: &Connection, id: &str) -> Result<Interview> {
    opt(c, &format!("{SELECT} WHERE i.id=?"), [id], row)?.ok_or_else(|| Error::not_found("interview", id))
}
fn get_in(c: &Connection, ws: &str, id: &str) -> Result<Interview> {
    opt(c, &format!("{SELECT} WHERE i.workspace_id=? AND i.id=?"), [ws, id], row)?
        .ok_or_else(|| Error::not_found("interview", id))
}
pub fn of(c: &Connection, candidate: &str) -> Result<Vec<Interview>> {
    all(
        c,
        &format!("{SELECT} WHERE i.candidate_id=? ORDER BY coalesce(i.starts_at, i.created_at) DESC"),
        [candidate],
        row,
    )
}
/// Interviews that count: one per role and round, attended taking the place of scheduled.
pub fn credited(c: &Connection, candidate: &str) -> Result<Vec<Interview>> {
    Ok(totals(c, candidate)?.0)
}

/// Reuse the same rule in both reports and the service totals. A review is
/// one open question per booking, separate from credit per role and round.
pub(crate) fn totals(c: &Connection, candidate: &str) -> Result<(Vec<Interview>, Vec<Interview>)> {
    let mut seen = std::collections::BTreeSet::new();
    let (mut counted, review): (Vec<_>, Vec<_>) = of(c, candidate)?
        .into_iter()
        .filter(|i| i.counts || i.calendar_review.is_some())
        .partition(|i| i.counts);
    counted.sort_by_key(|i| !matches!(i.state, InterviewState::Attended | InterviewState::Finished));
    counted.retain(|i| seen.insert((i.opportunity_id.clone(), i.round)));
    Ok((counted, review))
}

/// Parts of `wanted` inside times the candidate said they are free.
fn covered(c: &Connection, candidate: &str, wanted: &[Slot], now: Ms) -> Result<Vec<Slot>> {
    let free = all(
        c,
        "SELECT starts_at, ends_at FROM careers_availability WHERE candidate_id=? AND withdrawn_at IS NULL AND ends_at>? ORDER BY starts_at",
        params![candidate, now],
        |r| Ok(Slot { starts_at: r.get(0)?, ends_at: r.get(1)? }),
    )?;
    Ok(wanted
        .iter()
        .filter(|w| {
            w.starts_at > now && free.iter().any(|f| f.starts_at <= w.starts_at && f.ends_at >= w.ends_at)
        })
        .copied()
        .collect())
}
/// Record one time they said they can do.
pub fn free(tx: &Tx, ws: &str, candidate: &str, x: Slot, quote: &str) -> Result<()> {
    sane(&x)?;
    tx.execute("INSERT INTO careers_availability(id,workspace_id,candidate_id,starts_at,ends_at,quote,given_at) VALUES(?,?,?,?,?,?,?)", params![new_id("free"), ws, candidate, x.starts_at, x.ends_at, quote, tx.now])?;
    Ok(())
}
fn sane(s: &Slot) -> Result<()> {
    if s.ends_at <= s.starts_at || s.ends_at - s.starts_at > 12 * HOUR || s.ends_at - s.starts_at < 5 * MINUTE
    {
        Err(Error::invalid("That time does not look right."))
    } else {
        Ok(())
    }
}
fn dated(r: &Reference, now: Ms) -> Result<()> {
    if r.id.trim().is_empty() || r.source.trim().is_empty() || r.dated <= 0 || r.dated > now + 5 * MINUTE {
        return Err(Error::invalid(
            "An interview needs a dated reference, such as the email that set the time.",
        )
        .recovery("Give where the time was agreed and when that was written."));
    }
    Ok(())
}
fn into_interview(tx: &Tx, ws: &str, o: &opportunities::Opportunity) -> Result<()> {
    if OpportunityMachine::next(o.state, OpportunityEvent::Interview).is_some() {
        opportunities::advance(tx, &o.id, OpportunityEvent::Interview, None)?;
    } else if o.state != OpportunityState::Interview {
        return Err(Error::conflict("This role is not at a point where an interview can happen."));
    }
    stages::fire(tx, ws, &o.candidate_id, StageEvent::Interview, "an interview is being arranged")?;
    Ok(())
}
#[allow(clippy::too_many_arguments)]
fn insert(
    tx: &Tx,
    ws: &str,
    o: &opportunities::Opportunity,
    round: i64,
    slots: &[Slot],
    replaces: Option<&str>,
) -> Result<String> {
    let id = new_id("intv");
    tx.execute(
        "INSERT INTO careers_interviews(id,workspace_id,candidate_id,opportunity_id,round,state,slots,replaces,created_at,updated_at) VALUES(?,?,?,?,?,'proposed',?,?,?,?)",
        params![id, ws, o.candidate_id, o.id, round, serde_json::to_string(slots)?, replaces, tx.now, tx.now],
    )?;
    tx.emit(NewEvent::new(
        ws,
        "careers_interviews",
        "created",
        &id,
        json!({ "candidate_id": o.candidate_id }),
    ))?;
    due::tidy(tx, &o.candidate_id)?;
    Ok(id)
}
pub(crate) fn available(db: &Connection, i: &Interview, now: Ms) -> Result<bool> {
    let (Some(starts_at), Some(ends_at)) = (i.starts_at, i.ends_at) else { return Ok(false) };
    Ok(!covered(db, &i.candidate_id, &[Slot { starts_at, ends_at }], now)?.is_empty())
}
pub(crate) fn calendar(tx: &Tx, ws: &str, id: &str, action: &str, by: &Actor) -> Result<()> {
    tx.enqueue(
        NewJob::new(ws, "careers.calendar", json!({"id": id, "action": action, "by": by}))
            .dedupe(format!("calendar:{action}:{id}"))
            .lane(format!("calendar:{id}"))
            .attempts(3),
    )?;
    Ok(())
}
/// The job waits for both halves of approval, including remote cancellations.
/// A reschedule has two independent steps. No replacement can be sent before
/// its own candidate confirmation or while the old calendar entry remains.
pub struct CalendarJob;

fn actor(by: &[Actor], connected: bool) -> Actor {
    let actor = heard::least(by);
    if connected && matches!(actor, Actor::System { .. }) { heard::asked() } else { actor }
}

async fn request(as_: &Ctx, candidate: &str, op: &str, input: Value) -> Result<Value> {
    let result = if op == "calendar.cancel" {
        out::housekeeping(as_, candidate, op, "The calendar", input).await
    } else {
        out::call_as(as_, candidate, op, "The calendar", input).await
    };
    match result {
        Ok(v) => Ok(json!({"event":v["id"]})),
        Err(e) if e.code == Code::ApprovalRequired => {
            Ok(json!({"approval":e.data.as_ref().map(|d|d["approval_id"].clone())}))
        }
        Err(e) => Err(e),
    }
}

#[async_trait::async_trait]
impl JobHandler for CalendarJob {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        #[derive(Deserialize)]
        struct P {
            id: String,
            action: String,
            by: Actor,
        }
        let p: P = job.payload()?;
        let ws = job.workspace()?;
        let target = job.read(|c| booking::pinned(c, ws, &p.id))?;
        let i = job.read(|c| get(c, &p.id))?;
        let cancel = p.action == "cancel";
        let on = |i: &Interview| i.state == InterviewState::Confirmed && i.reference.is_some();
        if !cancel
            && on(&i)
            && target.is_some()
            && i.replaces.is_some()
            && let Some(key) = job.read(|db| booking::wait_for_previous(db, ws, &i.id))?
        {
            return Ok(Outcome::Wait { key, until: Some(job.k.now() + MINUTE) });
        }
        let made = job.read(|c| {
            let made: Option<String> =
                c.query_row("SELECT made_by FROM careers_interviews WHERE id=?", [&i.id], |r| r.get(0))?;
            Ok(match made {
                Some(m) => serde_json::from_str(&m)?,
                None => p.by.clone(),
            })
        })?;
        let who = if cancel && target.is_none() {
            heard::least(std::slice::from_ref(&p.by))
        } else {
            actor(&[made, p.by.clone()], target.is_some())
        };
        let as_ = Ctx::clone(&job).with_actor(who);
        let asked:Value=job.step(if cancel{"cancel"}else{"book"},||async {
            if cancel{
                let Some(event)=&i.calendar_event else{return Ok(json!({}))};
                return request(&as_,&i.candidate_id,"calendar.cancel",json!({"id":event})).await
            }
            if !on(&i)||i.calendar_event.is_some(){return Ok(json!({}))}
            let book=if let Some(t)=&target{
                json!({"calendar_id":t.id,"title":"Interview","start_at":i.starts_at,"end_at":i.ends_at,
                    "timezone":"UTC","allow_conflict":false,"key":booking::key(&i.id)})
            }else{
                let candidate=job.read(|c|crate::candidates::get(c,&i.candidate_id))?;
                json!({"title":format!("Interview: {} with {}",candidate.name,i.company),"start_at":i.starts_at,
                    "end_at":i.ends_at,"location":i.place,"timezone":candidate.timezone,"allow_conflict":false,"key":format!("careers:{}",i.id)})
            };
            request(&as_,&i.candidate_id,"calendar.book",book).await
        }).await?;
        let event = match asked["approval"].as_str() {
            None => asked["event"].as_str().map(str::to_string),
            Some(id) => {
                let a = job.read(|c| approvals::get(c, id))?;
                match a.state {
                    ApprovalState::Pending | ApprovalState::Approved => {
                        let soon = if a.state == ApprovalState::Pending { 10 * MINUTE } else { MINUTE / 12 };
                        return Ok(Outcome::Wait {
                            key: format!("approval:{id}"),
                            until: Some(job.k.now() + soon),
                        });
                    }
                    ApprovalState::Done => a.result.and_then(|r| r["id"].as_str().map(str::to_string)),
                    ApprovalState::Withdrawn if !cancel && !on(&i) => return Outcome::done(),
                    ApprovalState::Failed => {
                        let why = a
                            .result
                            .and_then(|v| serde_json::from_value::<Error>(v).ok())
                            .unwrap_or_else(|| {
                                Error::conflict(
                                    "The calendar update failed. Check the calendar before trying again.",
                                )
                            });
                        return Err(why);
                    }
                    _ => return Err(Error::new(Code::Denied, "The calendar update was not approved.")),
                }
            }
        };
        job.write(|tx|{
            let current=get(tx,&i.id)?;
            if cancel{
                tx.execute("UPDATE careers_interviews SET calendar_event=NULL,calendar_error=NULL WHERE id=? AND workspace_id=? AND calendar_event=?",params![i.id,ws,i.calendar_event])?;
            }else if let Some(event)=event{
                tx.execute("UPDATE careers_interviews SET calendar_event=?,calendar_error=NULL WHERE id=? AND workspace_id=?",params![event,i.id,ws])?;
                if target.is_some() && current.state == InterviewState::Confirmed {
                    crate::booking_review::attached(&job,tx,ws,&i.id,&event)?;
                }
                // This also covers cancellation between the provider accepting the
                // booking and us attaching its id to the interview.
                if matches!(current.state,InterviewState::Rescheduled|InterviewState::Cancelled){
                    calendar(tx,ws,&i.id,"cancel",&p.by)?;
                }
            }
            due::tidy(tx,&i.candidate_id)?;
            crate::db::changed(tx,ws,"careers_interviews",&i.id,"calendar")
        })?;
        Outcome::done()
    }
    async fn gave_up(&self, k: &chausar_kernel::Kernel, job: &chausar_kernel::job::Job, error: &Error) {
        let (Some(ws), Some(id)) = (job.workspace_id.clone(), job.payload["id"].as_str().map(str::to_string))
        else {
            return;
        };
        let done = k.db().write_as("system:careers", |tx| {
            let i = get(tx, &id)?;
            if job.payload["action"] == "book"
                && i.state != InterviewState::Confirmed
                && error.code != Code::Uncertain
            {
                return Ok(false);
            }
            tx.execute(
                "UPDATE careers_interviews SET calendar_error=? WHERE id=? AND workspace_id=?",
                params![error.message, id, ws],
            )?;
            crate::db::changed(tx, &ws, "careers_interviews", &id, "calendar")?;
            todo(
                tx,
                &ws,
                Some(&i.candidate_id),
                "calendar",
                &format!("calendar:{}:{id}", job.payload["action"]),
                &format!(
                    "The calendar was not updated for the interview with {}: {}",
                    i.company, error.message
                ),
                json!({ "interview_id": id }),
            )
        });
        if let Err(e) = done {
            tracing::error!(error = %e.message, "could not record a calendar problem");
        }
    }
}

pub fn cancel(tx: &Tx, ws: &str, id: &str, why: &str, by: &Actor) -> Result<()> {
    let i = get(tx, id)?;
    tx.advance::<InterviewMachine>(id, InterviewEvent::Cancel, Some(why))?;
    booking::stop_waiting(tx, ws, id)?;
    tx.execute("UPDATE careers_interviews SET cancel_reason=? WHERE id=?", params![why, id])?;
    if i.calendar_event.is_some() {
        calendar(tx, ws, id, "cancel", by)?;
    }
    let live = opt(
        tx,
        "SELECT 1 FROM careers_interviews WHERE opportunity_id=? AND state IN ('proposed','scheduled','confirmed','attended')",
        [&i.opportunity_id],
        |_| Ok(()),
    )?;
    if live.is_none() && opportunities::get(tx, &i.opportunity_id)?.state == OpportunityState::Interview {
        opportunities::advance(tx, &i.opportunity_id, OpportunityEvent::InterviewOff, Some(why))?;
    }
    due::tidy(tx, &i.candidate_id)
}
fn schedule(
    tx: &Tx,
    ws: &str,
    id: &str,
    at: Slot,
    place: Option<&str>,
    reference: &Reference,
    by: &Actor,
) -> Result<Interview> {
    sane(&at)?;
    dated(reference, tx.now)?;
    let current = get(tx, id)?;
    // This also covers cancelling and proposing again instead of moving in one call.
    for previous in of(tx, &current.candidate_id)? {
        if previous.opportunity_id == current.opportunity_id
            && previous.round == current.round
            && let Some(old) = previous.reference
            && (old.id.trim() == reference.id.trim() || reference.dated < old.dated)
        {
            return Err(Error::conflict("Use the new invitation and its date for the changed interview."));
        }
    }
    if covered(tx, &current.candidate_id, &[at], tx.now)?.is_empty() {
        return Err(Error::new(
            Code::NotAllowedNow,
            "The candidate has not said they are free at that time.",
        )
        .recovery("Ask them, and save their answer with careers.availability_set."));
    }
    tx.advance::<InterviewMachine>(id, InterviewEvent::Schedule, None)?;
    // An assistant that set the time before stays behind the booking when the interview moves.
    let before: Option<String> = opt(tx, "SELECT made_by FROM careers_interviews WHERE id=(SELECT replaces FROM careers_interviews WHERE id=?)", [id], |r| r.get::<_, Option<String>>(0))?.flatten();
    let mut hands = vec![by.clone()];
    if let Some(b) = before {
        hands.push(serde_json::from_str(&b)?);
    }
    let made = serde_json::to_string(&heard::least(&hands))?;
    tx.execute("UPDATE careers_interviews SET starts_at=?, ends_at=?, place=coalesce(?,place), evidence=?, made_by=? WHERE id=?", params![at.starts_at, at.ends_at, place, serde_json::to_string(reference)?, made, id])?;
    let i = get(tx, id)?;
    let zone = crate::candidates::get(tx, &i.candidate_id)?.timezone;
    messages::tell(
        tx,
        ws,
        &i.candidate_id,
        "interview_confirm",
        json!({"company": i.company, "when": time::appointment(at.starts_at, &zone, false)}),
        &format!("interview_confirm:{id}"),
        by,
    )?;
    Ok(i)
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Availability {
    pub candidate_id: String,
    pub slots: Vec<Slot>,
    /// Where they said it, and their words. Times are never guessed.
    pub statement_id: Option<String>,
    pub quote: Option<String>,
    /// Forget the times they gave before.
    #[serde(default)]
    pub replace: bool,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Propose {
    pub opportunity_id: String,
    /// Times the employer suggested.
    pub slots: Vec<Slot>,
    pub round: Option<i64>,
}
#[derive(Debug, Serialize, JsonSchema)]
pub struct Proposed {
    pub interview: Option<Interview>,
    /// The suggested times the candidate can do.
    pub can_do: Vec<Slot>,
    /// True when we had to ask the candidate.
    pub asked: bool,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Schedule {
    pub id: String,
    pub starts_at: Ms,
    pub ends_at: Ms,
    pub place: Option<String>,
    pub reference: Reference,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Yes {
    pub id: String,
    pub statement_id: Option<String>,
    pub quote: Option<String>,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct OutcomeSave {
    pub id: String,
    pub outcome: HowItWent,
    /// A dated reference, such as the offer email. Without one the outcome is kept as the
    /// candidate's word and left out of results.
    pub evidence: Option<Reference>,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ForCandidate {
    pub candidate_id: String,
}

/// A fact about an employer and the public page it came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Sourced {
    pub text: String,
    pub url: String,
    pub seen_on: Option<String>,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct DossierSave {
    pub company_id: String,
    pub facts: Vec<Sourced>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Prep {
    pub interview_id: String,
    /// What the candidate can show for what the job asks.
    pub strengths: Vec<Fit>,
    /// About the employer, each with its source.
    pub employer: Vec<Sourced>,
    /// Likely topics, quoted from the posting.
    pub topics: Vec<String>,
    /// Left out because we could not trace them.
    pub dropped: u32,
}
#[derive(Deserialize)]
struct PrepDraft {
    #[serde(default)]
    strengths: Vec<Fit>,
    #[serde(default)]
    topics: Vec<String>,
}
async fn prep(c: &Ctx, id: &str) -> Result<Prep> {
    let ws = c.workspace()?.to_string();
    let i = c.read(|db| get(db, id))?;
    if i.calendar_review.is_some() {
        return Err(Error::conflict(crate::booking_review::CHECK));
    }
    if !matches!(i.state, InterviewState::Scheduled | InterviewState::Confirmed) {
        return Err(Error::conflict("There is no upcoming interview to prepare for."));
    }
    let (posting, claims, employer) = c.read(|db| {
        let (posting, employer) = preparation::sources(db, &ws, &i)?;
        Ok((posting, evidence::confirmed(db, &i.candidate_id)?, employer))
    })?;
    let facts = claims.iter().map(|e| format!("[{}] {}", e.id, e.text)).collect::<Vec<_>>().join("\n");
    let schema = json!({"type": "object", "additionalProperties": false, "required": ["strengths", "topics"], "properties": {
        "strengths": {"type": "array", "items": {"type": "object", "additionalProperties": false, "required": ["says", "posting_quote", "evidence_ids"], "properties": {"says": {"type": "string"}, "posting_quote": {"type": "string"}, "evidence_ids": {"type": "array", "items": {"type": "string"}}}}},
        "topics": {"type": "array", "items": {"type": "string"}, "description": "Exact words copied from the posting that are likely to come up."}
    }});
    let body = format!(
        "Prepare a candidate for an interview. For each thing the job asks for that a claim answers, use “Talk about” followed by the exact confirmed claim, quoting the posting separately and naming the claim ids. Add nothing the claims do not say, and never suggest how the interview will turn out.\n\n{}\n\n{}",
        text::untrusted("claims confirmed by the candidate", &facts),
        text::untrusted("job posting", &text::clip(&posting, 8000)),
    );
    let title = format!("Interview preparation for {}", i.company);
    let d: PrepDraft = think::ask(
        c,
        Question {
            what: "Preparing interviews",
            about: &i.candidate_id,
            title,
            prompt: body,
            schema,
            key: None,
        },
    )
    .await?;
    let draft =
        Prep { interview_id: id.into(), strengths: d.strengths, employer, topics: d.topics, dropped: 0 };
    c.write(|tx| {
        let current = get(tx, id)?;
        if current.calendar_review.is_some()
            || !matches!(current.state, InterviewState::Scheduled | InterviewState::Confirmed)
        {
            return Err(Error::conflict(crate::booking_review::CHECK));
        }
        let p = preparation::check(tx, &ws, &current, draft)?;
        let company = i.company.as_str();
        messages::tell(
            tx,
            &ws,
            &i.candidate_id,
            "interview_prep",
            json!({ "company": company }),
            &format!("interview_prep:{id}"),
            &c.actor,
        )?;
        crate::db::set(tx, &ws, &format!("prep.{id}"), &serde_json::to_value(&p)?)?;
        due::tidy(tx, &i.candidate_id)?;
        Ok(p)
    })
}

pub fn register(s: &mut Setup) {
    s.job("careers.calendar", CalendarJob);
    s.ops.add(Op::write("careers.availability_set", "Record when a candidate is free").describe("Only times they gave, with their words."), |c: Ctx, i: Availability| async move {
        access::check(&c, &i.candidate_id, "careers.availability_set")?;
        let ws = c.workspace()?.to_string();
        c.write(|tx| {
            let how = said_yes(&c, tx, &i.candidate_id, i.statement_id.as_deref(), i.quote.as_deref(), 0)?;
            if i.replace {
                tx.execute("UPDATE careers_availability SET withdrawn_at=? WHERE candidate_id=? AND withdrawn_at IS NULL", params![tx.now, i.candidate_id])?;
            }
            for x in &i.slots {
                free(tx, &ws, &i.candidate_id, *x, i.quote.as_deref().unwrap_or(&how))?;
            }
            flags::withdraw_questions(tx, &i.candidate_id, "availability", "answered")?;
            all(tx, "SELECT starts_at, ends_at FROM careers_availability WHERE candidate_id=? AND withdrawn_at IS NULL AND ends_at>? ORDER BY starts_at", params![i.candidate_id, tx.now], |r| Ok(Slot { starts_at: r.get(0)?, ends_at: r.get(1)? }))
        })
    });
    s.ops.add(Op::write("careers.interview_propose", "Match an employer's suggested times with a candidate's").describe("Keeps only times inside what the candidate said they can do. If none fit, asks the candidate; never assumes."), |c: Ctx, i: Propose| async move {
        let o = c.read(|db| opportunities::get_in(db, c.workspace()?, &i.opportunity_id))?;
        access::check(&c, &o.candidate_id, "careers.interview_propose")?;
        let ws = c.workspace()?.to_string();
        i.slots.iter().try_for_each(sane)?;
        c.write(|tx| {
            let can = covered(tx, &o.candidate_id, &i.slots, tx.now)?;
            if can.is_empty() {
                let zone = crate::candidates::get(tx, &o.candidate_id)?.timezone;
                let when = i.slots.iter().map(|s| time::appointment(s.starts_at, &zone, false)).collect::<Vec<_>>();
                let list: Vec<&str> = when.iter().map(String::as_str).collect();
                flags::ask(tx, &ws, &o.candidate_id, ("availability", &format!("times:{}:{}", o.id, text::sha(&when.join("|")))), &format!("{} suggested a time to talk about {}. Can you do any of these?", o.company, o.title), &list, json!({"opportunity_id": o.id, "slots": i.slots}))?;
                return Ok(Proposed { interview: None, can_do: vec![], asked: true });
            }
            into_interview(tx, &ws, &o)?;
            let round = i.round.unwrap_or(1);
            let held: Option<String> = opt(tx, "SELECT id FROM careers_interviews WHERE workspace_id=? AND candidate_id=? AND opportunity_id=? AND round=? AND state='proposed'", params![ws, o.candidate_id, o.id, round], |r| r.get(0))?;
            let id = match held {
                Some(id) => {
                    tx.execute("UPDATE careers_interviews SET slots=?, updated_at=? WHERE id=?", params![serde_json::to_string(&can)?, tx.now, id])?;
                    id
                }
                None => insert(tx, &ws, &o, round, &can, None)?,
            };
            Ok(Proposed { interview: Some(get(tx, &id)?), can_do: can, asked: false })
        })
    });
    s.ops.add(Op::write("careers.interview_schedule", "Set an interview's time").describe("Needs the dated message or invitation that set the time. The calendar waits for the candidate to confirm."), |c: Ctx, i: Schedule| async move {
        let v = c.read(|db| get_in(db, c.workspace()?, &i.id))?;
        access::check(&c, &v.candidate_id, "careers.interview_schedule")?;
        let ws = c.workspace()?.to_string();
        c.write(|tx| schedule(tx, &ws, &i.id, Slot { starts_at: i.starts_at, ends_at: i.ends_at }, i.place.as_deref(), &i.reference, &c.actor))
    });
    s.ops.add(
        Op::write("careers.interview_confirm", "Record that a candidate confirmed an interview time"),
        |c: Ctx, i: Yes| async move {
            let v = c.read(|db| get_in(db, c.workspace()?, &i.id))?;
            access::check(&c, &v.candidate_id, "careers.interview_confirm")?;
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                // The time they are saying yes to has to be the one on record now.
                let asked: Ms =
                    tx.query_row("SELECT updated_at FROM careers_interviews WHERE id=?", [&i.id], |r| {
                        r.get(0)
                    })?;
                let how = approval(
                    &c,
                    tx,
                    &v.candidate_id,
                    i.statement_id.as_deref(),
                    i.quote.as_deref(),
                    asked,
                    &format!("interview:{}", i.id),
                )?;
                confirm(tx, &ws, &i.id, &how, &c.actor)
            })
        },
    );
    s.ops.add(Op::write("careers.interview_reschedule", "Move an interview to a new time").describe("The old one stops counting and a new one starts, with its own dated reference. The candidate confirms again."), |c: Ctx, i: Schedule| async move {
        let v = c.read(|db| get_in(db, c.workspace()?, &i.id))?;
        access::check(&c, &v.candidate_id, "careers.interview_reschedule")?;
        let ws = c.workspace()?.to_string();
        c.write(|tx| {
            tx.advance::<InterviewMachine>(&i.id, InterviewEvent::Reschedule, None)?;
            booking::stop_waiting(tx,&ws,&i.id)?;
            if get(tx,&i.id)?.calendar_event.is_some() {
                calendar(tx, &ws, &i.id, "cancel", &c.actor)?;
            }
            let o = opportunities::get(tx, &v.opportunity_id)?;
            let id = insert(tx, &ws, &o, v.round, &[], Some(&i.id))?;
            schedule(tx, &ws, &id, Slot { starts_at: i.starts_at, ends_at: i.ends_at }, i.place.as_deref().or(v.place.as_deref()), &i.reference, &c.actor)
        })
    });
    s.ops.add(
        Op::write("careers.interview_cancel", "Record that an interview was called off")
            .describe("It stops counting."),
        |c: Ctx, i: crate::candidates::Reason| async move {
            let v = c.read(|db| get_in(db, c.workspace()?, &i.id))?;
            access::check(&c, &v.candidate_id, "careers.interview_cancel")?;
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                cancel(tx, &ws, &i.id, &i.why, &c.actor)?;
                get(tx, &i.id)
            })
        },
    );
    for (name, title, ev) in [
        ("careers.interview_attended", "Record that an interview took place", InterviewEvent::Attend),
        ("careers.interview_missed", "Record that an interview did not take place", InterviewEvent::Miss),
    ] {
        s.ops.add(Op::write(name, title), move |c: Ctx, i: Yes| async move {
            let v = c.read(|db| get_in(db, c.workspace()?, &i.id))?;
            access::check(&c, &v.candidate_id, name)?;
            c.write(|tx| {
                let how = said_yes(
                    &c,
                    tx,
                    &v.candidate_id,
                    i.statement_id.as_deref(),
                    i.quote.as_deref(),
                    v.starts_at.unwrap_or(0),
                )?;
                if v.starts_at.is_none_or(|t| t > tx.now) {
                    return Err(Error::new(Code::NotAllowedNow, "That interview has not started yet."));
                }
                tx.advance::<InterviewMachine>(&i.id, ev, Some(&how))?;
                due::tidy(tx, &v.candidate_id)?;
                get(tx, &i.id)
            })
        });
    }
    s.ops.add(
        Op::write("careers.interview_outcome", "Record how an interview turned out")
            .describe("Without dated proof it is kept as the candidate's word and left out of results."),
        |c: Ctx, i: OutcomeSave| async move {
            let v = c.read(|db| get_in(db, c.workspace()?, &i.id))?;
            access::check(&c, &v.candidate_id, "careers.interview_outcome")?;
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                i.evidence.as_ref().map(|r| dated(r, tx.now)).transpose()?;
                if get(tx, &i.id)?.calendar_review.is_some() {
                    return Err(Error::conflict(
                        "Record whether the interview took place before adding an outcome.",
                    ));
                }
                if matches!(v.state, InterviewState::Scheduled | InterviewState::Confirmed)
                    && v.starts_at.is_some_and(|t| t <= tx.now)
                {
                    tx.advance::<InterviewMachine>(
                        &i.id,
                        InterviewEvent::Attend,
                        Some("its outcome is known"),
                    )?;
                }
                tx.advance::<InterviewMachine>(&i.id, InterviewEvent::Conclude, None)?;
                tx.execute(
                    "UPDATE careers_interviews SET outcome=?, outcome_evidence=? WHERE id=?",
                    params![
                        enum_str(&i.outcome)?,
                        i.evidence.as_ref().map(serde_json::to_string).transpose()?,
                        i.id
                    ],
                )?;
                match i.outcome {
                    HowItWent::Offer => offer(tx, &ws, &v, i.evidence.is_some())?,
                    HowItWent::Rejected => {
                        opportunities::close(tx, &ws, &v.opportunity_id, "they chose someone else")?
                    }
                    HowItWent::Withdrawn => {
                        opportunities::close(tx, &ws, &v.opportunity_id, "the candidate withdrew")?
                    }
                    HowItWent::NextRound => drop(todo(
                        tx,
                        &ws,
                        Some(&v.candidate_id),
                        "next_round",
                        &format!("next_round:{}", v.id),
                        &format!("{} wants another round. Arrange round {}.", v.company, v.round + 1),
                        json!({ "opportunity_id": v.opportunity_id }),
                    )?),
                    HowItWent::Unknown => {}
                }
                get(tx, &i.id)
            })
        },
    );
    s.ops.add(
        Op::read("careers.interviews", "List a candidate's interviews"),
        |c: Ctx, i: ForCandidate| async move {
            access::check(&c, &i.candidate_id, "careers.interviews")?;
            c.read(|db| of(db, &i.candidate_id))
        },
    );
    s.ops.add(Op::write("careers.dossier_save", "Save facts about an employer").describe("Each fact needs the public page it came from."), |c: Ctx, i: DossierSave| async move {
        let ws = c.workspace()?.to_string();
        if let Some(f) = i.facts.iter().find(|f| !preparation::source(f)) {
            return Err(Error::invalid(format!("\"{}\" has no source.", text::clip(&f.text, 60))));
        }
        c.write(|tx| {
            if opt(tx, "SELECT 1 FROM careers_companies WHERE id=? AND workspace_id=?", params![i.company_id, ws], |_| Ok(()))?.is_none() {
                return Err(Error::not_found("company", &i.company_id));
            }
            tx.execute("INSERT INTO careers_dossiers VALUES(?,?,?,?) ON CONFLICT DO UPDATE SET facts=excluded.facts, updated_at=excluded.updated_at", params![i.company_id, ws, serde_json::to_string(&i.facts)?, tx.now])?;
            Ok(chausar_kernel::DONE)
        })
    });
    s.ops.add(Op::write("careers.interview_prep", "Prepare a candidate for an interview").describe("Built from the posting, confirmed evidence and sourced facts about the employer. Anything that cannot be traced is left out.").timeout(1800), |c: Ctx, i: ById| async move {
        let v = c.read(|db| get_in(db, c.workspace()?, &i.id))?;
        access::check(&c, &v.candidate_id, "careers.interview_prep")?;
        prep(&c, &i.id).await
    });
    s.ops.add(
        Op::read("careers.interview_prep_get", "Read a candidate's interview preparation"),
        |c: Ctx, i: ById| async move {
            let v = c.read(|db| get_in(db, c.workspace()?, &i.id))?;
            access::check(&c, &v.candidate_id, "careers.interview_prep_get")?;
            let p = c.read(|db| preparation::saved(db, &v))?;
            Ok(p.map(serde_json::to_value).transpose()?)
        },
    );
}
pub fn confirm(tx: &Tx, ws: &str, id: &str, how: &str, by: &Actor) -> Result<Interview> {
    tx.advance::<InterviewMachine>(id, InterviewEvent::Confirm, Some(how))?;
    booking::pin(tx, ws, id)?;
    tx.execute("UPDATE careers_interviews SET confirmed_at=? WHERE id=?", params![tx.now, id])?;
    let i = get(tx, id)?;
    due::tidy(tx, &i.candidate_id)?;
    calendar(tx, ws, id, "book", by)?;
    todo(
        tx,
        ws,
        Some(&i.candidate_id),
        "interview_prep",
        &format!("prep:{id}"),
        &format!("Prepare the candidate for {}.", i.company),
        json!({ "interview_id": id }),
    )?;
    Ok(i)
}
/// An offer ends the search: everything else is called off.
fn offer(tx: &Tx, ws: &str, v: &Interview, proven: bool) -> Result<()> {
    opportunities::advance(tx, &v.opportunity_id, OpportunityEvent::Win, Some("they have an offer"))?;
    for i in strings(
        tx,
        "SELECT id FROM careers_interviews WHERE candidate_id=? AND state IN ('proposed','scheduled','confirmed') AND id!=?",
        [&v.candidate_id, &v.id],
    )? {
        cancel(tx, ws, &i, "the candidate has an offer", &heard::named(tx.actor()))?;
    }
    stages::close(tx, ws, &v.candidate_id, "offer")?;
    if !proven {
        // Asked after closing, so that closing does not withdraw it. Optional for them.
        flags::ask(
            tx,
            ws,
            &v.candidate_id,
            ("offer_proof", &v.id),
            "Congratulations. If you are happy to, send us the offer email or letter so we can count it. This is optional.",
            &["I would rather not"],
            json!({ "interview_id": v.id }),
        )?;
    }
    Ok(())
}
