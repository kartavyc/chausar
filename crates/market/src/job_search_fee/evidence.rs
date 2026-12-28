use super::{Bind, Offer, address, changed, unavailable};
use crate::final_notice;
use chausar_connect::inbox::direct_email::{SenderAuthentication, recipient_hash};
use chausar_kernel::{Code, Error, Money, Result, address::EMAIL_CHANNELS};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};

pub(super) fn person(
    db: &Connection,
    ws: &str,
    record: &str,
    candidate: &str,
    reference: &str,
) -> Result<(String, String, i64)> {
    // The owner attested control of this address. A later address or reference change voids that attestation.
    db.query_row(
        "SELECT c.name, c.email, confirmed.id FROM careers_candidates c
         JOIN careers_clocks clock ON clock.workspace_id=c.workspace_id AND clock.id=c.id
              AND clock.state='running'
         JOIN object_changes confirmed ON confirmed.id=(
             SELECT max(id) FROM object_changes WHERE workspace_id=?1 AND object_id=?2
                 AND kind IN ('created','updated') AND json_type(changes,'$.service_email_confirmed') IS NOT NULL)
         WHERE c.workspace_id=?1 AND c.id=?3 AND c.ref=?4 AND c.state<>'closed'
           AND c.opted_out_at IS NULL AND c.email IS NOT NULL
           AND confirmed.actor='owner' AND confirmed.source IS NULL
           AND CASE confirmed.kind WHEN 'created' THEN json_type(confirmed.changes,'$.service_email_confirmed')
               ELSE json_type(confirmed.changes,'$.service_email_confirmed.to') END='true'
           AND NOT EXISTS (SELECT 1 FROM object_changes later WHERE later.workspace_id=?1
               AND later.object_id=?2 AND later.id>confirmed.id AND later.kind IN ('created','updated')
               AND (json_type(later.changes,'$.email') IS NOT NULL OR json_type(later.changes,'$.ref') IS NOT NULL))
           AND NOT EXISTS (SELECT 1 FROM objects other WHERE other.workspace_id=?1 AND other.id<>?2
               AND other.type='js_client' AND other.archived_at IS NULL AND other.merged_into IS NULL
               AND (other.fields ->> '$.candidate'=c.id OR other.fields ->> '$.ref'=c.ref))",
        params![ws, record, candidate, reference],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    ).optional()?.ok_or_else(unavailable)
}

pub(super) fn last_clock_change(db: &Connection, ws: &str, candidate: &str) -> Result<Option<i64>> {
    Ok(db.query_row(
        "SELECT max(seq) FROM events WHERE workspace_id=?1 AND entity_id=?2 AND topic='careers_clocks'
           AND kind='state' AND data ->> '$.machine'='careers_clock'
           AND data ->> '$.event' IN ('pause','resume')",
        params![ws, candidate],
        |r| r.get(0),
    )?)
}

