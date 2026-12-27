//! The desk record reflects a question or approval kept by Careers and Outreach.

use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Actor, Code, Error, RecordStage, Result};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(super) fn check_stage(c: &Connection, ws: &str, stage: &RecordStage<'_>) -> Result<()> {
    if stage.type_ != "js_email" || !matches!(stage.to, "shown" | "agreed" | "answered") {
        return Ok(());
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
    let field = |key: &str| stage.fields.get(key).and_then(Value::as_str);
    // An answered email also counts as approved in the desk's measures. A reply must have
    // reached the linked Outreach conversation after a message actually left.
    if event == "answer" {
        let replied = c.query_row(
            "SELECT EXISTS(
               SELECT 1 FROM outreach_sequences draft
               JOIN outreach_steps step ON step.workspace_id=draft.workspace_id AND step.sequence_id=draft.id
               JOIN outreach_replies r ON r.workspace_id=draft.workspace_id AND r.sequence_id=draft.id
               WHERE draft.workspace_id=?1 AND draft.id=?2 AND draft.purpose='job_application'
                 AND draft.address=?3 AND r.kind IN ('reply','stop')
                 AND r.received_at>=coalesce(step.sent_at,step.sending_at)
                 AND step.subject IS ?4 AND step.text=?5
             )",
            params![ws, field("sequence"), field("to_email"), field("subject"), field("text")],
            |r| r.get::<_, bool>(0),
        )?;
        return if replied {
            Ok(())
        } else {
            Err(Error::new(Code::NotAllowedNow, "The linked employer email has no reply yet."))
        };
    }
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
               AND (
                 (:event='confirm' AND step.approved_at>=q.asked_at
                    AND step.state IN ('approved','sending','sent','uncertain','bounced')
                    AND EXISTS(SELECT 1 FROM json_each(q.versions) v WHERE v.value=step.approved_fingerprint))
                 OR (:event IN ('show','agree') AND q.id=:question AND q.direct=0
                    AND step.text=:shown AND mail_step.id IS NOT NULL
                    AND mail_step.state NOT IN ('cancelled','skipped'))
               )
               AND (:event='show' OR EXISTS (
                 SELECT 1 FROM careers_statements s
                 WHERE s.id=q.answer_statement AND s.workspace_id=q.workspace_id AND s.candidate_id=q.candidate_id
                   AND s.used_for=json_object('employer_question',q.id)
                   AND ((q.direct=1 AND s.actor='owner' AND q.answer_ref IS NULL)
                     OR (q.direct=0 AND q.answer_ref GLOB 'authenticated:*'))
               ))",
        )?
        .query(chausar_kernel::rusqlite::named_params! {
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
        event == "confirm"
            || subject.zip(text).is_some_and(|(subject, text)| {
                let words = json!([subject, text.replace("\r\n", "\n").trim_end()]);
                content == hex::encode(Sha256::digest(words.to_string().as_bytes()))
            })
    }) {
        return Ok(());
    }
    Err(Error::new(
        Code::NotAllowedNow,
        "The linked email does not have the exact question or approval needed for this stage.",
    ))
}
