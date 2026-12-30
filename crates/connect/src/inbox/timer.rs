//! Timed replies retain one job through quiet hours, approval, cancellation and delivery.
//! The follow-up stays active until the service accepts the message or the schedule stops.
use super::send::SendInput;
use super::*;
use chausar_kernel::approval::{self, ApprovalEvent, ApprovalMachine, ApprovalState};
use chausar_kernel::{Actor, Code, JobCtx, JobHandler, MINUTE, Outcome, Tx};

pub const FOLLOW_UP_JOB: &str = "inbox.follow_up";
pub(super) struct FollowUpTimer;

// Match the same workspace, thread and keyed message, including after a restart.
fn owner(tx: &Tx, id: &str) -> Result<Option<String>> {
    Ok(tx
        .query_row(
            "SELECT f.id FROM inbox_outbox o JOIN inbox_followups f
        ON f.thread_id=o.thread_id AND f.workspace_id=o.workspace_id AND f.id=substr(o.key,length('followup:')+1)
        WHERE o.id=? AND o.key='followup:'||f.id AND f.state='waiting'",
            [id],
            |r| r.get(0),
        )
        .optional()?)
}

/// The timer owns a quiet-hours delay. An independent dispatcher would outlive cancellation.
pub(super) fn owns(tx: &Tx, id: &str) -> Result<bool> {
    Ok(owner(tx, id)?.is_some())
}

pub(super) fn accepted(tx: &Tx, id: &str) -> Result<()> {
    if let Some(follow) = owner(tx, id)? {
        tx.execute("UPDATE inbox_followups SET note=NULL WHERE id=?", [&follow])?;
        tx.advance::<FollowUpMachine>(&follow, FollowUpEvent::Send, None)?;
        tx.wake_jobs(&format!("followup:{follow}"))?;
    }
    Ok(())
}

pub(super) fn not_sent(tx: &Tx, id: &str) -> Result<()> {
    if let Some(follow) = owner(tx, id)? {
        stop(tx, &follow, "The owner confirmed this email was not sent.")?;
    }
    Ok(())
}

