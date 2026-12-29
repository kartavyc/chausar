//! Tailored CVs and cover letters. Every line that says something about the candidate names the
//! confirmed claims it rests on, and code refuses a line that says more than they do.

use crate::db::{all, need, opt, strings};
use crate::evidence::{self, Evidence};
use crate::heard;
use crate::machines::*;
use crate::text::{self, pat};
use crate::think::{self, Question};
use crate::{access, lint, opportunities, roles};
use chausar_kernel::rusqlite::{self, Connection, Row, params};
use chausar_kernel::{
    Actor, ById, Code, Ctx, Error, Ms, NewEvent, Op, Result, Setup, Tx, enum_col, enum_str, json_col, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DocKind {
    Cv,
    CoverLetter,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LineKind {
    /// A section title, such as "Experience".
    Heading,
    /// Says something about the candidate. Needs evidence.
    Claim,
    /// Joins the letter together and claims nothing.
    Plain,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Line {
    pub kind: LineKind,
    pub text: String,
    /// The confirmed claims a claim line rests on.
    #[serde(default)]
    pub evidence_ids: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Problem {
    /// Line number from 1.
    pub line: usize,
    pub text: String,
    pub why: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Change {
    /// `kept`, `reworded`, `added` or `left_out`, against the candidate's own CV.
    pub kind: String,
    pub before: Option<String>,
    pub after: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Document {
    pub id: String,
    pub candidate_id: String,
    pub opportunity_id: Option<String>,
    pub kind: DocKind,
    pub version: i64,
    pub lines: Vec<Line>,
    pub problems: Vec<Problem>,
    pub changes: Vec<Change>,
    /// Identifies these exact words for this exact role. Approval is for this and nothing else.
    pub fingerprint: String,
    pub state: DocumentState,
    pub approved_at: Option<Ms>,
    pub approved_how: Option<String>,
    pub file_id: Option<String>,
    pub file_sha: Option<String>,
    pub created_at: Ms,
}
fn row(r: &Row) -> rusqlite::Result<Document> {
    Ok(Document {
        id: r.get("id")?,
        candidate_id: r.get("candidate_id")?,
        opportunity_id: r.get("opportunity_id")?,
        kind: enum_col(r, "kind")?,
        version: r.get("version")?,
        lines: json_col(r, "lines")?,
        problems: json_col(r, "problems")?,
        changes: json_col(r, "changes")?,
        fingerprint: r.get("fingerprint")?,
        state: enum_col(r, "state")?,
        approved_at: r.get("approved_at")?,
        approved_how: r.get("approved_how")?,
        file_id: r.get("file_id")?,
        file_sha: r.get("file_sha")?,
        created_at: r.get("created_at")?,
    })
}
pub(crate) fn get_in(c: &Connection, ws: &str, id: &str) -> Result<Document> {
    opt(
        c,
        "SELECT d.* FROM careers_documents d
        JOIN careers_candidates c ON c.id=d.candidate_id AND c.workspace_id=d.workspace_id
        WHERE d.workspace_id=? AND d.id=?",
        [ws, id],
        row,
    )?
    .ok_or_else(|| Error::not_found("document", id))
}
pub fn get(c: &Connection, id: &str) -> Result<Document> {
    opt(c, "SELECT * FROM careers_documents WHERE id=?", [id], row)?
        .ok_or_else(|| Error::not_found("document", id))
}

pat!(PAGE, r"^(?:-+ ?page \d+ ?-+|(?:page )?\d+ ?(?:/|of) ?\d+)$");

const HEADINGS: &[&str] = &[
    "summary",
    "profile",
    "experience",
    "work experience",
    "education",
    "skills",
    "key skills",
    "projects",
    "certifications",
    "certificates",
    "achievements",
    "languages",
    "volunteering",
    "awards",
    "publications",
    "contact",
    "interests",
    "tools",
];
/// Words that claim seniority, credit or a qualification. Each must be in the evidence itself.
const WEIGHTY: &[&str] = &[
    "led",
    "lead",
    "leader",
    "leading",
    "managed",
    "manager",
    "managing",
    "head",
    "headed",
    "director",
    "founder",
    "founded",
    "owned",
    "owner",
    "expert",
    "senior",
    "principal",
    "chief",
    "award",
    "awarded",
    "winner",
    "certified",
    "certificate",
    "degree",
    "bachelor",
    "master",
    "masters",
    "mba",
    "phd",
    "doctorate",
    "engineer",
    "architect",
    "fluent",
    "native",
    "increased",
    "grew",
    "reduced",
    "doubled",
    "tripled",
    "saved",
    "launched",
    "pioneered",
    "spearheaded",
    "patent",
    "published",
    "team",
    "revenue",
    "million",
    "crore",
    "lakh",
    "billion",
    "years",
    "decade",
    "extensive",
    "proven",
];
/// Words that name a position. Having managed something is not having been a manager, so these must
/// be in the evidence exactly as written.
const TITLES: &[&str] = &[
    "manager",
    "leader",
    "head",
    "director",
    "founder",
    "cofounder",
    "owner",
    "expert",
    "senior",
    "principal",
    "chief",
    "president",
    "officer",
    "partner",
    "engineer",
    "architect",
    "analyst",
    "designer",
    "developer",
    "consultant",
    "specialist",
    "scientist",
    "supervisor",
    "coordinator",
    "executive",
    "vp",
    "ceo",
    "cto",
    "cfo",
    "coo",
];
const SMALL: &[&str] = &[
    "about",
    "above",
    "after",
    "also",
    "among",
    "and",
    "around",
    "because",
    "been",
    "being",
    "both",
    "during",
    "each",
    "for",
    "from",
    "have",
    "having",
    "including",
    "into",
    "more",
    "most",
    "other",
    "over",
    "some",
    "such",
    "than",
    "that",
    "their",
    "them",
    "then",
    "there",
    "these",
    "they",
    "this",
    "those",
    "through",
    "under",
    "using",
    "used",
    "very",
    "was",
    "were",
    "what",
    "when",
    "where",
    "which",
    "while",
    "with",
    "within",
    "work",
    "worked",
    "working",
    "would",
    "your",
    "role",
    "roles",
    "where",
    "across",
    "well",
    "where",
];
pat!(WORDS, r"[a-z][a-z0-9+#.]*");
pat!(
    ABOUT_ME,
    r"(?i)\b(?:i|my|i've|i'm|i am|i have)\b.{0,40}\b(?:led|managed|built|worked|delivered|ran|owned|achieved|grew|launched|years?|experience[ds]?|skilled|expert|certified|degree|designed|developed|increased|reduced|specialis|specializ|trained|hired|won)"
);

fn words(s: &str) -> Vec<String> {
    let s = text::squash(s);
    WORDS.find_iter(&s).map(|m| m.as_str().trim_end_matches('.').to_string()).collect()
}
/// Enough of a word to match its other forms: "managing" and "managed" share "manag".
fn stem(w: &str) -> &str {
    let n = w.char_indices().nth(5).map_or(w.len(), |x| x.0);
    &w[..n]
}

/// What one line claims beyond its evidence, if anything.
fn overreach(line: &str, rests_on: &str, names: &str) -> Option<String> {
    if let Some(n) = text::numbers(line).into_iter().find(|n| !text::numbers(rests_on).contains(n)) {
        return Some(format!("The figure {n} is not in the evidence."));
    }
    let have: BTreeSet<String> = words(rests_on).into_iter().collect();
    let stems: BTreeSet<&str> = have.iter().map(|w| stem(w)).collect();
    let named: BTreeSet<String> = words(names).into_iter().collect();
    let mine = words(line);
    if let Some(w) = mine.iter().find(|w| TITLES.contains(&w.as_str()) && !have.contains(*w)) {
        return Some(format!("\"{w}\" is a position the evidence does not give."));
    }
    if let Some(w) = mine.iter().find(|w| {
        WEIGHTY.contains(&w.as_str()) && !have.contains(*w) && !(w.len() > 4 && stems.contains(stem(w)))
    }) {
        return Some(format!("\"{w}\" is not in the evidence."));
    }
    // A name of a company, tool or place in the middle of a line must be one the evidence gives.
    let mut first = true;
    for raw in line.split_whitespace() {
        let w = raw.trim_matches(|c: char| !c.is_alphanumeric() && c != '+' && c != '#');
        let proper = w.chars().next().is_some_and(char::is_uppercase) && w.len() > 1;
        let low = w.to_lowercase();
        if proper && !first && !have.contains(&low) && !named.contains(&low) && !stems.contains(stem(&low)) {
            return Some(format!("\"{w}\" is not in the evidence."));
        }
        first = raw.ends_with(['.', ':', '!', '?']);
    }
    let content: Vec<&String> = mine.iter().filter(|w| w.len() > 3 && !SMALL.contains(&w.as_str())).collect();
    let extra = content.iter().filter(|w| !stems.contains(stem(w)) && !named.contains(**w)).count();
    (extra * 5 > content.len() * 2).then(|| "It says more than the evidence does.".into())
}

pub struct Check {
    pub problems: Vec<Problem>,
}
/// The checker. Nothing is fixed quietly: each refused line says why.
pub fn check(
    c: &Connection,
    candidate: &str,
    kind: DocKind,
    opportunity: Option<&opportunities::Opportunity>,
    lines: &[Line],
) -> Result<Check> {
    let claims = evidence::list(c, candidate)?;
    let name = crate::candidates::name(c, candidate)?;
    let names =
        format!("{name} {}", opportunity.map_or(String::new(), |o| format!("{} {}", o.company, o.title)));
    let mut problems = vec![];
    for (i, l) in lines.iter().enumerate() {
        let t = l.text.trim();
        let why = if t.is_empty() {
            Some("It is empty.".to_string())
        } else if let Some(p) = lint::promises(t) {
            Some(p.message)
        } else if let Some(p) = lint::personal_numbers(t).into_iter().next() {
            Some(p.message)
        } else {
            match l.kind {
                LineKind::Heading => (!HEADINGS.contains(&text::squash(t).trim_end_matches(':'))
                    && text::squash(t) != text::squash(&name))
                .then(|| "Use a plain section title.".into()),
                LineKind::Claim => claim_problem(&claims, l, &names),
                LineKind::Plain if kind == DocKind::Cv => Some("Every line of a CV needs evidence.".into()),
                LineKind::Plain => plain_problem(t, &names),
            }
        };
        if let Some(why) = why {
            problems.push(Problem { line: i + 1, text: t.into(), why });
        }
    }
    if !lines.iter().any(|l| l.kind == LineKind::Claim) {
        problems.push(Problem {
            line: 0,
            text: String::new(),
            why: "There is nothing about the candidate in it.".into(),
        });
    }
    Ok(Check { problems })
}
fn claim_problem(claims: &[Evidence], l: &Line, names: &str) -> Option<String> {
    if l.evidence_ids.is_empty() {
        return Some("It names no evidence.".into());
    }
    let mut rests = String::new();
    for id in &l.evidence_ids {
        match claims.iter().find(|e| &e.id == id) {
            None => return Some("It points at evidence that does not exist.".into()),
            Some(e) if e.state == EvidenceState::Claimed => {
                return Some(format!("The candidate has not confirmed \"{}\".", text::clip(&e.text, 80)));
            }
            Some(e) if e.state == EvidenceState::Rejected => {
                return Some(format!("The candidate said \"{}\" is wrong.", text::clip(&e.text, 80)));
            }
            Some(e) => rests += &format!(" {} {}", e.text, e.quote),
        }
    }
    overreach(&l.text, &rests, names)
}
fn plain_problem(t: &str, names: &str) -> Option<String> {
    let rest = names.split_whitespace().fold(t.to_string(), |s, n| s.replace(n, " "));
    if ABOUT_ME.is_match(&rest) || !text::numbers(&rest).is_empty() {
        return Some("It says something about the candidate, so it needs evidence.".into());
    }
    None
}

/// Compare with the candidate's own CV, line by line.
fn changes(c: &Connection, candidate: &str, lines: &[Line]) -> Result<Vec<Change>> {
    let original: Option<String> = opt(
        c,
        "SELECT text FROM careers_statements WHERE candidate_id=? AND kind='cv' ORDER BY at DESC, id DESC LIMIT 1",
        [candidate],
        |r| r.get(0),
    )?;
    let Some(original) = original else { return Ok(vec![]) };
    let name = crate::candidates::name(c, candidate)?;
    // What a page is made of, and the name at its top, are not things a CV says.
    let furniture =
        |l: &&str| PAGE.is_match(&text::squash(l)) || words(l).iter().all(|w| words(&name).contains(w));
    let tidy = |s: &str| text::squash(s.trim_start_matches(['-', '•', '*', ' ', '·']));
    let old: Vec<&str> =
        original.lines().map(str::trim).filter(|l| l.len() > 3).filter(|l| !furniture(l)).collect();
    let mut used = BTreeSet::new();
    let alike = |a: &str, b: &str| {
        let (a, b): (BTreeSet<String>, BTreeSet<String>) =
            (words(a).into_iter().collect(), words(b).into_iter().collect());
        let both = a.intersection(&b).count();
        both * 10 >= a.len().min(b.len()).max(1) * 6 && both > 1
    };
    let mut out = vec![];
    for l in lines.iter().filter(|l| l.kind != LineKind::Heading) {
        let same = old.iter().position(|o| tidy(o) == tidy(&l.text));
        let near = same
            .or_else(|| old.iter().enumerate().position(|(i, o)| !used.contains(&i) && alike(o, &l.text)));
        let kind = if same.is_some() {
            "kept"
        } else if near.is_some() {
            "reworded"
        } else {
            "added"
        };
        used.extend(near);
        out.push(Change {
            kind: kind.into(),
            before: near.map(|i| old[i].into()),
            after: Some(l.text.clone()),
        });
    }
    out.extend(
        old.iter()
            .enumerate()
            .filter(|(i, o)| !used.contains(i) && !HEADINGS.contains(&tidy(o).trim_end_matches(':')))
            .map(|(_, o)| Change { kind: "left_out".into(), before: Some((*o).into()), after: None }),
    );
    Ok(out)
}
pub(super) fn print(
    candidate: &str,
    opportunity: Option<&str>,
    kind: DocKind,
    lines: &[Line],
) -> Result<String> {
    Ok(text::sha(&json!([candidate, opportunity, kind, lines]).to_string()))
}

pub fn save(
    tx: &Tx,
    ws: &str,
    candidate: &str,
    opportunity: Option<&str>,
    kind: DocKind,
    lines: &[Line],
) -> Result<Document> {
    let o = opportunity.map(|id| opportunities::get_in(tx, ws, id)).transpose()?;
    if o.as_ref().is_some_and(|o| o.candidate_id != candidate) {
        return Err(Error::invalid("That role belongs to another candidate."));
    }
    let k = enum_str(&kind)?;
    let fp = print(candidate, opportunity, kind, lines)?;
    if let Some(d) = opt(
        tx,
        "SELECT * FROM careers_documents WHERE workspace_id=? AND candidate_id=? AND fingerprint=? AND state!='replaced' ORDER BY version DESC LIMIT 1",
        [ws, candidate, &fp],
        row,
    )? && d.state != DocumentState::Rejected
    {
        return Ok(d);
    }
    let found = check(tx, candidate, kind, o.as_ref(), lines)?.problems;
    let version: i64 = tx.query_row("SELECT coalesce(max(version),0)+1 FROM careers_documents WHERE workspace_id=? AND candidate_id=? AND kind=? AND opportunity_id IS ?", params![ws, candidate, k, opportunity], |r| r.get(0))?;
    // A version that fails the check never takes the place of one that passed.
    let replaces = if found.is_empty() { "state!='replaced'" } else { "state='rejected'" };
    for old in strings(
        tx,
        &format!(
            "SELECT id FROM careers_documents WHERE workspace_id=? AND candidate_id=? AND kind=? AND opportunity_id IS ? AND {replaces}"
        ),
        params![ws, candidate, k, opportunity],
    )? {
        tx.advance::<DocumentMachine>(&old, DocumentEvent::Replace, Some("a newer version"))?;
        unapprove(tx, &old)?;
    }
    let id = new_id("cdoc");
    tx.execute(
        "INSERT INTO careers_documents(id,workspace_id,candidate_id,opportunity_id,kind,version,lines,problems,changes,fingerprint,state,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,?,?,'rejected',?,?)",
        params![id, ws, candidate, opportunity, k, version, serde_json::to_string(lines)?, serde_json::to_string(&found)?, serde_json::to_string(&changes(tx, candidate, lines)?)?, fp, tx.now, tx.now],
    )?;
    tx.emit(NewEvent::new(
        ws,
        "careers_documents",
        "created",
        &id,
        json!({"candidate_id": candidate, "kind": k}),
    ))?;
    if found.is_empty() {
        tx.advance::<DocumentMachine>(
            &id,
            DocumentEvent::Pass,
            Some("every line traces to confirmed evidence"),
        )?;
    }
    get(tx, &id)
}
/// Applications holding this document lose their approval, because what was approved is gone.
fn unapprove(tx: &Tx, document: &str) -> Result<()> {
    for id in strings(
        tx,
        "SELECT id FROM careers_applications WHERE state IN ('ready','approved','handed_over') AND (pack->>'$.cv.document_id'=?1 OR pack->>'$.letter.document_id'=?1)",
        [document],
    )? {
        tx.advance::<ApplicationMachine>(&id, ApplicationEvent::Change, Some("a document in it changed"))?;
        tx.execute(
            "UPDATE careers_applications SET approved=NULL, approved_at=NULL, approved_how=NULL WHERE id=?",
            [&id],
        )?;
    }
    Ok(())
}
/// A claim is no longer confirmed: documents that use it cannot be used either.
pub fn doubt(tx: &Tx, evidence_id: &str) -> Result<()> {
    for d in all(
        tx,
        "SELECT * FROM careers_documents WHERE state IN ('ready','approved') AND lines LIKE ?",
        [format!("%{evidence_id}%")],
        row,
    )? {
        tx.advance::<DocumentMachine>(
            &d.id,
            DocumentEvent::Doubt,
            Some("a claim in it is no longer confirmed"),
        )?;
        let line = d.lines.iter().position(|l| l.evidence_ids.iter().any(|e| e == evidence_id)).unwrap_or(0);
        let p = vec![Problem {
            line: line + 1,
            text: d.lines.get(line).map(|l| l.text.clone()).unwrap_or_default(),
            why: "A claim behind it is no longer confirmed.".into(),
        }];
        tx.execute(
            "UPDATE careers_documents SET problems=?, approved_at=NULL, approved_how=NULL WHERE id=?",
            params![serde_json::to_string(&p)?, d.id],
        )?;
        unapprove(tx, &d.id)?;
    }
    Ok(())
}
pub fn approve(tx: &Tx, id: &str, fingerprint: &str, how: &str) -> Result<Document> {
    let d = get(tx, id)?;
    if d.fingerprint != fingerprint {
        return Err(Error::conflict("This document changed after it was shown.")
            .recovery("Show the new version and ask again."));
    }
    if d.state != DocumentState::Approved {
        tx.advance::<DocumentMachine>(id, DocumentEvent::Approve, Some(how))?;
        tx.execute(
            "UPDATE careers_documents SET approved_at=?, approved_how=? WHERE id=?",
            params![tx.now, how, id],
        )?;
    }
    get(tx, id)
}

fn markdown(d: &Document, name: &str, contact: &str) -> String {
    let mut out = format!("# {name}\n\n{contact}\n");
    for l in &d.lines {
        match l.kind {
            LineKind::Heading => out += &format!("\n## {}\n\n", l.text),
            _ if d.kind == DocKind::Cv => out += &format!("- {}\n", l.text),
            _ => out += &format!("\n{}\n", l.text),
        }
    }
    out
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Draft {
    pub candidate_id: String,
    /// The role it is for. Leave out for a general CV.
    pub opportunity_id: Option<String>,
    pub kind: DocKind,
    /// Lines to check. Leave out to have them written from confirmed evidence.
    pub lines: Option<Vec<Line>>,
}
fn schema() -> Value {
    json!({"type": "object", "additionalProperties": false, "required": ["lines"], "properties": {"lines": {"type": "array", "items": {
        "type": "object", "additionalProperties": false, "required": ["kind", "text", "evidence_ids"],
        "properties": {"kind": {"type": "string", "enum": ["heading", "claim", "plain"]}, "text": {"type": "string"}, "evidence_ids": {"type": "array", "items": {"type": "string"}}}
    }}}})
}
async fn write(c: &Ctx, i: &Draft, problems: &[Problem]) -> Result<Vec<Line>> {
    let (claims, role, o) = c.read(|db| {
        let o = i
            .opportunity_id
            .as_deref()
            .map(|id| opportunities::get_in(db, c.workspace()?, id))
            .transpose()?;
        let r = o
            .as_ref()
            .and_then(|o| o.role_id.as_deref())
            .map(|r| roles::get_in(db, c.workspace()?, r))
            .transpose()?;
        Ok((evidence::confirmed(db, &i.candidate_id)?, r, o))
    })?;
    if claims.is_empty() {
        return Err(Error::missing(
            "evidence",
            "The candidate has not confirmed anything yet, so there is nothing to write from.",
        )
        .recovery("Show them their profile card first."));
    }
    let facts =
        claims.iter().map(|e| format!("[{}] ({}) {}", e.id, e.kind, e.text)).collect::<Vec<_>>().join("\n");
    let what = match i.kind {
        DocKind::Cv => {
            "Write the lines of a CV. Use headings from: Summary, Experience, Education, Skills, Projects, Certifications. Put what matters most for this job first."
        }
        DocKind::CoverLetter => {
            "Write a cover letter of four to seven sentences, one per line. Lines that say something about the candidate are claims; greetings and links between them are plain and must not describe the candidate."
        }
    };
    let again = if problems.is_empty() {
        String::new()
    } else {
        format!(
            "\n\nThe last try was refused:\n{}\nFix these and keep the rest.",
            problems.iter().map(|p| format!("- \"{}\": {}", p.text, p.why)).collect::<Vec<_>>().join("\n")
        )
    };
    let body = format!(
        "{what}\nEvery claim line lists the ids of the claims it rests on and says nothing they do not: no new figures, titles, employers, tools or results. Rephrase and choose; never add.{again}\n\n{}\n\n{}",
        text::untrusted("claims confirmed by the candidate", &facts),
        text::untrusted(
            "job posting",
            &role.map_or_else(
                || o.map_or_else(
                    || "A general application.".into(),
                    |o| format!("{} at {}", o.title, o.company)
                ),
                |r| format!(
                    "{} at {}\n{}",
                    r.title,
                    r.company,
                    text::clip(r.text.as_deref().unwrap_or(""), 6000)
                )
            )
        ),
    );
    #[derive(Deserialize)]
    struct Draft {
        lines: Vec<Line>,
    }
    let title = if i.kind == DocKind::Cv { "Tailor a CV" } else { "Write a cover letter" }.to_string();
    let d: Draft = think::ask(
        c,
        Question {
            what: "Writing documents",
            about: &i.candidate_id,
            title,
            prompt: body,
            schema: schema(),
            key: None,
        },
    )
    .await?;
    Ok(d.lines)
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DocApprove {
    pub id: String,
    /// The fingerprint of the version the candidate saw.
    pub fingerprint: String,
    /// Where they approved it.
    pub statement_id: Option<String>,
    pub quote: Option<String>,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct DocFile {
    pub id: String,
    /// `pdf`, `docx`, `html` or `md`. Defaults to `pdf`.
    pub format: Option<String>,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct DocList {
    pub candidate_id: String,
}
/// The candidate's own approval: their quoted words, or the owner recording it. For an assistant,
/// the words must be known to be theirs and written after `since`, when they were asked.
pub fn said_yes(
    c: &Ctx,
    tx: &Tx,
    candidate: &str,
    statement: Option<&str>,
    quote: Option<&str>,
    since: Ms,
) -> Result<String> {
    match (statement, quote) {
        (Some(s), Some(q)) => {
            let s = evidence::own_words(tx, candidate, s, q)?;
            if s.at < since && heard::is_helper(tx.actor()) {
                return Err(Error::conflict("They wrote that before they were asked.")
                    .recovery("Show them what it is about, and wait for their answer."));
            }
            Ok(format!("They said \"{}\"", text::clip(q, 120)))
        }
        _ if matches!(c.actor, Actor::Owner | Actor::Person { .. }) => Ok("Recorded by the owner".into()),
        _ => Err(Error::new(Code::Denied, "Only the candidate can approve this.")
            .recovery("Save their answer with careers.statement_add, then quote it.")),
    }
}

/// A yes to one exact thing, `about`. From an assistant only a message that is nothing but a yes
/// will do, since three words out of "I never said yes" are not one, and it answers for one thing.
pub fn approval(
    c: &Ctx,
    tx: &Tx,
    candidate: &str,
    statement: Option<&str>,
    quote: Option<&str>,
    since: Ms,
    about: &str,
) -> Result<String> {
    let how = said_yes(c, tx, candidate, statement, quote, since)?;
    if let (Some(s), Some(q)) = (statement, quote)
        && heard::is_helper(tx.actor())
    {
        if !evidence::means_yes(&evidence::own_words(tx, candidate, s, q)?.text) {
            return Err(Error::conflict("Their message is not a clear yes.")
                .recovery("Ask them to answer yes, or to approve it on their page."));
        }
        let first = tx.execute(
            "UPDATE careers_statements SET used_for=?1 WHERE id=?2 AND (used_for IS NULL OR used_for=?1)",
            [about, s],
        )?;
        if first == 0 {
            return Err(Error::conflict("That message already answered something else.")
                .recovery("Show them this one by itself, and wait for their answer."));
        }
    }
    Ok(how)
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("careers.document_draft", "Write or check a tailored CV or cover letter")
            .describe("Every claim line must name confirmed evidence and say nothing beyond it. Give lines to check your own, or leave them out to have them written. Shows what changed against the candidate's CV.")
            .timeout(1800),
        |c: Ctx, i: Draft| async move {
            access::check(&c, &i.candidate_id, "careers.document_draft")?;
            if let Some(o) = &i.opportunity_id {
                c.read(|db| {
                    if opportunities::get_in(db, c.workspace()?, o)?.candidate_id != i.candidate_id {
                        return Err(Error::invalid("That role belongs to another candidate."));
                    }
                    crate::conflicts::clear_of(db, o)
                })?;
            }
            let ws = c.workspace()?.to_string();
            let put = |lines: &[Line]| c.write(|tx| save(tx, &ws, &i.candidate_id, i.opportunity_id.as_deref(), i.kind, lines));
            if let Some(lines) = &i.lines {
                return put(lines);
            }
            let mut d = put(&write(&c, &i, &[]).await?)?;
            // One more try with the reasons. After that a person should look.
            if d.state == DocumentState::Rejected {
                d = put(&write(&c, &i, &d.problems).await?)?;
            }
            Ok(d)
        },
    );
    s.ops.add(Op::read("careers.documents", "List a candidate's tailored documents"), |c: Ctx, i: DocList| async move {
        access::check(&c, &i.candidate_id, "careers.documents")?;
        let out: Vec<Document> = c.read(|db| all(db, "SELECT * FROM careers_documents WHERE workspace_id=? AND candidate_id=? ORDER BY created_at DESC, version DESC LIMIT 100", [c.workspace()?, &i.candidate_id], row))?;
        Ok(out)
    });
    s.ops.add(Op::read("careers.document", "Open a tailored document"), |c: Ctx, i: ById| async move {
        let d = c.read(|db| get_in(db, c.workspace()?, &i.id))?;
        access::check(&c, &d.candidate_id, "careers.document")?;
        Ok(d)
    });
    s.ops.add(
        Op::write("careers.document_approve", "Record that a candidate approved a document")
            .describe("For exactly the version they saw. Needs their words."),
        |c: Ctx, i: DocApprove| async move {
            let d = c.read(|db| get_in(db, c.workspace()?, &i.id))?;
            access::check(&c, &d.candidate_id, "careers.document_approve")?;
            c.write(|tx| {
                let how = approval(
                    &c,
                    tx,
                    &d.candidate_id,
                    i.statement_id.as_deref(),
                    i.quote.as_deref(),
                    d.created_at,
                    &format!("document:{}:{}", i.id, i.fingerprint),
                )?;
                approve(tx, &i.id, &i.fingerprint, &how)
            })
        },
    );
    s.ops.add(Op::write("careers.document_file", "Make the file for a tailored document").describe("Only for a document that passed the check.").timeout(300), |c: Ctx, i: DocFile| async move {
        let (d, who) = c.read(|db| {
            let d = get_in(db, c.workspace()?, &i.id)?;
            let w = crate::candidates::get_in(db, c.workspace()?, &d.candidate_id)?;
            Ok((d, w))
        })?;
        access::check(&c, &d.candidate_id, "careers.document_file")?;
        if !matches!(d.state, DocumentState::Ready | DocumentState::Approved) {
            return Err(Error::new(Code::NotAllowedNow, "This document has lines without confirmed evidence, so no file is made from it.").data(json!({ "problems": d.problems })));
        }
        let contact = [who.email.clone(), who.phone.clone()].into_iter().flatten().collect::<Vec<_>>().join(" | ");
        let kind = if d.kind == DocKind::Cv { ("CV", "resume") } else { ("Cover letter", "letter") };
        let path = format!("Candidates/{}/{} v{} {}.{}", who.reference, kind.0, d.version, &d.fingerprint[..8], i.format.as_deref().unwrap_or("pdf"));
        let f = need(&c, "documents.make", "Making documents", json!({"path": path, "format": i.format.as_deref().unwrap_or("pdf"), "content": markdown(&d, &who.name, &contact), "title": format!("{} - {}", who.name, kind.0), "style": kind.1})).await?;
        let (file, sha) = (f["id"].as_str().unwrap_or_default().to_string(), f["sha256"].as_str().or(f["hash"].as_str()).or(f["sha"].as_str()).map(Into::<String>::into));
        c.write(|tx| {
            tx.execute("UPDATE careers_documents SET file_id=?, file_sha=? WHERE id=?", params![file, sha, d.id])?;
            get(tx, &d.id)
        })
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    const HAVE: &str = "Managed the billing product at Orbit Labs for 3 years. I managed billing at Orbit Labs for 3 years and cut refunds by 18%";

    #[test]
    fn rephrasing_is_fine_and_adding_is_not() {
        let ok = |l: &str| overreach(l, HAVE, "Asha Verma Zenith Corp Product Manager");
        assert_eq!(ok("Managed billing at Orbit Labs for 3 years"), None);
        assert_eq!(ok("Managing the billing product, cut refunds by 18%"), None);
        assert!(ok("Managed billing for 5 years").unwrap().contains('5'));
        assert!(ok("Led the billing product at Orbit Labs").unwrap().contains("led"));
        assert!(ok("Managed billing at Orbit Labs using Salesforce").unwrap().contains("Salesforce"));
        assert!(
            ok("Managed complex enterprise negotiations throughout difficult economic conditions").is_some()
        );
    }
    #[test]
    fn plain_lines_cannot_smuggle_claims() {
        assert_eq!(
            plain_problem(
                "I am writing about the Product Manager role at Zenith.",
                "Asha Verma Zenith Product Manager"
            ),
            None
        );
        assert_eq!(plain_problem("Thank you for reading this.", ""), None);
        assert!(plain_problem("I have led large teams.", "").is_some());
        assert!(plain_problem("I bring 12 years to this.", "").is_some());
    }
}
