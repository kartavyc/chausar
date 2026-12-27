//! Proof that the job search desk's final notice went to the departing client.

use crate::{format::Playbook, runtime};
use chausar_kernel::address::{Address, EMAIL_CHANNELS};
use chausar_kernel::{Ctx, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};

pub(super) const MESSAGE: &str = "last-letter";

pub(super) fn required(pb: &Playbook, check: &str) -> bool {
    pb.manifest.id == "job-search-service" && check == "was_told"
}

/// A durable boundary even when the candidate reopens and closes in the same millisecond.
pub(super) fn lifecycle(db: &Connection, ws: &str, candidate: &str) -> Result<Option<(i64, String)>> {
    Ok(db
        .query_row(
            "SELECT seq, data ->> '$.event' FROM events
             WHERE entity_id=?1 AND workspace_id=?2 AND topic='careers_candidates' AND kind='state'
               AND data ->> '$.machine'='careers_stage' AND data ->> '$.event' IN ('close','reopen','restart')
             ORDER BY seq DESC LIMIT 1",
            params![candidate, ws],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

pub(super) fn prepared_after(db: &Connection, ws: &str, sequence: &str, boundary: i64) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM events WHERE entity_id=?1 AND workspace_id=?2
           AND topic='outreach_sequences' AND kind='created' AND seq>?3)",
        params![sequence, ws, boundary],
        |r| r.get(0),
    )?)
}

#[derive(Serialize)]
pub(super) struct Notice {
    pub name: String,
    pub recipient: String,
    pub subject: Option<String>,
    pub text: String,
    closure: i64,
    sequence: String,
    step: String,
    message: String,
    receipt: String,
}

pub(super) fn receipt(
    db: &Connection,
    ws: &str,
    record: &str,
    candidate: &str,
) -> Result<Option<(Value, Notice)>> {
    let Some((closure, event)) = lifecycle(db, ws, candidate)? else { return Ok(None) };
    if event != "close" {
        return Ok(None);
    }
    let sent = db
        .query_row(
            "SELECT desk.fields, candidate.email, candidate.name, seq.address, seq.id,
                    step.id, step.message_id, receipt.id, step.subject, step.text
             FROM objects desk
             JOIN careers_candidates candidate ON candidate.workspace_id=desk.workspace_id
                  AND candidate.id=desk.fields ->> '$.candidate' AND candidate.ref=desk.fields ->> '$.ref'
             JOIN outreach_sequences seq ON seq.workspace_id=desk.workspace_id
                  AND seq.id=desk.fields ->> '$.final_notice_sequence'
                  AND seq.about_type=desk.type AND seq.about_id=desk.id
                  AND (seq.purpose='reply' OR (seq.purpose='service' AND seq.created_by='system:market.departure'))
                  AND seq.channel IN (SELECT value FROM json_each(?4))
             JOIN outreach_steps step ON step.workspace_id=seq.workspace_id AND step.sequence_id=seq.id
                  AND step.id=desk.fields ->> '$.final_notice_step' AND step.state='sent'
                  AND step.sent_at IS NOT NULL
             JOIN inbox_outbox mail ON mail.workspace_id=step.workspace_id AND mail.id=step.message_id
                  AND mail.key=printf('outreach:%s:%d', step.id, step.attempt)
                  AND mail.receipt_id=step.receipt_id
             JOIN receipts receipt ON receipt.workspace_id=mail.workspace_id AND receipt.id=mail.receipt_id
                  AND receipt.state='confirmed'
             WHERE desk.workspace_id=?1 AND desk.id=?2 AND desk.type='js_client' AND desk.state='leaving'
                  AND desk.archived_at IS NULL AND desk.merged_into IS NULL
                  AND candidate.id=?3 AND candidate.state='closed' AND candidate.name<>'Erased'
                  AND candidate.email IS NOT NULL",
            params![ws, record, candidate, json!(EMAIL_CHANNELS).to_string()],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    Notice {
                        name: r.get(2)?,
                        recipient: r.get(3)?,
                        sequence: r.get(4)?,
                        step: r.get(5)?,
                        message: r.get(6)?,
                        receipt: r.get(7)?,
                        subject: r.get(8)?,
                        text: r.get(9)?,
                        closure,
                    },
                ))
            },
        )
        .optional()?;
    let Some((fields, candidate_email, notice)) = sent else { return Ok(None) };
    let fields: Value = serde_json::from_str(&fields)?;
    let email = |raw: &str| Address::parse(raw, Some("email")).ok();
    let to = email(&notice.recipient);
    if to.is_none()
        || fields["email"].as_str().and_then(email) != to
        || email(&candidate_email) != to
        || !prepared_after(db, ws, &notice.sequence, closure)?
    {
        return Ok(None);
    }
    Ok(Some((fields, notice)))
}

pub(super) fn confirmed(c: &Ctx, pb: &Playbook, ctx: &Value) -> Result<bool> {
    let record = &ctx["record"];
    let (Some(id), Some(candidate)) = (record["id"].as_str(), record["fields"]["candidate"].as_str()) else {
        return Ok(false);
    };
    let ws = c.workspace()?;
    Ok(c.read(|db| receipt(db, ws, id, candidate))?
        .is_some_and(|(_, notice)| matches_letter(pb, ctx, notice.subject.as_deref(), &notice.text)))
}

pub(super) fn matches_letter(pb: &Playbook, ctx: &Value, subject: Option<&str>, text: &str) -> bool {
    runtime::render(pb, MESSAGE, ctx)
        .is_ok_and(|letter| subject == letter.subject.as_deref().map(str::trim) && text == letter.body)
}