/// In the same write as a user's cancellation, close, opt-out or inbound reply. Once
/// delivery has been claimed, claiming that we prevented it would be misleading.
pub(super) fn stop(tx: &Tx, id: &str, why: &str) -> Result<bool> {
    let row: Option<(Option<String>, Option<String>, Option<String>)> = tx
        .query_row(
            "SELECT o.id,o.state,f.send_approval_id FROM inbox_followups f LEFT JOIN inbox_outbox o
        ON o.workspace_id=f.workspace_id AND o.thread_id=f.thread_id AND o.key='followup:'||f.id
        WHERE f.id=? AND f.state='waiting'",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((outbox, state, approval)) = row else { return Ok(false) };
    if let Some(message) = outbox {
        match state.as_deref() {
            Some("draft" | "queued" | "failed") => {
                tx.execute(
                    "UPDATE inbox_outbox SET scheduled_for=NULL,error=? WHERE id=?",
                    params![why, message],
                )?;
                tx.advance::<OutboxMachine>(&message, OutboxEvent::Discard, Some(why))?;
            }
            Some("discarded") => (),
            _ => return Ok(false),
        }
    }
    if let Some(a) = approval {
        if approval::get(tx, &a)?.state == ApprovalState::Pending {
            tx.advance::<ApprovalMachine>(&a, ApprovalEvent::Withdraw, Some(why))?;
        }
        tx.wake_jobs(&format!("approval:{a}"))?;
    }
    tx.execute("UPDATE inbox_followups SET note=? WHERE id=?", params![why, id])?;
    tx.advance::<FollowUpMachine>(id, FollowUpEvent::Stop, Some(why))?;
    tx.wake_jobs(&format!("followup:{id}"))?;
    Ok(true)
}

fn halt(job: &JobCtx, id: &str, why: &str) -> Result<Outcome> {
    job.write(|tx| stop(tx, id, why))?;
    Outcome::done()
}

fn await_decision(id: &str, now: Ms) -> Outcome {
    // A decision can arrive in the gap before the job enters Waiting. Recheck even
    // if its wake event narrowly missed us, without repeating the send request.
    Outcome::Wait { key: format!("approval:{id}"), until: Some(now + MINUTE) }
}

#[derive(Deserialize)]
struct Timer {
    id: String,
}

#[async_trait::async_trait]
impl JobHandler for FollowUpTimer {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let p: Timer = job.payload()?;
        let ws = job.workspace()?;
        let row = job.read(|c| {
            Ok(c.query_row(
                "SELECT * FROM inbox_followups WHERE id=? AND workspace_id=?",
                params![p.id, ws],
                |r| {
                    Ok((
                        load_followup(r)?,
                        r.get::<_, Option<String>>("actor")?,
                        r.get::<_, Option<String>>("approval_id")?,
                        r.get::<_, Option<String>>("send_approval_id")?,
                        r.get::<_, Option<String>>("waiting_on")?,
                    ))
                },
            )
            .optional()?)
        })?;
        let Some((f, actor, mut approval, pending, waiting_on)) = row else { return Outcome::done() };
        if f.state != FollowUpState::Waiting {
            return Outcome::done();
        }
        let Some(actor) =
            actor.and_then(|a| serde_json::from_str::<Actor>(&a).ok()).filter(|_| f.route.is_some())
        else {
            return halt(&job, &f.id, "It was set before follow-ups were checked when due. Set it again.");
        };
        let now = job.k.now();
        if let Some(request) = pending {
            let answer = job.read(|db| approval::get(db, &request))?;
            match answer.state {
                ApprovalState::Approved | ApprovalState::Pending => return Ok(await_decision(&request, now)),
                // A successful approval may have produced a queued message at quiet hours.
                // Its own acceptance already settles the timer in completion::accepted.
                ApprovalState::Done
                    if answer.result.as_ref().and_then(|v| v["state"].as_str()) == Some("queued") =>
                {
                    approval = Some(request)
                }
                _ => return halt(&job, &f.id, "The follow-up was not approved or could not be sent."),
            }
        }
        let replied: bool = job.read(|c| {
            Ok(c.query_row(
                "SELECT EXISTS(SELECT 1 FROM inbox_messages WHERE thread_id=? AND direction='in' AND received_at>=?)",
                params![f.thread_id, f.created_at],
                |r| r.get(0),
            )?)
        })?;
        if replied {
            return halt(&job, &f.id, "They replied.");
        }
        if let Some(until) = job.read(|db| {
            let s = super::settings(db, ws)?;
            let (Some(from), Some(to)) = (s.quiet_from, s.quiet_to) else { return Ok(None) };
            let t = super::thread(db, ws, &f.thread_id)?;
            let tz = super::timezone(db, ws);
            let hours = super::rules::Quiet { from, to };
            let active = t.last_inbound_at.is_some_and(|l| now - l < s.active_minutes as i64 * MINUTE);
            Ok((!active && hours.contains(&tz, now)).then(|| hours.next_open(&tz, now)))
        })? {
            return Ok(Outcome::Wait { key: format!("followup:{}", f.id), until: Some(until) });
        }
        let input = SendInput {
            mail_recovery: None,
            owner_cc: None,
            reply_revision: None,
            from: None,
            route: f.route.clone(),
            thread_id: Some(f.thread_id.clone()),
            reply_to_message_id: None,
            to: None,
            channel: None,
            text: Some(f.text.clone()),
            subject: None,
            draft_id: None,
            template: None,
            files: vec![],
            expect: vec![],
            attachments: vec![],
            purpose: Some("follow_up".into()),
            about: None,
            key: format!("followup:{}", f.id),
        };
        let as_them = job.k.ctx(actor, Some(ws));
        let sent = as_them.call_under(approval.as_deref(), "inbox.send", serde_json::to_value(&input)?).await;
        match sent {
            Ok(result) if result["state"] == "queued" => {
                let Some(at) = result["scheduled_for"].as_i64() else {
                    return halt(&job, &f.id, "The follow-up did not have a delivery time.");
                };
                Ok(Outcome::Wait { key: input.key, until: Some(at) })
            }
            Ok(result) if matches!(result["state"].as_str(), Some("sent" | "delivered" | "read")) => {
                // Also settle an earlier, already accepted message when upgrading from an
                // engine which recorded delivery and timer completion separately.
                if let Some(id) = result["message"]["id"].as_str() {
                    job.write(|tx| accepted(tx, id))?;
                }
                Outcome::done()
            }
            Ok(_) => halt(&job, &f.id, "The follow-up could not be sent."),
            Err(e) if e.code == Code::ApprovalRequired => {
                let Some(id) = e.data.as_ref().and_then(|v| v["approval_id"].as_str()) else {
                    return halt(&job, &f.id, "The follow-up could not be approved.");
                };
                let saved = job.write(|tx| {
                    let changed = tx.execute(
                        "UPDATE inbox_followups SET send_approval_id=?, note='Waiting for approval.'
                         WHERE id=? AND state='waiting'",
                        params![id, f.id],
                    )?;
                    // A reply may have arrived while the permission check ran. A timer not
                    // bound to a previous message has no safe target to reapprove later.
                    if changed == 0 {
                        if approval::get(tx, id)?.state == ApprovalState::Pending {
                            tx.advance::<ApprovalMachine>(
                                id,
                                ApprovalEvent::Withdraw,
                                Some("follow-up cancelled"),
                            )?;
                        }
                        return Ok(false);
                    }
                    if waiting_on.is_none() {
                        stop(tx, &f.id, "The follow-up must be scheduled again.")?;
                        return Ok(false);
                    }
                    Ok(true)
                })?;
                if saved { Ok(await_decision(id, now)) } else { Outcome::done() }
            }
            Err(e) if e.code.is_transient() => Err(e),
            Err(e) => halt(&job, &f.id, &e.message),
        }
    }

    async fn gave_up(&self, k: &chausar_kernel::Kernel, job: &chausar_kernel::job::Job, error: &Error) {
        if let Ok(timer) = serde_json::from_value::<Timer>(job.payload.clone()) {
            let _ = k.db().write(|tx| stop(tx, &timer.id, &error.message));
        }
    }
}
