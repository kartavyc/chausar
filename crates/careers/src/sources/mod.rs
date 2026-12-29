//! Where jobs come from: which employers are read, how each one is doing, and an honest account of
//! what is not covered.

pub mod adapters;
pub mod fetch;
pub mod given;
pub mod website;

use crate::db::{all, count, opt};
use crate::machines::*;
use crate::roles::{self, Landed, Origin};
use crate::{Config, text, time};
use adapters::{Platform, Reading};
use chausar_kernel::rusqlite::{self, Connection, Row, params};
use chausar_kernel::{
    ById, Ctx, DAY, Effect, Empty, Error, HOUR, JobCtx, JobHandler, Ms, NewEvent, NewJob, Op, Outcome,
    Result, Setup, Tx, enum_col, new_id,
};
use fetch::ReadError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

/// How long a site that asked for a human check is left alone.
const REST: Ms = 7 * DAY;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "JobSource")]
pub struct Source {
    pub id: String,
    pub company_id: String,
    pub company: String,
    pub domain: String,
    pub platform: Platform,
    /// The board's name for the employer, or the address of the careers page.
    pub slug: String,
    pub state: SourceState,
    pub errors: i64,
    pub last_error: Option<String>,
    /// When a blocked site is tried again.
    pub resume_at: Option<Ms>,
    pub last_read_at: Option<Ms>,
    pub last_ok_at: Option<Ms>,
    /// Jobs listed at the last good read.
    pub last_count: Option<i64>,
    pub open_roles: i64,
    pub next_at: Ms,
}
const SELECT: &str = "SELECT s.*, c.name AS company, c.domain AS domain, (SELECT count(*) FROM careers_roles r WHERE r.workspace_id=s.workspace_id AND r.company_id=s.company_id AND r.state='open' AND EXISTS(SELECT 1 FROM careers_sightings p WHERE p.role_id=r.id AND p.withdrawn_at IS NULL AND p.origin IN (s.id, s.id || ':fallback'))) AS open_roles FROM careers_sources s JOIN careers_companies c ON c.id=s.company_id AND c.workspace_id=s.workspace_id";
fn row(r: &Row) -> rusqlite::Result<Source> {
    Ok(Source {
        id: r.get("id")?,
        company_id: r.get("company_id")?,
        company: r.get("company")?,
        domain: r.get("domain")?,
        platform: enum_col(r, "platform")?,
        slug: r.get("slug")?,
        state: enum_col(r, "state")?,
        errors: r.get("errors")?,
        last_error: r.get("last_error")?,
        resume_at: r.get("resume_at")?,
        last_read_at: r.get("last_read_at")?,
        last_ok_at: r.get("last_ok_at")?,
        last_count: r.get("last_count")?,
        open_roles: r.get("open_roles")?,
        next_at: r.get("next_at")?,
    })
}
pub fn get(c: &Connection, ws: &str, id: &str) -> Result<Source> {
    opt(c, &format!("{SELECT} WHERE s.workspace_id=? AND s.id=?"), [ws, id], row)?
        .ok_or_else(|| Error::not_found("job source", id))
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Sweep {
    pub source_id: String,
    /// `read`, `error` or `blocked`.
    pub outcome: String,
    pub pages: u32,
    pub listed: u32,
    /// Inside the last month.
    pub fresh: u32,
    pub added: u32,
    pub closed: u32,
    /// Left out because the posting has no date.
    pub undated: u32,
    pub too_old: u32,
    /// The whole list was read. Roles are closed only then.
    pub complete: bool,
    pub error: Option<String>,
}
impl Sweep {
    fn failed(id: &str, outcome: &str, e: &str) -> Self {
        Sweep {
            source_id: id.into(),
            outcome: outcome.into(),
            pages: 0,
            listed: 0,
            fresh: 0,
            added: 0,
            closed: 0,
            undated: 0,
            too_old: 0,
            complete: false,
            error: Some(e.into()),
        }
    }
}

/// Read one employer now.
pub async fn sweep(c: &Ctx, id: &str) -> Result<Sweep> {
    let cfg = Config::of(c);
    let ws = c.workspace()?.to_string();
    let src = c.read(|db| get(db, &ws, id))?;
    let started = c.k.now();
    match src.state {
        SourceState::Off => return Err(Error::conflict("This source is turned off.")),
        SourceState::Blocked => {
            if src.resume_at.is_some_and(|r| r > started) {
                return Ok(Sweep::failed(
                    id,
                    "blocked",
                    "Left alone for now because the site asked for a human check.",
                ));
            }
            c.write(|tx| tx.advance::<SourceMachine>(id, SourceEvent::TryAgain, Some("a week has passed")))?;
        }
        _ => {}
    }
    let was_blocked: bool = c.read(|db| {
        Ok(db.query_row(
            "SELECT ever_blocked FROM careers_sources WHERE workspace_id=? AND id=?",
            [&ws, id],
            |r| r.get(0),
        )?)
    })?;
    let mut got = Err(ReadError::HumanCheck);
    // After a human check, the employer's own site goes first.
    if was_blocked
        && !(src.platform == Platform::Website && text::within(&text::domain(&src.slug), &src.domain))
    {
        let own = c
            .read(|db| {
                Ok(db.query_row(
                    "SELECT careers_url FROM careers_companies WHERE workspace_id=? AND id=?",
                    [&ws, &src.company_id],
                    |r| r.get::<_, Option<String>>(0),
                )?)
            })?
            .unwrap_or_else(|| given::own_page(&src.domain));
        got = website::read(&cfg.reader, &own).await;
    }
    let fallback = got.is_ok();
    if !fallback {
        got = adapters::read(&cfg.reader, &cfg.bases, src.platform, &src.slug).await;
    }
    let platform = if fallback { Platform::Website } else { src.platform };
    if platform == Platform::Smartrecruiters
        && let Ok(read) = &mut got
    {
        fill_text(c, &cfg, &src.slug, read).await;
    }
    let id = if fallback { format!("{id}:fallback") } else { id.to_string() };
    c.write(|tx| {
        let current = get(tx, &ws, &src.id)?;
        if current.state == SourceState::Off {
            return Err(Error::conflict("This source is turned off."));
        }
        if let Some(latest) = opt(tx,
            "SELECT started_at FROM careers_sweeps WHERE workspace_id=? AND source_id=? ORDER BY id DESC LIMIT 1",
            [&ws, &src.id], |r| r.get::<_, Ms>(0))?
            && latest > started
        {
            return Err(Error::conflict("A newer read of this source has already finished."));
        }
        match got {
            Ok(got) => landed(tx, &ws, &current, platform, &id, got, started),
            Err(e) => failed(tx, &ws, &current, &e, started),
        }
    })
}
/// SmartRecruiters lists jobs without their text. Recheck details within the read budget
/// so a changed description can make a reviewed pack stale.
async fn fill_text(c: &Ctx, cfg: &Config, slug: &str, got: &mut Reading) {
    let cutoff = time::posting_cutoff(c.k.now());
    for p in got.postings.iter_mut().filter(|p| p.posted_at.is_some_and(|d| d >= cutoff)).take(30) {
        if let Some(id) = &p.detail
            && let Ok(body) = adapters::smart_text(&cfg.reader, &cfg.bases, slug, id).await
        {
            p.text.push_str(&body);
            p.detail = None;
        }
    }
}

fn record(tx: &Tx, ws: &str, s: &Sweep, started: Ms) -> Result<()> {
    tx.execute(
        "INSERT INTO careers_sweeps(workspace_id,source_id,outcome,pages,listed,fresh,added,closed,undated,too_old,complete,error,started_at,finished_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
        params![ws, s.source_id, s.outcome, s.pages, s.listed, s.fresh, s.added, s.closed, s.undated, s.too_old, s.complete, s.error, started, tx.now],
    )?;
    tx.emit(NewEvent::new(ws, "careers_sources", "swept", &s.source_id, serde_json::to_value(s)?))?;
    Ok(())
}
fn failed(tx: &Tx, ws: &str, src: &Source, e: &ReadError, started: Ms) -> Result<Sweep> {
    let said = e.to_string();
    let out = if *e == ReadError::HumanCheck {
        tx.advance::<SourceMachine>(&src.id, SourceEvent::HumanCheck, Some(&said))?;
        tx.execute("UPDATE careers_sources SET ever_blocked=1, resume_at=?, next_at=?, last_error=?, last_read_at=? WHERE id=?", params![tx.now + REST, tx.now + REST, said, tx.now, src.id])?;
        Sweep::failed(&src.id, "blocked", &said)
    } else {
        tx.advance::<SourceMachine>(&src.id, SourceEvent::Failed, Some(&said))?;
        // Back off with each failure, up to a day.
        let wait = (HOUR << src.errors.clamp(0, 5)).min(DAY);
        tx.execute(
            "UPDATE careers_sources SET errors=errors+1, next_at=?, last_error=?, last_read_at=? WHERE id=?",
            params![tx.now + wait, said, tx.now, src.id],
        )?;
        Sweep::failed(&src.id, "error", &said)
    };
    record(tx, ws, &out, started)?;
    Ok(out)
}
const EMPTY: &str = "The list came back empty. It is read again before any role is closed.";
fn landed(
    tx: &Tx,
    ws: &str,
    src: &Source,
    platform: Platform,
    id: &str,
    mut got: Reading,
    started: Ms,
) -> Result<Sweep> {
    let origin = Origin { id, url: &got.page };
    if got.postings.is_empty() && src.last_count.unwrap_or(0) > 0 && src.last_error.as_deref() != Some(EMPTY)
    {
        return failed(tx, ws, src, &ReadError::Refused(EMPTY.into()), started);
    }
    let complete = got.complete && got.postings.iter().all(|p| p.has_url() && !p.title.trim().is_empty());
    // A dated expiry is positive evidence even if every listing expired.
    got.postings.retain(|p| p.valid_through.is_none_or(|at| at >= tx.now));
    let mut s = Sweep {
        outcome: "read".into(),
        error: None,
        pages: got.pages,
        listed: got.postings.len() as u32,
        complete,
        ..Sweep::failed(&src.id, "read", "")
    };
    let mut links = BTreeMap::new();
    for p in &got.postings {
        if let Some(id) = &p.external_id {
            let key = text::posting_key(&p.url);
            if let Some(before) = links.insert(id, key.clone())
                && before != key
            {
                return failed(
                    tx,
                    ws,
                    src,
                    &ReadError::Shape("one job has conflicting posting links".into()),
                    started,
                );
            }
        }
    }
    for p in &got.postings {
        match roles::land(tx, ws, &src.company_id, &src.domain, platform, Some(&origin), p)? {
            Landed::Added(new) => {
                s.fresh += 1;
                s.added += u32::from(new);
            }
            Landed::Undated => s.undated += 1,
            Landed::TooOld => s.too_old += 1,
        }
    }
    if s.complete {
        s.closed = roles::finish_read(tx, ws, &origin, &got.postings)?;
        if id == src.id {
            s.closed += close_legacy(tx, ws, src, &got)?;
        }
    }
    tx.advance::<SourceMachine>(&src.id, SourceEvent::Worked, None)?;
    let warm = count(
        tx,
        "SELECT count(*) FROM careers_roles WHERE company_id=? AND state='open' AND posted_at>?",
        params![src.company_id, tx.now - time::WARM],
    )? > 0;
    let gap = if warm { 6 * HOUR } else { DAY };
    tx.execute("UPDATE careers_sources SET errors=0, last_error=NULL, resume_at=NULL, last_read_at=?, last_ok_at=?, last_count=?, next_at=? WHERE id=?", params![tx.now, tx.now, s.listed, tx.now + gap, src.id])?;
    record(tx, ws, &s, started)?;
    Ok(s)
}

/// Earlier builds kept the source id on some posting links. A complete read of that same board
/// can still retract them when the link identifies the board, even before it has a new sighting.
fn close_legacy(tx: &Tx, ws: &str, src: &Source, got: &Reading) -> Result<u32> {
    let urls: BTreeSet<_> = got.postings.iter().map(|p| text::posting_key(&p.url)).collect();
    let previous = all(
        tx,
        "SELECT DISTINCT r.id,r.url FROM careers_roles r JOIN careers_postings p ON p.role_id=r.id
        WHERE r.workspace_id=? AND r.origin IS NULL AND r.state!='closed' AND p.source_id=?",
        [ws, &src.id],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    )?;
    let mut closed = 0;
    for (id, url) in previous {
        let same_board =
            adapters::detect(&url).is_some_and(|(p, board)| p == src.platform && board == src.slug);
        let same_site = src.platform == Platform::Website && fetch::same_site(&url, &got.page);
        if (same_board || same_site) && !urls.contains(&text::posting_key(&url)) {
            roles::gone(tx, ws, &id, "the employer no longer lists it")?;
            closed += 1;
        }
    }
    Ok(closed)
}

pub struct SweepJob;
#[async_trait::async_trait]
impl JobHandler for SweepJob {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let i: ById = job.payload()?;
        match sweep(&job, &i.id).await {
            Ok(s) => Ok(Outcome::Done(serde_json::to_value(s)?)),
            Err(e) if e.code == chausar_kernel::Code::Conflict => {
                Ok(Outcome::Done(json!({"skipped": e.message})))
            }
            Err(e) => Err(e),
        }
    }
}
/// Queue every source whose time has come. One at a time per employer's board.
pub fn queue_due(tx: &Tx, ws: &str) -> Result<usize> {
    let due = all(
        tx,
        "SELECT id, platform FROM careers_sources WHERE workspace_id=? AND state!='off' AND next_at<=? ORDER BY next_at LIMIT 500",
        params![ws, tx.now],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    )?;
    for (id, platform) in &due {
        tx.enqueue(
            NewJob::new(ws, "careers.sweep", json!({ "id": id }))
                .dedupe(format!("sweep:{id}"))
                .lane(format!("sweep:{platform}"))
                .attempts(2),
        )?;
    }
    Ok(due.len())
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SourceAdd {
    pub company: String,
    /// The employer's own web address, such as `acme.example`.
    pub company_domain: String,
    /// Their job board or careers page. The board is recognised from it.
    pub url: String,
}
/// What is opened because of a source: the page, unless it is a list on a known board.
fn added(c: &Ctx, i: &SourceAdd) -> Result<Vec<chausar_net::Url>> {
    let (platform, page) = given::source(&i.url)?;
    given::opens(c, &i.company_domain, (platform == Platform::Website).then_some(page.as_str()))
}
fn source_opens(c: &Ctx, v: &serde_json::Value) -> Result<Vec<chausar_net::Url>> {
    added(c, &chausar_kernel::op::parse(v.clone())?)
}
#[derive(Debug, Serialize, JsonSchema)]
pub struct Coverage {
    pub employers: i64,
    /// Read without trouble in the last two days.
    pub current: i64,
    pub failing: i64,
    pub blocked: i64,
    pub off: i64,
    pub never_read: i64,
    pub open_roles: i64,
    pub open_hot: i64,
    /// Left out at the latest reads because they had no date.
    pub undated: i64,
    /// One plain line per employer we cannot vouch for.
    pub not_covered: Vec<String>,
    pub as_of: Ms,
}
pub fn coverage(c: &Connection, ws: &str, now: Ms) -> Result<Coverage> {
    let all_sources: Vec<Source> =
        all(c, &format!("{SELECT} WHERE s.workspace_id=? ORDER BY c.name"), [ws], row)?;
    let n = |f: &dyn Fn(&Source) -> bool| all_sources.iter().filter(|s| f(s)).count() as i64;
    let current =
        |s: &Source| s.state == SourceState::Active && s.last_ok_at.is_some_and(|t| now - t <= 2 * DAY);
    let not_covered = all_sources
        .iter()
        .filter(|s| !current(s))
        .map(|s| {
            let why = match s.state {
                SourceState::Blocked => format!(
                    "blocked. {} Next try on {}.",
                    s.last_error.clone().unwrap_or_default(),
                    time::day(s.resume_at.unwrap_or(now), "Asia/Kolkata")
                ),
                SourceState::Off => "turned off.".into(),
                SourceState::Failing => format!("not read. {}", s.last_error.clone().unwrap_or_default()),
                SourceState::Active => s.last_ok_at.map_or("not read yet.".into(), |t| {
                    format!("last read on {}.", time::day(t, "Asia/Kolkata"))
                }),
            };
            format!("{}: {why}", s.company)
        })
        .collect();
    Ok(Coverage {
        employers: all_sources.len() as i64,
        current: n(&current),
        failing: n(&|s| s.state == SourceState::Failing),
        blocked: n(&|s| s.state == SourceState::Blocked),
        off: n(&|s| s.state == SourceState::Off),
        never_read: n(&|s| s.last_ok_at.is_none()),
        open_roles: count(
            c,
            "SELECT count(*) FROM careers_roles WHERE workspace_id=? AND state='open'",
            [ws],
        )?,
        open_hot: count(
            c,
            "SELECT count(*) FROM careers_roles WHERE workspace_id=? AND state='open' AND posted_at>?",
            params![ws, now - time::HOT],
        )?,
        undated: count(
            c,
            "SELECT coalesce(sum(undated),0) FROM careers_sweeps w WHERE workspace_id=? AND outcome='read' AND id=(SELECT max(id) FROM careers_sweeps x WHERE x.source_id=w.source_id AND x.outcome='read')",
            [ws],
        )?,
        not_covered,
        as_of: now,
    })
}

pub fn register(s: &mut Setup) {
    s.job("careers.sweep", SweepJob);
    s.ops.add(Op::read("careers.sources", "List the employers whose jobs are read").describe("Each employer's board with its health: when it was last read, errors, and whether the site blocked us."), |c: Ctx, _: Empty| async move {
        let ws = c.workspace()?.to_string();
        let out: Vec<Source> = c.read(|db| all(db, &format!("{SELECT} WHERE s.workspace_id=? ORDER BY s.state='active', c.name"), [&ws], row))?;
        Ok(out)
    });
    s.ops.add(
        Op::read("careers.sources_coverage", "See which employers are covered and which are not"),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?.to_string();
            let now = c.k.now();
            c.read(|db| coverage(db, &ws, now))
        },
    );
    s.ops.add(Op::write("careers.sources_add", "Read an employer's jobs on a schedule").describe("Only for ongoing monitoring the owner requested. Check careers.sources first. Copy the employer’s exact public board or careers page. Never guess board names. Use jobboards.list for a one-time read.").ready(|c, v| async move { source_opens(&c, &v).map(drop) }).facts_in(|c, v| async move { given::facts(&c, "Read an employer's jobs on a schedule", source_opens(&c, &v)) }), |c: Ctx, i: SourceAdd| async move {
        let ws = c.workspace()?.to_string();
        let opens = added(&c, &i)?;
        let (platform, slug) = given::source(&i.url)?;
        c.write(|tx| {
            given::taken(tx, &ws, &opens)?;
            let comp = roles::company(tx, &ws, &i.company, &i.company_domain, "source")?;
            if platform == Platform::Website {
                tx.execute("UPDATE careers_companies SET careers_url=coalesce(careers_url,?) WHERE id=?", params![slug, comp])?;
            }
            let id = new_id("src");
            tx.execute("INSERT INTO careers_sources(id,workspace_id,company_id,platform,slug,state,next_at,created_at,updated_at) VALUES(?,?,?,?,?,'active',?,?,?) ON CONFLICT DO NOTHING", params![id, ws, comp, platform.as_str(), slug, tx.now, tx.now, tx.now])?;
            let held: String = tx.query_row("SELECT id FROM careers_sources WHERE workspace_id=? AND platform=? AND slug=?", params![ws, platform.as_str(), slug], |r| r.get(0))?;
            let existing = get(tx, &ws, &held)?;
            if existing.company_id != comp {
                return Err(Error::conflict("This board is already linked to a different employer.")
                    .recovery("Check the employer and the public board link before continuing."));
            }
            Ok(existing)
        })
    });
    s.ops.add(
        Op::new(Effect::Fetch, "careers.sources_sweep", "Read an employer's jobs now").timeout(300),
        |c: Ctx, i: ById| async move { sweep(&c, &i.id).await },
    );
    s.ops.add(
        Op::new(Effect::Fetch, "careers.roles_recheck", "Check that roles are still advertised").timeout(600),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| roles::age_out(tx, &ws))?;
            let (checked, closed) = roles::recheck(&c, &ws).await?;
            Ok(json!({"checked": checked, "closed": closed}))
        },
    );
    for (name, title, ev) in [
        ("careers.sources_off", "Stop reading an employer's jobs", SourceEvent::TurnOff),
        ("careers.sources_on", "Read an employer's jobs again", SourceEvent::TurnOn),
    ] {
        s.ops.add(Op::write(name, title), move |c: Ctx, i: ById| async move {
            let ws = c.workspace()?;
            c.write(|tx| {
                get(tx, ws, &i.id)?;
                tx.advance::<SourceMachine>(&i.id, ev, None)?;
                tx.execute(
                    "UPDATE careers_sources SET next_at=?, errors=0, last_error=NULL WHERE workspace_id=? AND id=?",
                    params![tx.now, ws, i.id],
                )?;
                get(tx, ws, &i.id)
            })
        });
    }
}
