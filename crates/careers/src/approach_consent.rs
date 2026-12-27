//! A candidate's direct answer is attached to the exact emails shown in Outreach.

use crate::approach::{ApproveStep, PURPOSE};
use crate::db::{all, opt};
use crate::evidence::{self, StatementKind};
use crate::{guard, project};
use chausar_kernel::address::Address;
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Code, Error, Ms, Releasing, Result, Tx, Withheld};
use serde::Deserialize;
use serde_json::{Value, json};

const MISSING: &str = "The candidate has not approved this exact email.";
const ATTACHMENTS: &str = "Employer emails with attachments cannot be approved. Prepare the emails without files and ask the candidate again.";

#[derive(Deserialize)]
struct Reviewed {
    approval: String,
    fingerprint: String,
    steps: Vec<Email>,
}

#[derive(Deserialize)]
pub(crate) struct Email {
    n: u32,
    state: String,
    fingerprint: String,
    revised_at: Ms,
    #[serde(default)]
    files: Vec<Value>,
}

pub(crate) fn review(value: Value, i: &ApproveStep) -> Result<Vec<Email>> {
    let s: Reviewed = serde_json::from_value(value).map_err(Error::internal)?;
    let changed = || {
        Error::conflict("This changed after you read it, so it was not approved.")
            .recovery("Read it again and approve what it says now.")
    };
    let mut drafts = s.steps.into_iter().filter(|x| x.state == "draft");
    let chosen: Vec<_> = if let Some(n) = i.step {
        let email = drafts.find(|x| x.n == n && x.fingerprint == i.fingerprint).ok_or_else(changed)?;
        vec![email]
    } else if s.approval == "sequence" && s.fingerprint == i.fingerprint {
        drafts.collect()
    } else {
        return Err(changed());
    };
    if chosen.is_empty() {
        return Err(changed());
    }
    if chosen.iter().any(|x| !x.files.is_empty()) {
        return Err(Error::new(Code::NotAllowedNow, ATTACHMENTS));
    }
    Ok(chosen)
}

fn affirmative(answer: &str) -> bool {
    let answer = answer.trim().to_lowercase();
    matches!(answer.strip_suffix(['.', '!']).unwrap_or(&answer), "yes" | "haan" | "हाँ")
}

pub(crate) fn bind(tx: &Tx, ws: &str, candidate: &str, i: &ApproveStep, emails: &[Email]) -> Result<()> {
    let refuse = || {
        Error::conflict(MISSING)
            .recovery("Ask them to reply “Yes” to this version. Record their whole reply. If anything changes, ask again.")
    };
    let (Some(id), Some(quote)) = (&i.statement_id, &i.quote) else { return Err(refuse()) };
    let said = evidence::own_words(tx, candidate, id, quote)?;
    if !said.sure
        || !matches!(said.kind, StatementKind::Call | StatementKind::Chat | StatementKind::Email)
        || said.at > tx.now
        || emails.iter().any(|email| email.revised_at <= 0 || said.at <= email.revised_at)
        || said.text.trim() != quote.trim()
        || !affirmative(quote)
    {
        return Err(refuse());
    }
    let versions: Vec<_> = emails.iter().map(|email| &email.fingerprint).collect();
    let binding = json!({ "employer_email": versions }).to_string();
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
    if draft.revised_at <= 0 {
        return missing();
    }
    let role = opt(c,
        "SELECT o.id, o.company, a.recipient FROM careers_outreach a JOIN careers_opportunities o ON o.id=a.opportunity_id AND o.workspace_id=a.workspace_id AND o.candidate_id=a.candidate_id
         WHERE a.workspace_id=? AND a.candidate_id=? AND a.sequence_id=? AND a.ended_at IS NULL",
        params![ws, candidate, draft.sequence], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
    let Some((role, company, recipient)) = role else { return missing() };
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
    let answers = all(c,
        "SELECT s.* FROM careers_statements s
         WHERE s.workspace_id=? AND s.candidate_id=? AND s.at>?
           AND EXISTS(SELECT 1 FROM json_each(CASE WHEN json_valid(s.used_for) THEN s.used_for ELSE '{}' END, '$.employer_email') v
                      WHERE v.value=?)",
        params![ws, candidate, draft.revised_at, draft.version], evidence::statement)?;
    if answers.iter().any(|s| s.sure && affirmative(&s.text)) { Ok(None) } else { missing() }
}
