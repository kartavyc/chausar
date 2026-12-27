//! Employers, where their jobs are listed, and the jobs. Shared by everyone, so none of it is
//! about a candidate.

use super::{Did, Run, old::Row, old::scaled};
use crate::sources::adapters::Platform;
use crate::{roles, text};
use chausar_kernel::rusqlite::params;
use chausar_kernel::{NewEvent, Result, new_id};

/// Lakhs a year to the smallest unit of rupees.
pub fn lakhs(s: &str) -> Option<i64> {
    scaled(s, 7).filter(|n| *n > 0)
}

pub fn company(r: &mut Run, o: &Row) -> Result<Did> {
    let domain = o.say("domain");
    if !text::domain(&domain).contains('.') {
        return Ok(Did::Out("it has no web address".into()));
    }
    let held = crate::db::count(
        r.tx,
        "SELECT count(*) FROM careers_companies WHERE workspace_id=? AND domain=?",
        [r.ws, &text::domain(&domain)],
    )?;
    let id = roles::company(r.tx, r.ws, &o.say("name"), &domain, "switchkar")?;
    r.tx.execute(
        "UPDATE careers_companies SET careers_url=coalesce(careers_url,?) WHERE id=?",
        params![o.text("careers_url"), id],
    )?;
    if let Some((platform, slug)) = board(&o.say("ats"), o.text("ats_slug"), o.text("careers_url")) {
        // Read on the next round, not all at once.
        let wait = r.tx.now + (o.int("id").unwrap_or(0).rem_euclid(24)) * chausar_kernel::HOUR;
        r.tx.execute(
            "INSERT INTO careers_sources(id,workspace_id,company_id,platform,slug,state,next_at,created_at,updated_at) VALUES(?,?,?,?,?,'active',?,?,?) ON CONFLICT DO NOTHING",
            params![new_id("src"), r.ws, id, platform.as_str(), slug, wait, r.tx.now, r.tx.now],
        )?;
    }
    Ok(if held == 0 { Did::Added(id) } else { Did::Merged(id) })
}
fn board(ats: &str, slug: Option<String>, page: Option<String>) -> Option<(Platform, String)> {
    let p = match ats.to_lowercase().as_str() {
        "greenhouse" => Platform::Greenhouse,
        "lever" => Platform::Lever,
        "ashby" => Platform::Ashby,
        "smartrecruiters" => Platform::Smartrecruiters,
        "workable" => Platform::Workable,
        "recruitee" => Platform::Recruitee,
        _ => return page.map(|u| (Platform::Website, u)),
    };
    slug.map(|s| (p, s))
}

