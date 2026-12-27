//! Moving a candidate through the service: deadlines, reminders, pausing, closing and retention.
//! Code decides every move. Agents and workflows report what happened; they do not set the stage.

use crate::db::{after, all, opt, strings, todo};
use crate::machines::*;
use crate::{candidates, flags, messages, text};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Actor, DAY, Error, HOUR, Machine, Ms, Result, Tx, enum_str};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WaitingOn {
    Candidate,
    Us,
    ThirdParty,
}

pub const RETENTION: Ms = 183 * DAY;
pub const MAX_NUDGES: i64 = 3;

/// How long a stage may last before something happens about it.
pub fn limit(s: Stage) -> Option<Ms> {
    Some(
        HOUR * match s {
            Stage::Picked => 48,
            Stage::OptedIn | Stage::TargetsProposed | Stage::AwaitingApproval => 72,
            Stage::Onboarded | Stage::TargetsRefine | Stage::Replied => 24,
            Stage::TargetsApproved | Stage::Drafting => 6,
            Stage::Interview => 336,
            Stage::Sent | Stage::Closed => return None,
        },
    )
}
fn waits(s: Stage) -> Option<WaitingOn> {
    Some(match s {
        Stage::Picked | Stage::OptedIn | Stage::TargetsProposed | Stage::AwaitingApproval => {
            WaitingOn::Candidate
        }
        Stage::Onboarded
        | Stage::TargetsRefine
        | Stage::TargetsApproved
        | Stage::Drafting
        | Stage::Replied => WaitingOn::Us,
        Stage::Sent | Stage::Interview => WaitingOn::ThirdParty,
        Stage::Closed => return None,
    })
}

pub fn stage(c: &Connection, id: &str) -> Result<Stage> {
    let raw: String = opt(c, "SELECT state FROM careers_candidates WHERE id=?", [id], |r| r.get(0))?
        .ok_or_else(|| Error::not_found("candidate", id))?;
    StageMachine::parse(&raw).ok_or_else(|| Error::internal(format!("unknown stage {raw}")))
}
pub fn paused(c: &Connection, id: &str) -> Result<bool> {
    Ok(opt(c, "SELECT 1 FROM careers_clocks WHERE id=? AND state='paused'", [id], |_| Ok(()))?.is_some())
}

/// Take one step. Resets the deadline, the reminder count and who we are waiting for.
pub fn enter(tx: &Tx, ws: &str, id: &str, event: StageEvent, why: &str) -> Result<Stage> {
    let from = stage(tx, id)?;
    let to = tx.advance::<StageMachine>(id, event, Some(why))?;
    let deadline = limit(to).map(|l| tx.now + l);
    // While paused the new deadline is kept as time left, not as a moment.
    let frozen = paused(tx, id)?;
    if frozen {
        tx.execute("UPDATE careers_clocks SET remaining=? WHERE id=?", params![limit(to), id])?;
    }
    tx.execute(
        "UPDATE careers_candidates SET stage_at=?, deadline_at=?, nudges=0, waiting_on=?, waiting_for=NULL WHERE id=?",
        params![tx.now, deadline.filter(|_| !frozen), waits(to).map(|w| enum_str(&w)).transpose()?, id],
    )?;
    log(tx, ws, id, Some(from), to, why, tx.actor(), tx.now)?;
    flags::clear(tx, ws, id, "stuck", "the stage moved on")?;
    crate::due::tidy(tx, id)?;
    Ok(to)
}
/// Put somebody where the old service has them, with its own times. Only while it is the one at work.
#[allow(clippy::too_many_arguments)]
pub fn follow(
    tx: &Tx,
    ws: &str,
    id: &str,
    to: Stage,
    at: Ms,
    deadline: Option<Ms>,
    nudges: i64,
    ended: Option<&str>,
) -> Result<()> {
    let from = stage(tx, id)?;
    if to == Stage::Closed && from != to {
        close(tx, ws, id, ended.unwrap_or("closed in the old service"))?;
    } else if from != to {
        crate::machines::walk::<StageMachine>(tx, id, from, to, "the old service moved them on")?;
        flags::clear(tx, ws, id, "stuck", "the stage moved on")?;
        crate::due::tidy(tx, id)?;
    }
    let left = deadline.map(|d| (d - tx.now).max(0));
    let frozen = tx
        .execute("UPDATE careers_clocks SET remaining=? WHERE id=? AND state='paused'", params![left, id])?
        > 0;
    tx.execute(
        "UPDATE careers_candidates SET stage_at=?, deadline_at=?, nudges=?, waiting_on=? WHERE id=?",
        params![
            at,
            deadline.filter(|_| !frozen && to != Stage::Closed),
            nudges,
            waits(to).map(|w| enum_str(&w)).transpose()?,
            id
        ],
    )?;
    Ok(())
}
#[allow(clippy::too_many_arguments)]
pub fn log(
    tx: &Tx,
    ws: &str,
    id: &str,
    from: Option<Stage>,
    to: Stage,
    why: &str,
    actor: &str,
    at: Ms,
) -> Result<()> {
    tx.execute("INSERT INTO careers_stage_log(workspace_id,candidate_id,from_stage,to_stage,reason,actor,at) VALUES(?,?,?,?,?,?,?)", params![ws, id, from.map(Stage::as_str), to.as_str(), why, actor, at])?;
    Ok(())
}
/// Take the step if it makes sense from here, and say whether it did. For steps that follow from
/// something else happening.
pub fn fire(tx: &Tx, ws: &str, id: &str, event: StageEvent, why: &str) -> Result<bool> {
    if StageMachine::next(stage(tx, id)?, event).is_none() {
        return Ok(false);
    }
    enter(tx, ws, id, event, why)?;
    Ok(true)
}