/// The same precedence as Careers: the latest set candidate price, or the latest workspace price.
pub(super) fn price(db: &Connection, ws: &str, candidate: &str) -> Result<(i64, Money, String)> {
    let (id, value, sentence): (i64, String, String) = db
        .query_row(
            "SELECT id, value, sentence FROM careers_terms WHERE value IS NOT NULL AND sentence IS NOT NULL
           AND id IN (SELECT max(id) FROM careers_terms WHERE workspace_id=?1 AND term='price'
                      AND (candidate_id=?2 OR candidate_id IS NULL) GROUP BY candidate_id)
         ORDER BY candidate_id IS NOT NULL DESC LIMIT 1",
            params![ws, candidate],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
        .ok_or_else(unavailable)?;
    Ok((id, chausar_kernel::op::parse(serde_json::from_str(&value)?)?, sentence))
}

#[derive(Serialize)]
pub(super) struct Reply {
    sequence: String,
    step: String,
    original: String,
    receipt: String,
    fingerprint: String,
    thread: String,
    message: String,
    statement: String,
    parent: String,
    sender: String,
    channel: String,
    provider_message: String,
    pub(super) text: String,
    pub(super) received_at: i64,
}

pub(super) fn reply(db: &Connection, ws: &str, i: &Bind, offer: &Offer) -> Result<Reply> {
    let fields = &offer.client.fields;
    let sequence = fields.get("asked_sequence").and_then(Value::as_str).ok_or_else(unavailable)?;
    let fingerprint = fields.get("asked_message_version").and_then(Value::as_str).ok_or_else(unavailable)?;
    if let Some(boundary) = offer.boundary
        && !final_notice::prepared_after(db, ws, sequence, boundary)?
    {
        return Err(changed());
    }
    // Read the inbox's actual sender and direct parent, not just Outreach's thread/address match.
    // The statement proves the candidate's recorded words; the owner judges what those words mean.
    let (reply, to, text, subject, words): (Reply, String, String, Option<String>, String) = db.query_row(
        "SELECT s.id, st.id, sent.id, receipt.id, st.approved_fingerprint, m.thread_id, m.id, proof.id,
                m.meta ->> '$.in_reply_to', sender.address, m.text, m.received_at,
                m.external_id, incoming.channel, s.address, st.text, st.subject, proof.text
         FROM outreach_sequences s
         JOIN outreach_steps st ON st.workspace_id=s.workspace_id AND st.sequence_id=s.id AND st.n=1
         JOIN inbox_outbox out ON out.workspace_id=s.workspace_id AND out.id=st.message_id
              AND out.key=printf('outreach:%s:%d', st.id, st.attempt) AND out.receipt_id=st.receipt_id
         JOIN receipts receipt ON receipt.workspace_id=s.workspace_id AND receipt.id=out.receipt_id
         JOIN inbox_messages sent ON sent.workspace_id=s.workspace_id AND sent.id=out.id
              AND sent.thread_id=out.thread_id AND sent.direction='out' AND sent.text=st.text AND sent.subject=st.subject
         JOIN inbox_threads sending ON sending.workspace_id=s.workspace_id AND sending.id=sent.thread_id
              AND sending.connection_id=s.connection_id AND sending.group_chat=0
         JOIN inbox_messages m ON m.workspace_id=s.workspace_id AND m.id=?7 AND m.direction='in'
              AND m.received_at>=st.sent_at AND m.thread_id=?8 AND m.author=m.identity_id AND m.external_id<>''
              AND m.meta ->> '$.in_reply_to'=sent.meta ->> '$.message_id'
         JOIN inbox_threads incoming ON incoming.workspace_id=s.workspace_id AND incoming.id=m.thread_id
              AND incoming.connection_id=s.connection_id AND incoming.group_chat=0 AND incoming.channel=sending.channel
         JOIN inbox_identities sender ON sender.workspace_id=s.workspace_id AND sender.id=m.identity_id
              AND sender.person_id=incoming.person_id AND sender.channel=incoming.channel
         JOIN inbox_people person ON person.workspace_id=s.workspace_id AND person.id=sender.person_id
              AND person.opted_out_at IS NULL
         JOIN outreach_replies heard ON heard.workspace_id=s.workspace_id AND heard.id=m.id
              AND heard.thread_id=m.thread_id AND heard.kind='reply'
         JOIN careers_statements proof ON proof.workspace_id=s.workspace_id AND proof.id=?9
              AND proof.candidate_id=?10 AND proof.kind='email' AND proof.ref=m.id AND proof.proof=m.id
         WHERE s.workspace_id=?1 AND s.id=?2 AND s.about_type='js_client' AND s.about_id=?3
           AND s.connection_id=?4 AND s.purpose='service' AND s.approval='each'
           AND s.channel IN (SELECT value FROM json_each(?11)) AND st.state='sent' AND st.sent_at IS NOT NULL
           AND st.approved_fingerprint=?5 AND receipt.state='confirmed' AND out.state IN ('sent','delivered','read')
           AND sent.meta ->> '$.sent_to'=?12
           AND NOT EXISTS (SELECT 1 FROM outreach_steps other WHERE other.sequence_id=s.id AND other.n<>1)
           AND EXISTS (SELECT 1 FROM json_each(st.only_while) rule WHERE rule.value ->> '$.id'=?3
                       AND rule.value ->> '$.field'='asked' AND rule.value ->> '$.is'='fee')
           AND EXISTS (SELECT 1 FROM json_each(st.only_while) rule WHERE rule.value ->> '$.id'=?3
                       AND rule.value ->> '$.field'='asked_version' AND rule.value ->> '$.is'=?6)",
        params![ws, sequence, i.record, offer.connection, fingerprint, offer.quote.version, i.message,
                i.thread, i.statement, offer.candidate, json!(EMAIL_CHANNELS).to_string(), recipient_hash(&offer.email)],
        |r| Ok((Reply { sequence: r.get(0)?, step: r.get(1)?, original: r.get(2)?, receipt: r.get(3)?,
            fingerprint: r.get(4)?, thread: r.get(5)?, message: r.get(6)?, statement: r.get(7)?, parent: r.get(8)?,
            sender: r.get(9)?, text: r.get(10)?, received_at: r.get(11)?, provider_message: r.get(12)?,
            channel: r.get(13)? }, r.get(14)?, r.get(15)?, r.get(16)?, r.get(17)?)),
    ).optional()?.ok_or_else(unavailable)?;
    let email = address(&offer.email);
    if email.is_none()
        || address(&to) != email
        || address(&reply.sender) != email
        || reply.text.trim() != words
        || text != offer.quote.body
        || subject.as_deref() != offer.quote.subject.as_deref().map(str::trim)
    {
        return Err(unavailable());
    }
    Ok(reply)
}

#[derive(Clone, Copy, Serialize)]
pub(super) enum SenderEvidence {
    Provider,
    OwnerVerificationRequired,
}

impl Reply {
    pub(super) fn sender_evidence(
        &self,
        ws: &str,
        offer: &Offer,
        authentication: Option<&SenderAuthentication>,
    ) -> Result<SenderEvidence> {
        // Routing and headers identify the reply under review. Only a separate attestation
        // can establish who sent it.
        let Some(authentication) = authentication else {
            return Ok(SenderEvidence::OwnerVerificationRequired);
        };
        let sender = (authentication.0)(ws, &self.channel, &offer.connection, &self.provider_message)
            .as_deref()
            .and_then(address)
            .ok_or_else(|| {
                Error::new(
                    Code::NotAllowedNow,
                    "The mail provider supplied no sender verification for this fee reply.",
                )
            })?;
        if Some(sender) != address(&offer.email) {
            return Err(Error::new(
                Code::NotAllowedNow,
                "The mail provider verified a different sender for this fee reply.",
            ));
        }
        Ok(SenderEvidence::Provider)
    }
}
