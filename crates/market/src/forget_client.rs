//! The job search desk can erase a departing candidate once their exact final notice has left.

use crate::{
    final_notice::{self, Notice},
    live, load,
    report::Report,
    runtime, store,
};
use chausar_kernel::forget::Forget;
use chausar_kernel::shown::Shown;
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, Facts, Op, Result, Setup};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};

pub(super) const TOOL: &str = "playbooks.erase_departing_client";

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
    let (fields, notice) = final_notice::receipt(db, ws, &i.record, &i.candidate)?.ok_or_else(no_notice)?;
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
        Op::new(Effect::Delete, TOOL, "Erase a departing candidate")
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
