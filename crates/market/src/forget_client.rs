//! The job search desk can erase a departing candidate once their exact final notice has left.

use crate::{final_notice, live, load, report::Report, runtime, store};
use chausar_kernel::forget::Forget;
use chausar_kernel::shown::Shown;
use chausar_kernel::{
    Actor, Code, Ctx, Effect, Error, Facts, Op, Result, Setup,
    address::{Address, EMAIL_CHANNELS},
};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "EraseDepartingClient")]
struct Input {
    installation: String,
    record: String,
    candidate: String,
}

impl Input {
    fn person(&self, ws: &str) -> Forget {
        Forget {
            workspace_id: ws.into(),
            record_id: self.candidate.clone(),
            other_ids: vec![self.record.clone()],
            ..Default::default()
        }
    }
}

#[derive(Serialize)]
struct Notice {
    name: String,
    recipient: String,
    sequence: String,
    step: String,
    message: String,
    receipt: String,
    subject: Option<String>,
    text: String,
}

impl Notice {
    fn digest(&self, person: &Forget) -> String {
        hex::encode(Sha256::digest(json!([self, person]).to_string().as_bytes()))
    }
}

fn no_notice() -> Error {
    Error::new(
        Code::NotAllowedNow,
        "The departing candidate needs a confirmed send receipt for their exact last letter.",
    )
    .recovery("Check the desk record, the linked candidate and the last letter, then start erasure again.")
}

fn allowed(c: &Ctx) -> Result<()> {
    // An agent run has its own candidate scope. The desk workflow and the owner can use this operation.
    if matches!(c.actor, Actor::Agent { .. }) {
        return Err(Error::new(Code::Denied, "Use the job search workflow to erase a departing candidate."));
    }
    Ok(())
}

fn confirmed(db: &Connection, ws: &str, i: &Input) -> Result<Notice> {
    let (fields, candidate_email, notice) = db
        .query_row(
            "SELECT desk.fields, candidate.email, candidate.name, seq.address, seq.id,
                    step.id, step.message_id, receipt.id, step.subject, step.text
             FROM objects desk
             JOIN careers_candidates candidate ON candidate.workspace_id=desk.workspace_id
                  AND candidate.id=desk.fields ->> '$.candidate'
             JOIN outreach_sequences seq ON seq.workspace_id=desk.workspace_id
                  AND seq.id=desk.fields ->> '$.final_notice_sequence'
                  AND seq.about_type=desk.type AND seq.about_id=desk.id AND seq.purpose='reply'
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
            params![ws, i.record, i.candidate, json!(EMAIL_CHANNELS).to_string()],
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
                    },
                ))
            },
        )
        .optional()?
        .ok_or_else(no_notice)?;
    let fields: Value = serde_json::from_str(&fields)?;
    let to = Address::parse(&notice.recipient, Some("email")).map_err(|_| no_notice())?;
    if fields["email"].as_str().and_then(|s| Address::parse(s, Some("email")).ok()).as_ref() != Some(&to)
        || Address::parse(&candidate_email, Some("email")).ok().as_ref() != Some(&to)
    {
        return Err(no_notice());
    }

    let inst = store::get(db, ws, &i.installation)?;
    if inst.kind != "playbook" || inst.ref_id != "job-search-service" {
        return Err(no_notice());
    }
    let pb = load::load(&inst.files, &mut Report::default()).ok_or_else(no_notice)?;
    let answers = inst.answers.into_iter().collect();
    let params = runtime::live_answers(&pb, &answers);
    let mut ctx = runtime::record_ctx("js_client", &live::plain(&fields), Some("leaving"), &params, None);
    ctx["record"]["id"] = json!(i.record);
    runtime::decorate(&pb, "js_client", &mut ctx, None);
    if !final_notice::matches_letter(&pb, &ctx, notice.subject.as_deref(), &notice.text) {
        return Err(no_notice());
    }
    Ok(notice)
}

fn preview(c: &Ctx, i: &Input) -> Result<(Notice, Forget)> {
    allowed(c)?;
    let ws = c.workspace()?;
    c.read(|db| Ok((confirmed(db, ws, i)?, c.k.recognise(db, &i.person(ws))?)))
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Delete, "playbooks.erase_departing_client", "Erase a departing candidate")
            .describe("Permanently erases the person across Chausar after confirming the job search desk's exact last letter was sent to them.")
            .owners_yes("The job search desk asks before permanently erasing a candidate.")
            .fixed_approval()
            .facts_in(|c, v| async move {
                Facts {
                    object_id: v["record"].as_str().map(str::to_string),
                    content: serde_json::from_value(v).ok().and_then(|i| preview(&c, &i).ok())
                        .map(|(notice, person)| notice.digest(&person)),
                    ..Default::default()
                }
            })
            .shows_or(|c, v| async move {
                let (notice, person) = preview(&c, &serde_json::from_value(v)?)?;
                let digest = notice.digest(&person);
                Ok(vec![
                    Shown::new("Candidate", format!("{} <{}>", notice.name, notice.recipient)),
                    Shown::new("Erasure", "Permanently erase this person's records, files and correspondence across Chausar. Issued invoices and a do-not-contact fingerprint are kept."),
                    Shown { digest: Some(digest), ..Shown::new("Last letter", format!("{}\n\n{}", notice.subject.unwrap_or_default(), notice.text)) },
                ])
            }),
        |c: Ctx, i: Input| async move {
            allowed(&c)?;
            let ws = c.workspace()?;
            let agreed = c.agreed()?;
            c.k.forget_held(&c.actor.to_string(), &i.person(ws), |tx, person| {
                c.hold_to_yes(tx)?;
                let digest = confirmed(tx, ws, &i)?.digest(person);
                // The transaction that clears the data must see the same person and proof as the yes.
                if let Some(facts) = &agreed
                    && (facts.content.as_deref() != Some(digest.as_str())
                        || !facts.shown.iter().any(|s| s.digest.as_deref() == Some(digest.as_str())))
                {
                    return Err(Error::conflict("The departing candidate or their last letter changed after approval."));
                }
                Ok(())
            })
        },
    );
}
