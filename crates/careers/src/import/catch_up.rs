//! Keeping records in step with the old service while it is still the one at work.
//!
//! Copies are read many times before the move: for the check, every day of running side by side, and
//! once more at the end. In between, the old service goes on sending emails and moving people along.
//! An email it sent since the last copy has to be known here, or the same person gets a second first
//! email from us. So a row that changed is brought up to date, by the same steps anybody would take.
//! Once sending has been turned on for anybody here, nothing is imported any more.

use super::{Did, Run, contact::Standing, old::Row, people, work};
use crate::db::{all, opt, strings};
use crate::machines::*;
use crate::{flags, stages, text};
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Machine, Ms, Result};
use std::collections::BTreeSet;

/// Ends the reason of a pause that the old service made, so that only those end when it does.
pub const THERE: &str = " (in the old service)";

pub fn member(r: &mut Run, o: &Row, id: &str) -> Result<Did> {
    let same = Did::Merged(id.into());
    if r.candidate(&o.key)?.is_none() {
        return Ok(Did::Out("they were erased here, and stay erased".into()));
    }
    // People who stopped, or have to be asked first, are dealt with before and after this.
    let Standing::Bring { content } = r.contact.of(&o.key) else { return Ok(same) };
    let Some(to) = StageMachine::parse(&o.say("stage")) else {
        r.note("stages_not_known");
        return Ok(same);
    };
    if let Some(p) = o.phone("phone") {
        r.tx.execute(
            "UPDATE careers_candidates SET phone=?1 WHERE id=?2 AND phone IS NOT ?1 AND NOT EXISTS(SELECT 1 FROM careers_candidates x WHERE x.workspace_id=?3 AND x.phone=?1)",
            params![p, id, r.ws],
        )?;
    }
    let at = o.at("stage_at").unwrap_or(r.tx.now);
    stages::follow(
        r.tx,
        r.ws,
        id,
        to,
        at,
        o.at("stage_deadline"),
        o.int("nudges_this_stage").unwrap_or(0),
        o.text("close_reason").as_deref(),
    )?;
    r.tx.execute(
        "UPDATE careers_candidates SET consent_at=coalesce(consent_at,?), last_activity_at=max(last_activity_at,?) WHERE id=?",
        params![o.at("opted_in_at"), o.at("last_activity_at"), id],
    )?;
    if to != Stage::Closed {
        let why: Option<String> =
            opt(r.tx, "SELECT reason FROM careers_clocks WHERE id=? AND state='paused'", [id], |x| {
                x.get::<_, Option<String>>(0)
            })?
            .map(Option::unwrap_or_default);
        match (o.yes("paused"), why) {
            (true, None) => stages::pause(r.tx, r.ws, id, &reason(o))?,
            // Somebody here paused them, or they have to be asked something first. That stays.
            (false, Some(w)) if w.ends_with(THERE) => {
                stages::resume(r.tx, r.ws, id, "they carried on in the old service")?;
                r.tx.execute(
                    "UPDATE careers_candidates SET deadline_at=? WHERE id=?",
                    params![o.at("stage_deadline"), id],
                )?;
            }
            _ => {}
        }
    }
    if content {
        people::wishes(r, id, &o.json("prefs"), o.at("last_activity_at").unwrap_or(at))?;
    }
    Ok(same)
}
pub fn reason(o: &Row) -> String {
    format!("{}{THERE}", o.text("pause_reason").unwrap_or_else(|| "paused".into()))
}

/// People brought over earlier about whom something came up since that has to be asked first.
pub fn hold_back(r: &mut Run) -> Result<()> {
    for (who, s) in r.contact.people.clone() {
        let Standing::AskFirst(why) = s else { continue };
        let Some(id) = r.candidate(&who)? else { continue };
        if !stages::paused(r.tx, &id)? && stages::stage(r.tx, &id)? != Stage::Closed {
            stages::pause(r.tx, r.ws, &id, &format!("ask them first: {why}"))?;
            r.note("people_held_back_since");
        }
    }
    Ok(())
}

/// Somebody on the waiting list here whom the old service has taken on. Choosing them here as well
/// would invite them a second time.
pub fn taken_on(r: &mut Run) -> Result<()> {
    let both = all(
        r.tx,
        "SELECT l.id, l.state, c.id FROM careers_leads l JOIN careers_candidates c ON c.workspace_id=l.workspace_id AND c.phone=l.phone WHERE l.workspace_id=? AND l.state!='picked'",
        [r.ws],
        |x| Ok((x.get::<_, String>(0)?, x.get::<_, String>(1)?, x.get::<_, String>(2)?)),
    )?;
    for (lead, state, candidate) in both {
        let Some(from) = LeadMachine::parse(&state) else { continue };
        walk::<LeadMachine>(r.tx, &lead, from, LeadState::Picked, "the old service took them on")?;
        r.tx.execute(
            "UPDATE careers_candidates SET lead_id=coalesce(lead_id,?) WHERE id=?",
            params![lead, candidate],
        )?;
    }
    Ok(())
}

