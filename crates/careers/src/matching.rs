//! Matching: the free rules first, then a model grades what is left. The model must point at words
//! in the posting and at confirmed evidence, and code checks that both exist before a reason counts.

use crate::db::all;
use crate::evidence::{self, Evidence};
use crate::filter::{self, Judge, Reason};
use crate::machines::*;
use crate::opportunities::{self, Fit, Grade};
use crate::roles::{self, Role};
use crate::think::{self, Question};
use crate::{access, prefs, text};
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Ctx, Effect, Error, Op, Result, Setup, enum_str};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const CHECK_LOCATION: &str = "Check where you can work from and which hours are required.";
const CHECK_PAY: &str = "Check the pay and currency with the employer.";
const NO_EVIDENCE: &str = "We could not tie this role to anything you have confirmed.";

/// New roles taken on per run, and roles graded per run. Grading costs money; filtering does not.
const TAKE: usize = 200;
const GRADE: u32 = 20;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Match {
    pub candidate_id: String,
    /// How many to grade now, up to 60. Defaults to 20.
    pub grade: Option<u32>,
}
#[derive(Debug, Serialize, JsonSchema)]
pub struct Matched {
    /// Open roles looked at.
    pub looked_at: u32,
    /// Newly attached to this candidate.
    pub found: u32,
    pub graded: u32,
    /// Waiting for a grade.
    pub waiting: u32,
    /// How many each rule left out.
    pub left_out: BTreeMap<String, u32>,
    /// Roles whose grading failed, and why.
    pub problems: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct Graded {
    grade: Grade,
    summary: String,
    #[serde(default)]
    reasons: Vec<Fit>,
    #[serde(default)]
    gaps: Vec<String>,
}
fn schema() -> Value {
    json!({
        "type": "object", "additionalProperties": false, "required": ["grade", "summary", "reasons", "gaps"],
        "properties": {
            "grade": {"type": "string", "enum": ["strong", "good", "stretch", "no"]},
            "summary": {"type": "string", "description": "One sentence for the candidate: why this role, or why not."},
            "reasons": {"type": "array", "items": {
                "type": "object", "additionalProperties": false, "required": ["says", "posting_quote", "evidence_ids"],
                "properties": {
                    "says": {"type": "string"},
                    "posting_quote": {"type": "string", "description": "Exact words copied from the posting."},
                    "evidence_ids": {"type": "array", "items": {"type": "string"}, "description": "Ids of the candidate's claims this rests on."}
                }
            }},
            "gaps": {"type": "array", "items": {"type": "string"}, "description": "What the posting asks for that the claims do not show."}
        }
    })
}
fn prompt(r: &Role, claims: &[Evidence], p: &prefs::Prefs) -> Result<String> {
    let facts: Vec<String> = claims.iter().map(|e| format!("[{}] {}", e.id, e.text)).collect();
    Ok(format!(
        "Grade how well one job fits one candidate.\n\n\
         strong: they clearly meet the must-haves. good: they meet most. stretch: possible, with a real gap. no: it does not fit.\n\
         Every reason needs exact words from the posting and the ids of the claims it rests on. Use only the claims listed. Flag missing requirements in gaps. Never assume earnings, hours, country eligibility or availability.\n\n\
         What the candidate wants: {}\n\n{}\n\n{}",
        text::untrusted("candidate preferences", &serde_json::to_string(p)?),
        text::untrusted("claims confirmed by the candidate", &facts.join("\n")),
        text::untrusted(
            "job posting",
            &format!(
                "{} at {}, {}\n{}",
                r.title,
                r.company,
                r.city,
                text::clip(r.text.as_deref().unwrap_or("The posting has no text."), 9000)
            )
        ),
    ))
}
/// Keep only reasons whose quotation and evidence are real.
fn grounded(g: Graded, r: &Role, claims: &[Evidence]) -> Graded {
    let posting = [&r.title[..], &r.city[..], r.text.as_deref().unwrap_or("")];
    let reasons: Vec<Fit> = g
        .reasons
        .into_iter()
        .filter(|f| {
            !f.evidence_ids.is_empty()
                && f.evidence_ids.iter().all(|id| claims.iter().any(|e| &e.id == id))
                && f.posting_quote.chars().any(char::is_alphanumeric)
                && posting.iter().any(|part| text::quotes(part, &f.posting_quote))
        })
        .collect();
    let mut gaps = g.gaps;
    let mut grade = g.grade;
    let mut summary = text::clip(&g.summary, 300);
    if reasons.is_empty() && matches!(grade, Grade::Strong | Grade::Good) {
        // A good grade nobody can trace is an opinion.
        grade = Grade::Stretch;
        summary = NO_EVIDENCE.into();
        gaps.insert(0, summary.clone());
    }
    Graded { grade, summary, reasons, gaps }
}

async fn grade_one(c: &Ctx, ws: &str, o: &opportunities::Opportunity) -> Result<()> {
    let (role, claims, p) = c.read(|db| {
        let r = roles::get(db, o.role_id.as_deref().unwrap_or_default())?;
        Ok((r, evidence::confirmed(db, &o.candidate_id)?, prefs::load(db, &o.candidate_id)?))
    })?;
    let body = prompt(&role, &claims, &p)?;
    let key = format!("grade:{}:{}", o.id, &text::sha(&body)[..16]);
    let title = format!("Grade {} at {}", role.title, role.company);
    let g = think::ask(
        c,
        Question {
            what: "Grading roles",
            about: &o.candidate_id,
            title,
            prompt: body.clone(),
            schema: schema(),
            key: Some(key),
        },
    )
    .await?;
    let mut g = grounded(g, &role, &claims);
    if role.remote.as_deref() == Some("remote") {
        g.gaps.push(CHECK_LOCATION.into());
    }
    if let Some(want) = &p.salary_min
        && role
            .salary_min
            .as_ref()
            .is_none_or(|floor| want.currency != floor.currency || floor.minor < want.minor)
    {
        g.gaps.push(CHECK_PAY.into());
    }
    c.write(|tx| {
        let now = opportunities::get(tx, &o.id)?;
        let current = roles::get(tx, &role.id)?;
        let judge = Judge::load(tx, &o.candidate_id)?;
        if now.state != OpportunityState::Found || current.revision != role.revision
            || judge.against(&current, tx.now).is_some()
            || filter::employer_out(tx, &current.company_id, tx.now)?.is_some()
            || prompt(&current, &evidence::confirmed(tx, &o.candidate_id)?, &judge.prefs)? != body {
            return Err(Error::conflict("The posting or candidate details changed during grading.")
                .recovery("Review the changes and match again."));
        }
        // A mention in the description can be incidental. Keep the role and flag it for review.
        if let Some(x) = judge.mentions(&current) {
            g.gaps.insert(0, format!("The posting mentions {x}, which you said no to. Check before you choose it."));
        }
        tx.execute(
            "UPDATE careers_opportunities SET grade=?, summary=?, reasons=?, gaps=? WHERE id=? AND workspace_id=?",
            params![enum_str(&g.grade)?, g.summary, serde_json::to_string(&g.reasons)?, serde_json::to_string(&g.gaps)?, o.id, ws],
        )?;
        if g.grade == Grade::No {
            opportunities::advance(tx, &o.id, OpportunityEvent::Drop, Some(&g.summary))?;
            tx.execute("UPDATE careers_opportunities SET fit=? WHERE id=?", params![serde_json::to_string(&Reason { code: "grade".into(), text: g.summary.clone() })?, o.id])?;
        } else {
            opportunities::advance(tx, &o.id, OpportunityEvent::Grade, None)?;
        }
        Ok(())
    })
}

/// A third-party excerpt can be a copy of a job this candidate declined.
/// Keep the pool and its evidence separate. Only suppress automatic suggestions,
/// and never conflate two official requisitions or transfer a candidate's answer.
fn mirrors_decline(role: &Role, declined: &[Role]) -> bool {
    if declined.is_empty()
        || role.origin.is_some()
        || role.platform.is_board()
        || text::within(&text::domain(&role.url), &role.domain)
    {
        return false;
    }
    let Some(body) = role.text.as_deref() else { return false };
    let excerpt = text::squash(body);
    let excerpt = excerpt.trim_matches(|c: char| !c.is_alphanumeric());
    if excerpt.split_whitespace().count() < 4 {
        return false;
    }
    declined.iter().any(|other| {
        role.id != other.id
            && role.company_id == other.company_id
            && (other.platform.is_board() || text::within(&text::domain(&other.url), &other.domain))
            && text::squash(&role.title) == text::squash(&other.title)
            && text::squash(&role.city) == text::squash(&other.city)
            && role.remote == other.remote
            && other.text.as_deref().is_some_and(|original| filter::has(&text::squash(original), excerpt))
    })
}

pub async fn run(c: &Ctx, candidate: &str, grade: u32) -> Result<Matched> {
    let ws = c.workspace()?.to_string();
    let mut out = Matched {
        looked_at: 0,
        found: 0,
        graded: 0,
        waiting: 0,
        left_out: BTreeMap::new(),
        problems: vec![],
    };
    c.write(|tx| {
        if !prefs::load(tx, candidate)?.searchable() {
            prefs::ask_missing(tx, &ws, candidate)?;
            return Err(Error::missing("preferences", "We do not know enough about what they want yet.")
                .recovery("Ask which job titles and cities they want."));
        }
        // News fades and the owner may allow an employer again, so look at ruled-out roles too.
        filter::recheck(tx, &ws, candidate)?;
        let judge = Judge::load(tx, candidate)?;
        let declined = all(
            tx,
            &format!(
                "{} JOIN careers_opportunities o ON o.role_id=r.id
            WHERE o.candidate_id=? AND o.state='declined' AND r.workspace_id=?",
                roles::SELECT
            ),
            [candidate, &ws],
            roles::row,
        )?;
        for r in all(
            tx,
            &format!("{} WHERE r.workspace_id=? AND r.state='open' ORDER BY r.posted_at DESC", roles::SELECT),
            [&ws],
            roles::row,
        )? {
            out.looked_at += 1;
            if let Some(why) = judge.against(&r, tx.now).or(filter::employer_out(tx, &r.company_id, tx.now)?)
            {
                *out.left_out.entry(why.code).or_default() += 1;
            } else if mirrors_decline(&r, &declined) {
                *out.left_out.entry("declined_copy".into()).or_default() += 1;
            } else if (out.found as usize) < TAKE && opportunities::find(tx, &ws, candidate, &r)?.is_some() {
                out.found += 1;
            }
        }
        Ok(())
    })?;
    let mut waiting = c.read(|db| opportunities::of(db, candidate, "'found'"))?;
    waiting.sort_by_key(opportunities::rank);
    let known = c.read(|db| evidence::confirmed(db, candidate))?.len();
    out.waiting = waiting.len() as u32;
    if known == 0 && !waiting.is_empty() {
        out.problems.push("Nothing about the candidate is confirmed yet, so roles cannot be graded.".into());
        return Ok(out);
    }
    for o in waiting.iter().take(grade.min(60) as usize) {
        match grade_one(c, &ws, o).await {
            Ok(()) => {
                out.graded += 1;
                out.waiting -= 1;
            }
            Err(e) => {
                out.problems.push(format!("{} at {}: {}", o.title, o.company, e.message));
                // Out of money, signed out or missing: the next one would fail the same way.
                if !e.code.is_transient() {
                    break;
                }
            }
        }
    }
    Ok(out)
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Write, "careers.match", "Find and grade roles for a candidate")
            .describe("For an existing candidate who wants a job search. Check preferences first, including freelance_only and worldwide_remote_only. Set grade to 0 for a rules-only pass. Check careers.sources_coverage for gaps. This never applies or authorizes contact.")
            .timeout(1800),
        |c: Ctx, i: Match| async move {
            access::check(&c, &i.candidate_id, "careers.match")?;
            run(&c, &i.candidate_id, i.grade.unwrap_or(GRADE)).await
        },
    );
}
