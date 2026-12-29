//! Messages in steps to one person. Nothing is sent that a person has not read and approved word
//! for word, each message leaves at most once, and the first sign of life from the recipient
//! stops the rest.
//!
//! `start` begins one, `edit` is what people and agents do to it, `desk` shows many at once, `plan` decides when the next step is due,
//! `authority` says on whose say it goes, `release` asks whether somebody else has to agree as well, `run` sends it, `store` reads and writes the rows.

pub mod authority;
pub mod desk;
pub mod edit;
pub mod plan;
pub(crate) mod reconcile;
pub mod release;
pub mod run;
pub mod start;
pub mod store;

use crate::address::consent_channel;
use crate::suppression::Covers;
use crate::{About, consent, limits};
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Machine, NewEvent, NewJob, Result, Tx, machine};
use serde_json::json;
use store::{Seq, Step};

machine! {
    /// `refresh` derives the working states from the steps; only the endings are decided elsewhere.
    SequenceMachine: "outreach_sequence" on "outreach_sequences";
    states SequenceState {
        Waiting = "needs_approval" ("Waiting for you to approve the next message."),
        Active = "active" ("Approved. The next message goes when it is due."),
        Paused = "paused" ("Paused. Nothing is sent until you resume it."),
        Attention = "attention" ("Something needs your decision before it can go on."),
        Finished = "finished" ("Every message has been sent. A reply will still be noticed."),
        Replied = "replied" final ("They answered, so nothing more is sent."),
        Stopped = "stopped" final ("Stopped. Nothing more is sent."),
        Bounced = "bounced" final ("The address does not work, so nothing more is sent."),
    }
    events SequenceEvent {
        Approve = "approve", NeedApproval = "need_approval", NeedPerson = "need_person", Pause = "pause", Resume = "resume",
        Finish = "finish", Reply = "reply", Stop = "stop", Bounce = "bounce",
    }
    Waiting: Approve => Active, NeedPerson => Attention, Pause => Paused, Finish => Finished, Reply => Replied, Stop => Stopped, Bounce => Bounced;
    Active: NeedApproval => Waiting, NeedPerson => Attention, Pause => Paused, Finish => Finished, Reply => Replied, Stop => Stopped, Bounce => Bounced;
    Paused: Resume => Active, Reply => Replied, Stop => Stopped, Bounce => Bounced;
    Attention: Approve => Active, NeedApproval => Waiting, Pause => Paused, Finish => Finished, Reply => Replied, Stop => Stopped, Bounce => Bounced;
    Finished: NeedPerson => Attention, NeedApproval => Waiting, Reply => Replied, Stop => Stopped, Bounce => Bounced;
}

machine! {
    /// `sending` is recorded before the message leaves. If we then lose track, the step is
    /// `uncertain` and only evidence or a person moves it on. There is no way back to `sending`.
    StepMachine: "outreach_step" on "outreach_steps";
    states StepState {
        Draft = "draft" ("Not approved yet."),
        Approved = "approved" ("Approved, waiting for its time."),
        Sending = "sending" ("On its way."),
        Sent = "sent" ("Sent."),
        Uncertain = "uncertain" ("We can't tell whether it was sent. It will not be sent again until you say."),
        Skipped = "skipped" final ("Left out."),
        Cancelled = "cancelled" final ("Not sent, because the sequence ended."),
        Bounced = "bounced" final ("It came back undelivered."),
    }
    events StepEvent {
        Approve = "approve", Void = "void", Send = "send", Accept = "accept", NotSent = "not_sent", LoseTrack = "lose_track",
        FoundSent = "found_sent", FoundNotSent = "found_not_sent", Skip = "skip", Cancel = "cancel", Bounce = "bounce",
    }
    Draft: Approve => Approved, Skip => Skipped, Cancel => Cancelled;
    Approved: Void => Draft, Send => Sending, Skip => Skipped, Cancel => Cancelled;
    Sending: Accept => Sent, NotSent => Approved, LoseTrack => Uncertain;
    Uncertain: FoundSent => Sent, FoundNotSent => Draft, Bounce => Bounced;
    Sent: Bounce => Bounced;
}

