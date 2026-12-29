//! Taking one person out of these records. What they told us, and everything made from it, is
//! cleared. That work happened, when, and what it cost stays, so totals keep adding up.
//!
//! The person can be somebody looking for work, or somebody at an employer whose name is in a
//! candidate's emails. The first loses their whole record, the second every mention.

use crate::db::{all, opt, strings};
use crate::machines::*;
use crate::{interviews, stages, text};
use chausar_kernel::forget::{Copy, Forget, Forgotten, Kept, Known, scrub_table};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Code, Ctx, Error, JobCtx, JobHandler, Kernel, NewJob, Outcome, Result, Setup, Tx};
use serde::Deserialize;
use serde_json::json;

/// Erase a candidate here and in every other part of Chausar. How else they are known is found
/// through `also_known`, here and in every other part.
pub fn everywhere(c: &Ctx, id: &str, why: &str) -> Result<Forgotten> {
    let ws = c.workspace()?.to_string();
    let reference: String = c
        .read(|db| {
            opt(db, "SELECT ref FROM careers_candidates WHERE id=? AND workspace_id=?", [id, &ws], |r| {
                r.get(0)
            })
        })?
        .ok_or_else(|| Error::not_found("candidate", id))?;
    let who = Forget { workspace_id: ws.clone(), record_id: id.into(), ..Default::default() };
    let out = c.k.forget(&c.actor.to_string(), &who)?;
    c.write(|tx| {
        tx.execute(
            "UPDATE careers_tombstones SET reason=? WHERE workspace_id=? AND ref=?",
            params![why, ws, reference],
        )?;
        Ok(())
    })?;
    Ok(out)
}

/// Enforce the documented retention deadline even if no departure notice can be delivered.
pub(super) fn expire(c: &Ctx, id: &str) -> Result<()> {
    let ws = c.workspace()?;
    let who = Forget { workspace_id: ws.into(), record_id: id.into(), ..Default::default() };
    let mut still_due = true;
    let result = c.k.forget_held(&c.actor.to_string(), &who, |tx, person| {
        // Check activity again with the records locked, including any other candidate file
        // the privacy lookup would clear along with this one.
        let ids = serde_json::to_string(&person.ids())?;
        let cutoff = tx.now - stages::RETENTION;
        still_due = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM careers_candidates WHERE workspace_id=?1 AND id=?2
                        AND name<>'Erased' AND last_activity_at<=?3)
               AND NOT EXISTS(SELECT 1 FROM careers_candidates WHERE workspace_id=?1 AND name<>'Erased'
                        AND id IN (SELECT value FROM json_each(?4)) AND last_activity_at>?3)",
            params![ws, id, cutoff, ids],
            |r| r.get(0),
        )?;
        if !still_due {
            return Err(Error::conflict("This record changed since you opened it."));
        }
        for candidate in strings(
            tx,
            "SELECT id FROM careers_candidates WHERE workspace_id=?1 AND name<>'Erased'
             AND id IN (SELECT value FROM json_each(?2))",
            params![ws, ids],
        )? {
            drop(tombstone(tx, ws, &candidate, "no activity for six months")?);
        }
        Ok(())
    });
    if still_due { result.map(drop) } else { Ok(()) }
}

/// Published desk versions and approvals already waiting may still name the general operation.
pub fn require_desk_notice(c: &Ctx) -> Result<()> {
    let Some(id) = c.actor.workflow_id() else { return Ok(()) };
    if c.k.ops().get("workflows.get").is_none() {
        return Ok(());
    }
    let ws = c.workspace()?;
    if c.read(|db| {
        Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM workflows WHERE workspace_id=? AND id=? AND origin='playbook:job-search-service')",
            [ws, id],
            |r| r.get::<_, bool>(0),
        )?)
    })? {
        return Err(Error::new(Code::NotAllowedNow, "The job search desk must check the last letter before erasing a candidate.")
            .recovery("Update the job search playbook and run the erasure workflow again."));
    }
    Ok(())
}

