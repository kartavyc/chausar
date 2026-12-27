//! The desk's profile and application questions are sent as one Outreach message. Bind the
//! candidate's reply to that message and the exact version in the same write as their answer.

use crate::db::opt;
use crate::evidence;
use crate::heard::{self, Heard, Proof};
use chausar_connect::inbox::{self, direct_email::SenderAuthentication};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Actor, Code, Error, Ms, NewEvent, Result, Tx};
use serde_json::json;

/// Tell the desk about an approval recorded outside its inbox workflow.
pub(crate) fn desk_approval(
    tx: &Tx,
    ws: &str,
    candidate: &str,
    kind: &str,
    id: &str,
    version: &str,
) -> Result<()> {
    let mut data = json!({"id": id, "version": version});
    // The candidate can see the card as soon as it is made, before the desk binds its email.
    // Save the version of the joining file so an answer cannot take over a later question.
    if kind == "profile"
        && opt(tx, "SELECT 1 FROM sqlite_schema WHERE type='table' AND name='objects'", [], |_| Ok(()))?
            .is_some()
        && let Some(client) = opt(
            tx,
            "SELECT id, version FROM objects WHERE workspace_id=?1 AND type='js_client'
             AND state='joining' AND archived_at IS NULL AND merged_into IS NULL
             AND fields ->> '$.candidate'=?2
             AND coalesce(fields ->> '$.asked', 'nothing') IN ('answers','nothing')
             AND coalesce(fields ->> '$.asked_about', '')=''
             AND coalesce(fields ->> '$.asked_version', '')=''
             AND coalesce(fields ->> '$.asked_sequence', '')=''
             AND coalesce(fields ->> '$.asked_message_version', '')=''
             LIMIT 1",
            [ws, candidate],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, u32>(1)?)),
        )?
    {
        data["early_profile"] = json!(client);
    }
    tx.emit(NewEvent::new(ws, "careers_reviews", kind, candidate, data))?;
    Ok(())
}

pub(crate) fn manages(db: &Connection, ws: &str, candidate: &str) -> Result<bool> {
    // A service candidate stays one even when the desk's editable file is unlinked or archived.
    let from_service: bool = db.query_row(
        "SELECT lead_id IS NOT NULL OR operator IS NOT NULL FROM careers_candidates
         WHERE workspace_id=? AND id=?",
        [ws, candidate],
        |r| r.get(0),
    )?;
    if from_service {
        return Ok(true);
    }
    // Business is optional in a standalone Careers installation.
    if opt(db, "SELECT 1 FROM sqlite_schema WHERE type='table' AND name='objects'", [], |_| Ok(()))?.is_none()
    {
        return Ok(false);
    }
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM objects o WHERE o.workspace_id=?1 AND o.type='js_client'
           AND (json_extract(o.fields,'$.candidate')=?2 OR EXISTS(
             SELECT 1 FROM object_changes h WHERE h.workspace_id=o.workspace_id AND h.object_id=o.id
               AND ((h.kind='created' AND json_extract(h.changes,'$.candidate')=?2)
                 OR (h.kind='updated' AND (json_extract(h.changes,'$.candidate.from')=?2
                                       OR json_extract(h.changes,'$.candidate.to')=?2)))
           )))",
        [ws, candidate],
        |r| r.get(0),
    )?)
}

pub(crate) struct Question<'a> {
    pub kind: &'static str,
    pub id: &'a str,
    pub version: &'a str,
    pub ready_at: Ms,
}

fn missing() -> Error {
    Error::conflict("Only the candidate can approve this.")
        .recovery("Show them this one by itself, and wait for their answer.")
}

