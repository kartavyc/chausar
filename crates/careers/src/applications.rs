//! Applications. The candidate approves one exact pack. It goes out only through a path the owner
//! has allowed for that site; otherwise the candidate gets the pack and applies. Chausar never
//! signs in to an employer's system as them.

mod bridge;
mod delivery;
mod vacancy;
pub use bridge::Bridge;
use delivery::may;
pub(crate) use delivery::recover;
pub use delivery::submit;
pub(crate) use vacancy::retire_for_preferences;
pub use vacancy::{VacancyProblem, VacancyVersion};

use crate::db::{all, opt, todo};
use crate::documents::{self, DocKind, LineKind, said_yes};
use crate::machines::*;
use crate::opportunities::{self, Opportunity};
use crate::sources::adapters::{self, Platform};
use crate::{Config, access, client_consent, due, guard, lint, messages, out, stages, text};
use chausar_connect::inbox::direct_email::SenderAuthentication;
use chausar_kernel::rusqlite::{self, Connection, Row, params};
use chausar_kernel::shown::Shown;
use chausar_kernel::{
    Actor, ById, Code, Ctx, Dispatch, Effect, Empty, Error, Facts, Ms, NewEvent, Op, Result, Setup, Tx,
    enum_col, json_col, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

/// A way to apply on one kind of site, used only where the owner allowed it.
#[async_trait::async_trait]
pub trait Submitter: Send + Sync {
    fn platform(&self) -> Platform;
    /// Send the pack once. Report exactly what is known: accepted with a reference, refused, or lost.
    async fn submit(&self, c: &Ctx, url: &str, pack: &Pack) -> Dispatch;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Attached {
    pub document_id: String,
    pub version: i64,
    /// The exact words, bound to this role.
    pub fingerprint: String,
    pub file_id: Option<String>,
    pub file_sha: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FormAnswer {
    pub question: String,
    pub answer: String,
    /// Confirmed claims it rests on. An answer without any is the candidate's to give.
    #[serde(default)]
    pub evidence_ids: Vec<String>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Pack {
    pub company: String,
    pub title: String,
    pub link: Option<String>,
    pub cv: Option<Attached>,
    pub letter: Option<Attached>,
    pub answers: Vec<FormAnswer>,
    pub checklist: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vacancy: Option<VacancyVersion>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Application {
    pub id: String,
    pub candidate_id: String,
    pub opportunity_id: String,
    /// `candidate_applies`, `direct` or `bridge`.
    pub route: String,
    pub state: ApplicationState,
    pub pack: Pack,
    /// Identifies this exact pack.
    pub fingerprint: String,
    /// The fingerprint the candidate approved.
    pub approved: Option<String>,
    pub approved_at: Option<Ms>,
    pub approved_how: Option<String>,
    /// Where the yes came from: `owner`, `message` or `page`.
    pub approved_by: Option<String>,
    pub receipt_id: Option<String>,
    /// The employer's reference. Only a confirmed submission has one.
    pub reference: Option<String>,
    pub submitted_at: Option<Ms>,
    /// When the candidate told us they applied. Not verified.
    pub reported_at: Option<Ms>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vacancy_problem: Option<VacancyProblem>,
    pub created_at: Ms,
}
fn row(r: &Row) -> rusqlite::Result<Application> {
    Ok(Application {
        id: r.get("id")?,
        candidate_id: r.get("candidate_id")?,
        opportunity_id: r.get("opportunity_id")?,
        route: r.get("route")?,
        state: enum_col(r, "state")?,
        // An erased application keeps its row and its hash, and nothing else.
        pack: json_col::<Value>(r, "pack").map(|v| serde_json::from_value(v).unwrap_or_default())?,
        fingerprint: r.get("fingerprint")?,
        approved: r.get("approved")?,
        approved_at: r.get("approved_at")?,
        approved_how: r.get("approved_how")?,
        approved_by: r.get("approved_by")?,
        receipt_id: r.get("receipt_id")?,
        reference: r.get("reference")?,
        submitted_at: r.get("submitted_at")?,
        reported_at: r.get("reported_at")?,
        vacancy_problem: (r.get::<_, Option<String>>("close_reason")?.as_deref() == Some(vacancy::MISMATCH))
            .then_some(VacancyProblem::Preferences),
        created_at: r.get("created_at")?,
    })
}
pub(super) fn find(c: &Connection, id: &str) -> Result<Option<Application>> {
    opt(c, "SELECT * FROM careers_applications WHERE id=?", [id], row)?
        .map(|a| vacancy::inspect(c, a))
        .transpose()
}
pub fn get(c: &Connection, id: &str) -> Result<Application> {
    find(c, id)?.ok_or_else(|| Error::not_found("application", id))
}
const SELECT: &str = "SELECT a.* FROM careers_applications a
    JOIN careers_candidates c ON c.id=a.candidate_id AND c.workspace_id=a.workspace_id
    JOIN careers_opportunities o ON o.id=a.opportunity_id AND o.workspace_id=a.workspace_id AND o.candidate_id=a.candidate_id";

pub(super) fn find_in(c: &Connection, ws: &str, id: &str) -> Result<Option<Application>> {
    opt(c, &format!("{SELECT} WHERE a.workspace_id=? AND a.id=?"), [ws, id], row)?
        .map(|a| vacancy::inspect(c, a))
        .transpose()
}

fn get_in(c: &Connection, ws: &str, id: &str) -> Result<Application> {
    find_in(c, ws, id)?.ok_or_else(|| Error::not_found("application", id))
}

pub fn of(c: &Connection, candidate: &str) -> Result<Vec<Application>> {
    all(c, &format!("{SELECT} WHERE a.candidate_id=? ORDER BY a.created_at DESC"), [candidate], row)?
        .into_iter()
        .map(|a| vacancy::inspect(c, a))
        .collect()
}

/// A review copy can go out only while this pack still needs the candidate's answer and its
/// documents, version and vacancy are current.
pub(crate) fn pack_for_review(
    db: &Connection,
    ws: &str,
    candidate: &str,
    id: &str,
    fingerprint: &str,
) -> Result<Option<Vec<(String, String)>>> {
    let Some(a) = opt(
        db,
        "SELECT * FROM careers_applications WHERE workspace_id=? AND candidate_id=? AND id=? AND state='ready' AND fingerprint=?",
        [ws, candidate, id, fingerprint],
        row,
    )?
    else {
        return Ok(None);
    };
    pack_files(db, &vacancy::inspect(db, a)?)
}

/// An email handing the papers to the candidate can go only while they would still get
/// this exact approved pack on their page.
pub(crate) fn pack_for_handoff(
    db: &Connection,
    ws: &str,
    candidate: &str,
    id: &str,
    fingerprint: &str,
) -> Result<Option<Vec<(String, String)>>> {
    let Some(a) = opt(
        db,
        "SELECT * FROM careers_applications
         WHERE workspace_id=? AND candidate_id=? AND id=? AND state='handed_over'
           AND route='candidate_applies' AND fingerprint=?4 AND approved=?4",
        [ws, candidate, id, fingerprint],
        row,
    )?
    else {
        return Ok(None);
    };
    pack_files(db, &vacancy::inspect(db, a)?)
}

fn pack_files(db: &Connection, a: &Application) -> Result<Option<Vec<(String, String)>>> {
    let Some(docs) = member_documents(db, a)? else { return Ok(None) };
    // Email needs actual files. On their private page the candidate can review text alone.
    Ok(docs.into_iter().map(|d| d.file_id.zip(d.file_sha)).collect())
}

pub(super) fn current_employer(db: &Connection, a: &Application) -> Result<Option<guard::Block>> {
    let o = opportunities::get(db, &a.opportunity_id)?;
    let role = vacancy::current(db, &o)?;
    let domain = role.as_ref().map_or("", |r| r.domain.as_str());
    guard::is_employer(db, &a.candidate_id, domain, Some(&a.pack.company))
}

/// The private page, its reminders and handoff email must agree on which revision is usable.
/// Read only the documents named in the pack. A newer document is never a substitute.
pub(super) fn member_documents(db: &Connection, a: &Application) -> Result<Option<Vec<documents::Document>>> {
    let approved = match a.state {
        ApplicationState::Ready => false,
        ApplicationState::HandedOver
            if a.route == "candidate_applies" && a.approved.as_deref() == Some(a.fingerprint.as_str()) =>
        {
            true
        }
        _ => return Ok(None),
    };
    if let Err(e) = vacancy::require(db, a) {
        return match e.code {
            Code::Conflict | Code::NotAllowedNow => Ok(None),
            _ => Err(e),
        };
    }
    if a.pack.cv.is_none() || current_employer(db, a)?.is_some() {
        return Ok(None);
    }
    let ws: String =
        db.query_row("SELECT workspace_id FROM careers_candidates WHERE id=?", [&a.candidate_id], |r| {
            r.get(0)
        })?;
    if print(&ws, &a.route, &a.candidate_id, &a.opportunity_id, &serde_json::to_string(&a.pack)?)
        != a.fingerprint
    {
        return Ok(None);
    }
    let mut docs = Vec::new();
    for (attached, kind) in [(&a.pack.cv, DocKind::Cv), (&a.pack.letter, DocKind::CoverLetter)] {
        let Some(attached) = attached else { continue };
        let d = match documents::get(db, &attached.document_id) {
            Ok(d) => d,
            Err(e) if e.code == Code::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        if d.candidate_id != a.candidate_id
            || d.opportunity_id.as_deref() != Some(&a.opportunity_id)
            || d.kind != kind
            || !(d.state == DocumentState::Approved || !approved && d.state == DocumentState::Ready)
            || d.version != attached.version
            || d.fingerprint != attached.fingerprint
            || documents::print(&d.candidate_id, d.opportunity_id.as_deref(), kind, &d.lines)?
                != d.fingerprint
            || d.file_id != attached.file_id
            || d.file_sha != attached.file_sha
        {
            return Ok(None);
        }
        docs.push(d);
    }
    Ok(Some(docs))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Prepare {
    pub opportunity_id: String,
    pub cv_id: String,
    pub letter_id: Option<String>,
    pub expected_vacancy_revision: Option<i64>,
    #[serde(default)]
    pub answers: Vec<FormAnswer>,
    /// What the candidate should have ready, when they apply themselves.
    #[serde(default)]
    pub checklist: Vec<String>,
}
fn attach(c: &Connection, ws: &str, o: &Opportunity, id: &str, kind: DocKind) -> Result<Attached> {
    let d = documents::get_in(c, ws, id)?;
    if d.candidate_id != o.candidate_id || d.opportunity_id.as_deref() != Some(&o.id) {
        return Err(Error::conflict("That document was not written for this role."));
    }
    if d.kind != kind {
        return Err(Error::invalid("That is the wrong kind of document."));
    }
    if !matches!(d.state, DocumentState::Ready | DocumentState::Approved) {
        return Err(Error::new(Code::NotAllowedNow, "That document has lines without confirmed evidence.")
            .data(json!({ "problems": d.problems })));
    }
    Ok(Attached {
        document_id: d.id,
        version: d.version,
        fingerprint: d.fingerprint,
        file_id: d.file_id,
        file_sha: d.file_sha,
    })
}
fn check_answers(db: &Connection, ws: &str, o: &Opportunity, answers: &[FormAnswer]) -> Result<()> {
    for a in answers {
        let found = lint::review(db, ws, &o.candidate_id, &a.answer, lint::Audience::Employer)?;
        if lint::blocked(&found) {
            return Err(Error::invalid(format!(
                "The answer to \"{}\" cannot be used. {}",
                text::clip(&a.question, 80),
                lint::say(&found)
            )));
        }
        if !a.evidence_ids.is_empty() {
            let line = documents::Line {
                kind: LineKind::Claim,
                text: a.answer.clone(),
                evidence_ids: a.evidence_ids.clone(),
            };
            if let Some(p) = documents::check(db, &o.candidate_id, DocKind::CoverLetter, Some(o), &[line])?
                .problems
                .first()
            {
                return Err(Error::invalid(format!(
                    "The answer to \"{}\" cannot be used. {}",
                    text::clip(&a.question, 80),
                    p.why
                )));
            }
        }
    }
    Ok(())
}

pub fn prepare(tx: &Tx, ws: &str, i: Prepare, caller: &Actor, cfg: &Config) -> Result<Application> {
    let o = opportunities::get_in(tx, ws, &i.opportunity_id)?;
    crate::conflicts::clear_of(tx, &o.id)?;
    if !vacancy::chosen(&o) {
        return Err(VacancyProblem::Choice.error());
    }
    let role = vacancy::current(tx, &o)?;
    if role.as_ref().is_some_and(|r| r.state != RoleState::Open) {
        return Err(VacancyProblem::Unavailable.error());
    }
    if let Some(revision) = i.expected_vacancy_revision
        && role.as_ref().is_none_or(|r| r.revision != revision)
    {
        return Err(VacancyProblem::Changed.error());
    }
    let dom = role.as_ref().map_or("", |r| r.domain.as_str());
    if let Some(b) = guard::is_employer(tx, &o.candidate_id, dom, Some(&o.company))? {
        return Err(b.err());
    }
    if let Some(role) = &role
        && let Some(why) = crate::filter::blocked(tx, &o.candidate_id, role)?
    {
        return Err(Error::conflict(why.text).recovery("Review the changes and match again."));
    }
    check_answers(tx, ws, &o, &i.answers)?;
    let pack = Pack {
        company: role.as_ref().map_or_else(|| o.company.clone(), |r| r.company.clone()),
        title: role.as_ref().map_or_else(|| o.title.clone(), |r| r.title.clone()),
        link: role.as_ref().map_or_else(|| o.url.clone(), |r| Some(r.url.clone())),
        cv: Some(attach(tx, ws, &o, &i.cv_id, DocKind::Cv)?),
        letter: i.letter_id.as_deref().map(|l| attach(tx, ws, &o, l, DocKind::CoverLetter)).transpose()?,
        answers: i.answers,
        checklist: i.checklist,
        vacancy: role.as_ref().map(vacancy::version),
    };
    let body = serde_json::to_string(&pack)?;
    // A manual handoff cannot turn into permission to send after the candidate saw it.
    let route = if cfg.bridge.as_ref().is_some_and(|b| b.supports(ws, &pack))
        && site(tx, ws, &pack)?.is_some_and(|(_, _, allowed)| allowed)
    {
        "bridge"
    } else {
        "candidate_applies"
    };
    let fp = print(ws, route, &o.candidate_id, &o.id, &body);
    let live: Option<Application> = opt(
        tx,
        "SELECT * FROM careers_applications WHERE workspace_id=? AND candidate_id=? AND opportunity_id=? AND state NOT IN ('withdrawn','closed')",
        [ws, &o.candidate_id, &o.id],
        row,
    )?;
    let id = match live {
        Some(a) if a.fingerprint == fp && a.state != ApplicationState::Preparing => return Ok(a),
        Some(a) => {
            if a.state != ApplicationState::Preparing {
                tx.advance::<ApplicationMachine>(&a.id, ApplicationEvent::Change, Some("the pack changed"))?;
            }
            tx.execute("UPDATE careers_applications SET pack=?, fingerprint=?, approved=NULL, approved_at=NULL, approved_how=NULL, approved_by=NULL WHERE id=?", params![body, fp, a.id])?;
            a.id
        }
        None => {
            let id = new_id("app");
            tx.execute(
                "INSERT INTO careers_applications(id,workspace_id,candidate_id,opportunity_id,route,state,pack,fingerprint,created_at,updated_at) VALUES(?,?,?,?,'candidate_applies','preparing',?,?,?,?)",
                params![id, ws, o.candidate_id, o.id, body, fp, tx.now, tx.now],
            )?;
            tx.emit(NewEvent::new(
                ws,
                "careers_applications",
                "created",
                &id,
                json!({ "candidate_id": o.candidate_id }),
            ))?;
            id
        }
    };
    tx.execute("UPDATE careers_applications SET route=? WHERE id=?", params![route, id])?;
    tx.advance::<ApplicationMachine>(&id, ApplicationEvent::Ready, None)?;
    stages::fire(tx, ws, &o.candidate_id, StageEvent::Ready, "an application is ready to approve")?;
    messages::tell(
        tx,
        ws,
        &o.candidate_id,
        "application_ready",
        json!({"title": pack.title, "company": pack.company}),
        &format!("application_ready:{id}:{}", &fp[..12]),
        caller,
    )?;
    due::tidy(tx, &o.candidate_id)?;
    get(tx, &id)
}

fn print(ws: &str, route: &str, candidate: &str, opportunity: &str, body: &str) -> String {
    if route == "bridge" {
        bridge::fingerprint(ws, candidate, opportunity, body)
    } else {
        text::sha(&format!("{opportunity}|{body}"))
    }
}
/// Where this posting would be submitted, if the owner allowed it there.
fn site(c: &Connection, ws: &str, pack: &Pack) -> Result<Option<(Platform, String, bool)>> {
    let Some((p, slug)) = pack.link.as_deref().and_then(adapters::detect) else { return Ok(None) };
    let ok = opt(
        c,
        "SELECT allowed FROM careers_submission_sites WHERE workspace_id=? AND platform=? AND slug=?",
        [ws, p.as_str(), &slug],
        |r| r.get(0),
    )?
    .unwrap_or(false);
    Ok(Some((p, slug, ok)))
}
pub fn approve(
    tx: &Tx,
    ws: &str,
    id: &str,
    fingerprint: &str,
    (by, how, caller): (&str, &str, &Actor),
    cfg: &Config,
) -> Result<Application> {
    let a = get(tx, id)?;
    if a.vacancy_problem == Some(VacancyProblem::Preferences) {
        return Err(VacancyProblem::Preferences.error());
    }
    if a.fingerprint != fingerprint
        || matches!(a.state, ApplicationState::Withdrawn | ApplicationState::Closed)
    {
        return Err(Error::conflict("This application changed after it was shown.")
            .recovery("Show the new version and ask again."));
    }
    vacancy::require(tx, &a)?;
    if a.approved.as_deref() == Some(fingerprint) {
        return Ok(a);
    }
    // Look again at everything that may have changed since it was prepared.
    let o = opportunities::get(tx, &a.opportunity_id)?;
    for (d, kind) in [(&a.pack.cv, DocKind::Cv), (&a.pack.letter, DocKind::CoverLetter)] {
        if let Some(d) = d {
            let now = attach(tx, ws, &o, &d.document_id, kind)?;
            if now.fingerprint != d.fingerprint || (d.file_sha.is_some() && now.file_sha != d.file_sha) {
                return Err(Error::conflict("A document in this application changed after it was prepared."));
            }
        }
    }
    let dom = o
        .role_id
        .as_deref()
        .map(|r| crate::roles::get(tx, r))
        .transpose()?
        .map(|r| r.domain)
        .unwrap_or_default();
    if let Some(b) = guard::is_employer(tx, &a.candidate_id, &dom, Some(&o.company))? {
        return Err(b.err());
    }
    tx.advance::<ApplicationMachine>(id, ApplicationEvent::Approve, Some(how))?;
    tx.execute(
        "UPDATE careers_applications SET approved=?, approved_at=?, approved_how=?, approved_by=? WHERE id=?",
        params![fingerprint, tx.now, how, by, id],
    )?;
    for d in [&a.pack.cv, &a.pack.letter].into_iter().flatten() {
        documents::approve(tx, &d.document_id, &d.fingerprint, how)?;
    }
    let can = site(tx, ws, &a.pack)?.is_some_and(|(p, _, ok)| {
        ok && if a.route == "bridge" {
            cfg.bridge.as_ref().is_some_and(|b| b.supports(ws, &a.pack))
        } else {
            cfg.submitters.iter().any(|s| s.platform() == p)
        }
    });
    if can {
        if a.route != "bridge" {
            tx.execute("UPDATE careers_applications SET route='direct' WHERE id=?", [id])?;
        }
        todo(
            tx,
            ws,
            Some(&a.candidate_id),
            "submit",
            &format!("submit:{id}:{fingerprint}"),
            &format!("Send the approved application for {} at {}.", a.pack.title, a.pack.company),
            json!({ "application_id": id, "fingerprint": fingerprint }),
        )?;
    } else {
        tx.execute("UPDATE careers_applications SET route='candidate_applies' WHERE id=?", [id])?;
        tx.advance::<ApplicationMachine>(
            id,
            ApplicationEvent::HandOver,
            Some("the candidate applies on the employer's site"),
        )?;
        if o.state == OpportunityState::Accepted {
            opportunities::advance(tx, &o.id, OpportunityEvent::Start, None)?;
        }
        messages::tell(
            tx,
            ws,
            &a.candidate_id,
            "apply_yourself",
            json!({"title": a.pack.title, "company": a.pack.company, "link": a.pack.link,
                   "application_id": id, "fingerprint": fingerprint}),
            &format!("apply_yourself:{id}:{fingerprint}"),
            caller,
        )?;
    }
    due::tidy(tx, &a.candidate_id)?;
    if by == "page" || (by == "owner" && matches!(caller, Actor::Owner)) {
        client_consent::desk_approval(tx, ws, &a.candidate_id, "papers", id, fingerprint)?;
    }
    get(tx, id)
}
/// The candidate says they applied. Recorded as their word, never as a confirmed submission.
pub fn report(tx: &Tx, ws: &str, id: &str, how: &str) -> Result<Application> {
    let a = get(tx, id)?;
    if a.state == ApplicationState::Reported {
        return Ok(a);
    }
    if a.state == ApplicationState::Approved {
        vacancy::require(tx, &a)?;
        tx.advance::<ApplicationMachine>(id, ApplicationEvent::HandOver, None)?;
    }
    tx.advance::<ApplicationMachine>(id, ApplicationEvent::Report, Some(how))?;
    tx.execute("UPDATE careers_applications SET reported_at=? WHERE id=?", params![tx.now, id])?;
    if opportunities::get(tx, &a.opportunity_id)?.state == OpportunityState::Accepted {
        opportunities::advance(tx, &a.opportunity_id, OpportunityEvent::Start, None)?;
    }
    stages::fire(tx, ws, &a.candidate_id, StageEvent::Send, "the candidate says they applied")?;
    due::tidy(tx, &a.candidate_id)?;
    get(tx, id)
}
pub fn unreport(tx: &Tx, id: &str) -> Result<Application> {
    tx.advance::<ApplicationMachine>(id, ApplicationEvent::Unreport, Some("they took it back"))?;
    tx.execute("UPDATE careers_applications SET reported_at=NULL WHERE id=?", [id])?;
    get(tx, id)
}
fn landed(tx: &Tx, ws: &str, a: &Application, reference: &str) -> Result<()> {
    tx.advance::<ApplicationMachine>(&a.id, ApplicationEvent::Confirm, Some(reference))?;
    tx.execute(
        "UPDATE careers_applications SET reference=?, submitted_at=? WHERE id=?",
        params![reference, tx.now, a.id],
    )?;
    if opportunities::get(tx, &a.opportunity_id)?.state == OpportunityState::Accepted {
        opportunities::advance(tx, &a.opportunity_id, OpportunityEvent::Start, None)?;
    }
    stages::fire(tx, ws, &a.candidate_id, StageEvent::Send, "an application was sent")?;
    due::tidy(tx, &a.candidate_id)?;
    Ok(())
}

/// The documents as they are in the workspace now, byte for byte what was approved.
async fn same_files(c: &Ctx, pack: &Pack) -> Result<()> {
    for d in [&pack.cv, &pack.letter].into_iter().flatten() {
        let changed = || {
            Error::conflict("A document in this application is not the one that was approved.")
                .recovery("Make the file again and ask the candidate to approve the new application.")
        };
        let (Some(id), Some(sha)) = (&d.file_id, &d.file_sha) else { return Err(changed()) };
        let sys = c.clone().with_actor(Actor::system("careers"));
        let f = crate::db::need(&sys, "files.get", "Looking at files", json!({ "id": id })).await?;
        if f["sha256"] != sha.as_str() {
            return Err(changed());
        }
    }
    Ok(())
}
/// What the owner is asked about: worked out from the stored application, never from the caller.
async fn submit_facts(c: Ctx, v: Value) -> Facts {
    let look = || -> Result<Facts> {
        let i: Submit = serde_json::from_value(v)?;
        let (a, who) = c.read(|db| {
            let a = get_in(db, c.workspace()?, &i.id)?;
            let who = crate::candidates::name(db, &a.candidate_id)?;
            Ok((a, who))
        })?;
        let (p, slug) = a
            .pack
            .link
            .as_deref()
            .and_then(adapters::detect)
            .ok_or_else(|| Error::invalid("That site is not known."))?;
        let mut with = vec!["their CV".to_string()];
        if a.pack.letter.is_some() {
            with.push("a cover letter".into());
        }
        match a.pack.answers.len() {
            0 => {}
            1 => with.push("1 answer".into()),
            n => with.push(format!("{n} answers")),
        }
        let site = format!("{}/{slug}", p.as_str());
        Ok(Facts {
            recipient: Some(site.clone()),
            recipient_note: Some(format!("The application form of \"{slug}\" on {}", p.as_str())),
            account: Some(who.clone()),
            connector: Some(p.as_str().into()),
            object_id: Some(a.id.clone()),
            // As it is now. If it changes after a yes, that yes no longer counts.
            content: Some(print(
                c.workspace()?,
                &a.route,
                &a.candidate_id,
                &a.opportunity_id,
                &serde_json::to_string(&a.pack)?,
            )),
            summary: Some(format!(
                "Apply on {site} for {who} with {}. The advert is called \"{}\". This exact application: {}",
                with.join(", "),
                text::clip(&a.pack.title, 80),
                i.fingerprint.chars().take(12).collect::<String>()
            )),
            ..Facts::default()
        })
    };
    look().unwrap_or_else(|_| Facts {
        summary: Some("Send an application that cannot be shown. It will not go out.".into()),
        effect: Some(Effect::Admin),
        ..Facts::default()
    })
}

/// What the owner reads before an application leaves: the job, the employer, the candidate, the
/// place it goes, every document (its words, and the file by name and digest) and every answer,
/// and the candidate's agreement. Read from the stored application, never from the caller; what
/// cannot be read is refused.
async fn submit_shows(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i: Submit = serde_json::from_value(v)?;
    let (a, who) = c.read(|db| {
        let a = get_in(db, c.workspace()?, &i.id)?;
        let who = crate::candidates::get_in(db, c.workspace()?, &a.candidate_id)?;
        Ok((a, who))
    })?;
    let (p, slug) = a
        .pack
        .link
        .as_deref()
        .and_then(adapters::detect)
        .ok_or_else(|| Error::invalid("That site is not known, so nobody was asked."))?;
    let mut out = vec![
        Shown::new("Job", a.pack.title.clone()),
        Shown::new("Employer", a.pack.company.clone()),
        Shown::new("Candidate", who.name.clone()),
        Shown::new(
            "Goes to",
            format!(
                "The application form of \"{slug}\" on {} ({})",
                p.as_str(),
                a.pack.link.clone().unwrap_or_default()
            ),
        ),
        Shown::new(
            "From",
            format!("{}, applying as themselves through the form; none of your accounts is used", who.name),
        ),
    ];
    let sys = c.clone().with_actor(Actor::system("careers"));
    for (label, at) in [("CV", &a.pack.cv), ("Cover letter", &a.pack.letter)] {
        let Some(at) = at else { continue };
        let d = c.read(|db| documents::get_in(db, c.workspace()?, &at.document_id))?;
        if d.version != at.version || d.fingerprint != at.fingerprint {
            return Err(Error::conflict(format!(
                "The {} is not the one that was approved, so nobody was asked.",
                label.to_lowercase()
            )));
        }
        let words = d.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n");
        out.push(Shown::new(label, words));
        let (Some(id), Some(sha)) = (&at.file_id, &at.file_sha) else {
            return Err(Error::conflict(format!(
                "The {}'s file cannot be read, so nobody was asked.",
                label.to_lowercase()
            )));
        };
        let f = crate::db::need(&sys, "files.get", "Looking at files", json!({ "id": id })).await?;
        if f["sha256"] != sha.as_str() {
            return Err(Error::conflict(format!(
                "The {}'s file is not the one that was approved, so nobody was asked.",
                label.to_lowercase()
            )));
        }
        out.push(Shown::file(
            f["name"].as_str().unwrap_or(label),
            f["size"].as_u64().unwrap_or_default(),
            sha,
        ));
    }
    for (n, x) in a.pack.answers.iter().enumerate() {
        out.push(Shown::new(format!("Question {}", n + 1), x.question.clone()));
        out.push(Shown::new(format!("Answer {}", n + 1), x.answer.clone()));
    }
    let (ok, why) = messages::consented(&sys, &who, "service").await?;
    if !ok {
        return Err(Error::new(
            Code::NotAllowedNow,
            format!("The candidate has not agreed to this: {why}. Nobody was asked."),
        ));
    }
    out.push(Shown::new("Candidate's agreement", why));
    out.push(Shown::new(
        "Approved by the candidate",
        format!(
            "This exact application, {}",
            match a.approved_by.as_deref() {
                Some("owner") => "said yes to in front of you",
                Some("message") => "said yes to in a message",
                Some("page") => "approved on their page",
                _ => "no yes recorded yet",
            }
        ),
    ));
    Ok(out)
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Approve {
    pub id: String,
    /// The fingerprint of the pack the candidate saw.
    pub fingerprint: String,
    pub statement_id: Option<String>,
    pub quote: Option<String>,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Submit {
    pub id: String,
    /// The fingerprint of the application that was approved. Anything else is refused.
    pub fingerprint: String,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Said {
    pub id: String,
    pub statement_id: Option<String>,
    pub quote: Option<String>,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Settle {
    pub id: String,
    /// Whether the employer received it.
    pub arrived: bool,
    /// Their reference, when it did.
    pub reference: Option<String>,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct SiteAllow {
    /// Any address on the employer's job board.
    pub url: String,
    pub allowed: bool,
    /// Why this is fine, such as a written agreement.
    pub note: Option<String>,
}
#[derive(Debug, Serialize, JsonSchema)]
pub struct Site {
    pub platform: String,
    pub slug: String,
    pub allowed: bool,
    pub note: Option<String>,
    /// Chausar knows how to apply on this kind of site.
    pub supported: bool,
}
#[derive(Debug, Serialize, JsonSchema)]
pub struct Waiting {
    /// `candidate`: they have to approve this exact pack. `owner`: approved, and a person sends or hands it over.
    pub waiting_for: String,
    pub candidate_name: String,
    pub application: Application,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct AppList {
    pub candidate_id: String,
}

fn supported(cfg: &Config, ws: &str, platform: &str, slug: &str) -> bool {
    cfg.bridge.as_ref().is_some_and(|b| b.board(ws, platform, slug))
        || cfg.submitters.iter().any(|s| s.platform().as_str() == platform)
}

pub fn register(s: &mut Setup) {
    s.ops.add(Op::write("careers.application_prepare", "Put an application together").describe("Takes documents that passed the evidence check and were written for this role. The candidate then approves this exact pack."), |c: Ctx, i: Prepare| async move {
        let o = c.read(|db| opportunities::get_in(db, c.workspace()?, &i.opportunity_id))?;
        access::check(&c, &o.candidate_id, "careers.application_prepare")?;
        let ws = c.workspace()?.to_string();
        c.write(|tx| prepare(tx, &ws, i, &c.actor, &Config::of(&c)))
    });
    s.ops.add(
        Op::read("careers.applications", "List a candidate's applications"),
        |c: Ctx, i: AppList| async move {
            access::check(&c, &i.candidate_id, "careers.applications")?;
            c.read(|db| of(db, &i.candidate_id))
        },
    );
    s.ops.add(
        Op::read("careers.applications_waiting", "Every application waiting for a yes")
            .describe("Across all candidates: packs a candidate has to approve, and approved ones a person still has to send or hand over.")
            .ui_only(),
        |c: Ctx, _: chausar_kernel::Empty| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| {
                let apps = all(db, &format!("{SELECT} WHERE a.workspace_id=? AND a.state IN ('ready','approved') ORDER BY a.updated_at"), [&ws], row)?;
                let mut waiting = Vec::new();
                for a in apps {
                    let a = vacancy::inspect(db, a)?;
                    if a.vacancy_problem.is_none() {
                        let name = crate::candidates::name(db, &a.candidate_id)?;
                        let waiting_for = if a.state == ApplicationState::Ready { "candidate" } else { "owner" };
                        waiting.push(Waiting { waiting_for: waiting_for.into(), candidate_name: name, application: a });
                    }
                }
                Ok(waiting)
            })
        },
    );
    s.ops.add(Op::read("careers.application", "Open an application"), |c: Ctx, i: ById| async move {
        let a = c.read(|db| get_in(db, c.workspace()?, &i.id))?;
        access::check(&c, &a.candidate_id, "careers.application")?;
        Ok(a)
    });
    s.ops.add(Op::write("careers.application_approve", "Record that a candidate approved an application").describe("For exactly the pack they saw, with their words. A change to anything in it needs a new approval."), |c: Ctx, i: Approve| async move {
        let a = c.read(|db| get_in(db, c.workspace()?, &i.id))?;
        access::check(&c, &a.candidate_id, "careers.application_approve")?;
        let (ws, cfg) = (c.workspace()?.to_string(), Config::of(&c));
        let authentication = c.k.ext::<SenderAuthentication>();
        c.write(|tx| {
            // A yes counts from the moment this version was ready to be shown.
            let ready: Ms = tx.query_row("SELECT updated_at FROM careers_applications WHERE id=?", [&i.id], |r| r.get(0))?;
            let about = format!("application:{}:{}", i.id, i.fingerprint);
            let a = get_in(tx, &ws, &i.id)?;
            vacancy::require(tx, &a)?;
            if a.route == "bridge" {
                bridge::candidate_yes(&c, tx, &a, &i, ready, &about)?;
            }
            if client_consent::manages(tx, &ws, &a.candidate_id)? {
                if a.approved.as_deref() == Some(&i.fingerprint) {
                    return approve(tx, &ws, &i.id, &i.fingerprint, ("owner", "", &c.actor), &cfg);
                }
                let by = client_consent::application(tx, &ws, &c.actor, &a, &i, ready, authentication.as_deref())?;
                let how = documents::said_yes(&c, tx, &a.candidate_id, i.statement_id.as_deref(), i.quote.as_deref(), ready)?;
                return approve(tx, &ws, &i.id, &i.fingerprint, (by, &how, &c.actor), &cfg);
            }
            let how = documents::approval(&c, tx, &a.candidate_id, i.statement_id.as_deref(), i.quote.as_deref(), ready, &about)?;
            let by = if crate::heard::is_person(&c.actor) { "owner" } else { "message" };
            approve(tx, &ws, &i.id, &i.fingerprint, (by, &how, &c.actor), &cfg)
        })
    });
    s.ops.add(
        Op::new(Effect::Send, "careers.application_submit", "Send an application to the employer")
            .describe("Only on a site the owner allowed, with the candidate's approval of this exact pack. Everywhere else the candidate applies themselves.")
            .timeout(300)
            .ready(|c: Ctx, v: Value| async move {
                let i: Submit = serde_json::from_value(v)?;
                let a = c.read(|db| get_in(db, c.workspace()?, &i.id))?;
                access::check(&c, &a.candidate_id, "careers.application_submit")?;
                may(&c, &i).await.map(drop)
            })
            .facts_in(submit_facts)
            .shows_or(submit_shows),
        |c: Ctx, i: Submit| async move {
            let a = c.read(|db| get_in(db, c.workspace()?, &i.id))?;
            access::check(&c, &a.candidate_id, "careers.application_submit")?;
            submit(&c, &i).await
        },
    );
    s.ops.add(
        Op::write("careers.application_report", "Record that a candidate says they applied")
            .describe("Kept as their word, marked as not verified."),
        |c: Ctx, i: Said| async move {
            let a = c.read(|db| get_in(db, c.workspace()?, &i.id))?;
            access::check(&c, &a.candidate_id, "careers.application_report")?;
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                let how = said_yes(
                    &c,
                    tx,
                    &a.candidate_id,
                    i.statement_id.as_deref(),
                    i.quote.as_deref(),
                    a.created_at,
                )?;
                report(tx, &ws, &i.id, &how)
            })
        },
    );
    s.ops.add(
        Op::write("careers.application_withdraw", "Withdraw an application"),
        |c: Ctx, i: crate::candidates::Reason| async move {
            let a = c.read(|db| get_in(db, c.workspace()?, &i.id))?;
            access::check(&c, &a.candidate_id, "careers.application_withdraw")?;
            c.write(|tx| {
                tx.advance::<ApplicationMachine>(&i.id, ApplicationEvent::Withdraw, Some(&i.why))?;
                tx.execute(
                    "UPDATE careers_applications SET close_reason=? WHERE id=?",
                    params![i.why, i.id],
                )?;
                get(tx, &i.id)
            })
        },
    );
    s.ops.add(
        Op::write("careers.application_settle", "Say whether an uncertain application arrived")
            .ui_only()
            .for_team(),
        |c: Ctx, i: Settle| async move {
            let ws = c.workspace()?.to_string();
            let current = c.read(|db| get_in(db, c.workspace()?, &i.id))?;
            access::check(&c, &current.candidate_id, "careers.application_settle")?;
            if current.route == "bridge" {
                return delivery::check(&c, &current, &i).await;
            }
            c.write(|tx| {
                let a = get_in(tx, &ws, &i.id)?;
                if a.route == "bridge" || a.state != ApplicationState::Uncertain {
                    return Err(Error::conflict("This application is not waiting to be settled."));
                }
                if let Some(r) = &a.receipt_id {
                    chausar_kernel::external::settle(tx, r, i.arrived, i.reference.as_deref())?;
                }
                if i.arrived {
                    let reference =
                        i.reference.as_deref().filter(|r| !r.trim().is_empty()).ok_or_else(|| {
                            Error::invalid("Give the employer's reference, so this counts as confirmed.")
                        })?;
                    landed(tx, &ws, &a, reference)?;
                } else {
                    tx.advance::<ApplicationMachine>(
                        &i.id,
                        ApplicationEvent::Refuse,
                        Some("checked: it did not arrive"),
                    )?;
                }
                crate::flags::clear_key(
                    tx,
                    &ws,
                    &format!("{}:ops:uncertain:{}", a.candidate_id, a.id),
                    "settled",
                )?;
                crate::db::changed(tx, &ws, "careers_applications", &i.id, "settled")?;
                get(tx, &i.id)
            })
        },
    );
    s.ops.add(Op::write("careers.site_allow", "Allow or stop sending applications on an employer's site").ui_only(), |c: Ctx, i: SiteAllow| async move {
        let ws = c.workspace()?.to_string();
        let Some((p, slug)) = adapters::detect(&i.url) else {
            return Err(Error::invalid("Applications can only be allowed on a job board Chausar recognises."));
        };
        let cfg = Config::of(&c);
        let supported = supported(&cfg, &ws, p.as_str(), &slug);
        c.write(|tx| {
            tx.execute(
                "INSERT INTO careers_submission_sites(id,workspace_id,platform,slug,allowed,note,at) VALUES(?,?,?,?,?,?,?) ON CONFLICT(workspace_id,platform,slug) DO UPDATE SET allowed=excluded.allowed, note=excluded.note, at=excluded.at",
                params![new_id("site"), ws, p.as_str(), slug, i.allowed, i.note, tx.now],
            )?;
            Ok(Site { platform: p.as_str().into(), slug, allowed: i.allowed, note: i.note, supported })
        })
    });
    s.ops.add(Op::read("careers.sites", "List sites where applications may be sent").ui_only(), |c: Ctx, _: Empty| async move {
        let (ws, cfg) = (c.workspace()?.to_string(), Config::of(&c));
        let out: Vec<Site> = c.read(|db| {
            all(db, "SELECT platform, slug, allowed, note FROM careers_submission_sites WHERE workspace_id=? ORDER BY platform, slug", [&ws], |r| {
                let platform: String = r.get(0)?;
                let slug: String = r.get(1)?;
                Ok(Site { supported: supported(&cfg, &ws, &platform, &slug), platform, slug, allowed: r.get(2)?, note: r.get(3)? })
            })
        })?;
        Ok(out)
    });
}
