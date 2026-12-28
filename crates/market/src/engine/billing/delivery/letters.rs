//! Recover Desk invoice letters using the saved PDF and the delivery records.

use chausar_kernel::address::{self, Address};
use chausar_kernel::{Ctx, Drafted, Releasing, Result, Tx};
use chausar_outreach::sequence::{self, Ended};
use rusqlite::{Connection, params};
use serde_json::Value;

const REVIEW_RECIPIENT: &str =
    "Confirm the candidate's private service email in the Candidate file before preparing an invoice letter.";
const REVIEW_DELIVERY: &str =
    "Check the Sent folder and review this invoice letter in Outreach before preparing another one.";
const REVIEW_DRAFT: &str =
    "Review the open invoice letter in Outreach. Stop it if it is out of date, then run billing again.";
const RETIRED: &str =
    "Billing stopped this unsent invoice letter because its attachment or recipient was out of date.";

pub(in crate::engine::billing) enum Progress {
    None,
    Waiting,
    Sent,
    Review(String),
}

struct Letter {
    sequence: String,
    step: String,
    order: i64,
    address: String,
    channel: String,
    for_client: bool,
    open: bool,
    pending: bool,
    sent: bool,
    sending: bool,
    unresolved: bool,
    dedicated: bool,
    workflow: bool,
    paused: bool,
    exact_paper: bool,
    prepared: Option<i64>,
}

impl Letter {
    fn addressed_to(&self, recipient: &Address) -> bool {
        self.for_client
            && address::family(&self.channel) == address::Family::Email
            && Address::parse(&self.address, Some("email")).ok().as_ref() == Some(recipient)
    }
}