pub fn opted_in(tx: &Tx, ws: &str, id: &str, at: Ms) -> Result<()> {
    tx.execute("UPDATE careers_candidates SET consent_at=?, opted_out_at=NULL, last_activity_at=max(last_activity_at,?) WHERE id=?", params![at, tx.now, id])?;
    if fire(tx, ws, id, StageEvent::OptIn, "agreed to take part")? {
        crate::prefs::ask_missing(tx, ws, id)?;
        todo(
            tx,
            ws,
            Some(id),
            "profile",
            &format!("profile:{id}"),
            "Build this candidate's profile from what they said and their CV.",
            json!({}),
        )?;
    }
    Ok(())
}
pub fn profile_confirmed(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    if fire(tx, ws, id, StageEvent::ConfirmProfile, "the candidate confirmed the profile")? {
        crate::prefs::ask_missing(tx, ws, id)?;
        todo(
            tx,
            ws,
            Some(id),
            "shortlist",
            &format!("shortlist:{id}:{}", tx.now),
            "Find and grade roles for the first shortlist.",
            json!({}),
        )?;
    }
    Ok(())
}

/// Stop everything for a candidate, keeping the place.
pub fn pause(tx: &Tx, ws: &str, id: &str, why: &str) -> Result<()> {
    let deadline: Option<Ms> =
        tx.query_row("SELECT deadline_at FROM careers_candidates WHERE id=?", [id], |r| r.get(0))?;
    tx.advance::<ClockMachine>(id, ClockEvent::Pause, Some(why))?;
    tx.execute(
        "UPDATE careers_clocks SET reason=?, since=?, remaining=? WHERE id=?",
        params![why, tx.now, deadline.map(|d| (d - tx.now).max(0)), id],
    )?;
    tx.execute("UPDATE careers_candidates SET deadline_at=NULL WHERE id=?", [id])?;
    stop_outgoing(tx, ws, id, "the candidate is paused")?;
    flags::drop_todos(tx, id, "paused")?;
    crate::notices::drop_all(tx, id, "paused")?;
    flags::raise(
        tx,
        ws,
        Some(id),
        "paused",
        "paused",
        &format!("{} is paused: {why}", candidates::name(tx, id)?),
    )?;
    crate::db::changed(tx, ws, "careers_candidates", id, "paused")
}
pub fn resume(tx: &Tx, ws: &str, id: &str, why: &str) -> Result<()> {
    let left: Option<Ms> =
        tx.query_row("SELECT remaining FROM careers_clocks WHERE id=?", [id], |r| r.get(0))?;
    tx.advance::<ClockMachine>(id, ClockEvent::Resume, Some(why))?;
    tx.execute(
        "UPDATE careers_clocks SET reason=NULL, since=?, remaining=NULL WHERE id=?",
        params![tx.now, id],
    )?;
    tx.execute(
        "UPDATE careers_candidates SET deadline_at=?, last_activity_at=? WHERE id=?",
        params![left.map(|l| tx.now + l), tx.now, id],
    )?;
    flags::clear(tx, ws, id, "paused", "resumed")?;
    crate::db::changed(tx, ws, "careers_candidates", id, "resumed")
}

