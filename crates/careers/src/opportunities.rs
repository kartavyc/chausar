//! One role for one candidate: shortlists, the candidate's answers, and what happens when a role
//! disappears.

use crate::db::{all, opt, strings, todo};
use crate::filter::{self, Judge, Reason};
use crate::machines::*;
use crate::prefs::{self, New, Slot, Source};
use crate::roles::{self, Role};
use crate::{access, due, evidence, flags, messages, stages, text};
use chausar_kernel::rusqlite::{self, Connection, Row, params};
use chausar_kernel::{
    Actor, ById, Ctx, DAY, Error, Ms, NewEvent, Op, Result, Setup, Tx, enum_col, enum_str, json_col, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Why a role fits, each with the posting's words and the candidate's evidence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Fit {
    pub says: String,
    /// Words from the posting.
    pub posting_quote: String,
    /// Confirmed claims it rests on.
    pub evidence_ids: Vec<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Grade {
    Strong,
    Good,
    Stretch,
    /// Does not fit.
    No,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Decline {
    WrongLevel,
    WrongWork,
    WrongCity,
    PayTooLow,
    /// They do not want this employer at all.
    NotThisCompany,
    AlreadyApplied,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Opportunity {
    pub id: String,
    pub candidate_id: String,
    pub role_id: Option<String>,
    pub company: String,
    pub title: String,
    pub url: Option<String>,
    pub posting_key: String,
    pub state: OpportunityState,
    pub grade: Option<Grade>,
    pub summary: Option<String>,
    pub reasons: Vec<Fit>,
    /// What the candidate may lack, or what the posting leaves out.
    pub gaps: Vec<String>,
    /// `candidate_applies`, `email` or `both`.
    pub route: Option<String>,
    /// How much the candidate wants this employer, 1 to 3.
    pub tier: Option<i64>,
    /// Why it does not fit, when it was dropped.
    pub fit: Option<Reason>,
    pub shortlist_no: Option<i64>,
    pub interested_at: Option<Ms>,
    pub shown_at: Option<Ms>,
    pub decided_at: Option<Ms>,
    pub decline_reason: Option<String>,
    pub contact_name: Option<String>,
    pub contact_email: Option<String>,
    /// When a resting role may be shown again.
    pub eligible_after: Option<Ms>,
    pub close_reason: Option<String>,
    pub posted_at: Option<Ms>,
    pub city: Option<String>,
    pub updated_at: Ms,
}
const SELECT: &str = "SELECT o.*, r.posted_at AS posted_at, r.city AS city FROM careers_opportunities o
    JOIN careers_candidates c ON c.id=o.candidate_id AND c.workspace_id=o.workspace_id
    LEFT JOIN careers_roles r ON r.id=o.role_id AND r.workspace_id=o.workspace_id";
fn row(r: &Row) -> rusqlite::Result<Opportunity> {
    let parsed = |k: &str| -> rusqlite::Result<Option<String>> { r.get(k) };
    Ok(Opportunity {
        id: r.get("id")?,
        candidate_id: r.get("candidate_id")?,
        role_id: r.get("role_id")?,
        company: r.get("company")?,
        title: r.get("title")?,
        url: r.get("url")?,
        posting_key: r.get("posting_key")?,
        state: enum_col(r, "state")?,
        grade: parsed("grade")?.and_then(|g| serde_json::from_value(json!(g)).ok()),
        summary: r.get("summary")?,
        reasons: json_col(r, "reasons")?,
        gaps: json_col(r, "gaps")?,
        route: r.get("route")?,
        tier: r.get("tier")?,
        fit: parsed("fit")?.and_then(|f| serde_json::from_str(&f).ok()),
        shortlist_no: r.get("shortlist_no")?,
        interested_at: r.get("interested_at")?,
        shown_at: r.get("shown_at")?,
        decided_at: r.get("decided_at")?,
        decline_reason: r.get("decline_reason")?,
        contact_name: r.get("contact_name")?,
        contact_email: r.get("contact_email")?,
        eligible_after: r.get("eligible_after")?,
        close_reason: r.get("close_reason")?,
        posted_at: r.get("posted_at")?,
        city: r.get("city")?,
        updated_at: r.get("updated_at")?,
    })
}
pub fn get(c: &Connection, id: &str) -> Result<Opportunity> {
    opt(c, &format!("{SELECT} WHERE o.id=?"), [id], row)?
        .ok_or_else(|| Error::not_found("role on this shortlist", id))
}
pub(crate) fn get_in(c: &Connection, ws: &str, id: &str) -> Result<Opportunity> {
    opt(
        c,
        &format!("{SELECT} WHERE o.workspace_id=? AND o.id=? AND (o.role_id IS NULL OR r.id IS NOT NULL)"),
        [ws, id],
        row,
    )?
    .ok_or_else(|| Error::not_found("role on this shortlist", id))
}
pub fn of(c: &Connection, candidate: &str, states: &str) -> Result<Vec<Opportunity>> {
    all(
        c,
        &format!(
            "{SELECT} WHERE o.candidate_id=? AND o.state IN ({states}) ORDER BY o.shown_at DESC, o.shortlist_no, o.updated_at DESC"
        ),
        [candidate],
        row,
    )
}
/// Past decisions stay available through the full history, even if no longer actionable.
pub(crate) fn current(c: &Connection, candidate: &str, states: &str) -> Result<Vec<Opportunity>> {
    let judge = Judge::load(c, candidate)?;
    let mut visible = vec![];
    for o in of(c, candidate, states)? {
        if matches!(
            o.state,
            OpportunityState::Eligible
                | OpportunityState::Shown
                | OpportunityState::Accepted
                | OpportunityState::Working
                | OpportunityState::Replied
        ) && let Some(id) = &o.role_id
            && judge.mismatch(&roles::get(c, id)?).is_some()
        {
            continue;
        }
        visible.push(o);
    }
    Ok(visible)
}

pub fn advance(tx: &Tx, id: &str, e: OpportunityEvent, why: Option<&str>) -> Result<OpportunityState> {
    tx.advance::<OpportunityMachine>(id, e, why)
}

/// The order roles are offered in: what they asked for first, then how well it fits, then how much
/// they want the employer, then newest.
pub fn rank(o: &Opportunity) -> (u8, u8, i64, i64) {
    let fit = match o.grade {
        Some(Grade::Strong) => 0,
        Some(Grade::Good) => 1,
        None => 2,
        Some(Grade::Stretch) => 3,
        Some(Grade::No) => 4,
    };
    (u8::from(o.interested_at.is_none()), fit, o.tier.unwrap_or(4), -o.posted_at.unwrap_or(0))
}

/// Attach a role to a candidate once. The posting key makes a declined role impossible to add again.
pub fn find(tx: &Tx, ws: &str, candidate: &str, r: &Role) -> Result<Option<String>> {
    let known = opt(
        tx,
        "SELECT 1 FROM careers_opportunities WHERE workspace_id=?3 AND candidate_id=?1 AND (role_id=?2 OR posting_key IN (SELECT posting_key FROM careers_postings WHERE workspace_id=?3 AND role_id=?2) OR posting_key=?4)",
        [candidate, &r.id, ws, &r.posting_key],
        |_| Ok(()),
    )?;
    if known.is_some() {
        return Ok(None);
    }
    let tier: Option<i64> = opt(
        tx,
        "SELECT tier FROM careers_watches WHERE workspace_id=? AND candidate_id=? AND company_id=? AND skipped=0",
        [ws, candidate, &r.company_id],
        |x| x.get(0),
    )?;
    let id = new_id("opp");
    if tx.execute(
        "INSERT INTO careers_opportunities(id,workspace_id,candidate_id,role_id,company,title,url,posting_key,state,route,tier,created_at,updated_at)
         VALUES(?,?,?,?,?,?,?,?,'found','candidate_applies',?,?,?) ON CONFLICT(candidate_id,posting_key) DO NOTHING",
        params![id, ws, candidate, r.id, r.company, r.title, r.url, r.posting_key, tier, tx.now, tx.now],
    )? == 0 {
        return Err(Error::not_found("role", &r.id));
    }
    tx.emit(NewEvent::new(
        ws,
        "careers_opportunities",
        "created",
        &id,
        json!({ "candidate_id": candidate }),
    ))?;
    Ok(Some(id))
}

pub fn close(tx: &Tx, ws: &str, id: &str, why: &str) -> Result<()> {
    advance(tx, id, OpportunityEvent::Close, Some(why))?;
    tx.execute(
        "UPDATE careers_opportunities SET close_reason=?, eligible_after=NULL WHERE id=?",
        params![why, id],
    )?;
    crate::approach::stop_for(tx, ws, id, why)
}
pub fn rest(tx: &Tx, ws: &str, id: &str, days: i64, why: &str) -> Result<()> {
    let o = get(tx, id)?;
    advance(tx, id, OpportunityEvent::Rest, Some(why))?;
    tx.execute(
        "UPDATE careers_opportunities SET eligible_after=? WHERE id=?",
        params![tx.now + days * DAY, id],
    )?;
    todo(
        tx,
        ws,
        Some(&o.candidate_id),
        "second_contact",
        &format!("second_contact:{id}:{}", tx.now),
        &format!("No answer from {}. Look for another person to write to.", o.company),
        json!({ "opportunity_id": id }),
    )?;
    Ok(())
}
/// Resting is not the end: once its time is up a role can be offered again.
pub fn wake_rested(tx: &Tx, ws: &str) -> Result<()> {
    for id in strings(
        tx,
        "SELECT id FROM careers_opportunities WHERE workspace_id=? AND state='resting' AND eligible_after<=?",
        params![ws, tx.now],
    )? {
        advance(tx, &id, OpportunityEvent::Wake, Some("its rest is over"))?;
        tx.execute("UPDATE careers_opportunities SET eligible_after=NULL WHERE id=?", [&id])?;
    }
    Ok(())
}

fn touching_role(c: &Connection, role: &str, states: &str) -> Result<Vec<Opportunity>> {
    all(c, &format!("{SELECT} WHERE o.role_id=? AND o.state IN ({states})"), [role], row)
}
/// A quote or grade for an earlier version cannot justify a new shortlist.
/// Leave the candidate's answers, applications and historical records intact.
pub(crate) fn posting_changed(tx: &Tx, role: &str, title: &str, url: &str) -> Result<()> {
    for o in touching_role(tx, role, "'found','eligible','shown','unsuitable'")? {
        if o.decided_at.is_some() {
            continue;
        }
        if matches!(o.state, OpportunityState::Eligible | OpportunityState::Shown) {
            advance(tx, &o.id, OpportunityEvent::Drop, Some("the posting changed"))?;
            advance(tx, &o.id, OpportunityEvent::Reconsider, None)?;
        }
        tx.execute(
            "UPDATE careers_opportunities SET title=?,url=?,grade=NULL,summary=NULL,reasons='[]',gaps='[]' WHERE id=?",
            params![title, url, o.id],
        )?;
        if o.state == OpportunityState::Shown {
            due::tidy(tx, &o.candidate_id)?;
        }
    }
    Ok(())
}

/// A job left the pool. Candidates hear about it only if they had already been shown it.
pub fn role_gone(tx: &Tx, ws: &str, role: &str, why: &str) -> Result<()> {
    for o in touching_role(tx, role, "'found','eligible','shown','accepted'")? {
        let seen = matches!(o.state, OpportunityState::Shown | OpportunityState::Accepted);
        if o.state == OpportunityState::Accepted {
            // Availability belongs to the posting. Keep the candidate's recorded answer.
            crate::approach::stop_for(tx, ws, &o.id, why)?;
        } else {
            close(tx, ws, &o.id, why)?;
            tx.execute(
                "UPDATE careers_opportunities SET fit=? WHERE id=?",
                params![serde_json::to_string(&Reason { code: "role_gone".into(), text: why.into() })?, o.id],
            )?;
        }
        due::tidy(tx, &o.candidate_id)?;
        if seen {
            messages::tell(
                tx,
                ws,
                &o.candidate_id,
                "role_closed",
                json!({"title": o.title, "company": o.company}),
                &format!("role_closed:{}", o.id),
                &crate::heard::named(tx.actor()),
            )?;
        }
    }
    Ok(())
}
/// It is advertised again: bring back what closed only because it had gone.
pub fn role_back(tx: &Tx, role: &str) -> Result<()> {
    for o in touching_role(tx, role, "'closed'")?
        .into_iter()
        .filter(|o| o.fit.as_ref().is_some_and(|f| f.code == "role_gone"))
    {
        if stages::stage(tx, &o.candidate_id)? == Stage::Closed {
            continue;
        }
        advance(tx, &o.id, OpportunityEvent::Reopen, Some("advertised again"))?;
        tx.execute("UPDATE careers_opportunities SET fit=NULL, close_reason=NULL WHERE id=?", [&o.id])?;
        if o.decided_at.is_some() && o.interested_at.is_some() && o.decline_reason.is_none() {
            // Older builds closed accepted roles, but kept the candidate's answer.
            advance(tx, &o.id, OpportunityEvent::Accept, None)?;
        } else if o.grade.is_some() {
            advance(tx, &o.id, OpportunityEvent::Grade, None)?;
        }
    }
    Ok(())
}
pub fn company_avoided(tx: &Tx, ws: &str, company: &str) -> Result<()> {
    let Some(why) = filter::employer_out(tx, company, tx.now)? else { return Ok(()) };
    for id in strings(
        tx,
        "SELECT o.id FROM careers_opportunities o JOIN careers_roles r ON r.id=o.role_id WHERE r.company_id=? AND o.state IN ('found','eligible','shown')",
        [company],
    )? {
        advance(tx, &id, OpportunityEvent::Drop, Some(&why.text))?;
        tx.execute(
            "UPDATE careers_opportunities SET fit=? WHERE id=? AND workspace_id=?",
            params![serde_json::to_string(&why)?, id, ws],
        )?;
    }
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Build {
    pub candidate_id: String,
    /// How many roles, up to 10. Defaults to 5.
    pub count: Option<u32>,
}
#[derive(Debug, Serialize, JsonSchema)]
pub struct Shortlist {
    pub roles: Vec<Opportunity>,
    /// Why good roles were left out, so nothing disappears quietly.
    pub left_out: Vec<Reason>,
}
/// Put the best eligible roles in front of the candidate.
pub fn build(tx: &Tx, ws: &str, candidate: &str, count: usize, by: &Actor) -> Result<Shortlist> {
    let stage = stages::stage(tx, candidate)?;
    if stages::paused(tx, candidate)? {
        return Err(Error::conflict("This candidate is paused."));
    }
    if matches!(stage, Stage::Picked | Stage::OptedIn | Stage::Closed) {
        return Err(Error::conflict(
            "Their profile is not confirmed yet, so there is nothing to base a shortlist on.",
        ));
    }
    if !of(tx, candidate, "'shown'")?.is_empty() {
        return Err(Error::conflict("They still have a shortlist to answer.")
            .recovery("Wait for their answers, or let them ask for different roles."));
    }
    let judge = Judge::load(tx, candidate)?;
    let mut pool = of(tx, candidate, "'eligible'")?;
    pool.sort_by_key(rank);
    let (mut out, mut left_out) = (vec![], vec![]);
    let mut per_company = std::collections::HashMap::<String, u32>::new();
    for o in pool {
        if out.len() == count {
            break;
        }
        let Some(role) = o.role_id.as_deref().map(|r| roles::get(tx, r)).transpose()? else { continue };
        if let Some(why) =
            judge.against(&role, tx.now).or(filter::employer_out(tx, &role.company_id, tx.now)?)
        {
            advance(tx, &o.id, OpportunityEvent::Drop, Some(&why.text))?;
            tx.execute(
                "UPDATE careers_opportunities SET fit=? WHERE id=?",
                params![serde_json::to_string(&why)?, o.id],
            )?;
            left_out
                .push(Reason { code: why.code, text: format!("{} at {}: {}", o.title, o.company, why.text) });
            continue;
        }
        let n = per_company.entry(text::company_key(&o.company)).or_default();
        if *n >= 2 {
            left_out.push(Reason {
                code: "same_company".into(),
                text: format!("{} at {}: already two roles from this employer.", o.title, o.company),
            });
            continue;
        }
        *n += 1;
        advance(tx, &o.id, OpportunityEvent::Show, None)?;
        tx.execute(
            "UPDATE careers_opportunities SET shown_at=?, shortlist_no=? WHERE id=?",
            params![tx.now, out.len() as i64 + 1, o.id],
        )?;
        out.push(get(tx, &o.id)?);
    }
    if out.is_empty() {
        return Err(Error::missing("roles", "There are no suitable roles to show yet.")
            .recovery("Grade more roles, or add more employers to read.")
            .data(json!({ "left_out": left_out })));
    }
    stages::fire(tx, ws, candidate, StageEvent::Propose, "a shortlist was shown")?;
    messages::tell(
        tx,
        ws,
        candidate,
        "shortlist_ready",
        json!({ "count": out.len() }),
        &format!("shortlist:{candidate}:{}", tx.now),
        by,
    )?;
    due::tidy(tx, candidate)?;
    Ok(Shortlist { roles: out, left_out })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AnswerKind {
    /// Go ahead with this one.
    Accept,
    /// Not this one. Give a reason.
    Decline,
    /// They have a question about it.
    Ask,
    /// Take back an accept or a decline.
    Undo,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ShortlistAnswer {
    pub opportunity_id: String,
    pub answer: AnswerKind,
    pub reason: Option<Decline>,
    /// Their own words.
    pub words: Option<String>,
}
pub struct Told<'a> {
    pub answer: AnswerKind,
    pub reason: Option<Decline>,
    pub words: Option<&'a str>,
    /// `chat` or `page`.
    pub via: Source,
}
pub fn answer(tx: &Tx, ws: &str, id: &str, t: Told) -> Result<Opportunity> {
    let o = get(tx, id)?;
    let who = o.candidate_id.as_str();
    let via = enum_str(&t.via)?;
    if let Some(w) = t.words {
        let kind =
            if t.via == Source::Page { evidence::StatementKind::Page } else { evidence::StatementKind::Chat };
        evidence::add_statement(tx, ws, who, kind, None, w, tx.now)?;
    }
    let decided = |tx: &Tx, reason: Option<String>| {
        tx.execute(
            "UPDATE careers_opportunities SET decided_at=?, decided_how=?, decline_reason=? WHERE id=?",
            params![tx.now, via, reason, id],
        )
    };
    match t.answer {
        AnswerKind::Accept => {
            if let Some(r) = &o.role_id
                && let Some(why) = filter::blocked(tx, who, &roles::get(tx, r)?)?
            {
                return Err(Error::conflict(format!("This role can no longer go ahead. {}", why.text)));
            }
            advance(tx, id, OpportunityEvent::Accept, t.words)?;
            decided(tx, None)?;
            tx.execute(
                "UPDATE careers_opportunities SET interested_at=coalesce(interested_at,?) WHERE id=?",
                params![tx.now, id],
            )?;
            todo(
                tx,
                ws,
                Some(who),
                "prepare",
                &format!("prepare:{id}:{}", tx.now),
                &format!("Prepare the application for {} at {}.", o.title, o.company),
                json!({ "opportunity_id": id }),
            )?;
            stages::fire(tx, ws, who, StageEvent::Choose, "they chose roles")?;
        }
        AnswerKind::Decline => {
            let reason = t.reason.unwrap_or(Decline::Other);
            advance(tx, id, OpportunityEvent::Decline, t.words)?;
            decided(tx, Some(enum_str(&reason)?))?;
            if reason == Decline::NotThisCompany {
                let s = prefs::put(
                    tx,
                    ws,
                    who,
                    New {
                        slot: Slot::ExcludedCompany,
                        value: json!(o.company),
                        source: t.via,
                        explicit: true,
                        quote: t.words,
                        statement: None,
                        said_at: tx.now,
                    },
                )?;
                tx.execute(
                    "UPDATE careers_opportunities SET fit=? WHERE id=?",
                    params![json!({"code": "constraint", "text": s.in_force.id}).to_string(), id],
                )?;
            }
            // The reason may rule out others on the list.
            filter::recheck(tx, ws, who)?;
            if of(tx, who, "'shown'")?.is_empty() && of(tx, who, "'accepted'")?.is_empty() {
                stages::fire(tx, ws, who, StageEvent::Refine, "they declined every role")?;
            }
        }
        AnswerKind::Ask => {
            let w = t
                .words
                .filter(|w| !w.trim().is_empty())
                .ok_or_else(|| Error::invalid("What would they like to know?"))?;
            todo(
                tx,
                ws,
                Some(who),
                "role_question",
                &format!("role_question:{id}:{}", text::sha(w)),
                &format!("They asked about {} at {}: {}", o.title, o.company, text::clip(w, 300)),
                json!({ "opportunity_id": id }),
            )?;
        }
        AnswerKind::Undo => {
            if o.state == OpportunityState::Declined {
                if let Some(f) = o.fit.filter(|f| f.code == "constraint") {
                    prefs::take_back(tx, ws, who, &f.text, "they took the answer back").ok();
                }
            } else if opt(tx, "SELECT 1 FROM careers_applications WHERE opportunity_id=? AND state NOT IN ('withdrawn','closed','preparing')", [id], |_| Ok(()))?.is_some() {
                return Err(Error::conflict("An application is already under way for this role."));
            }
            advance(tx, id, OpportunityEvent::Undo, Some("they took the answer back"))?;
            tx.execute("UPDATE careers_opportunities SET decided_at=NULL, decided_how=NULL, decline_reason=NULL, fit=NULL WHERE id=?", [id])?;
            filter::recheck(tx, ws, who)?;
        }
    }
    tx.execute("UPDATE careers_candidates SET last_activity_at=? WHERE id=?", params![tx.now, who])?;
    due::tidy(tx, who)?;
    get(tx, id)
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Refine {
    pub candidate_id: String,
    /// What they want instead, in their words.
    pub words: String,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Watch {
    pub candidate_id: String,
    pub company_id: String,
    /// 1 wants it most, 3 least.
    pub tier: i64,
    pub why: Option<String>,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Interest {
    pub candidate_id: String,
    pub role_id: String,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct List {
    pub candidate_id: String,
    /// Include declined, unsuitable and finished ones.
    #[serde(default)]
    pub all: bool,
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("careers.shortlist_build", "Put a shortlist in front of a candidate").describe("Takes the best graded roles in a fixed order, checks every rule again, and shows them. Refused while an earlier list is unanswered."),
        |c: Ctx, i: Build| async move {
            access::check(&c, &i.candidate_id, "careers.shortlist_build")?;
            let ws = c.workspace()?.to_string();
            c.write(|tx| build(tx, &ws, &i.candidate_id, i.count.unwrap_or(5).clamp(1, 10) as usize, &c.actor))
        },
    );
    s.ops.add(Op::read("careers.shortlist", "Read a candidate's roles and why each fits"), |c: Ctx, i: List| async move {
        access::check(&c, &i.candidate_id, "careers.shortlist")?;
        let states = if i.all { "'found','eligible','shown','accepted','working','replied','interview','resting','declined','unsuitable','won','closed'" } else { "'eligible','shown','accepted','working','replied','interview','resting','won'" };
        c.read(|db| if i.all { of(db, &i.candidate_id, states) } else { current(db, &i.candidate_id, states) })
    });
    s.ops.add(
        Op::write("careers.shortlist_answer", "Record a candidate's answer about a role").describe("Accept, decline with a reason, ask a question, or undo. A declined job is never offered again unless they undo it."),
        |c: Ctx, i: ShortlistAnswer| async move {
            let who = c.read(|db| get_in(db, c.workspace()?, &i.opportunity_id))?.candidate_id;
            access::check(&c, &who, "careers.shortlist_answer")?;
            let ws = c.workspace()?.to_string();
            c.write(|tx| answer(tx, &ws, &i.opportunity_id, Told { answer: i.answer, reason: i.reason, words: i.words.as_deref(), via: Source::Chat }))
        },
    );
    s.ops.add(Op::write("careers.shortlist_refine", "Record that a candidate wants different roles"), |c: Ctx, i: Refine| async move {
        access::check(&c, &i.candidate_id, "careers.shortlist_refine")?;
        let ws = c.workspace()?.to_string();
        c.write(|tx| {
            evidence::add_statement(tx, &ws, &i.candidate_id, evidence::StatementKind::Chat, None, &i.words, tx.now)?;
            for o in of(tx, &i.candidate_id, "'shown'")? {
                advance(tx, &o.id, OpportunityEvent::Decline, Some(&i.words))?;
                tx.execute("UPDATE careers_opportunities SET decided_at=?, decided_how='chat', decline_reason='other' WHERE id=?", params![tx.now, o.id])?;
            }
            stages::fire(tx, &ws, &i.candidate_id, StageEvent::Refine, &i.words)?;
            flags::ask(tx, &ws, &i.candidate_id, ("preferences", "refine"), "What should we look for instead?", &[], json!({}))?;
            Ok(chausar_kernel::DONE)
        })
    });
    s.ops.add(Op::write("careers.employer_watch", "Note how much a candidate wants an employer"), |c: Ctx, i: Watch| async move {
        access::check(&c, &i.candidate_id, "careers.employer_watch")?;
        let ws = c.workspace()?.to_string();
        if !(1..=3).contains(&i.tier) {
            return Err(Error::invalid("Use 1, 2 or 3."));
        }
        c.write(|tx| {
            access::require_candidate(tx, &ws, &i.candidate_id)?;
            let saved = tx.execute(
                "INSERT INTO careers_watches(candidate_id,company_id,workspace_id,tier,why,skipped,at)
                 SELECT ?,id,workspace_id,?,?,0,? FROM careers_companies WHERE workspace_id=? AND id=?
                 ON CONFLICT(candidate_id,company_id) DO UPDATE SET tier=excluded.tier, why=excluded.why, skipped=0
                 WHERE careers_watches.workspace_id=excluded.workspace_id",
                params![i.candidate_id, i.tier, i.why, tx.now, ws, i.company_id],
            )?;
            if saved == 0 {
                return Err(Error::not_found("company", &i.company_id));
            }
            tx.execute(
                "UPDATE careers_opportunities SET tier=?1 WHERE workspace_id=?2 AND candidate_id=?3
                 AND role_id IN (SELECT id FROM careers_roles WHERE workspace_id=?2 AND company_id=?4)",
                params![i.tier, ws, i.candidate_id, i.company_id],
            )?;
            Ok(chausar_kernel::DONE)
        })
    });
    s.ops.add(
        Op::write("careers.role_interested", "Record that a candidate likes a role from the pool"),
        |c: Ctx, i: Interest| async move {
            access::check(&c, &i.candidate_id, "careers.role_interested")?;
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                access::require_candidate(tx, &ws, &i.candidate_id)?;
                let r = roles::get_in(tx, &ws, &i.role_id)?;
                if let Some(w) = filter::blocked(tx, &i.candidate_id, &r)? {
                    return Err(Error::conflict(w.text));
                }
                find(tx, &ws, &i.candidate_id, &r)?;
                let id: String = opt(
                    tx,
                    "UPDATE careers_opportunities SET interested_at=? WHERE workspace_id=? AND candidate_id=? AND role_id=? RETURNING id",
                    params![tx.now, ws, i.candidate_id, i.role_id],
                    |r| r.get(0),
                )?.ok_or_else(|| Error::not_found("role", &i.role_id))?;
                get_in(tx, &ws, &id)
            })
        },
    );
    s.ops.add(
        Op::read("careers.opportunity", "Open one role for a candidate"),
        |c: Ctx, i: ById| async move {
            let o = c.read(|db| get_in(db, c.workspace()?, &i.id))?;
            access::check(&c, &o.candidate_id, "careers.opportunity")?;
            Ok(o)
        },
    );
}
