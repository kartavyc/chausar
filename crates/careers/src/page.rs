//! The candidate's private web page. It shows only what is waiting for them, always read fresh from
//! the records, so there is never an old copy to answer. Every tap is checked again before anything
//! changes. The link is a secret: only its hash is kept.

use crate::db::{count, opt, setting, strings};
use crate::machines::*;
use crate::opportunities::{self, AnswerKind, Decline, Told};
use crate::{
    Config, access, applications, candidates, evidence, flags, interviews, prefs, stages, text, time,
};
use axum::Router;
use axum::extract::{Form, Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Code, Ctx, DAY, DONE, Error, Kernel, Ms, Op, Result, Setup, Tx, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

mod application;
#[cfg(test)]
mod tests;

const LIFE: Ms = 60 * DAY;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Choice {
    /// What tapping it does, such as `accept`.
    pub action: String,
    pub title: String,
    /// Ask for words with it.
    pub words: bool,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PageItem {
    /// Such as `role:opp_...`.
    pub id: String,
    /// Changes whenever what is shown changes. An answer must carry the one that was on screen.
    pub version: String,
    pub title: String,
    pub detail: Vec<String>,
    pub link: Option<String>,
    pub choices: Vec<Choice>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PageView {
    pub first_name: String,
    pub paused: bool,
    pub items: Vec<PageItem>,
    pub expires_at: Ms,
}
fn item(
    id: String,
    title: String,
    detail: Vec<String>,
    link: Option<String>,
    choices: &[(&str, &str, bool)],
) -> PageItem {
    let choices: Vec<Choice> = choices
        .iter()
        .map(|(a, t, w)| Choice { action: (*a).into(), title: (*t).into(), words: *w })
        .collect();
    let version = text::sha(&json!([id, title, detail, link, choices]).to_string())[..20].to_string();
    PageItem { id, version, title, detail, link, choices }
}
const DECLINES: &[(&str, &str, bool)] = &[
    ("accept", "Go ahead", false),
    ("ask", "Ask about it", true),
    ("decline_wrong_level", "Wrong level", false),
    ("decline_wrong_work", "Not my kind of work", false),
    ("decline_wrong_city", "Wrong city", false),
    ("decline_pay_too_low", "Pay too low", false),
    ("decline_not_this_company", "Not this employer", false),
    ("decline_already_applied", "I already applied", false),
    ("decline_other", "Not for me", true),
];

// Closing the service revokes all previous links. An owner may then make
// a new, proof-only link. It must never grant access to other work.
fn proof_question(c: &Connection, candidate: &str) -> Result<Option<flags::Question>> {
    let who = candidates::get(c, candidate)?;
    if who.stage != Stage::Closed
        || who.close_reason.as_deref() != Some("offer")
        || who.opted_out_at.is_some()
        || who.name == "Erased"
    {
        return Ok(None);
    }
    Ok(flags::open_questions(c, candidate)?.into_iter().find(|q| q.kind == "offer_proof"))
}

fn accessible(c: &Connection, candidate: &str) -> Result<bool> {
    Ok(stages::stage(c, candidate)? != Stage::Closed || proof_question(c, candidate)?.is_some())
}

/// Everything waiting for this candidate, in the order it matters.
fn items(c: &Connection, candidate: &str, now: Ms) -> Result<Vec<PageItem>> {
    items_in(c, candidate, now, false)
}

fn items_in(c: &Connection, candidate: &str, now: Ms, hi: bool) -> Result<Vec<PageItem>> {
    if stages::stage(c, candidate)? == Stage::Closed {
        return Ok(proof_question(c, candidate)?
            .map(|q| {
                item(
                    format!("question:{}", q.id),
                    q.text,
                    vec![],
                    None,
                    &[("option_0", "I would rather not", false), ("answer", "Share a reference", true)],
                )
            })
            .into_iter()
            .collect());
    }
    let mut out = vec![];
    let zone = candidates::get(c, candidate)?.timezone;
    for i in interviews::of(c, candidate)?.into_iter().filter(|i| {
        matches!(i.state, InterviewState::Scheduled | InterviewState::Confirmed)
            && i.calendar_review.is_none()
            && i.starts_at.is_some_and(|t| t > now)
    }) {
        if let Some(notes) = interviews::preparation::saved(c, &i)? {
            let mut detail = Vec::new();
            for f in notes.strengths {
                detail.push(format!("{} · {}", f.says, f.posting_quote));
            }
            detail.extend(notes.topics);
            detail.extend(notes.employer.into_iter().map(|f| format!("{} · {}", f.text, f.url)));
            if !detail.is_empty() {
                out.push(item(
                    format!("prep:{}", i.id),
                    format!("Interview preparation for {}", i.company),
                    detail,
                    None,
                    &[],
                ));
            }
        }
        if i.state != InterviewState::Scheduled {
            continue;
        }
        let when = i.starts_at.map(|t| time::say(t, &zone)).unwrap_or_default();
        out.push(item(
            format!("interview:{}", i.id),
            format!("Interview with {}", i.company),
            [Some(i.title), Some(when), i.place].into_iter().flatten().collect(),
            None,
            &[("confirm", "I can make it", false), ("cannot", "I cannot make it", true)],
        ));
    }
    for a in applications::of(c, candidate)? {
        if let Some(entry) = application::entry(c, &a, hi)? {
            out.push(entry);
        }
    }
    for q in flags::open_questions(c, candidate)? {
        let mut choices: Vec<(String, String, bool)> =
            q.options.iter().enumerate().map(|(n, o)| (format!("option_{n}"), o.clone(), false)).collect();
        choices.push(("answer".into(), "Send".into(), true));
        let shown: Vec<(&str, &str, bool)> =
            choices.iter().map(|(a, t, w)| (a.as_str(), t.as_str(), *w)).collect();
        let mut detail = vec![];
        if let Some(card) = q.data["card_id"].as_str()
            && let Some(lines) = opt(c, "SELECT lines FROM careers_profile_cards WHERE id=?", [card], |r| {
                r.get::<_, String>(0)
            })?
        {
            detail = serde_json::from_str::<Vec<evidence::CardLine>>(&lines)?
                .into_iter()
                .map(|l| l.text)
                .collect();
        }
        detail.extend(
            q.data["facts"].as_array().into_iter().flatten().filter_map(|f| f.as_str().map(str::to_string)),
        );
        out.push(item(format!("question:{}", q.id), q.text, detail, None, &shown));
    }
    for o in opportunities::current(c, candidate, "'shown'")? {
        let mut detail: Vec<String> = [
            o.city.clone(),
            o.posted_at.map(|t| format!("Posted {}", time::day(t, &zone))),
            o.summary.clone(),
        ]
        .into_iter()
        .flatten()
        .collect();
        detail.extend(o.reasons.iter().map(|r| r.says.clone()));
        detail.extend(o.gaps.iter().map(|g| format!("To check: {g}")));
        out.push(item(
            format!("role:{}", o.id),
            format!("{} at {}", o.title, o.company),
            detail,
            o.url,
            DECLINES,
        ));
    }
    for o in opportunities::current(c, candidate, "'declined','accepted'")?
        .into_iter()
        .filter(|o| o.decided_at.is_some_and(|t| now - t < DAY))
    {
        let what = if o.state == OpportunityState::Accepted { "You said go ahead." } else { "You said no." };
        let role = o.role_id.as_deref().map(|id| crate::roles::get(c, id)).transpose()?;
        let mut detail = vec![what.into()];
        let link = if role.as_ref().is_some_and(|r| r.state != RoleState::Open) {
            detail.push(applications::VacancyProblem::Unavailable.error().message);
            None
        } else {
            role.map(|r| r.url).or(o.url)
        };
        out.push(item(
            format!("role:{}", o.id),
            format!("{} at {}", o.title, o.company),
            detail,
            link,
            &[("undo", "Undo", false)],
        ));
    }
    Ok(out)
}

struct Opened {
    page: String,
    ws: String,
    candidate: String,
    expires_at: Ms,
}
/// The live page behind a link, or the one answer everyone else gets.
fn open(c: &Connection, token: &str, now: Ms) -> Result<Opened> {
    let gone = || Error::new(Code::NotFound, "This link has ended.").recovery("Ask us for a new one.");
    if token.len() < 20
        || token.len() > 64
        || !token.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(gone());
    }
    let o = opt(c, "SELECT id, workspace_id, candidate_id, expires_at FROM careers_pages WHERE token_hash=? AND state='live'", [text::sha(token)], |r| {
        Ok(Opened { page: r.get(0)?, ws: r.get(1)?, candidate: r.get(2)?, expires_at: r.get(3)? })
    })?
    .ok_or_else(gone)?;
    if o.expires_at <= now || !accessible(c, &o.candidate)? {
        return Err(gone());
    }
    Ok(o)
}
fn view(c: &Connection, o: &Opened, now: Ms, hi: bool) -> Result<PageView> {
    let name = candidates::name(c, &o.candidate)?;
    Ok(PageView {
        first_name: name.split(' ').next().unwrap_or("").into(),
        paused: stages::paused(c, &o.candidate)?,
        items: items_in(c, &o.candidate, now, hi)?,
        expires_at: o.expires_at,
    })
}

fn stale() -> Error {
    Error::conflict("This changed since your page was loaded, so nothing was done.")
        .recovery("Look at it again and answer the new version.")
}
/// Do what was tapped, if it is still what they were looking at.
fn act(
    tx: &Tx,
    cfg: &Config,
    o: &Opened,
    id: &str,
    version: &str,
    action: &str,
    words: Option<&str>,
) -> Result<()> {
    let (ws, who) = (o.ws.as_str(), o.candidate.as_str());
    if stages::paused(tx, who)? {
        return Err(Error::conflict("Your search is paused, so nothing was changed.")
            .recovery("Write to us when you want to carry on."));
    }
    let now = items(tx, who, tx.now)?;
    let shown = now.iter().find(|i| i.id == id).ok_or_else(stale)?;
    if shown.version != version || !shown.choices.iter().any(|c| c.action == action) {
        return Err(stale());
    }
    let words = words.map(str::trim).filter(|w| !w.is_empty()).map(|w| text::clip(w, 2000));
    let words = words.as_deref();
    let said = |tx: &Tx, w: &str| {
        evidence::add_statement(tx, ws, who, evidence::StatementKind::Page, None, w, tx.now)
    };
    let (kind, key) = id.split_once(':').ok_or_else(stale)?;
    let how = format!(
        "They tapped \"{}\" on their page",
        shown.choices.iter().find(|c| c.action == action).map(|c| c.title.as_str()).unwrap_or_default()
    );
    match kind {
        "role" => {
            let (answer, reason) = match action {
                "accept" => (AnswerKind::Accept, None),
                "ask" => (AnswerKind::Ask, None),
                "undo" => (AnswerKind::Undo, None),
                d => (
                    AnswerKind::Decline,
                    d.strip_prefix("decline_").and_then(|r| serde_json::from_value::<Decline>(json!(r)).ok()),
                ),
            };
            opportunities::answer(tx, ws, key, Told { answer, reason, words, via: prefs::Source::Page })?;
        }
        "application" => {
            let a = applications::get(tx, key)?;
            match action {
                "approve" => drop(applications::approve(
                    tx,
                    ws,
                    key,
                    &a.fingerprint,
                    ("page", &how, &chausar_kernel::Actor::system("careers")),
                    cfg,
                )?),
                "applied" => drop(applications::report(tx, ws, key, &how)?),
                "not_applied" => drop(applications::unreport(tx, key)?),
                "withdraw" => {
                    tx.advance::<ApplicationMachine>(key, ApplicationEvent::Withdraw, Some(&how))?;
                    if let Some(w) = words {
                        said(tx, w)?;
                    }
                }
                _ => {
                    let w = words.ok_or_else(|| Error::invalid("What should change?"))?;
                    said(tx, w)?;
                    crate::db::todo(
                        tx,
                        ws,
                        Some(who),
                        "change_application",
                        &format!("change:{key}:{}", text::sha(w)),
                        &format!("They want a change to the application for {}: {w}", a.pack.company),
                        json!({ "application_id": key }),
                    )?;
                }
            }
        }
        "interview" => {
            if action == "confirm" {
                interviews::confirm(tx, ws, key, &how, &chausar_kernel::Actor::system("careers"))?;
            } else {
                let i = interviews::get(tx, key)?;
                said(tx, words.unwrap_or("I cannot make it"))?;
                crate::db::todo(
                    tx,
                    ws,
                    Some(who),
                    "rearrange",
                    &format!("rearrange:{key}"),
                    &format!(
                        "They cannot make the interview with {}. Ask the employer for another time.",
                        i.company
                    ),
                    json!({ "interview_id": key }),
                )?;
            }
        }
        _ => {
            let q = flags::open_questions(tx, who)?.into_iter().find(|q| q.id == key).ok_or_else(stale)?;
            let picked = action.strip_prefix("option_").and_then(|n| n.parse::<usize>().ok());
            let said = picked
                .and_then(|n| q.options.get(n).map(String::as_str))
                .or(words)
                .ok_or_else(|| Error::invalid("Write your answer first."))?;
            candidates::answered(tx, ws, &q, said, picked, evidence::ProfileReply::Page)?;
        }
    }
    tx.execute("UPDATE careers_candidates SET last_activity_at=? WHERE id=?", params![tx.now, who])?;
    Ok(())
}

pub fn revoke_live(tx: &Tx, candidate: &str, why: &str) -> Result<()> {
    for id in strings(tx, "SELECT id FROM careers_pages WHERE candidate_id=? AND state='live'", [candidate])?
    {
        tx.advance::<PageMachine>(&id, PageEvent::Revoke, Some(why))?;
    }
    Ok(())
}
pub fn expire(tx: &Tx, ws: &str) -> Result<()> {
    for id in strings(
        tx,
        "SELECT id FROM careers_pages WHERE workspace_id=? AND state='live' AND expires_at<=?",
        params![ws, tx.now],
    )? {
        tx.advance::<PageMachine>(&id, PageEvent::Expire, None)?;
    }
    Ok(())
}
fn mint(tx: &Tx, ws: &str, candidate: &str) -> Result<(String, Ms)> {
    if !accessible(tx, candidate)? {
        return Err(Error::conflict("The service has ended for this candidate."));
    }
    revoke_live(tx, candidate, "a new link was made")?;
    let token = uuid::Uuid::new_v4().simple().to_string();
    let until = tx.now + LIFE;
    tx.execute("INSERT INTO careers_pages(id,workspace_id,candidate_id,state,token_hash,expires_at,created_at,updated_at) VALUES(?,?,?,'live',?,?,?,?)", params![new_id("page"), ws, candidate, text::sha(&token), until, tx.now, tx.now])?;
    Ok((token, until))
}

/// Where candidates can open their page, and where only this computer can.
fn addresses(c: &Ctx, ws: &str) -> Result<(Option<String>, Option<String>)> {
    let local =
        c.k.ext::<chausar_server::devices::Reach>().and_then(|r| r.url.read().ok().and_then(|u| u.clone()));
    Ok((c.read(|db| setting(db, ws, "page_base"))?, local))
}
/// A new link for a message that is about to leave, or nothing when candidates could not open it.
pub fn fresh(c: &Ctx, ws: &str, candidate: &str) -> Result<Option<String>> {
    let (Some(base), _) = addresses(c, ws)? else { return Ok(None) };
    let (token, _) = c.write(|tx| mint(tx, ws, candidate))?;
    Ok(Some(format!("{base}/c/{token}")))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Of {
    pub candidate_id: String,
}
#[derive(Debug, Serialize, JsonSchema)]
pub struct Link {
    /// The whole address, shown once. Making another ends this one.
    pub url: String,
    pub expires_at: Ms,
    /// False when the address only works on this computer.
    pub reachable: bool,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Address {
    /// Where candidates reach this Chausar, such as `https://jobs.example.com`.
    pub url: String,
}
#[derive(Debug, Serialize, JsonSchema)]
pub struct PageStatus {
    pub live: bool,
    pub expires_at: Option<Ms>,
    pub opened_at: Option<Ms>,
    pub answers: i64,
    pub view: PageView,
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("careers.page_link", "Make a candidate's private link").describe(
            "Works for 60 days. Making a new one ends the old one. Send it only to that candidate. Whoever holds the link can answer as them, so assistants never get one: put {page} in the wording of a message instead.",
        ).ui_only(),
        |c: Ctx, i: Of| async move {
            access::check(&c, &i.candidate_id, "careers.page_link")?;
            let ws = c.workspace()?.to_string();
            let (base, local) = addresses(&c, &ws)?;
            let (token, expires_at) = c.write(|tx| mint(tx, &ws, &i.candidate_id))?;
            let reachable = base.is_some();
            Ok(Link {
                url: format!("{}/c/{token}", base.or(local).unwrap_or_default()),
                expires_at,
                reachable,
            })
        },
    );
    s.ops.add(
        Op::write("careers.page_revoke", "Turn off a candidate's private link"),
        |c: Ctx, i: Of| async move {
            access::check(&c, &i.candidate_id, "careers.page_revoke")?;
            c.write(|tx| {
                revoke_live(tx, &i.candidate_id, "turned off")?;
                Ok(DONE)
            })
        },
    );
    s.ops.add(Op::read("careers.page", "See what a candidate's page shows"), |c: Ctx, i: Of| async move {
        access::check(&c, &i.candidate_id, "careers.page")?;
        let now = c.k.now();
        c.read(|db| {
            let live = opt(db, "SELECT expires_at, opened_at FROM careers_pages WHERE candidate_id=? AND state='live' AND expires_at>?", params![i.candidate_id, now], |r| Ok((r.get::<_, Ms>(0)?, r.get::<_, Option<Ms>>(1)?)))?;
            let name = candidates::name(db, &i.candidate_id)?;
            let live = if accessible(db, &i.candidate_id)? { live } else { None };
            Ok(PageStatus {
                live: live.is_some(),
                expires_at: live.map(|l| l.0),
                opened_at: live.and_then(|l| l.1),
                answers: count(db, "SELECT count(*) FROM careers_page_answers WHERE page_id IN (SELECT id FROM careers_pages WHERE candidate_id=?)", [&i.candidate_id])?,
                view: PageView { first_name: name.split(' ').next().unwrap_or("").into(), paused: stages::paused(db, &i.candidate_id)?, items: items(db, &i.candidate_id, now)?, expires_at: live.map_or(0, |l| l.0) },
            })
        })
    });
    s.ops.add(
        Op::write("careers.page_address_set", "Set where candidates open their pages").ui_only(),
        |c: Ctx, i: Address| async move {
            let ws = c.workspace()?.to_string();
            let u = i.url.trim().trim_end_matches('/');
            if !u.is_empty() && !u.starts_with("https://") {
                return Err(Error::invalid(
                    "Use an address that starts with https://, because the link is private.",
                ));
            }
            c.write(|tx| {
                if u.is_empty() {
                    tx.execute(
                        "DELETE FROM careers_settings WHERE workspace_id=? AND key='page_base'",
                        [&ws],
                    )?;
                } else {
                    crate::db::set(tx, &ws, "page_base", &json!(u))?;
                }
                Ok(DONE)
            })
        },
    );
}

/// Serves `/c/{token}`. Add it to the engine's routes.
pub struct Pages;
impl chausar_server::Routes for Pages {
    fn routes(&self, k: &Kernel) -> Router {
        Router::new()
            .route("/c/{token}", get(show))
            .route("/c/{token}/answer", post(tap))
            .with_state(k.clone())
    }
}
fn private(status: StatusCode, body: String) -> Response {
    let mut h = HeaderMap::new();
    for (k, v) in [
        (header::CACHE_CONTROL, "no-store"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_FRAME_OPTIONS, "DENY"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'",
        ),
    ] {
        h.insert(k, HeaderValue::from_static(v));
    }
    h.insert("x-robots-tag", HeaderValue::from_static("noindex, nofollow"));
    (status, h, Html(body)).into_response()
}
fn refused(e: &Error, back: Option<&str>) -> Response {
    let status = match e.code {
        Code::NotFound => StatusCode::NOT_FOUND,
        Code::InvalidInput => StatusCode::BAD_REQUEST,
        Code::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        _ => StatusCode::CONFLICT,
    };
    if status == StatusCode::INTERNAL_SERVER_ERROR {
        tracing::error!(detail = ?e.detail, "candidate page: {}", e.message);
    }
    let link = back.map(|t| format!("<p><a href=\"/c/{t}\">Back to your page</a></p>")).unwrap_or_default();
    private(
        status,
        shell(
            "Your job search",
            &format!("<h1>{}</h1><p>{}</p>{link}", esc(&e.message), esc(e.recovery.as_deref().unwrap_or(""))),
        ),
    )
}
fn hindi(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT_LANGUAGE)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.split(['-', ',', ';']).next())
        .is_some_and(|s| s.trim().eq_ignore_ascii_case("hi"))
}
async fn show(State(k): State<Kernel>, Path(token): Path<String>, headers: HeaderMap) -> Response {
    let hi = hindi(&headers);
    let now = k.now();
    let found = k.db().read(|c| {
        let o = open(c, &token, now)?;
        let v = view(c, &o, now, hi)?;
        Ok((o, v))
    });
    match found {
        Ok((o, v)) => {
            let seen = k.db().write_as("system:careers", |tx| {
                Ok(tx.execute(
                    "UPDATE careers_pages SET opened_at=coalesce(opened_at,?) WHERE id=?",
                    params![tx.now, o.page],
                )?)
            });
            if let Err(e) = seen {
                tracing::warn!(error = %e.message, "could not note that a page was opened");
            }
            private(StatusCode::OK, render(&token, &v, hi))
        }
        Err(e) => refused(&e, None),
    }
}
#[derive(Deserialize)]
struct Tap {
    item: String,
    version: String,
    action: String,
    words: Option<String>,
}
async fn tap(
    State(k): State<Kernel>,
    Path(token): Path<String>,
    headers: HeaderMap,
    Form(t): Form<Tap>,
) -> Response {
    let now = k.now();
    let o = match k.db().read(|c| open(c, &token, now)) {
        Ok(o) => o,
        Err(e) => return refused(&e, None),
    };
    let Some(cfg) = k.ext::<Config>() else {
        return refused(&Error::internal("careers is not set up"), None);
    };
    let who = format!("candidate:{}", o.candidate);
    let done = k.db().write_as(&who, |tx| {
        // The link may have been turned off since it was looked up.
        open(tx, &token, tx.now)?;
        act(tx, &cfg, &o, &t.item, &t.version, &t.action, t.words.as_deref())?;
        let ended = stages::stage(tx, &o.candidate)? == Stage::Closed;
        if ended {
            revoke_live(tx, &o.candidate, "answered")?;
        }
        Ok(ended)
    });
    let note = done.as_ref().err().map(|e| e.message.clone());
    let kept = k.db().write_as(&who, |tx| {
        tx.execute(
            "INSERT INTO careers_page_answers(workspace_id,page_id,item,action,value,accepted,note,at) VALUES(?,?,?,?,?,?,?,?)",
            params![o.ws, o.page, text::clip(&t.item, 100), text::clip(&t.action, 60), t.words.as_deref().map(|w| text::clip(w, 2000)), done.is_ok(), note, tx.now],
        )?;
        Ok(())
    });
    if let Err(e) = kept {
        tracing::error!(error = %e.message, "could not keep a page answer");
    }
    match done {
        Ok(true) => {
            private(StatusCode::OK, shell("Your job search", "<p>Thank you. Your answer was recorded.</p>"))
        }
        Ok(false) => Redirect::to(&format!("/c/{token}")).into_response(),
        Err(e) if t.item.starts_with("application:") && hindi(&headers) && e.message == stale().message => {
            private(
                StatusCode::CONFLICT,
                shell(
                    "आपका आवेदन",
                    &format!(
                        r#"<section lang="hi"><h1>आवेदन बदल गया है। आपका जवाब दर्ज नहीं हुआ।</h1><a href="/c/{}">नया संस्करण देखें और फिर जवाब दें।</a></section>"#,
                        esc(&token)
                    ),
                ),
            )
        }
        Err(e) => refused(&e, Some(&token)),
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
fn shell(title: &str, body: &str) -> String {
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{}</title><style>\
         :root{{color-scheme:light dark}}body{{font:16px/1.5 system-ui,sans-serif;max-width:38rem;margin:0 auto;padding:1.5rem 1rem 4rem}}h1{{font-size:1.4rem;margin:0 0 1rem}}h2{{font-size:1.05rem;margin:0 0 .4rem}}\
         section{{border:1px solid color-mix(in srgb,currentColor 18%,transparent);border-radius:12px;padding:1rem;margin:0 0 1rem}}ul{{margin:.2rem 0 .8rem;padding-left:1.1rem}}li{{white-space:pre-wrap;overflow-wrap:anywhere}}form{{display:flex;flex-wrap:wrap;gap:.5rem;margin:.4rem 0}}\
         button{{font:inherit;min-height:44px;padding:.4rem .9rem;border-radius:8px;border:1px solid color-mix(in srgb,currentColor 35%,transparent);background:transparent;color:inherit;cursor:pointer}}button:focus-visible,input:focus-visible,a:focus-visible{{outline:2px solid;outline-offset:2px}}\
         input[type=text]{{font:inherit;flex:1 1 12rem;min-height:44px;padding:.3rem .6rem;border-radius:8px;border:1px solid color-mix(in srgb,currentColor 35%,transparent);background:transparent;color:inherit}}small{{opacity:.7}}</style></head><body>{body}</body></html>",
        esc(title)
    )
}
fn render(token: &str, v: &PageView, hi: bool) -> String {
    let mut out = format!("<h1>Hello {}</h1>", esc(&v.first_name));
    if v.paused {
        out += "<p>Your search is paused. Write to us when you want to carry on.</p>";
    } else if v.items.is_empty() {
        out += "<p>Nothing needs you right now.</p>";
    }
    for i in &v.items {
        let hindi = hi && i.id.starts_with("application:");
        let lang = if hindi { " lang=\"hi\"" } else { "" };
        out += &format!("<section{lang} aria-label=\"{0}\"><h2>{0}</h2>", esc(&i.title));
        if !i.detail.is_empty() {
            out += &format!(
                "<ul>{}</ul>",
                i.detail.iter().map(|d| format!("<li>{}</li>", esc(d))).collect::<String>()
            );
        }
        if let Some(l) = i.link.as_deref().filter(|l| l.starts_with("https://")) {
            let label = if hindi {
                "नौकरी का विज्ञापन खोलें"
            } else {
                "Open the job advert"
            };
            out += &format!(
                "<p><a href=\"{}\" rel=\"noreferrer noopener\" target=\"_blank\">{label}</a></p>",
                esc(l)
            );
        }
        if !v.paused {
            let hidden = format!(
                "<input type=\"hidden\" name=\"item\" value=\"{}\"><input type=\"hidden\" name=\"version\" value=\"{}\">",
                esc(&i.id),
                esc(&i.version)
            );
            for c in &i.choices {
                let words = if c.words {
                    format!(
                        "<input type=\"text\" name=\"words\" maxlength=\"2000\" aria-label=\"{}\">",
                        esc(&c.title)
                    )
                } else {
                    String::new()
                };
                out += &format!(
                    "<form method=\"post\" action=\"/c/{token}/answer\">{hidden}{words}<button name=\"action\" value=\"{}\">{}</button></form>",
                    esc(&c.action),
                    esc(&c.title)
                );
            }
        }
        out += "</section>";
    }
    out += "<p><small>This page is private to you. Please do not share the link.</small></p>";
    shell("Your job search", &out)
}
