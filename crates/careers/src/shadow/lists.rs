//! Comparing what each side has on offer: the jobs open at each employer and each person's
//! shortlist. Not a reason to hold the move (a job board read an hour apart can differ), but every
//! difference is named so a person can look.

use super::compare::{Line, Look, counted};
use crate::db::all;
use chausar_kernel::{Result, rusqlite::Connection};
use std::collections::{BTreeMap, BTreeSet};

type Sets = BTreeMap<String, BTreeSet<String>>;

fn differ(what: &str, there: &Sets, here: &Sets) -> Line {
    let keys: BTreeSet<&String> = there.keys().chain(here.keys()).collect();
    let empty = BTreeSet::new();
    let mut d = vec![];
    for k in &keys {
        let (a, b) = (there.get(*k).unwrap_or(&empty), here.get(*k).unwrap_or(&empty));
        let (only_there, only_here) = (a.difference(b).count(), b.difference(a).count());
        if only_there + only_here > 0 {
            d.push(format!("{k}: {only_there} only there, {only_here} only here"));
        }
    }
    counted(what, false, keys.len(), d)
}

/// Open jobs at each employer, by the fingerprint both sides give a job.
pub fn jobs(c: &Connection, l: &Look) -> Result<Line> {
    let homes: BTreeMap<String, String> =
        l.old.rows("jobs.companies")?.iter().map(|r| (r.key.clone(), r.say("domain"))).collect();
    let mut there = Sets::new();
    for r in l.old.rows("jobs.roles")? {
        if let (Some(f), Some(home), "open") =
            (r.text("fingerprint"), homes.get(&r.say("company_id")), r.say("status").as_str())
        {
            there.entry(home.clone()).or_default().insert(f);
        }
    }
    let mut here = Sets::new();
    for (home, f) in all(
        c,
        "SELECT co.domain, r.fingerprint FROM careers_roles r JOIN careers_companies co ON co.id=r.company_id WHERE r.workspace_id=? AND r.state='open'",
        [l.ws],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    )? {
        here.entry(home).or_default().insert(f);
    }
    Ok(differ("jobs found", &there, &here))
}

/// The jobs each person is being offered and has not answered yet: the old service's proposed
/// targets, and the roles shown here. A job is known by its fingerprint, or by its employer when the
/// old target named no job.
pub fn shortlists(c: &Connection, l: &Look) -> Result<Line> {
    let prints: BTreeMap<String, String> = l
        .old
        .rows("jobs.roles")?
        .iter()
        .filter_map(|r| Some((r.key.clone(), r.text("fingerprint")?)))
        .collect();
    let mut there = Sets::new();
    for t in l.old.rows("case.targets")? {
        if t.say("status") == "proposed" {
            let job = prints
                .get(&t.say("role_id"))
                .cloned()
                .unwrap_or_else(|| format!("at {}", t.say("company").to_lowercase()));
            there.entry(t.say("ref")).or_default().insert(job);
        }
    }
    let mut here = Sets::new();
    for who in l.old.rows("case.members")?.iter().map(|r| r.key.clone()) {
        let Some(id) = l.candidate(c, &who)? else { continue };
        let shown: Vec<String> = all(
            c,
            "SELECT coalesce(r.fingerprint, 'at ' || lower(o.company)) FROM careers_opportunities o LEFT JOIN careers_roles r ON r.id=o.role_id WHERE o.candidate_id=? AND o.state='shown'",
            [&id],
            |r| r.get(0),
        )?;
        if !shown.is_empty() {
            here.entry(who).or_default().extend(shown);
        }
    }
    Ok(differ("shortlists", &there, &here))
}
