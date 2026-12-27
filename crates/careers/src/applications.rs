//! Applications. The candidate approves one exact pack. It goes out only through a path the owner
//! has allowed for that site; otherwise the candidate gets the pack and applies. Chausar never
//! signs in to an employer's system as them.

use crate::db::{all, opt, todo};
use crate::documents::{self, DocKind, LineKind, said_yes};
use crate::machines::*;
use crate::opportunities::{self, Opportunity};
use crate::sources::adapters::{self, Platform};
use crate::{Config, access, due, guard, lint, messages, out, stages, text};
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
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Application {
    pub id: String,
    pub candidate_id: String,
    pub opportunity_id: String,
    /// `candidate_applies` or `direct`.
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
        created_at: r.get("created_at")?,
    })
}
pub fn get(c: &Connection, id: &str) -> Result<Application> {
    opt(c, "SELECT * FROM careers_applications WHERE id=?", [id], row)?
        .ok_or_else(|| Error::not_found("application", id))
}
pub fn of(c: &Connection, candidate: &str) -> Result<Vec<Application>> {
    all(
        c,
        "SELECT * FROM careers_applications WHERE candidate_id=? ORDER BY created_at DESC",
        [candidate],
        row,
    )
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Prepare {
    pub opportunity_id: String,
    pub cv_id: String,
    pub letter_id: Option<String>,
    #[serde(default)]
    pub answers: Vec<FormAnswer>,
    /// What the candidate should have ready, when they apply themselves.
    #[serde(default)]
    pub checklist: Vec<String>,
}
fn attach(c: &Connection, o: &Opportunity, id: &str, kind: DocKind) -> Result<Attached> {
    let d = documents::get(c, id)?;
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
pub fn prepare(tx: &Tx, ws: &str, i: Prepare, caller: &Actor) -> Result<Application> {
    let o = opportunities::get(tx, &i.opportunity_id)?;
    crate::conflicts::clear_of(tx, &o.id)?;
    if !matches!(o.state, OpportunityState::Accepted | OpportunityState::Working | OpportunityState::Replied)
    {
        return Err(Error::conflict("The candidate has not chosen this role."));
    }
    let dom = o
        .role_id
        .as_deref()
        .map(|r| crate::roles::get(tx, r))
        .transpose()?
        .map(|r| r.domain)
        .unwrap_or_default();
    if let Some(b) = guard::is_employer(tx, &o.candidate_id, &dom, Some(&o.company))? {
        return Err(b.err());
    }
    for a in &i.answers {
        let found = lint::review(tx, ws, &o.candidate_id, &a.answer, lint::Audience::Employer)?;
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
            if let Some(p) = documents::check(tx, &o.candidate_id, DocKind::CoverLetter, Some(&o), &[line])?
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
    let pack = Pack {
        company: o.company.clone(),
        title: o.title.clone(),
        link: o.url.clone(),
        cv: Some(attach(tx, &o, &i.cv_id, DocKind::Cv)?),
        letter: i.letter_id.as_deref().map(|l| attach(tx, &o, l, DocKind::CoverLetter)).transpose()?,
        answers: i.answers,
        checklist: i.checklist,
    };
    let body = serde_json::to_string(&pack)?;
    let fp = print(&o.id, &body);
    let live: Option<Application> = opt(
        tx,
        "SELECT * FROM careers_applications WHERE opportunity_id=? AND state NOT IN ('withdrawn','closed')",
        [&o.id],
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
    tx.advance::<ApplicationMachine>(&id, ApplicationEvent::Ready, None)?;
    stages::fire(tx, ws, &o.candidate_id, StageEvent::Ready, "an application is ready to approve")?;
    messages::tell(
        tx,
        ws,
        &o.candidate_id,
        "application_ready",
        json!({"title": o.title, "company": o.company}),
        &format!("application_ready:{id}:{}", &fp[..12]),
        caller,
    )?;
    due::tidy(tx, &o.candidate_id)?;
    get(tx, &id)
}

fn print(opportunity: &str, body: &str) -> String {
    text::sha(&format!("{opportunity}|{body}"))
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
    direct: impl Fn(Platform) -> bool,
) -> Result<Application> {
    let a = get(tx, id)?;
    if a.fingerprint != fingerprint {
        return Err(Error::conflict("This application changed after it was shown.")
            .recovery("Show the new version and ask again."));
    }
    if a.approved.as_deref() == Some(fingerprint) {
        return Ok(a);
    }
    // Look again at everything that may have changed since it was prepared.
    let o = opportunities::get(tx, &a.opportunity_id)?;
    for (d, kind) in [(&a.pack.cv, DocKind::Cv), (&a.pack.letter, DocKind::CoverLetter)] {
        if let Some(d) = d {
            let now = attach(tx, &o, &d.document_id, kind)?;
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
    let can = site(tx, ws, &a.pack)?.is_some_and(|(p, _, ok)| ok && direct(p));
    if can {
        tx.execute("UPDATE careers_applications SET route='direct' WHERE id=?", [id])?;
        todo(
            tx,
            ws,
            Some(&a.candidate_id),
            "submit",
            &format!("submit:{id}:{fingerprint}"),
            &format!("Send the approved application for {} at {}.", o.title, o.company),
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
            json!({"title": o.title, "company": o.company, "link": a.pack.link}),
            &format!("apply_yourself:{id}:{}", &fingerprint[..12]),
            caller,
        )?;
    }
    due::tidy(tx, &a.candidate_id)?;
    get(tx, id)
}
/// The candidate says they applied. Recorded as their word, never as a confirmed submission.
pub fn report(tx: &Tx, ws: &str, id: &str, how: &str) -> Result<Application> {
    let a = get(tx, id)?;
    if a.state == ApplicationState::Reported {
        return Ok(a);
    }
    if a.state == ApplicationState::Approved {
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
            let a = get(db, &i.id)?;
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
            content: Some(print(&a.opportunity_id, &serde_json::to_string(&a.pack)?)),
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
        let a = get(db, &i.id)?;
        let who = crate::candidates::get(db, &a.candidate_id)?;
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
        let d = c.read(|db| documents::get(db, &at.document_id))?;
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

/// Everything that has to hold for this exact application to go out now. Looked at before the owner
/// is asked, and again when it goes.
async fn may(c: &Ctx, i: &Submit) -> Result<(Application, Arc<dyn Submitter>)> {
    let id = i.id.as_str();
    let ws = c.workspace()?.to_string();
    let a = c.read(|db| get(db, id))?;
    let refuse = |why: &str| -> Result<Error> {
        access::log(c, &ws, Some(&a.candidate_id), "careers.application_submit", why)?;
        Ok(Error::new(Code::Denied, why.to_string())
            .recovery("Give the candidate the pack so they can apply themselves."))
    };
    let Some((platform, slug, allowed)) = c.read(|db| site(db, &ws, &a.pack))? else {
        return Err(refuse("There is no supported way to apply on this site for the candidate.")?);
    };
    if !allowed {
        return Err(refuse(&format!(
            "You have not allowed applications to be sent on {} for \"{slug}\".",
            platform.as_str()
        ))?);
    }
    let cfg = Config::of(c);
    let Some(way) = cfg.submitters.iter().find(|s| s.platform() == platform).cloned() else {
        return Err(refuse("There is no supported way to apply on this site for the candidate.")?);
    };
    let body = serde_json::to_string(&a.pack)?;
    if i.fingerprint != a.fingerprint || print(&a.opportunity_id, &body) != a.fingerprint {
        return Err(Error::conflict("This application is not the one this was asked for.")
            .recovery("Open it again and use the fingerprint it has now."));
    }
    if a.approved.as_deref() != Some(&a.fingerprint) || a.state != ApplicationState::Approved {
        return Err(Error::new(
            Code::NotAllowedNow,
            "The candidate has not approved this exact application.",
        ));
    }
    // Their page opens with a link, and an assistant may have read the message the link was in.
    if a.approved_by.as_deref() == Some("page") && !crate::heard::is_person(&c.actor) {
        return Err(Error::new(
            Code::Denied,
            "This was approved on the candidate's page, so you have to send it yourself.",
        )
        .recovery("The owner can open it under Applications and send it."));
    }
    same_files(c, &a.pack).await?;
    let who = c.read(|db| crate::candidates::get(db, &a.candidate_id))?;
    let dom = text::domain(a.pack.link.as_deref().unwrap_or_default());
    if let Some(b) = c.read(|db| guard::sending(db, &a.candidate_id, &dom, Some(&a.pack.company)))? {
        if b.code == "employer_unknown" {
            c.write(|tx| guard::ask_employer(tx, &ws, &a.candidate_id))?;
        }
        return Err(b.err());
    }
    let (ok, why) =
        messages::consented(&c.clone().with_actor(Actor::system("careers")), &who, "service").await?;
    if !ok {
        return Err(Error::new(Code::NotAllowedNow, format!("The candidate has not agreed to this: {why}.")));
    }
    if let Some(why) = c.read(|db| out::shut(db, &ws, &a.candidate_id))? {
        return Err(Error::new(Code::NotAllowedNow, why));
    }
    Ok((a, way))
}
pub async fn submit(c: &Ctx, i: &Submit) -> Result<Application> {
    let (a, way) = may(c, i).await?;
    let (id, ws) = (i.id.as_str(), c.workspace()?.to_string());
    let who = c.read(|db| crate::candidates::name(db, &a.candidate_id))?;
    c.write(|tx| tx.advance::<ApplicationMachine>(id, ApplicationEvent::Submit, None))?;
    let key = format!("application:{id}:{}", a.fingerprint);
    let done = out::submit(
        c,
        &a.candidate_id,
        &key,
        &format!("Apply for {} at {} for {}", a.pack.title, a.pack.company, who),
        serde_json::to_value(&a.pack)?,
        || async { way.submit(c, a.pack.link.as_deref().unwrap_or_default(), &a.pack).await },
    )
    .await;
    c.write(|tx| {
        match &done {
            Ok(r) => {
                tx.execute("UPDATE careers_applications SET receipt_id=? WHERE id=?", params![r.id, id])?;
                let reference = r.response.as_ref().and_then(|v| v["reference"].as_str()).unwrap_or(&r.id).to_string();
                landed(tx, &ws, &a, &reference)?;
            }
            Err(e) if e.code == Code::Uncertain => {
                let rid = e.data.as_ref().and_then(|d| d["receipt_id"].as_str()).map(str::to_string);
                tx.execute("UPDATE careers_applications SET receipt_id=? WHERE id=?", params![rid, id])?;
                tx.advance::<ApplicationMachine>(id, ApplicationEvent::LoseTrack, Some(&e.message))?;
                crate::flags::raise(tx, &ws, Some(&a.candidate_id), "ops", &format!("uncertain:{id}"), &format!("We cannot tell whether the application to {} arrived. Check with the employer before anything else is sent.", a.pack.company))?;
            }
            Err(e) => {
                tx.advance::<ApplicationMachine>(id, ApplicationEvent::Refuse, Some(&e.message))?;
            }
        }
        Ok(())
    })?;
    done?;
    c.read(|db| get(db, id))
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

pub fn register(s: &mut Setup) {
    s.ops.add(Op::write("careers.application_prepare", "Put an application together").describe("Takes documents that passed the evidence check and were written for this role. The candidate then approves this exact pack."), |c: Ctx, i: Prepare| async move {
        let o = c.read(|db| opportunities::get(db, &i.opportunity_id))?;
        access::check(&c, &o.candidate_id, "careers.application_prepare")?;
        let ws = c.workspace()?.to_string();
        c.write(|tx| prepare(tx, &ws, i, &c.actor))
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
                let apps = all(db, "SELECT a.* FROM careers_applications a JOIN careers_candidates c ON c.id=a.candidate_id WHERE c.workspace_id=? AND a.state IN ('ready','approved') ORDER BY a.updated_at", [&ws], row)?;
                apps.into_iter()
                    .map(|a| {
                        let name: String = db.query_row("SELECT name FROM careers_candidates WHERE id=?", [&a.candidate_id], |r| r.get(0))?;
                        let waiting_for = if a.state == ApplicationState::Ready { "candidate" } else { "owner" };
                        Ok(Waiting { waiting_for: waiting_for.into(), candidate_name: name, application: a })
                    })
                    .collect::<Result<Vec<_>>>()
            })
        },
    );
    s.ops.add(Op::read("careers.application", "Open an application"), |c: Ctx, i: ById| async move {
        let a = c.read(|db| get(db, &i.id))?;
        access::check(&c, &a.candidate_id, "careers.application")?;
        Ok(a)
    });
    s.ops.add(Op::write("careers.application_approve", "Record that a candidate approved an application").describe("For exactly the pack they saw, with their words. A change to anything in it needs a new approval."), |c: Ctx, i: Approve| async move {
        let a = c.read(|db| get(db, &i.id))?;
        access::check(&c, &a.candidate_id, "careers.application_approve")?;
        let (ws, cfg) = (c.workspace()?.to_string(), Config::of(&c));
        c.write(|tx| {
            // A yes counts from the moment this version was ready to be shown.
            let ready: Ms = tx.query_row("SELECT updated_at FROM careers_applications WHERE id=?", [&i.id], |r| r.get(0))?;
            let how = documents::approval(&c, tx, &a.candidate_id, i.statement_id.as_deref(), i.quote.as_deref(), ready, &format!("application:{}:{}", i.id, i.fingerprint))?;
            let by = if crate::heard::is_person(&c.actor) { "owner" } else { "message" };
            approve(tx, &ws, &i.id, &i.fingerprint, (by, &how, &c.actor), |p| cfg.submitters.iter().any(|s| s.platform() == p))
        })
    });
    s.ops.add(
        Op::new(Effect::Send, "careers.application_submit", "Send an application to the employer")
            .describe("Only on a site the owner allowed, with the candidate's approval of this exact pack. Everywhere else the candidate applies themselves.")
            .timeout(300)
            .ready(|c: Ctx, v: Value| async move {
                let i: Submit = serde_json::from_value(v)?;
                let a = c.read(|db| get(db, &i.id))?;
                access::check(&c, &a.candidate_id, "careers.application_submit")?;
                may(&c, &i).await.map(drop)
            })
            .facts_in(submit_facts)
            .shows_or(submit_shows),
        |c: Ctx, i: Submit| async move {
            let a = c.read(|db| get(db, &i.id))?;
            access::check(&c, &a.candidate_id, "careers.application_submit")?;
            submit(&c, &i).await
        },
    );
    s.ops.add(
        Op::write("careers.application_report", "Record that a candidate says they applied")
            .describe("Kept as their word, marked as not verified."),
        |c: Ctx, i: Said| async move {
            let a = c.read(|db| get(db, &i.id))?;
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
            let a = c.read(|db| get(db, &i.id))?;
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
            c.write(|tx| {
                let a = get(tx, &i.id)?;
                if a.state != ApplicationState::Uncertain {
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
        let supported = Config::of(&c).submitters.iter().any(|s| s.platform() == p);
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
                Ok(Site { supported: cfg.submitters.iter().any(|s| s.platform().as_str() == platform), platform, slug: r.get(1)?, allowed: r.get(2)?, note: r.get(3)? })
            })
        })?;
        Ok(out)
    });
}