/// What ended a sequence. Decides whether another may ever follow it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Ended {
    Reply,
    /// They asked us to stop.
    Stop,
    Complaint,
    Bounce,
    /// Put on the do-not-contact list by someone here.
    Listed,
    ByHand,
    /// Something in `stop_on` happened.
    Rule,
    /// Another sequence already sent the first message.
    Duplicate,
}
impl Ended {
    fn event(self) -> SequenceEvent {
        match self {
            Ended::Reply => SequenceEvent::Reply,
            Ended::Bounce => SequenceEvent::Bounce,
            _ => SequenceEvent::Stop,
        }
    }
}

/// Nothing has been decided for good.
pub fn is_live(s: SequenceState) -> bool {
    !SequenceMachine::is_terminal(s)
}

/// Tell the rest of Chausar what happened. The address stays out of the event log.
pub fn announce(tx: &Tx, s: &Seq, kind: &str, step: Option<&Step>, reason: Option<&str>) -> Result<()> {
    let data = json!({ "sequence_id": s.id, "step": step.map(|s| s.n), "message_id": step.and_then(|s| s.message_id.clone()), "about": s.about, "purpose": s.purpose, "reason": reason });
    tx.emit(NewEvent::new(&s.workspace_id, "outreach", kind, &s.id, data))?;
    Ok(())
}

/// Note a change, so screens and the projected record follow.
pub fn touch(tx: &Tx, s: &Seq) -> Result<()> {
    let rev: i64 = tx.query_row(
        "UPDATE outreach_sequences SET rev=rev+1, updated_at=? WHERE id=? RETURNING rev",
        params![tx.now, s.id],
        |r| r.get(0),
    )?;
    tx.emit(NewEvent::new(&s.workspace_id, "outreach_sequences", "updated", &s.id, json!({})))?;
    tx.enqueue(
        NewJob::new(&s.workspace_id, crate::project::SEQUENCE_JOB, json!({ "id": s.id }))
            .dedupe(format!("outreach.project:{}:{rev}", s.id))
            .lane(format!("outreach.project:{}", s.id)),
    )?;
    Ok(())
}

fn go(tx: &Tx, s: &Seq, e: SequenceEvent, reason: Option<&str>) -> Result<()> {
    tx.advance::<SequenceMachine>(&s.id, e, reason)?;
    tx.execute("UPDATE outreach_sequences SET reason=? WHERE id=?", params![reason, s.id])?;
    Ok(())
}

/// End it: the rest is cancelled. A message already on its way finishes by itself.
pub fn end(tx: &Tx, id: &str, by: Ended, reason: &str) -> Result<()> {
    end_for(tx, id, by, reason, None)
}
/// The same, because of a message from them. `heard` is that message, for whoever acts on it.
pub fn end_for(tx: &Tx, id: &str, by: Ended, reason: &str, heard: Option<&str>) -> Result<()> {
    let e = by.event();
    let s = store::get(tx, id)?;
    if !is_live(s.state) {
        return Ok(());
    }
    go(tx, &s, e, Some(reason))?;
    tx.execute(
        "UPDATE outreach_sequences SET ended_by=? WHERE id=?",
        params![chausar_kernel::enum_str(&by)?, s.id],
    )?;
    cancel_rest(tx, &s)?;
    plan::unplan(tx, &s)?;
    let kind = match e {
        SequenceEvent::Reply => "replied",
        SequenceEvent::Bounce => "bounced",
        _ => "stopped",
    };
    let data = json!({ "sequence_id": s.id, "step": null, "message_id": heard, "ended_by": by, "about": s.about, "purpose": s.purpose, "reason": reason });
    tx.emit(NewEvent::new(&s.workspace_id, "outreach", kind, &s.id, data))?;
    touch(tx, &s)
}
pub(crate) fn cancel_rest(tx: &Tx, s: &Seq) -> Result<()> {
    let steps = store::steps(tx, &s.id)?;
    for st in steps.iter().filter(|st| matches!(st.state, StepState::Draft | StepState::Approved)) {
        tx.advance::<StepMachine>(&st.id, StepEvent::Cancel, None)?;
    }
    // Somebody who never got a first message may still get one.
    if steps.iter().all(|st| st.sending_at.is_none()) {
        tx.execute("DELETE FROM outreach_firsts WHERE sequence_id=?", [&s.id])?;
    }
    Ok(())
}