pub fn flag(r: &mut Run, o: &Row, id: &str) -> Result<Did> {
    let open = opt(r.tx, "SELECT 1 FROM careers_flags WHERE id=? AND state='open'", [id], |_| Ok(()))?;
    if open.is_some() {
        if o.say("status") == "open" {
            r.tx.execute(
                "UPDATE careers_flags SET deadline_at=coalesce(?,deadline_at), escalated_at=coalesce(?,escalated_at) WHERE id=?",
                params![o.at("deadline"), o.at("escalated_at"), id],
            )?;
        } else {
            r.tx.advance::<FlagMachine>(id, FlagEvent::Clear, Some("settled in the old service"))?;
        }
    }
    Ok(Did::Merged(id.into()))
}

/// Roles whose old records changed: who was written to, who answered, what is over. Two people at one
/// employer are one role here, and it is where the one furthest along is.
pub fn roles(r: &mut Run, targets: &[Row]) -> Result<()> {
    let moved = std::mem::take(&mut r.moved);
    let mut done = BTreeSet::new();
    let mut again = BTreeSet::new();
    for o in targets.iter().filter(|o| moved.contains(&o.key)) {
        again.extend(r.id("case.targets", &o.key)?);
    }
    // Furthest along first, so the first one met decides.
    for o in targets {
        let Some(id) = r.id("case.targets", &o.key)? else { continue };
        if !again.contains(&id) || !done.insert(id.clone()) {
            continue;
        }
        work::settle(r, o, &id)?;
    }
    Ok(())
}

/// An email we already count as sent. Its own ids may have arrived since.
pub fn draft(r: &mut Run, o: &Row, id: &str) -> Result<Did> {
    if o.say("status") == "sent" {
        let sent: Option<Ms> = o.at("sent_at");
        r.tx.execute(
            "UPDATE careers_sends SET provider_id=?, thread_id=?, message_id=?, sent_at=coalesce(?,sent_at) WHERE id=? AND provider_id IS NULL",
            params![o.text("gmail_id"), o.text("thread_id"), o.text("rfc_message_id"), sent, id],
        )?;
    }
    Ok(Did::Merged(id.into()))
}

/// Emails the old service sent, or may have sent, for somebody who is here, that are not counted
/// here. It has to be empty before anything can be sent: each one is a person we would write to as
/// if for the first time.
pub fn uncounted(
    c: &chausar_kernel::rusqlite::Connection,
    ws: &str,
    old: &super::Old,
    found: &[String],
) -> Result<Vec<String>> {
    let unsure = work::unsure(old, found)?;
    let mut out = vec![];
    for o in old.rows("outbox.drafts")? {
        if !work::left(&o, &unsure) {
            continue;
        }
        let here = strings(
            c,
            "SELECT c.id FROM careers_import_rows i JOIN careers_candidates c ON c.id=i.entity_id WHERE i.workspace_id=? AND i.source='case.members' AND i.key=? AND c.name!='Erased'",
            [ws, &o.say("member_ref")],
        )?;
        let (Some(who), Some(to)) = (here.first(), o.email("to_email")) else { continue };
        let counted = opt(
            c,
            "SELECT 1 FROM careers_import_rows i JOIN careers_sends s ON s.id=i.entity_id WHERE i.workspace_id=? AND i.source='outbox.drafts' AND i.key=? AND s.candidate_id=? AND s.recipient=?",
            params![ws, o.key, who, to],
            |_| Ok(()),
        )?;
        if counted.is_none() {
            out.push(o.key.clone());
        }
    }
    Ok(out)
}

/// Told to the owner once: it counts as sent, and only a look in the mailbox can say.
pub fn cannot_tell(r: &mut Run, candidate: &str, o: &Row, to: &str) -> Result<()> {
    r.note("may_have_been_sent");
    flags::raise(
        r.tx,
        r.ws,
        Some(candidate),
        "old_send",
        &o.key,
        &format!(
            "The old service tried to email {} and did not hear whether it left. It counts as sent, so it is not written again. Its Sent folder has the answer.",
            text::clip(to, 80)
        ),
    )
}
