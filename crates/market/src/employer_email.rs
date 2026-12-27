//! The desk record reflects a question or approval kept by Careers and Outreach.

use chausar_kernel::rusqlite::{Connection, OptionalExtension, named_params};
use chausar_kernel::{Actor, Code, Error, RecordStage, Result};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

pub(super) fn check_stage(c: &Connection, ws: &str, stage: &RecordStage<'_>) -> Result<Map<String, Value>> {
    if stage.type_ != "js_email" || !matches!(stage.to, "shown" | "agreed" | "answered") {
        return Ok(Map::new());
    }
    let event = match (stage.actor, stage.event, stage.to) {
        (Actor::Workflow { .. }, Some("show"), "shown") => "show",
        (Actor::Workflow { .. }, Some(event @ ("agree" | "confirm")), "agreed") => event,
        (Actor::Workflow { .. }, Some("answer"), "answered") => "answer",
        _ => {
            return Err(Error::new(
                Code::Denied,
                "Use the job search workflow to record this employer email stage.",
            ));
        }
    };
    if matches!(event, "confirm" | "answer") {
        return match released(c, ws, stage, event)? {
            Some(fields) => Ok(fields),
            None if event == "answer" => {
                Err(Error::new(Code::NotAllowedNow, "The linked employer email has no reply yet."))
            }
            None => Err(question_needed()),
        };
    }
    check_question(c, ws, stage, event)?;
    Ok(Map::new())
}

fn question_needed() -> Error {
    Error::new(
        Code::NotAllowedNow,
        "The linked email does not have the exact question or approval needed for this stage.",
    )
}

fn released(
    c: &Connection,
    ws: &str,
    stage: &RecordStage<'_>,
    event: &str,
) -> Result<Option<Map<String, Value>>> {
    let field = |key: &str| stage.fields.get(key).and_then(Value::as_str);
    // The revision that was approved or sent is the source for the Desk copy. A reply must
    // be the specific message Outreach matched to that sequence after an approved send.
    let fields: Option<String> = c
        .query_row(
            "SELECT json_object(
                'job', job.id, 'company', job.company, 'to_email', draft.address, 'to_name', draft.name,
                'subject', step.subject, 'text', step.text, 'step', q.step, 'fingerprint', q.fingerprint,
                'question', q.id,
                'question_sequence', CASE WHEN q.id=:desk_question AND q.direct=0 THEN :desk_mail END,
                'shown_text', CASE WHEN q.id=:desk_question AND q.direct=0 THEN :desk_shown END
             )
             FROM outreach_sequences draft
             JOIN careers_outreach a ON a.workspace_id=draft.workspace_id AND a.sequence_id=draft.id
                AND a.recipient=draft.address
             JOIN careers_candidates candidate ON candidate.workspace_id=a.workspace_id
                AND candidate.id=a.candidate_id AND candidate.record_id=draft.about_id
             JOIN careers_opportunities job ON job.workspace_id=a.workspace_id AND job.id=a.opportunity_id
                AND job.candidate_id=a.candidate_id
             JOIN objects client ON client.workspace_id=a.workspace_id AND client.id=:client
                AND client.type='js_client' AND client.fields ->> '$.candidate'=candidate.id
                AND client.fields ->> '$.ref'=candidate.ref
                AND client.archived_at IS NULL AND client.merged_into IS NULL
             JOIN outreach_steps step ON step.workspace_id=draft.workspace_id AND step.sequence_id=draft.id
             JOIN careers_approach_questions q ON q.workspace_id=a.workspace_id AND q.sequence_id=draft.id
                AND q.candidate_id=a.candidate_id AND (q.step IS NULL OR q.step=step.n)
                AND q.asked_at BETWEEN step.revised_at AND step.approved_at
             JOIN careers_statements s ON s.id=q.answer_statement AND s.workspace_id=q.workspace_id
                AND s.candidate_id=q.candidate_id AND s.used_for=json_object('employer_question',q.id)
             LEFT JOIN outreach_replies reply ON reply.workspace_id=draft.workspace_id
                AND reply.sequence_id=draft.id AND reply.id=:reply AND reply.state='done'
                AND reply.kind IN ('reply','stop')
             WHERE draft.workspace_id=:ws AND draft.id=:draft AND draft.purpose='job_application'
               AND draft.about_type='candidate'
               AND EXISTS(SELECT 1 FROM json_each(q.versions) v WHERE v.value=step.approved_fingerprint)
               AND ((q.direct=1 AND s.actor='owner' AND q.answer_ref IS NULL)
                 OR (q.direct=0 AND q.answer_ref GLOB 'authenticated:*'))
               AND ((:event='confirm' AND step.n=1
                    AND step.state IN ('approved','sending','sent','uncertain','bounced'))
                 OR (:event='answer' AND reply.received_at>=step.sent_at AND NOT EXISTS (
                    SELECT 1 FROM transitions t WHERE t.workspace_id=draft.workspace_id
                      AND t.machine='object:js_email' AND t.event='answer' AND t.reason=reply.id
                 )))
             ORDER BY step.n DESC, q.asked_at DESC, q.id DESC LIMIT 1",
            named_params! {
                ":ws": ws, ":draft": field("sequence"), ":client": field("client"), ":event": event,
                ":reply": stage.reason, ":desk_question": field("question"),
                ":desk_mail": field("question_sequence"), ":desk_shown": field("shown_text"),
            },
            |r| r.get(0),
        )
        .optional()?;
    fields.map(|fields| serde_json::from_str(&fields).map_err(Error::from)).transpose()
}