/// Why a person has to look at it, if they do.
fn problem(tx: &Tx, s: &Seq, steps: &[Step]) -> Result<Option<String>> {
    if let Some(st) = steps.iter().find(|st| st.state == StepState::Uncertain) {
        return Ok(Some(format!("We can't tell whether message {} was sent.", st.n)));
    }
    let unclear: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM outreach_replies r, json_each(r.candidates) c WHERE r.workspace_id=? AND r.state='unclear' AND c.value=?)",
        params![s.workspace_id, s.id],
        |r| r.get(0),
    )?;
    if unclear {
        return Ok(Some(
            "A reply arrived that may belong to this sequence. Say which one it answers.".into(),
        ));
    }
    Ok(store::next(steps).and_then(|st| st.problem.clone()))
}

/// Bring the sequence's state in line with its steps and set the timer for the next one.
pub fn refresh(tx: &Tx, id: &str, not_before: Option<chausar_kernel::Ms>) -> Result<()> {
    use SequenceState::{Active, Attention, Finished, Paused, Waiting};
    let s = store::get(tx, id)?;
    let steps = store::steps(tx, id)?;
    if !is_live(s.state) {
        cancel_rest(tx, &s)?;
        return touch(tx, &s);
    }
    if s.state != Paused && !steps.iter().any(|st| st.state == StepState::Sending) {
        let why = problem(tx, &s, &steps)?;
        let (want, e) = match (why.as_ref(), store::next(&steps)) {
            (Some(_), _) => (Attention, SequenceEvent::NeedPerson),
            (None, None) => (Finished, SequenceEvent::Finish),
            (None, Some(st)) if st.state == StepState::Approved => (Active, SequenceEvent::Approve),
            (None, Some(_)) => (Waiting, SequenceEvent::NeedApproval),
        };
        if s.state != want {
            go(tx, &s, e, why.as_deref())?;
            if want == Attention {
                announce(tx, &s, "paused", store::next(&steps), why.as_deref())?;
            }
        } else if s.reason != why {
            tx.execute("UPDATE outreach_sequences SET reason=? WHERE id=?", params![why, id])?;
        }
    }
    plan::replan(tx, id, not_before)?;
    touch(tx, &s)
}

/// Someone withdrew: end what that covers.
pub fn refused(tx: &Tx, ws: &str, key: &str, purpose: &str, channel: Option<&str>) -> Result<()> {
    for s in store::live_to(tx, ws, key)? {
        let purpose_hit = purpose == consent::ANY || purpose == consent::MESSAGES || purpose == s.purpose;
        if purpose_hit && channel.is_none_or(|c| c == consent_channel(&s.channel)) {
            end(tx, &s.id, Ended::Stop, "They asked you to stop.")?;
        }
    }
    Ok(())
}

/// A new do-not-contact entry: end every sequence it covers.
pub fn suppressed(tx: &Tx, ws: &str, covers: Covers, key: &str) -> Result<u32> {
    let mut n = 0;
    for s in store::live_covered(tx, ws, covers, key)? {
        end(tx, &s.id, Ended::Listed, "They are on your do-not-contact list.")?;
        n += 1;
    }
    Ok(n)
}

/// The first message about this, to this person, belongs to one sequence for good.
pub fn claim_first(tx: &Tx, s: &Seq) -> Result<Option<String>> {
    tx.execute(
        "INSERT OR IGNORE INTO outreach_firsts(workspace_id,first_key,match_key,sequence_id,at) VALUES(?,?,?,?,?)",
        params![s.workspace_id, s.first_key, s.match_key, s.id, tx.now],
    )?;
    let owner: String = tx.query_row(
        "SELECT sequence_id FROM outreach_firsts WHERE workspace_id=? AND first_key=? AND match_key=?",
        params![s.workspace_id, s.first_key, s.match_key],
        |r| r.get(0),
    )?;
    Ok((owner != s.id).then_some(owner))
}
/// Sequences with the same key to the same person are the same business. Everything unasked shares
/// one key per record, so calling it something else does not earn a second first message.
pub fn first_key(about: Option<&About>, purpose: &crate::settings::Purpose) -> String {
    let thing = about.map_or_else(|| "nothing".to_string(), |a| format!("{}:{}", a.kind, a.id));
    format!("{}|{thing}", if purpose.unasked { "unasked" } else { &purpose.name })
}

/// Undo the count of a message that did not leave.
pub(crate) fn uncount(tx: &Tx, s: &Seq, st: &Step) -> Result<()> {
    limits::release(tx, &s.workspace_id, &st.send_key())
}
