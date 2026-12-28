//! Desk mail can leave only while the candidate is still being served, except for their last letter.

use crate::{engine::billing, final_notice, job_search_fee, live, load, report::Report, runtime, store};
use chausar_kernel::address::Address;
use chausar_kernel::{Releasing, Result, Withheld};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

const ENDED: &str = "The service has ended for this candidate.";
const PAUSED: &str = "This candidate is paused.";

pub(super) fn withheld(c: &Connection, ws: &str, message: &Releasing<'_>) -> Result<Option<Withheld>> {
    let Some(("js_client", id)) = message.about else { return Ok(None) };
    let closed = || Some(Withheld::Never(ENDED.into()));
    let record = c
        .query_row(
            "SELECT state, fields FROM objects WHERE workspace_id=? AND id=? AND type='js_client'
             AND archived_at IS NULL AND merged_into IS NULL",
            params![ws, id],
            |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?;
    let Some((Some(state), fields)) = record else { return Ok(closed()) };
    let fields: Value = serde_json::from_str(&fields)?;
    let candidate = if let Some(reference) = fields["ref"].as_str() {
        c.query_row(
            "SELECT c.id, c.state, c.opted_out_at IS NOT NULL, coalesce(k.state='paused',0), c.email
             FROM careers_candidates c LEFT JOIN careers_clocks k ON k.workspace_id=c.workspace_id AND k.id=c.id
             WHERE c.workspace_id=? AND c.ref=?",
            params![ws, reference],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?, r.get::<_, bool>(3)?, r.get::<_, Option<String>>(4)?)),
        )
        .optional()?
    } else {
        None
    };
    let linked = fields["candidate"].as_str().filter(|id| !id.is_empty());
    match (state.as_str(), candidate.as_ref()) {
        ("enquired", None) if linked.is_none() && !message.files => Ok(None),
        ("enquired" | "invited" | "joining" | "active", Some((candidate, stage, false, paused, email)))
            if linked == Some(candidate.as_str()) && stage != "closed" =>
        {
            if let (Some(draft), Some((boundary, _))) =
                (&message.prepared, final_notice::lifecycle(c, ws, candidate)?)
                && !final_notice::prepared_after(c, ws, draft.sequence, boundary)?
            {
                return Ok(closed());
            }
            if *paused {
                return Ok(Some(Withheld::Never(PAUSED.into())));
            }
            if let Some(reason) = job_search_fee::withheld(c, ws, id, &fields, message)? {
                return Ok(Some(reason));
            }
            if message.files && !current_file_recipient(c, ws, id, &fields, email.as_deref(), message)? {
                return Ok(Some(Withheld::Never(
                    "Verify the candidate's private service email and confirm it in their Candidate file before preparing a new message.".into(),
                )));
            }
            billing::withhold_invoice_letter(c, ws, id, &fields, message)
        }
        ("leaving", Some((id, stage, false, _, _))) if linked == Some(id.as_str()) && stage == "closed" => {
            let Some((boundary, event)) = final_notice::lifecycle(c, ws, id)? else { return Ok(closed()) };
            if event != "close" {
                return Ok(closed());
            }
            final_letter(c, ws, message, &fields, boundary)
        }
        _ => Ok(closed()),
    }
}

fn current_file_recipient(
    c: &Connection,
    ws: &str,
    record: &str,
    fields: &Value,
    candidate_email: Option<&str>,
    message: &Releasing<'_>,
) -> Result<bool> {
    let Some(draft) = &message.prepared else { return Ok(false) };
    let exact = |email: Option<&str>| {
        email.and_then(|raw| Address::parse(raw, Some("email")).ok()).as_ref() == Some(message.to)
    };
    if fields["service_email_confirmed"] != true
        || !exact(fields["email"].as_str())
        || !exact(candidate_email)
    {
        return Ok(false);
    }
    // Careers checks the owner's confirmation. Even after reconfirmation, a draft with files
    // predating a change of address or identity must be prepared again. Event order also handles
    // a change and reversal within the same millisecond.
    c.query_row(
        "SELECT EXISTS (
           SELECT 1 FROM events prepared WHERE prepared.workspace_id=?1 AND prepared.entity_id=?2
             AND prepared.topic='outreach_sequences' AND prepared.kind='created'
             AND NOT EXISTS (SELECT 1 FROM events changed WHERE changed.workspace_id=?1 AND changed.seq>prepared.seq
                 AND ((changed.entity_id=?3 AND changed.topic='objects' AND changed.kind='updated'
                       AND EXISTS (SELECT 1 FROM json_each(changed.data -> '$.changed')
                                   WHERE value IN ('email','ref','candidate','service_email_confirmed')))
                      OR (changed.entity_id=?4 AND changed.topic='careers_candidates' AND changed.kind='changed'
                          AND changed.data ->> '$.what'='updated'))))
         AND NOT EXISTS (SELECT 1 FROM objects other WHERE other.workspace_id=?1 AND other.id<>?3
             AND other.type='js_client' AND other.archived_at IS NULL AND other.merged_into IS NULL
             AND (other.fields ->> '$.candidate'=?4 OR other.fields ->> '$.ref'=?5))",
        params![ws, draft.sequence, record, fields["candidate"].as_str(), fields["ref"].as_str()],
        |r| r.get(0),
    ).map_err(Into::into)
}

fn final_letter(
    c: &Connection,
    ws: &str,
    message: &Releasing<'_>,
    fields: &Value,
    closure: i64,
) -> Result<Option<Withheld>> {
    let closed = || Some(Withheld::Never(ENDED.into()));
    let Some(draft) = &message.prepared else { return Ok(closed()) };
    let recipient = fields["email"].as_str().and_then(|email| Address::parse(email, Some("email")).ok());
    if message.files
        || recipient.as_ref() != Some(message.to)
        || !final_notice::prepared_after(c, ws, draft.sequence, closure)?
    {
        return Ok(closed());
    }
    let (subject, body, created_by): (Option<String>, String, String) = c.query_row(
        "SELECT step.subject, step.text, seq.created_by FROM outreach_steps step
         JOIN outreach_sequences seq ON seq.id=step.sequence_id AND seq.workspace_id=step.workspace_id
         WHERE step.workspace_id=? AND step.sequence_id=? AND step.id=?",
        params![ws, draft.sequence, draft.step],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    if message.purpose != "reply"
        && !(message.purpose == "service" && created_by == "system:market.departure")
    {
        return Ok(closed());
    }
    let exact = store::list(c, ws, Some("playbook"))?.into_iter().any(|inst| {
        if inst.ref_id != "job-search-service"
            || !matches!(inst.state.as_str(), "installed" | "active" | "paused")
        {
            return false;
        }
        let Some(pb) = load::load(&inst.files, &mut Report::default()) else { return false };
        if pb.manifest.id != "job-search-service" {
            return false;
        }
        let answers = inst.answers.into_iter().collect();
        let params = runtime::live_answers(&pb, &answers);
        let mut ctx = runtime::record_ctx("js_client", &live::plain(fields), Some("leaving"), &params, None);
        runtime::decorate(&pb, "js_client", &mut ctx, None);
        final_notice::matches_letter(&pb, &ctx, subject.as_deref(), &body)
    });
    if !exact {
        return Ok(closed());
    }
    if fields["final_notice_sequence"].as_str() == Some(draft.sequence)
        && fields["final_notice_step"].as_str() == Some(draft.step)
    {
        return Ok(None);
    }
    // The workflow records these IDs after creating the draft. Approval and dispatch need both.
    Ok(Some(Withheld::NotYet(ENDED.into())))
}