/// Everything prepared or queued that has not gone out yet is called off.
fn stop_outgoing(tx: &Tx, ws: &str, id: &str, why: &str) -> Result<()> {
    for s in strings(
        tx,
        "SELECT sequence_id FROM careers_outreach WHERE candidate_id=? AND ended_at IS NULL",
        [id],
    )? {
        tx.execute(
            "UPDATE careers_outreach SET ended_at=?, ended_why=? WHERE sequence_id=?",
            params![tx.now, why, s],
        )?;
        after(tx, ws, "outreach.stop", json!({ "id": s }), &s)?;
    }
    for a in strings(
        tx,
        "SELECT id FROM careers_applications WHERE candidate_id=? AND state IN ('ready','approved')",
        [id],
    )? {
        tx.advance::<ApplicationMachine>(&a, ApplicationEvent::Change, Some(why))?;
        tx.execute(
            "UPDATE careers_applications SET approved=NULL, approved_at=NULL, approved_how=NULL, approved_by=NULL WHERE id=?",
            [&a],
        )?;
    }
    Ok(())
}

pub fn close(tx: &Tx, ws: &str, id: &str, why: &str) -> Result<()> {
    close_with_desk_mail(tx, ws, id, why).map(drop)
}

pub(crate) fn close_with_desk_mail(tx: &Tx, ws: &str, id: &str, why: &str) -> Result<Vec<String>> {
    enter(tx, ws, id, StageEvent::Close, why)?;
    tx.execute(
        "UPDATE careers_candidates SET close_reason=?, deadline_at=NULL, waiting_on=NULL WHERE id=?",
        params![why, id],
    )?;
    stop_outgoing(tx, ws, id, why)?;
    for a in strings(
        tx,
        "SELECT id FROM careers_applications WHERE candidate_id=? AND state IN ('preparing','handed_over')",
        [id],
    )? {
        tx.advance::<ApplicationMachine>(&a, ApplicationEvent::Withdraw, Some(why))?;
    }
    for o in strings(
        tx,
        "SELECT id FROM careers_opportunities WHERE candidate_id=? AND state NOT IN ('won','closed','declined')",
        [id],
    )? {
        crate::opportunities::close(tx, ws, &o, why)?;
    }
    flags::drop_todos(tx, id, why)?;
    crate::notices::drop_all(tx, id, why)?;
    for q in flags::open_questions(tx, id)? {
        tx.advance::<QuestionMachine>(&q.id, QuestionEvent::Withdraw, Some(why))?;
    }
    crate::page::revoke_live(tx, id, why)?;
    crate::service_email::stop_pending(tx, ws, id)
}