/// Text that can mention anybody: an employer's contact, a referee, a colleague.
#[rustfmt::skip]
const MENTIONS: &[(&str, &str, &[&str])] = &[
    ("careers_statements", "id", &["text"]),
    ("careers_evidence", "id", &["text", "quote", "settled_how"]),
    ("careers_constraints", "id", &["value", "quote", "ended_why"]),
    ("careers_profile_cards", "id", &["lines"]),
    ("careers_questions", "id", &["text", "options", "data", "answer"]),
    ("careers_flags", "id", &["summary", "decision"]),
    ("careers_todos", "id", &["detail", "data", "note"]),
    ("careers_refusals", "id", &["what", "why"]),
    ("careers_candidates", "id", &["waiting_for", "close_reason"]),
    ("careers_clocks", "id", &["reason"]),
    ("careers_stage_log", "id", &["reason"]),
    ("careers_leads", "id", &["data", "breakdown", "flagged"]),
    ("careers_lead_submissions", "id", &["data"]),
    ("careers_signals", "id", &["summary"]),
    ("careers_dossiers", "company_id", &["facts"]),
    ("careers_roles", "id", &["text"]),
    ("careers_opportunities", "id", &["summary", "reasons", "gaps", "decline_reason", "decided_how", "contact_name", "contact_email", "close_reason"]),
    ("careers_documents", "id", &["lines", "problems", "changes", "approved_how"]),
    ("careers_applications", "id", &["pack", "approved", "approved_how", "reference", "close_reason"]),
    ("careers_sends", "id", &["recipient"]),
    ("careers_replies", "id", &["sender", "subject"]),
    ("careers_outreach", "sequence_id", &["recipient", "ended_why"]),
    ("careers_interviews", "id", &["place", "evidence", "outcome_evidence", "cancel_reason"]),
    ("careers_reports", "id", &["body"]),
    ("careers_page_answers", "id", &["value", "note"]),
    ("careers_settings", "key", &["value"]),
    ("careers_imports", "id", &["options", "report", "problem"]),
    ("careers_notices", "id", &["vars", "problem"]),
    ("careers_lookups", "id", &["query", "found", "problem"]),
    ("careers_policies", "id", &["text"]),
];

/// The candidates and sign-ups that are this person: the same record, number or email.
fn them(c: &Connection, f: &Forget) -> Result<(Vec<String>, Vec<String>)> {
    let ws = f.workspace_id.as_str();
    let mut ways: Vec<String> = f.addresses.iter().map(|a| a.trim().to_lowercase()).collect();
    ways.extend(f.addresses.iter().filter_map(|a| text::phone(a)));
    let (ids, ways) = (serde_json::to_string(&f.ids())?, serde_json::to_string(&ways)?);
    Ok((
        strings(
            c,
            "SELECT id FROM careers_candidates WHERE workspace_id=?1 AND name!='Erased' AND (id IN (SELECT value FROM json_each(?2)) OR phone IN (SELECT value FROM json_each(?3)) OR lower(email) IN (SELECT value FROM json_each(?3)))",
            params![ws, ids, ways],
        )?,
        strings(
            c,
            "SELECT id FROM careers_leads WHERE workspace_id=?1 AND name!='Erased' AND (id IN (SELECT value FROM json_each(?2)) OR phone IN (SELECT value FROM json_each(?3)) OR lower(json_extract(data,'$.email')) IN (SELECT value FROM json_each(?3)))",
            params![ws, ids, ways],
        )?,
    ))
}

/// A reviewed Switchkar fee binds a buyer to the candidate even after their addresses change.
pub(super) fn reviewed_fee_parties(c: &Connection, ws: &str, ids: &[&str]) -> Result<Vec<String>> {
    let pairs: Vec<[String; 2]> = all(
        c,
        "SELECT DISTINCT candidate.id, buyer.id FROM objects desk
         JOIN careers_candidates candidate ON candidate.workspace_id=desk.workspace_id
            AND candidate.id=desk.fields ->> '$.candidate' AND candidate.ref=desk.fields ->> '$.ref'
         JOIN objects buyer ON buyer.workspace_id=desk.workspace_id AND buyer.type='customer'
            AND buyer.id=desk.fields ->> '$.customer'
         JOIN object_changes review ON review.workspace_id=desk.workspace_id AND review.object_id=desk.id
            AND review.kind='updated' AND review.source='playbooks.job_search_fee_bind:price_reviewed'
            AND review.changes ->> '$.customer.to'=buyer.id
            AND json_type(review.changes,'$.fee_charge.to')='text'
         WHERE desk.workspace_id=?1 AND desk.type='js_client' AND desk.merged_into IS NULL
           AND candidate.name<>'Erased'
           AND (candidate.id IN (SELECT value FROM json_each(?2))
                OR buyer.id IN (SELECT value FROM json_each(?2)))
           AND NOT EXISTS (SELECT 1 FROM object_changes later
               WHERE later.workspace_id=desk.workspace_id AND later.object_id=desk.id AND later.id>review.id
                 AND (json_type(later.changes,'$.candidate') IS NOT NULL
                      OR json_type(later.changes,'$.ref') IS NOT NULL))",
        params![ws, serde_json::to_string(ids)?],
        |r| Ok([r.get(0)?, r.get(1)?]),
    )?;
    Ok(pairs.into_iter().flatten().collect())
}