pub fn role(r: &mut Run, o: &Row) -> Result<Did> {
    let Some(company) = r.id("jobs.companies", &o.say("company_id"))? else {
        return Ok(Did::Out("its employer was not brought in".into()));
    };
    let Some(posted) = o.at("posted_at") else {
        return Ok(Did::Out("no posting date, so it cannot be shown".into()));
    };
    let (title, url) = (o.say("title"), o.say("url"));
    if title.is_empty() || url.is_empty() {
        return Ok(Did::Out("no title or address".into()));
    }
    let (domain, platform): (String, Option<String>) = r.tx.query_row(
        "SELECT domain, (SELECT platform FROM careers_sources WHERE company_id=c.id ORDER BY created_at LIMIT 1) FROM careers_companies c WHERE id=?",
        [&company],
        |x| Ok((x.get(0)?, x.get(1)?)),
    )?;
    let city = o.say("city");
    let print = text::fingerprint(&domain, &title, &city);
    if o.text("fingerprint").is_some_and(|f| f != print) {
        r.note("role_fingerprints_differ");
    }
    let key = text::posting_key(&url);
    let held = crate::db::opt(
        r.tx,
        "SELECT id FROM careers_roles WHERE workspace_id=?1 AND (fingerprint=?2 OR id=(SELECT role_id FROM careers_postings WHERE workspace_id=?1 AND posting_key=?3))",
        [r.ws, &print, &key],
        |x| x.get::<_, String>(0),
    )?;
    if let Some(id) = held {
        return Ok(Did::Merged(id));
    }
    let platform = match o.say("source").as_str() {
        "ats" => platform.unwrap_or_else(|| "website".into()),
        "board" | "browser" => "website".into(),
        _ => "other".into(),
    };
    let state = match o.say("status").as_str() {
        "open" => "open",
        "stale" => "stale",
        _ => "closed",
    };
    let (min, max) =
        (o.text("salary_min").and_then(|s| lakhs(&s)), o.text("salary_max").and_then(|s| lakhs(&s)));
    let id = new_id("role");
    let first = o.at("first_seen_at").unwrap_or(posted);
    let last = o.at("last_seen_at").unwrap_or(first);
    r.tx.execute(
        "INSERT INTO careers_roles(id,workspace_id,company_id,title,title_norm,city,city_norm,remote,level,salary_min,salary_max,currency,field,url,posting_key,platform,fingerprint,posted_at,first_seen_at,last_seen_at,checked_at,misses,state,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
        params![
            id, r.ws, company, title, text::title(&title), city, text::city(&city), o.text("remote"), o.text("level").or_else(|| text::level_of(&title).map(Into::into)),
            min, max, min.or(max).map(|_| "INR"), o.text("field"), url, key, platform, print, posted, first, last, o.at("last_checked_at"), o.int("miss_count").unwrap_or(0), state, first, r.tx.now
        ],
    )?;
    r.tx.execute(
        "INSERT INTO careers_postings VALUES(?,?,?,?,NULL,?) ON CONFLICT DO NOTHING",
        params![r.ws, key, id, url, last],
    )?;
    r.tx.emit(NewEvent::new(r.ws, "careers_roles", "created", &id, serde_json::json!({})))?;
    Ok(Did::Added(id))
}

/// Only the part that protects somebody: an employer who must be left alone.
pub fn stats(r: &mut Run, o: &Row) -> Result<Did> {
    if !o.yes("dnc") {
        return Ok(Did::Out("counts start again from what Chausar sees".into()));
    }
    let Some(id) = r.id("jobs.companies", &o.key)? else {
        return Ok(Did::Out("its employer was not brought in".into()));
    };
    r.tx.execute("UPDATE careers_companies SET do_not_use=1 WHERE id=?", [&id])?;
    Ok(Did::Added(id))
}
pub fn signal(r: &mut Run, o: &Row) -> Result<Did> {
    let Some(company) = r.id("jobs.companies", &o.say("company_id"))? else {
        return Ok(Did::Out("its employer was not brought in".into()));
    };
    // The old service wrote two of these shorter.
    let kind = match o.say("kind").as_str() {
        "freeze" => "hiring_freeze".into(),
        k => k.to_string(),
    };
    let id = new_id("sig");
    r.tx.execute(
        "INSERT INTO careers_signals(id,workspace_id,company_id,kind,summary,url,seen_at) VALUES(?,?,?,?,?,?,?)",
        params![id, r.ws, company, kind, o.say("summary"), o.text("url"), o.at("seen_at").unwrap_or(r.tx.now)],
    )?;
    Ok(Did::Added(id))
}
pub fn spend(r: &mut Run, o: &Row) -> Result<Did> {
    let Some(m) = o.micros("usd").filter(|m| *m != 0) else {
        return Ok(Did::Out("nothing was spent".into()));
    };
    cost(r, None, "lookup", m, "USD", o.text("source"), o.at("at"))
}
pub fn cost(
    r: &mut Run,
    candidate: Option<&str>,
    kind: &str,
    micros: i64,
    currency: &str,
    source: Option<String>,
    at: Option<chausar_kernel::Ms>,
) -> Result<Did> {
    r.tx.execute(
        "INSERT INTO careers_costs(workspace_id,candidate_id,kind,micros,currency,source,at) VALUES(?,?,?,?,?,?,?)",
        params![r.ws, candidate, kind, micros, currency, source, at.unwrap_or(r.tx.now)],
    )?;
    Ok(Did::Added(r.tx.last_insert_rowid().to_string()))
}