/// The candidate said stop. Blocks are queued in the same transaction as the close, so one cannot
/// happen without the other.
pub fn opt_out(tx: &Tx, ws: &str, id: &str, words: &str) -> Result<()> {
    let (phone, email): (Option<String>, Option<String>) =
        tx.query_row("SELECT phone, email FROM careers_candidates WHERE id=?", [id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    tx.execute(
        "UPDATE careers_candidates SET opted_out_at=?, consent_at=NULL WHERE id=?",
        params![tx.now, id],
    )?;
    let no = |address: Option<&String>| json!({"address": address, "about": {"type": "candidate", "id": id}, "purpose": "*", "granted": false, "evidence": {"source": "candidate", "text": words, "given_by": "person", "at": tx.now}});
    after(tx, ws, "consent.record", no(None), &format!("stop:{id}:{}", tx.now))?;
    for v in [phone, email].into_iter().flatten() {
        let block = json!({"value": v, "reason": "The candidate asked to stop", "source": "careers"});
        after(tx, ws, "suppression.add", block, &v)?;
        after(tx, ws, "consent.record", no(Some(&v)), &format!("stop:{v}:{}", tx.now))?;
    }
    if stage(tx, id)? != Stage::Closed {
        close(tx, ws, id, "the candidate asked to stop")?;
    }
    Ok(())
}

/// Everything time does: reminders, stuck cases, resting roles, expired pages and retention.
pub fn tick(tx: &Tx, ws: &str) -> Result<()> {
    flags::escalate(tx, ws)?;
    let due = all(
        tx,
        "SELECT c.id, c.nudges, c.name, c.phone FROM careers_candidates c JOIN careers_clocks k ON k.id=c.id WHERE c.workspace_id=? AND c.deadline_at<=? AND k.state='running' AND c.state!='closed' ORDER BY c.deadline_at",
        params![ws, tx.now],
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        },
    )?;
    for (id, nudges, name, phone) in due {
        // Somebody the old service still looks after, or who is between the two. A reminder could not
        // go out, and closing them for not answering one that never came would block them for good.
        if crate::out::shut(tx, ws, &id)?.is_some() {
            continue;
        }
        overdue(tx, ws, &id, nudges, &name, phone)?;
    }
    crate::approach::rest_unanswered(tx, ws)?;
    crate::opportunities::wake_rested(tx, ws)?;
    crate::page::expire(tx, ws)?;
    Ok(())
}
/// People with no activity for six months. Their details are cleared.
pub fn expired(c: &Connection, ws: &str, now: Ms) -> Result<Vec<String>> {
    strings(
        c,
        "SELECT id FROM careers_candidates WHERE workspace_id=? AND last_activity_at<=? AND name!='Erased'",
        params![ws, now - RETENTION],
    )
}
fn overdue(tx: &Tx, ws: &str, id: &str, nudges: i64, name: &str, phone: Option<String>) -> Result<()> {
    let s = stage(tx, id)?;
    let again = |tx: &Tx, n: i64| -> Result<()> {
        tx.execute(
            "UPDATE careers_candidates SET nudges=?, deadline_at=? WHERE id=?",
            params![n, limit(s).map(|l| tx.now + l), id],
        )?;
        Ok(())
    };
    let stop_clock = |tx: &Tx| tx.execute("UPDATE careers_candidates SET deadline_at=NULL WHERE id=?", [id]);
    let label = s.as_str().replace('_', " ");
    match s {
        Stage::Picked if nudges == 0 => {
            messages::tell(
                tx,
                ws,
                id,
                "opt_in_reminder",
                json!({}),
                &format!("opt_in_reminder:{id}"),
                &Actor::system("careers"),
            )?;
            again(tx, 1)?;
        }
        Stage::Picked => {
            close(tx, ws, id, "no reply to the invitation")?;
            if let Some(p) = phone {
                after(
                    tx,
                    ws,
                    "suppression.add",
                    json!({"value": p, "reason": "No reply to the invitation", "source": "careers"}),
                    &p,
                )?;
            }
        }
        Stage::OptedIn | Stage::TargetsProposed | Stage::AwaitingApproval | Stage::Interview
            if nudges < MAX_NUDGES =>
        {
            let since: Ms =
                tx.query_row("SELECT stage_at FROM careers_candidates WHERE id=?", [id], |r| r.get(0))?;
            messages::tell(
                tx,
                ws,
                id,
                &format!("nudge_{}", s.as_str()),
                json!({"times": nudges + 1}),
                &format!("nudge:{id}:{since}:{}", nudges + 1),
                &Actor::system("careers"),
            )?;
            again(tx, nudges + 1)?;
        }
        Stage::OptedIn
        | Stage::TargetsProposed
        | Stage::AwaitingApproval
        | Stage::Interview
        | Stage::Replied => {
            flags::raise(
                tx,
                ws,
                Some(id),
                "stuck",
                "stuck",
                &format!("{name} has been at \"{label}\" without moving on."),
            )?;
            stop_clock(tx)?;
        }
        _ => {
            // Our own work is late. One flag, and the work is asked for again.
            flags::raise(
                tx,
                ws,
                Some(id),
                "stuck",
                "stuck",
                &format!("Our work for {name} at \"{label}\" is late."),
            )?;
            todo(
                tx,
                ws,
                Some(id),
                "late",
                &format!("late:{id}:{}:{}", s.as_str(), nudges + 1),
                &format!("Finish the late step: {label}."),
                json!({ "stage": s.as_str() }),
            )?;
            again(tx, nudges + 1)?;
        }
    }
    Ok(())
}

pub fn tombstoned(c: &Connection, ws: &str, phone: &str) -> Result<bool> {
    Ok(opt(
        c,
        "SELECT 1 FROM careers_tombstones WHERE workspace_id=? AND phone_hash=?",
        [ws, &text::sha(phone)],
        |_| Ok(()),
    )?
    .is_some())
}