fn check_question(c: &Connection, ws: &str, stage: &RecordStage<'_>, event: &str) -> Result<()> {
    let field = |key: &str| stage.fields.get(key).and_then(Value::as_str);
    let approved = c
        .prepare_cached(
            "SELECT q.content, mail_step.subject, mail_step.text
             FROM objects client
             JOIN careers_outreach a ON a.workspace_id=client.workspace_id
                AND a.candidate_id=client.fields ->> '$.candidate'
             JOIN outreach_sequences draft ON draft.workspace_id=a.workspace_id AND draft.id=a.sequence_id
             JOIN outreach_steps step ON step.workspace_id=draft.workspace_id AND step.sequence_id=draft.id
             JOIN careers_approach_questions q ON q.workspace_id=a.workspace_id AND q.candidate_id=a.candidate_id
                AND q.sequence_id=draft.id AND q.asked_at>=step.revised_at
             LEFT JOIN outreach_sequences mail ON mail.workspace_id=client.workspace_id AND mail.id=:mail
                AND mail.about_type='js_client' AND mail.about_id=client.id AND mail.purpose='service'
                AND mail.channel IN (SELECT value FROM json_each(:channels))
                AND mail.address=client.fields ->> '$.email'
             LEFT JOIN outreach_steps mail_step ON mail_step.workspace_id=mail.workspace_id
                AND mail_step.sequence_id=mail.id AND mail_step.n=1
             WHERE client.workspace_id=:ws AND client.id=:client AND client.type='js_client'
               AND client.archived_at IS NULL AND client.merged_into IS NULL
               AND draft.id=:draft AND draft.purpose='job_application' AND draft.address=:recipient
               AND a.recipient=draft.address
               AND a.opportunity_id=:job AND step.n=coalesce(:step, 1)
               AND step.subject IS :subject AND step.text=:text AND length(trim(step.text))>0
               AND q.step IS :step AND q.fingerprint=:fingerprint
               AND q.id=:question AND q.direct=0 AND step.text=:shown
               AND mail_step.state NOT IN ('cancelled','skipped')
               AND (:event='show' OR EXISTS (
                 SELECT 1 FROM careers_statements s
                 WHERE s.id=q.answer_statement AND s.workspace_id=q.workspace_id AND s.candidate_id=q.candidate_id
                   AND s.used_for=json_object('employer_question',q.id)
                   AND q.answer_ref GLOB 'authenticated:*'
               ))",
        )?
        .query(named_params! {
            ":ws": ws, ":client": field("client"), ":draft": field("sequence"),
            ":recipient": field("to_email"), ":job": field("job"),
            ":step": stage.fields.get("step").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()),
            ":subject": field("subject"), ":text": field("text"), ":shown": field("shown_text"),
            ":fingerprint": field("fingerprint"), ":question": field("question"),
            ":channels": json!(chausar_kernel::address::EMAIL_CHANNELS).to_string(),
            ":mail": field("question_sequence"), ":event": event,
        })?
        .mapped(|row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?, row.get::<_, Option<String>>(2)?)))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    // An editable desk record cannot attest to the question text. Compare the prepared
    // Outreach message with the exact question Careers recorded, using its mail normalization.
    if approved.into_iter().any(|(content, subject, text)| {
        subject.zip(text).is_some_and(|(subject, text)| {
            let words = json!([subject, text.replace("\r\n", "\n").trim_end()]);
            content == hex::encode(Sha256::digest(words.to_string().as_bytes()))
        })
    }) {
        return Ok(());
    }
    Err(question_needed())
}