fn letters(db: &Connection, ws: &str, invoice: &str, record: &str) -> Result<Vec<Letter>> {
    // A workflow's saved result can identify an old draft whose attachment was removed or lost.
    // That link is enough to detect a delivery attempt or retire a draft, but only a PDF can go.
    // Keep the outbox and its receipts in view even when Outreach stopped tracking the step.
    // An earlier uncertain attempt can be left behind when the owner records that it did not send.
    let mut q = db.prepare_cached(
        "WITH billing_workflow AS (
             SELECT item.value ->> '$.id' AS id FROM market_bills bill
             JOIN market_installations inst ON inst.workspace_id=bill.workspace_id AND inst.id=bill.installation
             JOIN json_each(inst.items) item ON item.value ->> '$.key'='workflow:bill-agreed-fees'
             WHERE bill.workspace_id=?1 AND bill.invoice=?2 AND bill.record=?3
         ), recorded AS (
             SELECT DISTINCT seq.id FROM billing_workflow owner
             JOIN workflow_runs run ON run.workspace_id=?1 AND run.workflow_id=owner.id
             JOIN workflow_steps pdf ON pdf.workspace_id=?1 AND pdf.run_id=run.id AND pdf.node_id='pdf'
               AND pdf.state='done' AND pdf.pinned=0 AND pdf.input ->> '$.tool'='money.document_file'
               AND pdf.input ->> '$.input.id'=?2
             JOIN workflow_steps note ON note.workspace_id=?1 AND note.run_id=run.id AND note.iter=pdf.iter
               AND note.node_id='note_send' AND note.state='done' AND note.pinned=0
               AND note.input ->> '$.tool'='outreach.start' AND note.output ->> '$.existing'=0
             JOIN outreach_sequences seq ON seq.workspace_id=?1 AND seq.id=note.output ->> '$.id'
               AND seq.about_type='js_client' AND seq.about_id=?3 AND seq.created_by='workflow:' || owner.id
         ), papers AS (
             SELECT paper.fields ->> '$.file_id' AS file_id,
                    paper.fields ->> '$.sha256' AS sha,
                    paper.fields ->> '$.format'='pdf' AND paper.archived_at IS NULL
                      AND paper.merged_into IS NULL AND file.state='live'
                      AND file.sha256=paper.fields ->> '$.sha256' AS usable
             FROM objects paper LEFT JOIN files file ON file.workspace_id=paper.workspace_id
                 AND file.id=paper.fields ->> '$.file_id'
             WHERE paper.workspace_id=?1 AND paper.type='document_file'
                AND paper.fields ->> '$.document'=?2
         ), linked AS (
             SELECT step.id, count(*)=1 AND json_array_length(step.files)=1
                    AND max(coalesce(paper.usable AND paper.sha=attached.value ->> '$.sha256',0))=1 AS exact
             FROM papers paper JOIN outreach_steps step ON step.workspace_id=?1
             JOIN json_each(step.files) attached ON attached.value ->> '$.id'=paper.file_id
             GROUP BY step.id
         )
         SELECT seq.id, step.id, step.rowid, seq.address, seq.channel,
           coalesce(seq.about_type='js_client' AND seq.about_id=?3 AND seq.purpose='service',0),
           seq.state IN ('needs_approval','active','paused','attention','finished'),
           step.state IN ('draft','approved'), step.state='sent', step.state='sending',
           (step.state IN ('sending','uncertain','bounced') OR step.sending_at IS NOT NULL
             OR step.sent_at IS NOT NULL OR step.external_id IS NOT NULL OR step.rfc_message_id IS NOT NULL
             OR EXISTS (SELECT 1 FROM inbox_outbox out
                 LEFT JOIN receipts receipt ON receipt.workspace_id=out.workspace_id AND (
                   receipt.id=out.receipt_id OR receipt.key=receipt.tool || ':inbox:' || seq.connection_id || ':' || out.id)
                 WHERE out.workspace_id=?1 AND (out.id=step.message_id OR
                     substr(out.key,1,length(step.id)+10)='outreach:' || step.id || ':')
                   AND (out.state NOT IN ('failed','discarded','uncertain')
                     OR (out.state='uncertain' AND out.key='outreach:' || step.id || ':' || step.attempt)
                     OR receipt.state IN ('sending','confirmed')
                     OR (receipt.state='uncertain' AND out.key='outreach:' || step.id || ':' || step.attempt)))
             OR EXISTS (SELECT 1 FROM receipts receipt WHERE receipt.workspace_id=?1
                 AND (receipt.id=step.receipt_id OR receipt.key='outreach:' || step.id || ':' || step.attempt)
                 AND receipt.state NOT IN ('failed','not_done'))
             OR (step.message_id IS NOT NULL AND NOT EXISTS (
                 SELECT 1 FROM inbox_outbox out WHERE out.workspace_id=?1 AND out.id=step.message_id))
             OR (step.receipt_id IS NOT NULL AND NOT EXISTS (
                 SELECT 1 FROM receipts receipt WHERE receipt.workspace_id=?1 AND receipt.id=step.receipt_id))),
           step.n=1 AND seq.approval='each' AND NOT EXISTS (
               SELECT 1 FROM outreach_steps other WHERE other.workspace_id=?1
                 AND other.sequence_id=seq.id AND other.id<>step.id),
           EXISTS(SELECT 1 FROM billing_workflow owner WHERE seq.created_by='workflow:' || owner.id),
           seq.state='paused', coalesce(linked.exact,0),
           (SELECT min(event.seq) FROM events event WHERE event.workspace_id=?1 AND event.entity_id=seq.id
              AND event.topic='outreach_sequences' AND event.kind='created')
         FROM outreach_steps step
         JOIN outreach_sequences seq ON seq.workspace_id=step.workspace_id AND seq.id=step.sequence_id
         LEFT JOIN linked ON linked.id=step.id
         LEFT JOIN recorded ON recorded.id=seq.id
         WHERE step.workspace_id=?1 AND (linked.id IS NOT NULL OR (recorded.id IS NOT NULL AND NOT EXISTS (
             SELECT 1 FROM json_each(step.files) attached JOIN objects paper
               ON paper.workspace_id=?1 AND paper.type='document_file'
               AND paper.fields ->> '$.file_id'=attached.value ->> '$.id')))",
    )?;
    let rows = q.query_map(params![ws, invoice, record], |r| {
        Ok(Letter {
            sequence: r.get(0)?,
            step: r.get(1)?,
            order: r.get(2)?,
            address: r.get(3)?,
            channel: r.get(4)?,
            for_client: r.get(5)?,
            open: r.get(6)?,
            pending: r.get(7)?,
            sent: r.get(8)?,
            sending: r.get(9)?,
            unresolved: r.get(10)?,
            dedicated: r.get(11)?,
            workflow: r.get(12)?,
            paused: r.get(13)?,
            exact_paper: r.get(14)?,
            prepared: r.get(15)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(super) fn blocking(
    db: &Connection,
    ws: &str,
    draft: &Drafted<'_>,
    invoice: &str,
    record: &str,
    recipient: &Address,
) -> Result<Option<&'static str>> {
    let linked = letters(db, ws, invoice, record)?;
    let Some(current) = linked.iter().find(|l| l.step == draft.step && l.sequence == draft.sequence) else {
        return Ok(Some(super::binding::RECONCILE));
    };
    if !current.exact_paper || !current.addressed_to(recipient) {
        return Ok(Some(REVIEW_DRAFT));
    }
    for l in linked.iter().filter(|l| l.step != current.step) {
        if l.sent || l.unresolved {
            return Ok(Some(REVIEW_DELIVERY));
        }
        // If two drafts were saved before approval, only the first can be approved or sent.
        if l.open && l.pending && l.order < current.order {
            return Ok(Some(REVIEW_DRAFT));
        }
    }
    Ok(None)
}

pub(in crate::engine::billing) fn recover(
    c: &Ctx,
    tx: &Tx,
    ws: &str,
    invoice: &str,
    record: &str,
) -> Result<Progress> {
    let client = chausar_business::objects::load(tx, ws, record)?;
    let fields = &client.fields;
    let Some(email) = fields
        .get("email")
        .and_then(Value::as_str)
        .and_then(|email| Address::parse(email, Some("email")).ok())
    else {
        return Ok(Progress::Review(REVIEW_RECIPIENT.into()));
    };
    let Some(candidate) = fields.get("candidate").and_then(Value::as_str).filter(|id| !id.is_empty()) else {
        return Ok(Progress::Review(REVIEW_RECIPIENT.into()));
    };
    let duplicate: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM objects WHERE workspace_id=?1 AND id<>?2 AND type='js_client'
             AND archived_at IS NULL AND merged_into IS NULL
             AND (fields ->> '$.candidate'=?3 OR fields ->> '$.ref'=?4))",
        params![ws, record, candidate, fields.get("ref").and_then(Value::as_str)],
        |r| r.get(0),
    )?;
    if fields.get("service_email_confirmed") != Some(&Value::Bool(true)) || duplicate {
        return Ok(Progress::Review(REVIEW_RECIPIENT.into()));
    }
    // Ask the same modules that check the owner confirmation and active candidate at delivery.
    if let Some(why) = c.k.withheld(
        tx,
        ws,
        &Releasing {
            to: &email,
            about: Some(("js_client", record)),
            purpose: "service",
            files: false,
            prepared: None,
        },
    )? {
        return Ok(Progress::Review(why.why().into()));
    }
    let updated: Option<i64> = tx.query_row(
        "SELECT max(seq) FROM events WHERE workspace_id=?1 AND (
            (entity_id=?2 AND topic='objects' AND kind='updated'
              AND EXISTS (SELECT 1 FROM json_each(data -> '$.changed')
                          WHERE value IN ('email','ref','candidate','service_email_confirmed')))
            OR (entity_id=?3 AND topic='careers_candidates' AND kind='changed' AND data ->> '$.what'='updated'))",
        params![ws, record, candidate], |r| r.get(0),
    )?;
    let lifecycle = crate::final_notice::lifecycle(tx, ws, candidate)?.map(|(seq, _)| seq);
    let boundary = updated.max(lifecycle);
    let mut sent = false;
    let mut waiting = false;
    let mut manual = None;
    for l in letters(tx, ws, invoice, record)? {
        let current_recipient = l.addressed_to(&email);
        if l.sent && l.exact_paper && current_recipient {
            sent = true;
        } else if l.sending && l.exact_paper && current_recipient {
            waiting = true;
        } else if l.sent || l.unresolved {
            manual = Some(REVIEW_DELIVERY);
        } else if l.open && l.pending {
            let stale = !l.exact_paper
                || !current_recipient
                || l.prepared.is_some_and(|prepared| Some(prepared) <= boundary);
            if stale && l.for_client && l.dedicated && l.workflow && !l.paused {
                sequence::end(tx, &l.sequence, Ended::ByHand, RETIRED)?;
            } else if stale || l.prepared.is_none() {
                manual = manual.or(Some(REVIEW_DRAFT));
            } else {
                waiting = true;
            }
        }
    }
    Ok(match (manual, sent, waiting) {
        (Some(why), _, _) => Progress::Review(why.into()),
        (_, true, _) => Progress::Sent,
        (_, _, true) => Progress::Waiting,
        _ => Progress::None,
    })
}
