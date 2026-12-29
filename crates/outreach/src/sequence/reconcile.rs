//! A lost SMTP response can leave us with only the receipt id. Bind the
//! original attempt before looking in Sent, including after a crash.
use super::store::{self, Seq, Step};
use super::{StepState, edit};
use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{Code, Error, JobCtx, JobHandler, NewJob, Outcome, Result, Tx};
use serde::Deserialize;
use serde_json::json;

pub(crate) const JOB: &str = "outreach.check_application";
pub(crate) struct Check;

struct Original {
    id: String,
    thread: String,
    receipt: String,
    rfc: String,
    state: String,
}

fn original(tx: &Tx, s: &Seq, st: &Step) -> Result<Option<Original>> {
    if s.purpose != "job_application"
        || !matches!(s.channel.as_str(), "mail" | "gmail" | "outlook")
        || !tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='inbox_outbox')", [], |r| {
            r.get::<_, bool>(0)
        })?
    {
        return Ok(None);
    }
    // The outbox key names one attempt, even when a previous attempt had
    // identical text. A match on the recipient or subject alone proves nothing.
    let hit = tx
        .query_row(
            "SELECT o.id,o.thread_id,r.id,json_extract(m.meta,'$.message_id'),r.state
         FROM inbox_outbox o
         JOIN inbox_messages m ON m.id=o.id AND m.thread_id=o.thread_id AND m.workspace_id=o.workspace_id
         JOIN inbox_threads t ON t.id=o.thread_id AND t.workspace_id=o.workspace_id
         JOIN receipts r ON r.id=o.receipt_id AND r.workspace_id=o.workspace_id
         JOIN outreach_steps x ON x.workspace_id=o.workspace_id AND x.id=?1
         WHERE o.workspace_id=?2 AND o.key=?3 AND t.connection_id=?4 AND t.channel=?5
           AND (?6 IS NULL OR o.thread_id=?6) AND m.direction='out'
           AND (x.receipt_id IS NULL OR x.receipt_id=r.id) AND (x.message_id IS NULL OR x.message_id=o.id)
           AND m.text=x.text AND coalesce(m.subject,'')=coalesce(x.subject,'')
           AND json_extract(m.meta,'$.purpose')='job_application' AND r.attempts=1
           AND json_extract(r.request,'$.text')=m.text
           AND json_extract(r.request,'$.subject')=coalesce(m.subject,'')
           AND json_extract(r.request,'$.cc') IS NULL AND json_extract(r.request,'$.bcc') IS NULL
           AND r.tool=t.channel||'.send' AND r.key=r.tool||':inbox:'||t.connection_id||':'||o.id
           AND json_extract(r.request,'$.message_id')=json_extract(m.meta,'$.message_id')
           AND json_extract(r.request,'$.to')=?7 AND json_extract(r.request,'$.connection_id')=t.connection_id
           AND r.state IN ('uncertain','confirmed')",
            params![st.id, s.workspace_id, st.send_key(), s.connection_id, s.channel, s.thread_id, s.address],
            |r| {
                Ok(Original {
                    id: r.get(0)?,
                    thread: r.get(1)?,
                    receipt: r.get(2)?,
                    rfc: r.get(3)?,
                    state: r.get(4)?,
                })
            },
        )
        .optional()?;
    Ok(hit)
}

pub(super) fn link(tx: &Tx, s: &Seq, st: &Step) -> Result<()> {
    let Some(Original { id, thread, receipt, rfc, state }) = original(tx, s, st)? else { return Ok(()) };
    tx.execute(
        "UPDATE outreach_steps SET message_id=?, receipt_id=?, rfc_message_id=? WHERE id=?",
        params![id, receipt, crate::reply::matching::bare_id(&rfc), st.id],
    )?;
    tx.execute("UPDATE outreach_sequences SET thread_id=? WHERE id=?", params![thread, s.id])?;
    if state == "confirmed" {
        if let Some((s, st)) = store::by_message(tx, &s.workspace_id, &id)? {
            edit::settle(tx, &s, &st, true, "confirmed by the original receipt")?;
        }
    } else {
        tx.enqueue(
            NewJob::new(&s.workspace_id, JOB, json!({"message_id":id,"receipt_id":receipt}))
                .dedupe(format!("{JOB}:{receipt}")),
        )?;
    }
    Ok(())
}

/// A person deciding in Outreach must settle the same receipt as Activity.
/// Reject changes while Sent is being checked or a confirmation is in transit.
pub(crate) fn decide(tx: &Tx, s: &Seq, st: &Step, sent: bool) -> Result<()> {
    if s.purpose == "job_application" && st.state == StepState::Uncertain && st.receipt_id.is_some() {
        if tx.actor() != "owner" {
            return Err(Error::new(Code::Denied, "Only the owner can check Sent."));
        }
        let Some(attempt) = original(tx, s, st)? else {
            return Err(Error::conflict(
                "The original email account or receipt is unavailable. Check Sent in that account before writing again.",
            ));
        };
        if attempt.state != "uncertain" {
            return Err(Error::new(Code::NotAllowedNow, "We already know what happened to this message."));
        }
        if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM jobs WHERE dedupe=? AND state IN ('queued','running','waiting'))",
            [format!("{JOB}:{}", attempt.receipt)],
            |r| r.get::<_, bool>(0),
        )? {
            return Err(Error::conflict("This email is already being checked."));
        }
        chausar_kernel::external::settle(tx, &attempt.receipt, sent, Some("a person checked"))?;
    }
    edit::settle(tx, s, st, sent, "a person checked")
}

#[derive(Deserialize)]
struct Attempt {
    message_id: String,
    receipt_id: String,
}

#[async_trait::async_trait]
impl JobHandler for Check {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let p: Attempt = job.payload()?;
        let ws = job.workspace()?;
        let Some((s, st)) = job.read(|db| store::by_message(db, ws, &p.message_id))? else {
            return Outcome::done();
        };
        if s.purpose == "job_application"
            && st.state == StepState::Uncertain
            && st.receipt_id.as_deref() == Some(p.receipt_id.as_str())
            && let Err(e) =
                chausar_connect::inbox::check_application(&job, &p.message_id, &p.receipt_id).await
        {
            // The Inbox event settles the linked step on success. A miss or
            // unavailable account leaves the owner in control. Never resend.
            tracing::info!(code=?e.code, sequence=%s.id, "application remains uncertain");
        }
        Outcome::done()
    }
}
