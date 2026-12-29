//! A candidate's direct answer is attached to the exact emails shown in Outreach.

use crate::approach::{ApproveStep, MAX_STEPS, PURPOSE};
use crate::db::opt;
use crate::evidence::{self, StatementKind};
use crate::{approach_mailbox, guard, heard, lint, project, text};
use chausar_connect::inbox::direct_email::SenderAuthentication;
use chausar_kernel::address::Address;
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Code, DAY, Error, Ms, Releasing, Result, Tx, Withheld, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const MISSING: &str = "The candidate has not approved this exact email.";
const ATTACHMENTS: &str = "Employer emails with attachments cannot be approved. Prepare the emails without files and ask the candidate again.";
const REPLY_BY: Ms = 7 * DAY;
const DIRECT_RECOVERY: &str = "Ask the candidate directly using the approval question with a code. The owner can record the whole reply with the code and review the email in Outreach.";
// Earlier inbox bindings had only a hash of the reply ID and did not establish sender identity.
const AUTHENTICATED_REPLY: &str = "authenticated:";

#[derive(Deserialize)]
pub(crate) struct Reviewed {
    approval: String,
    fingerprint: String,
    recipient: Recipient,
    from: Mailbox,
    sender: Option<String>,
    steps: Vec<Email>,
}

#[derive(Deserialize)]
struct Mailbox {
    connection_id: String,
}

#[derive(Deserialize)]
struct Recipient {
    address: String,
    name: Option<String>,
}

#[derive(Deserialize)]
struct Email {
    n: u32,
    state: String,
    fingerprint: String,
    revised_at: Ms,
    subject: Option<String>,
    text: String,
    when: Option<String>,
    #[serde(default)]
    files: Vec<Value>,
}

pub(crate) fn review(value: Value, step: Option<u32>, fingerprint: &str) -> Result<Reviewed> {
    let mut s: Reviewed = serde_json::from_value(value).map_err(Error::internal)?;
    let changed = || {
        Error::conflict("This changed after you read it, so it was not approved.")
            .recovery("Read it again and approve what it says now.")
    };
    match step {
        Some(n) => s.steps.retain(|x| x.state == "draft" && x.n == n && x.fingerprint == fingerprint),
        None if s.approval == "sequence" && s.fingerprint == fingerprint => {
            s.steps.retain(|x| x.state == "draft")
        }
        None => return Err(changed()),
    }
    // A restored draft may predate the limit on edits. Check the original step
    // numbers even when the candidate reviews only the remaining messages.
    if s.steps.iter().any(|x| !(1..=MAX_STEPS).contains(&(x.n as usize))) {
        return Err(Error::invalid("Write one to three emails."));
    }
    if s.steps.is_empty() || s.steps.iter().any(|x| x.revised_at <= 0) {
        return Err(changed());
    }
    if s.steps.iter().any(|x| !x.files.is_empty()) {
        return Err(Error::new(Code::NotAllowedNow, ATTACHMENTS));
    }
    Ok(s)
}

#[derive(Debug, Clone, Copy, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Language {
    #[default]
    En,
    Hi,
}

#[derive(Deserialize, JsonSchema)]
pub(crate) struct Ask {
    pub sequence_id: String,
    pub step: Option<u32>,
    pub fingerprint: String,
    #[serde(default)]
    language: Language,
    /// For the owner's conversation outside the inbox, ask for a reply with the question's code.
    #[serde(default)]
    pub direct: bool,
}

#[derive(Serialize, JsonSchema)]
pub(crate) struct Question {
    pub id: String,
    pub subject: String,
    pub text: String,
    pub code: Option<String>,
}

impl Reviewed {
    fn check_evidence(&self, c: &Connection, candidate: &str) -> Result<()> {
        for email in &self.steps {
            let words = format!("{}\n{}", email.subject.as_deref().unwrap_or_default(), email.text);
            let findings = lint::evidence_findings(c, candidate, &words, lint::Audience::Employer)?;
            if lint::blocked(&findings) {
                return Err(Error::conflict(lint::say(&findings)));
            }
        }
        Ok(())
    }

