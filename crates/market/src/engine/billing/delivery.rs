//! Check the invoice and the draft together before Outreach can queue, approve or send it.

use super::binding;
use chausar_kernel::{Code, Drafted, Releasing, Result, Withheld};
use rusqlite::{Connection, params};
use serde_json::Value;

pub(crate) fn withhold_invoice_letter(
    db: &Connection,
    ws: &str,
    record: &str,
    fields: &Value,
    message: &Releasing<'_>,
) -> Result<Option<Withheld>> {
    let held = || Some(Withheld::Never(binding::RECONCILE.into()));
    let Some(draft) = &message.prepared else {
        // The direct-send boundary cannot identify attachments. Desk invoice delivery needs
        // the exact Outreach draft that was reviewed.
        return Ok(if message.files { held() } else { None });
    };
    let (files, billing_workflow): (Option<String>, bool) = db.query_row(
        "SELECT step.files, EXISTS(SELECT 1 FROM market_installations inst, json_each(inst.items) item
              WHERE inst.workspace_id=?1 AND inst.kind='playbook' AND inst.ref_id='job-search-service'
                AND item.value ->> '$.key'='workflow:bill-agreed-fees'
                AND seq.created_by='workflow:' || (item.value ->> '$.id'))
         FROM outreach_steps step JOIN outreach_sequences seq ON seq.workspace_id=step.workspace_id
            AND seq.id=step.sequence_id
         WHERE step.workspace_id=?1 AND step.sequence_id=?2 AND step.id=?3",
        params![ws, draft.sequence, draft.step],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let Some(files) = files else { return Ok(if billing_workflow || message.files { held() } else { None }) };
    let mut stmt = db.prepare_cached(
        "SELECT paper.fields ->> '$.document', paper.fields ->> '$.sha256' = attached.value ->> '$.sha256'
            AND paper.fields ->> '$.format' = 'pdf' AND paper.archived_at IS NULL AND paper.merged_into IS NULL
         FROM objects paper
         JOIN json_each(?2) attached ON attached.value ->> '$.id'=paper.fields ->> '$.file_id'
         LEFT JOIN objects document ON document.workspace_id=paper.workspace_id
            AND document.id=paper.fields ->> '$.document'
         WHERE paper.workspace_id=?1 AND paper.type='document_file'
           AND (document.type='invoice' OR document.id IS NULL)",
    )?;
    let mut papers = stmt.query(params![ws, files])?;
    let Some(paper) = papers.next()? else { return Ok(if billing_workflow { held() } else { None }) };
    let invoice: Option<String> = paper.get(0)?;
    let exact: Option<bool> = paper.get(1)?;
    let file_count = serde_json::from_str::<Vec<Value>>(&files)?.len();
    let Some(invoice) = invoice
        .filter(|_| file_count == 1 && exact == Some(true) && message.files && message.purpose == "service")
    else {
        return Ok(held());
    };
    if papers.next()?.is_some() {
        return Ok(held());
    }
    match binding::check_fee_delivery(db, ws, &invoice, record, fields["customer"].as_str()) {
        Ok(()) => {}
        Err(e) if matches!(e.code, Code::Conflict | Code::NotFound) => return Ok(held()),
        Err(e) => return Err(e),
    }
    if another_letter(db, ws, draft, &invoice, record, &message.to.text())? {
        return Ok(held());
    }
    Ok(None)
}

fn another_letter(
    db: &Connection,
    ws: &str,
    draft: &Drafted<'_>,
    invoice: &str,
    record: &str,
    recipient: &str,
) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM outreach_steps other
         JOIN outreach_sequences seq ON seq.workspace_id=other.workspace_id AND seq.id=other.sequence_id
         JOIN outreach_steps current ON current.workspace_id=other.workspace_id AND current.id=?2
         JOIN json_each(other.files) attached
         JOIN objects paper ON paper.workspace_id=other.workspace_id AND paper.type='document_file'
           AND paper.fields ->> '$.file_id'=attached.value ->> '$.id' AND paper.fields ->> '$.document'=?3
         WHERE other.workspace_id=?1 AND other.id<>current.id AND (
            other.state IN ('sending','uncertain','sent') OR
            (other.rowid<current.rowid AND other.state IN ('draft','approved')
             AND seq.about_type='js_client' AND seq.about_id=?4 AND seq.address=?5
             AND seq.state IN ('needs_approval','active','paused','attention'))))",
        params![ws, draft.step, invoice, record, recipient],
        |r| r.get(0),
    )?)
}