pub(crate) fn reply(
    tx: &Tx,
    ws: &str,
    candidate: &str,
    question: Question<'_>,
    heard: &Heard,
    words: &str,
    authentication: Option<&SenderAuthentication>,
) -> Result<Proof> {
    let authentication = authentication.ok_or_else(missing)?;
    let reply = heard::employer_reply(authentication, tx, ws, candidate, heard)?.ok_or_else(missing)?;
    if reply.original.sent_at < question.ready_at || reply.answer.text.trim() != words.trim() {
        return Err(missing());
    }
    let receipt = reply.original.receipt_id.as_deref().ok_or_else(missing)?;
    // The record's current question must agree with the conditions covered by approval of
    // the actual sent email. Current record fields alone can be edited after a message goes.
    let exact: bool = tx.query_row(
        "SELECT EXISTS(
           SELECT 1 FROM objects o
           JOIN careers_candidates c ON c.workspace_id=o.workspace_id AND c.id=?2
           JOIN outreach_sequences s ON s.workspace_id=o.workspace_id
             AND s.id=json_extract(o.fields,'$.asked_sequence')
             AND s.about_type=o.type AND s.about_id=o.id AND s.channel IN (SELECT value FROM json_each(?9))
             AND s.address=c.email COLLATE NOCASE
           JOIN outreach_steps st ON st.workspace_id=s.workspace_id AND st.sequence_id=s.id
           JOIN inbox_threads t ON t.workspace_id=s.workspace_id AND t.id=?8
             AND t.connection_id=s.connection_id
           WHERE o.workspace_id=?1 AND o.type='js_client' AND o.archived_at IS NULL
             AND o.merged_into IS NULL AND json_extract(o.fields,'$.candidate')=?2
             AND json_extract(o.fields,'$.email')=c.email COLLATE NOCASE
             AND json_extract(o.fields,'$.asked')=?3 AND json_extract(o.fields,'$.asked_about')=?4
             AND json_extract(o.fields,'$.asked_version')=?5
             AND st.state='sent' AND st.message_id=?6 AND st.receipt_id=?7
             AND st.approved_fingerprint=json_extract(o.fields,'$.asked_message_version')
             AND NOT EXISTS (SELECT 1 FROM outreach_steps other
               WHERE other.sequence_id=s.id AND other.id<>st.id)
             AND json_array_length(st.only_while)=3
             AND (SELECT count(DISTINCT rule.value ->> '$.field') FROM json_each(st.only_while) rule
               WHERE rule.value ->> '$.id'=o.id AND (
                    (rule.value ->> '$.field'='asked' AND rule.value ->> '$.is'=?3)
                 OR (rule.value ->> '$.field'='asked_about' AND rule.value ->> '$.is'=?4)
                 OR (rule.value ->> '$.field'='asked_version' AND rule.value ->> '$.is'=?5)
               )
             )=3
         )",
        params![
            ws,
            candidate,
            question.kind,
            question.id,
            question.version,
            reply.original.id,
            receipt,
            reply.original.thread_id,
            serde_json::json!(chausar_kernel::address::EMAIL_CHANNELS).to_string()
        ],
        |r| r.get(0),
    )?;
    if !exact {
        return Err(missing());
    }
    // The provider matched this address in the same transaction. A later change
    // to the desk contact must not let the old invitation approve new work.
    let email = crate::candidates::get(tx, candidate)?.email.ok_or_else(missing)?;
    let address = chausar_kernel::address::Address::parse(&email, Some("email"))?;
    if crate::service_email::for_candidate(tx, ws, candidate)?
        .is_some_and(|current| current.address != address || current.at > reply.original.sent_at)
    {
        return Err(missing());
    }
    Ok(Proof {
        message_id: reply.answer.id,
        text: reply.answer.text,
        at: reply.received_at,
        email: Some(address),
    })
}

/// The answer belongs to this one version, even if the inbox message was kept under two kinds.
pub(crate) fn use_statement(tx: &Tx, ws: &str, id: &str, binding: &str, proof: Option<&str>) -> Result<()> {
    if tx.execute(
        "UPDATE careers_statements AS s SET used_for=?1
         WHERE workspace_id=?2 AND id=?3 AND proof IS ?4 AND (used_for IS NULL OR used_for=?1)
           AND NOT EXISTS(SELECT 1 FROM careers_statements other
             WHERE other.workspace_id=s.workspace_id AND other.proof=s.proof
               AND other.used_for IS NOT NULL AND other.used_for<>?1)",
        params![binding, ws, id, proof],
    )? != 1
    {
        return Err(Error::conflict("That message already answered something else.")
            .recovery("Show them this one by itself, and wait for their answer."));
    }
    Ok(())
}

pub(crate) fn affirmative(words: &str, kind: &str) -> bool {
    let words = words.trim().to_lowercase();
    let words = words.strip_suffix(['.', '!', '।']).unwrap_or(&words);
    matches!(words, "yes" | "haan" | "हाँ")
        || match kind {
            "profile" => matches!(words, "looks right" | "yes, that is right" | "yes, they are good"),
            "papers" => {
                matches!(words, "yes, submit this application" | "yes, that is right" | "yes, they are good")
            }
            _ => false,
        }
}

pub(crate) fn application(
    tx: &Tx,
    ws: &str,
    actor: &Actor,
    app: &crate::applications::Application,
    input: &crate::applications::Approve,
    ready_at: Ms,
    authentication: Option<&SenderAuthentication>,
) -> Result<&'static str> {
    let only_owner = || {
        Error::new(Code::Denied, "Only the candidate can approve this.")
            .recovery("Ask them to answer yes, or to approve it on their page.")
    };
    let (id, words) = match (&input.statement_id, &input.quote) {
        (Some(id), Some(words)) => (id, words),
        _ => return Err(only_owner()),
    };
    let said = evidence::own_words(tx, &app.candidate_id, id, words)?;
    if said.at < ready_at
        || said.at > tx.now
        || said.text.trim() != words.trim()
        || !affirmative(words, "papers")
    {
        return Err(missing());
    }
    let (said_by, proof): (String, Option<String>) = tx.query_row(
        "SELECT actor, proof FROM careers_statements WHERE workspace_id=? AND id=?",
        [ws, id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let by = match &proof {
        Some(message_id) => {
            let m = inbox::message(tx, ws, message_id)?;
            reply(
                tx,
                ws,
                &app.candidate_id,
                Question { kind: "papers", id: &app.id, version: &app.fingerprint, ready_at },
                &Heard { thread_id: m.thread_id, message_id: message_id.clone() },
                words,
                authentication,
            )?;
            "message"
        }
        None if matches!(actor, Actor::Owner)
            && said_by == "owner"
            && matches!(
                said.kind,
                evidence::StatementKind::Call
                    | evidence::StatementKind::Chat
                    | evidence::StatementKind::Email
            ) =>
        {
            "owner"
        }
        None => return Err(only_owner()),
    };
    use_statement(tx, ws, id, &format!("application:{}:{}", app.id, app.fingerprint), proof.as_deref())?;
    Ok(by)
}