    fn versions(&self) -> String {
        json!(self.steps.iter().map(|email| &email.fingerprint).collect::<Vec<_>>()).to_string()
    }

    fn question(&self, id: String, company: &str, i: &Ask) -> Question {
        let hi = matches!(i.language, Language::Hi);
        let company = text::clip(&company.split_whitespace().collect::<Vec<_>>().join(" "), 100);
        let code = i.direct.then(|| answer_code(&id).to_owned());
        let answer = if hi { "हाँ" } else { "Yes" };
        let answer = code.as_ref().map_or(answer.to_owned(), |code| format!("{answer} {code}"));
        let (title, ask, from, to, email, subject) = if hi {
            (
                format!("क्या यह ईमेल आपके नाम से {company} को भेजें?"),
                "क्या हम नीचे दिए गए ईमेल आपके नाम से भेज सकते हैं? अगर आप सहमत हैं, तो इस सवाल का जवाब सिर्फ़",
                "भेजने वाला",
                "प्राप्तकर्ता",
                "ईमेल",
                "विषय",
            )
        } else {
            (
                format!("May this go to {company} in your name?"),
                "May we send the email below on your behalf? If you agree, reply directly to this question with only",
                "From",
                "To",
                "Email",
                "Subject",
            )
        };
        let ask = if !hi && self.steps.len() > 1 {
            "May we send the emails below on your behalf? If you agree, reply directly to this question with only"
        } else {
            ask
        };
        let mut body = if hi {
            format!("{ask} ‘{answer}’ लिखकर दें।")
        } else {
            format!("{ask} ‘{answer}’.")
        };
        let recipient = &self.recipient;
        let to_address = recipient
            .name
            .as_ref()
            .map_or_else(|| recipient.address.clone(), |name| format!("{name} <{}>", recipient.address));
        if let Some(sender) = &self.sender {
            body.push_str(&format!("\n\n{from}: {sender}"));
        }
        body.push_str(&format!("\n{to}: {to_address}"));
        for draft in &self.steps {
            body.push_str(&format!("\n\n{email} {}", draft.n));
            if let Some(when) = &draft.when {
                body.push_str(&format!("\n{when}"));
            }
            if let Some(words) = &draft.subject {
                body.push_str(&format!("\n{subject}: {words}"));
            }
            body.push_str(&format!("\n\n{}", draft.text));
        }
        Question { subject: format!("{title} [{}]", answer_code(&id)), text: body, id, code }
    }
}

fn answer_code(id: &str) -> &str {
    // The random tail distinguishes two questions, even when the same draft is asked about again.
    &id[id.len() - 12..]
}

fn content(subject: &str, body: &str) -> String {
    // Mail bodies can pick up CRLF and a final newline during transport.
    text::sha(&json!([subject, body.replace("\r\n", "\n").trim_end()]).to_string())
}

