//! Addresses somebody gives us that Chausar opens later, by itself and again and again. A customer's
//! details could leave inside one (safety finding 15), so it is judged when it comes in, by what will
//! happen with it: an address an assistant made up that could carry something is a message to that
//! site. The judgement is `chausar_net::seen`, the same as for every other address.

use super::adapters::{self, Platform};
use crate::db::opt;
use crate::text;
use chausar_kernel::{Actor, Ctx, Effect, Error, Facts, Result, Tx};
use chausar_net::Url;
use chausar_net::seen::{self, Verdict};

/// Read an address the way the reader will. The scheme may be left out.
pub fn address(s: &str) -> Result<Url> {
    let s = s.trim();
    let full = if s.contains("://") { s.to_string() } else { format!("https://{s}") };
    Url::parse(&full)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
        .ok_or_else(|| Error::invalid("That is not a web address.").recovery("Copy it from the browser."))
}
/// Where a new employer's jobs are looked for when its board asks for a human check.
pub fn own_page(domain: &str) -> String {
    format!("https://{domain}/careers")
}

/// The board and the employer's name on it, or the page to read.
pub fn source(url: &str) -> Result<(Platform, String)> {
    let parsed = address(url)?;
    let host = parsed.host_str().unwrap_or_default();
    let invalid = || {
        Error::invalid("That is not how an employer is named on a job board.")
            .recovery("Copy the address of the employer's list of jobs.")
    };
    if parsed.password().is_some() || !parsed.username().is_empty() {
        return Err(invalid());
    }
    let known = matches!(
        host,
        "jobs.lever.co"
            | "jobs.ashbyhq.com"
            | "boards.greenhouse.io"
            | "job-boards.greenhouse.io"
            | "job-boards.eu.greenhouse.io"
            | "boards-api.greenhouse.io"
            | "jobs.smartrecruiters.com"
            | "careers.smartrecruiters.com"
            | "apply.workable.com"
    );
    if known && parsed.path().trim_matches('/').is_empty() {
        return Err(invalid());
    }
    let Some((platform, name)) = adapters::detect(url.trim()) else {
        if known {
            return Err(invalid());
        }
        return Ok((Platform::Website, parsed.to_string()));
    };
    if adapters::is_name(&name) { Ok((platform, name)) } else { Err(invalid()) }
}

/// What will be opened because of a company and, where there is one, a page of theirs. A company we
/// know already keeps the address it has.
pub fn opens(c: &Ctx, domain: &str, page: Option<&str>) -> Result<Vec<Url>> {
    let d = text::domain(domain);
    let ws = c.workspace()?;
    let known = c.read(|db| {
        opt(db, "SELECT 1 FROM careers_companies WHERE workspace_id=? AND domain=?", [ws, &d], |_| Ok(()))
    })?;
    let mut out = page.map(address).transpose()?.into_iter().collect::<Vec<_>>();
    if known.is_none() {
        out.push(address(&own_page(&d))?);
    }
    Ok(out)
}

/// The call as it really is. What cannot be read is refused when it runs, and counts as the worst
/// until then.
pub fn facts(c: &Ctx, what: &str, opens: Result<Vec<Url>>) -> Facts {
    if matches!(c.actor, Actor::Owner) {
        return Facts::default();
    }
    let (Ok(urls), Ok(ws)) = (opens, c.workspace()) else {
        return Facts {
            effect: Some(Effect::Send),
            summary: Some(format!("{what}: a web address that cannot be read")),
            ..Default::default()
        };
    };
    let (mut carrying, mut plain) = (vec![], vec![]);
    for u in &urls {
        match c.read(|db| seen::judge(db, ws, u, c.k.now())) {
            Ok(Verdict::Seen | Verdict::Plain) => plain.push(u),
            Ok(Verdict::Carries { why, .. }) => carrying.push((u, why)),
            Err(_) => carrying.push((u, "it could not be checked")),
        }
    }
    // Every place that will hear from us, those that could be told something first. The host comes
    // before its site: a yes for one host does not cover its neighbours, and a rule against the site
    // still holds.
    let mut to: Vec<String> = vec![];
    for u in carrying.iter().map(|x| x.0).chain(plain) {
        for r in [u.host_str().unwrap_or_default().to_lowercase(), seen::site(u)] {
            if !r.is_empty() && !to.contains(&r) {
                to.push(r);
            }
        }
    }
    let says: Vec<String> = carrying.iter().map(|(u, why)| format!("{u} (new to Chausar; {why})")).collect();
    let mut to = to.into_iter();
    Facts {
        effect: (!says.is_empty()).then_some(Effect::Send),
        summary: (!says.is_empty())
            .then(|| format!("{what}, which opens this address again and again: {}", says.join(", "))),
        recipient: to.next(),
        recipients: to.collect(),
        ..Default::default()
    }
}

/// Taken in. The owner's own addresses are known from now on. New ones from anybody else count toward
/// their site's day, so that a secret cut into many small pieces is asked about.
pub fn taken(tx: &Tx, ws: &str, urls: &[Url]) -> Result<()> {
    if tx.actor() == "owner" {
        seen::remember(tx, ws, urls.iter().map(Url::as_str), tx.now)?;
        return Ok(());
    }
    for u in urls {
        if seen::judge(tx, ws, u, tx.now)? != Verdict::Seen {
            seen::opened(tx, ws, u, tx.now)?;
        }
    }
    Ok(())
}