/// What else this module knows about the same person: how to reach them, the sign-up they came
/// from, and the copies of their records that others can see.
pub fn also_known(c: &Connection, f: &Forget) -> Result<Known> {
    let (candidates, leads) = them(c, f)?;
    let ws = f.workspace_id.as_str();
    let mut k = Known::default();
    let has_desk =
        opt(c, "SELECT 1 FROM sqlite_schema WHERE name='objects' AND type='table'", [], |_| Ok(()))?
            .is_some();
    if has_desk {
        k.record_ids.extend(reviewed_fee_parties(c, ws, &f.ids())?);
    }
    for id in candidates {
        if has_desk {
            k.record_ids.extend(strings(
                c,
                "SELECT o.id FROM objects o JOIN careers_candidates c
                   ON c.workspace_id=o.workspace_id AND c.id=o.fields ->> '$.candidate'
                  AND c.ref=o.fields ->> '$.ref'
                 WHERE o.workspace_id=? AND c.id=? AND o.type='js_client'",
                [ws, &id],
            )?);
        }
        let (name, phone, email, signup): (String, Option<String>, Option<String>, Option<String>) = c
            .query_row(
                "SELECT name, phone, email, lead_id FROM careers_candidates WHERE id=?",
                [&id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
        k.names.push(name);
        k.addresses.extend(phone.into_iter().chain(email));
        k.record_ids.extend(signup);
        for (type_, table) in [("application", "careers_applications"), ("interview", "careers_interviews")] {
            let sql = format!("SELECT id FROM {table} WHERE candidate_id=?");
            k.copies
                .extend(strings(c, &sql, [&id])?.into_iter().map(|key| Copy { type_: type_.into(), key }));
        }
        k.copies.push(Copy { type_: "candidate".into(), key: id.clone() });
        k.record_ids.push(id);
    }
    for id in leads {
        let (name, phone, email): (String, String, Option<String>) = c.query_row(
            "SELECT name, phone, json_extract(data,'$.email') FROM careers_leads WHERE id=?",
            [&id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        k.names.push(name);
        k.addresses.push(phone);
        k.addresses.extend(email);
        k.record_ids.push(id);
    }
    Ok(k)
}

/// This module's part of forgetting a person, inside the transaction every module shares.
pub fn forget(tx: &Tx, f: &Forget) -> Result<Vec<Kept>> {
    let ws = f.workspace_id.as_str();
    let (mine, leads) = them(tx, f)?;
    let mut kept = vec![];
    for id in &mine {
        kept.extend(candidate(tx, ws, id, "they asked to be forgotten")?);
    }
    for id in leads {
        lead(tx, &id)?;
    }
    let values = f.values();
    for (table, key, cols) in MENTIONS {
        scrub_table(tx, table, key, cols, Some(ws), &values)?;
    }
    Ok(kept)
}

/// Somebody who signed up. The number goes; the row stays so counts of sign-ups stay true.
fn lead(tx: &Tx, id: &str) -> Result<()> {
    let state: String = tx.query_row("SELECT state FROM careers_leads WHERE id=?", [id], |r| r.get(0))?;
    if matches!(state.as_str(), "new" | "scored" | "flagged") {
        tx.advance::<LeadMachine>(id, LeadEvent::Decline, Some("erased"))?;
    }
    tx.execute("DELETE FROM careers_lead_submissions WHERE lead_id=?", [id])?;
    tx.execute("UPDATE careers_leads SET name='Erased', phone='erased:'||id, data='{}', breakdown='[]', flagged=NULL WHERE id=?", [id])?;
    Ok(())
}

fn tombstone(tx: &Tx, ws: &str, id: &str, why: &str) -> Result<Option<String>> {
    let (reference, phone, signup): (String, Option<String>, Option<String>) =
        tx.query_row("SELECT ref, phone, lead_id FROM careers_candidates WHERE id=?", [id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
    tx.execute(
        "INSERT INTO careers_tombstones VALUES(?,?,?,?,?) ON CONFLICT DO NOTHING",
        params![ws, reference, phone.as_deref().map(text::sha), why, tx.now],
    )?;
    Ok(signup)
}

/// Clear one candidate. The fingerprint left behind stops them being taken on again by mistake.
fn candidate(tx: &Tx, ws: &str, id: &str, why: &str) -> Result<Vec<Kept>> {
    for i in strings(
        tx,
        "SELECT id FROM careers_interviews WHERE candidate_id=? AND state IN ('proposed','scheduled','confirmed')",
        [id],
    )? {
        interviews::cancel(tx, ws, &i, why, &crate::heard::named(tx.actor()))?;
    }
    if stages::stage(tx, id)? != Stage::Closed {
        stages::close(tx, ws, id, why)?;
    }
    let signup = tombstone(tx, ws, id, why)?;
    // The files themselves belong to the files module, so they are deleted through it.
    let files = strings(
        tx,
        "SELECT file_id FROM careers_documents WHERE candidate_id=?1 AND file_id IS NOT NULL UNION SELECT ref FROM careers_statements WHERE candidate_id=?1 AND kind='cv' AND ref IS NOT NULL",
        [id],
    )?;
    let count = files.len();
    for x in files {
        tx.enqueue(
            NewJob::new(ws, "careers.forget_file", json!({ "file_id": x }))
                .dedupe(format!("careers.forget_file:{x}"))
                .attempts(6),
        )?;
    }
    let past = all(
        tx,
        "SELECT 1 FROM careers_interviews WHERE candidate_id=? AND calendar_event IS NOT NULL AND state!='cancelled'",
        [id],
        |_| Ok(()),
    )?
    .len();
    for sql in CLEAR {
        tx.execute(sql, [id])?;
    }
    // Interview preparation quotes their claims.
    tx.execute(
        "DELETE FROM careers_settings WHERE workspace_id=?1 AND key IN (SELECT 'prep.'||id FROM careers_interviews WHERE candidate_id=?2)",
        [ws, id],
    )?;
    tx.execute(
        "DELETE FROM careers_settings WHERE workspace_id=? AND (key GLOB 'payment:*' OR key GLOB 'payment_check:*') AND json_extract(value,'$.candidate_id')=?",
        [ws, id],
    )?;
    if let Some(l) = signup {
        lead(tx, &l)?;
    }
    // Their own words also explain moves between states, and can sit in what was announced.
    for t in OWN {
        tx.execute(
            &format!("UPDATE events SET data='{{\"forgotten\":true}}' WHERE entity_id IN (SELECT id FROM {t} WHERE candidate_id=?)"),
            [id],
        )?;
        tx.execute(
            &format!("UPDATE transitions SET reason=NULL WHERE reason IS NOT NULL AND entity_id IN (SELECT id FROM {t} WHERE candidate_id=?)"),
            [id],
        )?;
    }
    tx.execute("UPDATE transitions SET reason=NULL WHERE entity_id=?", [id])?;
    crate::db::changed(tx, ws, "careers_candidates", id, "erased")?;
    let mut kept = vec![
        Kept {
            what: "A one-way fingerprint of their phone number".into(),
            why: "It stops them being taken on again by mistake. The number cannot be read from it.".into(),
        },
        Kept {
            what: "That applications, emails and interviews happened, with their dates and costs".into(),
            why: "Your totals stay right. Nothing in them says who it was for.".into(),
        },
    ];
    if count > 0 {
        kept.push(Kept {
            what: format!(
                "For a moment: {count} {} with their CV or letters",
                if count == 1 { "file" } else { "files" }
            ),
            why: "Deleted for good right after this, even where this list says a file was left.".into(),
        });
    }
    if past > 0 {
        kept.push(Kept {
            what: format!(
                "{past} past {} in your calendar under their name",
                if past == 1 { "interview" } else { "interviews" }
            ),
            why: "Your calendar is kept by its own service. Delete them there if you want them gone.".into(),
        });
    }
    Ok(kept)
}

const OWN: &[&str] = &[
    "careers_evidence",
    "careers_questions",
    "careers_flags",
    "careers_todos",
    "careers_opportunities",
    "careers_documents",
    "careers_applications",
    "careers_interviews",
    "careers_pages",
    "careers_notices",
    "careers_strangers",
];
#[rustfmt::skip]
const CLEAR: &[&str] = &[
    "UPDATE careers_candidates SET name='Erased', phone=NULL, email=NULL, waiting_for=NULL, close_reason='erased', consent_at=NULL, record_id=NULL WHERE id=?",
    "UPDATE careers_clocks SET reason=NULL WHERE id=?",
    "UPDATE careers_stage_log SET reason=NULL WHERE candidate_id=?",
    "UPDATE careers_statements SET text='', ref=NULL WHERE candidate_id=?",
    "DELETE FROM careers_approach_questions WHERE candidate_id=?",
    "UPDATE careers_evidence SET text='', quote='', settled_how=NULL WHERE candidate_id=?",
    "UPDATE careers_constraints SET value='null', quote=NULL, ended_why=NULL, ended_at=coalesce(ended_at, created_at) WHERE candidate_id=?",
    "DELETE FROM careers_profile_cards WHERE candidate_id=?",
    "UPDATE careers_questions SET text='', answer=NULL, data='{}', options='[]' WHERE candidate_id=?",
    "UPDATE careers_documents SET lines='[]', changes='[]', problems='[]', approved_how=NULL, file_id=NULL, file_sha=NULL WHERE candidate_id=?",
    "UPDATE careers_applications SET pack='{}', reference=NULL, approved=NULL, approved_how=NULL, close_reason=NULL WHERE candidate_id=?",
    "UPDATE careers_opportunities SET summary=NULL, reasons='[]', gaps='[]', fit=NULL, decline_reason=NULL, decided_how=NULL, close_reason=NULL, contact_name=NULL, contact_email=NULL WHERE candidate_id=?",
    "UPDATE careers_replies SET subject=NULL, sender='' WHERE candidate_id=?",
    "UPDATE careers_interviews SET evidence=NULL, outcome_evidence=NULL, place=NULL, cancel_reason=NULL, slots='[]' WHERE candidate_id=?",
    "DELETE FROM careers_availability WHERE candidate_id=?",
    "UPDATE careers_todos SET detail='', data='{}', note=NULL WHERE candidate_id=?",
    "UPDATE careers_flags SET summary='', decision=NULL WHERE candidate_id=?",
    "UPDATE careers_notices SET vars='{}', problem=NULL WHERE candidate_id=?",
    "UPDATE careers_strangers SET topics='[]' WHERE candidate_id=?",
    "DELETE FROM careers_reports WHERE candidate_id=?",
    "DELETE FROM careers_employers WHERE candidate_id=?",
    "DELETE FROM careers_watches WHERE candidate_id=?",
    "DELETE FROM careers_terms WHERE candidate_id=?",
    "UPDATE careers_page_answers SET value=NULL, note=NULL WHERE page_id IN (SELECT id FROM careers_pages WHERE candidate_id=?)",
];

/// Deletes a file they gave us or one made for them, with every version of it.
struct ForgetFile;
#[derive(Deserialize)]
struct FileId {
    file_id: String,
}
#[async_trait::async_trait]
impl JobHandler for ForgetFile {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let p: FileId = job.payload()?;
        if job.k.ops().get("files.purge").is_none() {
            return Outcome::done();
        }
        // A file that is already in the trash, or gone, is not found here.
        match job.call("files.get", json!({ "id": p.file_id })).await {
            Ok(f) => {
                let gone = job.call("files.remove", json!({ "path": f["path"] })).await;
                gone.map(|_| ()).or_else(|e| if e.code == Code::NotFound { Ok(()) } else { Err(e) })?;
            }
            Err(e) if e.code == Code::NotFound => {}
            Err(e) => return Err(e),
        }
        match job.call("files.purge", json!({ "id": p.file_id })).await {
            Err(e) if e.code != Code::NotFound => Err(e),
            _ => Outcome::done(),
        }
    }
    async fn gave_up(&self, k: &Kernel, job: &chausar_kernel::job::Job, error: &Error) {
        let Some(ws) = job.workspace_id.clone() else { return };
        let done = k.db().write_as("system:careers", |tx| {
            let what = format!("A file of somebody who was erased could not be deleted: {}. Find it in Files and delete it for good.", error.message);
            crate::flags::raise(tx, &ws, None, "data", &format!("forget_file:{}", job.id), &what)
        });
        if let Err(e) = done {
            tracing::error!(error = %e.message, "could not record a file that was not deleted");
        }
    }
}
pub fn register(s: &mut Setup) {
    s.job("careers.forget_file", ForgetFile);
}