pub(crate) fn ask(
    tx: &Tx,
    ws: &str,
    candidate: &str,
    company: &str,
    i: &Ask,
    reviewed: &Reviewed,
) -> Result<Question> {
    approach_mailbox::require(tx, ws, candidate, &reviewed.from.connection_id)?;
    reviewed.check_evidence(tx, candidate)?;
    let versions = reviewed.versions();
    let language = match i.language {
        Language::En => "en",
        Language::Hi => "hi",
    };
    let prior = opt(tx,
        "SELECT id, content FROM careers_approach_questions
         WHERE workspace_id=? AND candidate_id=? AND sequence_id=? AND step IS ? AND fingerprint=?
           AND versions=? AND direct=? AND language=? AND asked_at>? AND asked_at<=? AND answer_statement IS NULL
         ORDER BY asked_at DESC, id DESC LIMIT 1",
        params![ws, candidate, i.sequence_id, i.step, i.fingerprint, versions, i.direct, language, tx.now - REPLY_BY, tx.now],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    if let Some((id, saved)) = prior {
        let question = reviewed.question(id, company, i);
        if saved == content(&question.subject, &question.text) {
            return Ok(question);
        }
    }
    let question = reviewed.question(new_id("caq"), company, i);
    tx.execute("INSERT INTO careers_approach_questions(id,workspace_id,candidate_id,sequence_id,step,fingerprint,versions,language,direct,content,asked_at)
                VALUES(?,?,?,?,?,?,?,?,?,?,?)",
        params![question.id, ws, candidate, i.sequence_id, i.step, i.fingerprint, versions, language, i.direct,
            content(&question.subject, &question.text), tx.now])?;
    Ok(question)
}

fn affirmative(answer: &str, code: Option<&str>) -> bool {
    let answer = answer.trim().to_lowercase();
    let answer = answer.strip_suffix(['.', '!', '।']).unwrap_or(&answer);
    let words = match code {
        Some(code) => answer.strip_suffix(code).and_then(|words| words.strip_suffix(' ')),
        None => Some(answer),
    };
    matches!(words, Some("yes" | "haan" | "हाँ"))
}

fn refuse() -> Error {
    Error::conflict(MISSING).recovery(DIRECT_RECOVERY)
}

pub(crate) fn unverified_inbox() -> Error {
    Error::conflict("This inbox connection cannot verify who sent approval replies.")
        .recovery(DIRECT_RECOVERY)
}

pub(crate) fn bind(
    tx: &Tx,
    ws: &str,
    candidate: &str,
    i: &ApproveStep,
    reviewed: &Reviewed,
    authentication: Option<&SenderAuthentication>,
) -> Result<()> {
    approach_mailbox::require(tx, ws, candidate, &reviewed.from.connection_id)?;
    reviewed.check_evidence(tx, candidate)?;
    let (Some(question), Some(id), Some(quote)) = (&i.question_id, &i.statement_id, &i.quote) else {
        return Err(refuse());
    };
    let (asked_at, direct, expected) = opt(tx,
        "SELECT asked_at, direct, content FROM careers_approach_questions
         WHERE id=? AND workspace_id=? AND candidate_id=? AND sequence_id=? AND step IS ? AND fingerprint=? AND versions=?",
        params![question, ws, candidate, i.sequence_id, i.step, i.fingerprint, reviewed.versions()],
        |r| Ok((r.get::<_, Ms>(0)?, r.get::<_, bool>(1)?, r.get::<_, String>(2)?)))?.ok_or_else(refuse)?;
    let said = evidence::own_words(tx, candidate, id, quote)?;
    if !said.sure
        || !matches!(said.kind, StatementKind::Call | StatementKind::Chat | StatementKind::Email)
        || said.at > tx.now
        || tx.now - asked_at >= REPLY_BY
        || reviewed.steps.iter().any(|email| asked_at < email.revised_at)
        || said.text.trim() != quote.trim()
        || !affirmative(quote, direct.then(|| answer_code(question)))
    {
        return Err(refuse());
    }
    let (actor, proof) =
        tx.query_row("SELECT actor, proof FROM careers_statements WHERE id=?", [id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
        })?;
    let answer_ref = match (&i.heard, direct) {
        (None, true)
            if tx.actor() == "owner" && actor == "owner" && proof.is_none() && said.at > asked_at =>
        {
            None
        }
        (Some(h), false) if proof.as_deref() == Some(h.message_id.as_str()) => {
            let authentication = authentication.ok_or_else(unverified_inbox)?;
            let reply = heard::employer_reply(authentication, tx, ws, candidate, h)?.ok_or_else(refuse)?;
            if reply.original.sent_at < asked_at
                || reply.received_at <= asked_at
                || reply.answer.text.trim() != quote.trim()
                || reply
                    .original
                    .subject
                    .as_deref()
                    .is_none_or(|subject| content(subject, &reply.original.text) != expected)
            {
                return Err(refuse());
            }
            Some(format!("{AUTHENTICATED_REPLY}{}", text::sha(&reply.rfc_id.to_ascii_lowercase())))
        }
        _ => return Err(refuse()),
    };
    let binding = json!({ "employer_question": question }).to_string();
    if tx.execute(
        "UPDATE careers_statements AS s SET used_for=?1
         WHERE workspace_id=?2 AND candidate_id=?3 AND id=?4 AND (used_for IS NULL OR used_for=?1)
           AND NOT EXISTS(SELECT 1 FROM careers_statements other
             WHERE other.workspace_id=s.workspace_id AND other.candidate_id=s.candidate_id
             AND other.proof=s.proof AND other.id!=s.id AND other.used_for IS NOT NULL AND other.used_for!=?1)",
        params![binding, ws, candidate, id],
    )? != 1
    {
        return Err(Error::conflict("That message already answered something else.")
            .recovery("Show them this one by itself, and wait for their answer."));
    }
    if tx.execute(
        "UPDATE careers_approach_questions AS q SET answer_statement=?1, answer_ref=?2
         WHERE id=?3 AND (answer_statement IS NULL OR (answer_statement=?1 AND answer_ref IS ?2))
           AND NOT EXISTS(SELECT 1 FROM careers_approach_questions other
             WHERE other.workspace_id=q.workspace_id AND other.answer_ref=?2 AND other.id!=q.id)",
        params![id, answer_ref, question],
    )? != 1
    {
        return Err(refuse());
    }
    Ok(())
}

pub(crate) fn withheld(c: &Connection, ws: &str, m: &Releasing<'_>) -> Result<Option<Withheld>> {
    if m.purpose != PURPOSE && !matches!(m.to, Address::Email { .. }) {
        return Ok(None);
    }
    let to = m.to.text();
    let (candidate, opportunity) = match m.about {
        Some(("candidate", id)) => (Some(project::named(c, ws, id)?), None),
        Some(("opportunity", id)) => {
            let candidate = opt(
                c,
                "SELECT candidate_id FROM careers_opportunities WHERE workspace_id=? AND id=?",
                [ws, id],
                |r| r.get::<_, String>(0),
            )?;
            (candidate, Some(id))
        }
        _ => (None, None),
    };
    if m.purpose != PURPOSE {
        let Some(candidate) = &candidate else { return Ok(None) };
        let own_email = opt(
            c,
            "SELECT email FROM careers_candidates WHERE workspace_id=? AND id=?",
            [ws, candidate],
            |r| r.get::<_, Option<String>>(0),
        )?
        .flatten();
        let to_key = m.to.key();
        let reaches_recipient =
            |email: &str| Address::parse(email, Some("email")).is_ok_and(|a| a.key() == to_key);
        if own_email.as_deref().is_some_and(reaches_recipient) {
            // The candidate's address is exempt unless we also know it as their employer contact.
            let employers = crate::db::strings(
                c,
                "SELECT contact_email FROM careers_opportunities WHERE workspace_id=?1 AND candidate_id=?2 AND contact_email IS NOT NULL
                 UNION SELECT recipient FROM careers_outreach WHERE workspace_id=?1 AND candidate_id=?2
                 UNION SELECT recipient FROM careers_sends WHERE workspace_id=?1 AND candidate_id=?2",
                [ws, candidate],
            )?;
            if !employers.iter().any(|email| reaches_recipient(email)) {
                return Ok(None);
            }
        }
    }
    if m.files {
        return Ok(Some(Withheld::Never(ATTACHMENTS.into())));
    }
    let missing = || Ok(Some(Withheld::NotYet(MISSING.into())));
    let (Some(candidate), Some(draft)) = (candidate, &m.prepared) else { return missing() };
    // This hook runs inside the Outreach write, including when a step is appended,
    // and again on the actual message at dispatch. Never trust the initial count.
    if m.purpose == PURPOSE && !c.query_row(
        "SELECT EXISTS(SELECT 1 FROM outreach_steps WHERE workspace_id=? AND sequence_id=? AND id=? AND n BETWEEN 1 AND ?)",
        params![ws, draft.sequence, draft.step, MAX_STEPS as i64],
        |r| r.get::<_, bool>(0),
    )? {
        return Ok(Some(Withheld::Never("Write one to three emails.".into())));
    }
    if m.purpose == PURPOSE && !approach_mailbox::owns(c, ws, &candidate, draft.connection_id)? {
        return Ok(Some(Withheld::Never(approach_mailbox::required().message)));
    }
    if draft.revised_at <= 0 {
        return missing();
    }
    let role = opt(c,
        "SELECT o.id, o.company, a.recipient FROM careers_outreach a JOIN careers_opportunities o ON o.id=a.opportunity_id AND o.workspace_id=a.workspace_id AND o.candidate_id=a.candidate_id
         WHERE a.workspace_id=? AND a.candidate_id=? AND a.sequence_id=? AND a.ended_at IS NULL",
        params![ws, candidate, draft.sequence], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
    let Some((role, company, recipient)) = role else { return missing() };
    if m.purpose != PURPOSE && !approach_mailbox::owns(c, ws, &candidate, draft.connection_id)? {
        return Ok(Some(Withheld::Never(approach_mailbox::required().message)));
    }
    if opportunity.is_some_and(|id| id != role) || &Address::parse(&recipient, Some("email"))? != m.to {
        return missing();
    }
    if let Some(block) = guard::sending(c, &candidate, &to, Some(&company))? {
        return Ok(Some(Withheld::NotYet(block.message)));
    }
    if let Err(e) = crate::conflicts::clear_of(c, &role) {
        if e.code == Code::NotAllowedNow {
            return Ok(Some(Withheld::NotYet(e.message)));
        }
        return Err(e);
    }
    let opportunity = crate::opportunities::get(c, &role)?;
    if let Some(id) = &opportunity.role_id
        && crate::filter::Judge::load(c, &candidate)?.mismatch(&crate::roles::get(c, id)?).is_some()
    {
        return Ok(Some(Withheld::Never(crate::applications::VacancyProblem::Preferences.error().message)));
    }
    // The evidence can change after the candidate and the owner have both said yes.
    let Some(words) = opt(
        c,
        "SELECT coalesce(subject,'') || char(10) || text FROM outreach_steps
         WHERE workspace_id=? AND sequence_id=? AND id=?",
        [ws, draft.sequence, draft.step],
        |r| r.get::<_, String>(0),
    )?
    else {
        return missing();
    };
    let evidence = lint::evidence_findings(c, &candidate, &words, lint::Audience::Employer)?;
    if lint::blocked(&evidence) {
        return Ok(Some(Withheld::Never(lint::say(&evidence))));
    }
    let mut q = c.prepare_cached(
        "SELECT s.text, q.id, q.direct, q.answer_ref FROM careers_approach_questions q
         JOIN careers_statements s ON s.id=q.answer_statement AND s.workspace_id=q.workspace_id AND s.candidate_id=q.candidate_id
         WHERE q.workspace_id=? AND q.candidate_id=? AND q.sequence_id=? AND q.asked_at>=?
           AND s.used_for=json_object('employer_question', q.id)
           AND EXISTS(SELECT 1 FROM json_each(q.versions) v WHERE v.value=?)",
    )?;
    let mut answers = q.query(params![ws, candidate, draft.sequence, draft.revised_at, draft.version])?;
    let mut unverified = false;
    while let Some(answer) = answers.next()? {
        let words: String = answer.get(0)?;
        let id: String = answer.get(1)?;
        let direct: bool = answer.get(2)?;
        let reference: Option<String> = answer.get(3)?;
        let authenticated = reference.as_deref().is_some_and(|r| r.starts_with(AUTHENTICATED_REPLY));
        if (direct && reference.is_none() || !direct && authenticated)
            && affirmative(&words, direct.then(|| answer_code(&id)))
        {
            return Ok(None);
        }
        unverified |= !direct && !authenticated;
    }
    if unverified {
        return Ok(Some(Withheld::NotYet(DIRECT_RECOVERY.into())));
    }
    missing()
}
