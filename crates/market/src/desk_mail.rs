//! Desk mail can leave only while the candidate is still being served, except for their last letter.

use crate::{live, load, report::Report, runtime, store};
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
            "SELECT c.id, c.state, c.opted_out_at IS NOT NULL, coalesce(k.state='paused',0)
             FROM careers_candidates c LEFT JOIN careers_clocks k ON k.workspace_id=c.workspace_id AND k.id=c.id
             WHERE c.workspace_id=? AND c.ref=?",
            params![ws, reference],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?, r.get::<_, bool>(3)?)),
        )
        .optional()?
    } else {
        None
    };
    let linked = fields["candidate"].as_str().filter(|id| !id.is_empty());
    match (state.as_str(), candidate.as_ref()) {
        ("enquired", None) if linked.is_none() => Ok(None),
        ("enquired" | "invited" | "joining" | "active", Some((id, stage, false, paused)))
            if linked == Some(id.as_str()) && stage != "closed" =>
        {
            Ok(paused.then(|| Withheld::Never(PAUSED.into())))
        }
        ("leaving", Some((id, stage, _, _))) if linked == Some(id.as_str()) && stage == "closed" => {
            final_letter(c, ws, message, &fields)
        }
        _ => Ok(closed()),
    }
}

fn final_letter(
    c: &Connection,
    ws: &str,
    message: &Releasing<'_>,
    fields: &Value,
) -> Result<Option<Withheld>> {
    let closed = || Some(Withheld::Never(ENDED.into()));
    let Some(draft) = &message.prepared else { return Ok(closed()) };
    let recipient = fields["email"].as_str().and_then(|email| Address::parse(email, Some("email")).ok());
    if message.purpose != "reply" || message.files || recipient.as_ref() != Some(message.to) {
        return Ok(closed());
    }
    let (subject, body): (Option<String>, String) = c.query_row(
        "SELECT subject, text FROM outreach_steps WHERE workspace_id=? AND sequence_id=? AND id=?",
        params![ws, draft.sequence, draft.step],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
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
        runtime::render(&pb, "last-letter", &ctx).is_ok_and(|letter| {
            subject.as_deref() == letter.subject.as_deref().map(str::trim) && body == letter.body
        })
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
