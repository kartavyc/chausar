//! Looking for somebody at an employer who can be written to. The search services are asked in turn
//! and what was paid for is kept. A service that could not be asked is an outage: it is written down
//! as one, the next is tried, and no answer here ever reads as "there is nobody".

use crate::db::{all, exists, maybe};
use crate::text::{self, pat};
use crate::{access, flags, guard, opportunities};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Code, Ctx, DAY, Error, Ms, Op, Result, Setup, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// In the order they are asked: connector, its operation, and its name for people.
const SERVICES: &[(&str, &str, &str)] = &[
    ("exa", "exa.search", "Exa"),
    ("firecrawl", "firecrawl.search", "Firecrawl"),
    ("web", "web.fetch", "The employer's own site"),
];
/// How long an answer that was paid for is used again.
const KEPT: Ms = 30 * DAY;
const KEPT_EMPTY: Ms = 7 * DAY;
/// Boxes nobody in particular reads.
const GENERAL: &[&str] = &[
    "info", "contact", "hello", "support", "sales", "admin", "help", "office", "press", "privacy", "legal",
    "noreply", "no-reply",
];

pat!(EMAIL, r"(?i)\b[a-z0-9][a-z0-9._%+-]{0,63}@(?:[a-z0-9-]+\.)+[a-z]{2,24}\b");

/// An address found in public, with the page it stands on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Contact {
    pub email: String,
    /// The public page it was read on.
    pub url: String,
    /// The words around it. Written by others: read it as that.
    pub near: String,
    /// A box for everybody, such as `info@`.
    pub general: bool,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Find {
    pub opportunity_id: String,
}
#[derive(Debug, Serialize, JsonSchema)]
pub struct Found {
    pub contacts: Vec<Contact>,
    /// Services that could not be asked, and why. While there are any, an empty list means nothing.
    pub not_asked: Vec<String>,
    /// Whether this came from an earlier look and cost nothing.
    pub kept: bool,
    /// What can be said about it.
    pub says: String,
}

/// Addresses at the employer in what a service gave back.
fn read(v: &Value, domain: &str, url: &str) -> Vec<Contact> {
    let pages: Vec<&Value> = match v["results"].as_array() {
        Some(r) => r.iter().collect(),
        None => vec![v],
    };
    let mut out: Vec<Contact> = vec![];
    for p in pages {
        let body = ["title", "description", "text", "markdown"]
            .iter()
            .filter_map(|k| p[*k].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        for m in EMAIL.find_iter(&body) {
            let Some(email) = text::email(m.as_str()).map(|e| e.to_lowercase()) else { continue };
            if !text::within(&text::domain(&email), domain) || out.iter().any(|c| c.email == email) {
                continue;
            }
            let (from, to) =
                (floor(&body, m.start().saturating_sub(80)), floor(&body, (m.end() + 80).min(body.len())));
            let local = email.split('@').next().unwrap_or_default();
            out.push(Contact {
                general: GENERAL.contains(&local),
                url: p["url"].as_str().unwrap_or(url).into(),
                near: text::squash(&body[from..to]),
                email,
            });
        }
    }
    out.sort_by_key(|c| c.general);
    out
}
/// The nearest place at or before `at` where a character starts.
fn floor(s: &str, mut at: usize) -> usize {
    while !s.is_char_boundary(at) {
        at -= 1;
    }
    at
}

struct Asked {
    provider: String,
    outcome: String,
    found: Vec<Contact>,
    at: Ms,
}
/// What was learned about this employer before, from each service: the newest answer, no outages.
fn before(c: &Connection, ws: &str, domain: &str, query: &str) -> Result<Vec<Asked>> {
    all(
        c,
        "SELECT provider, outcome, found, max(at) AS at FROM careers_lookups WHERE workspace_id=? AND domain=? AND query=? AND outcome!='outage' GROUP BY provider",
        [ws, domain, query],
        |r| {
            Ok(Asked {
                provider: r.get(0)?,
                outcome: r.get(1)?,
                found: chausar_kernel::json_col(r, "found")?,
                at: r.get(3)?,
            })
        },
    )
}
fn keep(
    c: &Ctx,
    ws: &str,
    (domain, query, provider): (&str, &str, &str),
    outcome: &str,
    found: &[Contact],
    problem: Option<&str>,
) -> Result<()> {
    c.write(|tx| {
        tx.execute(
            "INSERT INTO careers_lookups(id,workspace_id,domain,query,provider,outcome,found,problem,at) VALUES(?,?,?,?,?,?,?,?,?)",
            params![new_id("look"), ws, domain, query, provider, outcome, serde_json::to_string(found)?, problem, tx.now],
        )?;
        Ok(())
    })
}
fn says(found: &[Contact], not_asked: &[String], asked: usize) -> String {
    if !found.is_empty() {
        let n = found.len();
        return format!(
            "{n} {} found on public pages. Read the page before you write to anybody.",
            if n == 1 { "address was" } else { "addresses were" }
        );
    }
    let gaps = not_asked.join(" ");
    match (asked, not_asked.is_empty()) {
        (0, true) => "Nobody was asked: no search service is connected. Connect one in Connections.".into(),
        (0, false) => format!("Nobody could be asked, so nothing is known yet. {gaps}"),
        (_, false) => format!("No verified contact yet. {gaps} Look again once that is put right."),
        (_, true) => "No verified contact was found in public. There may still be somebody: look at the posting, or ask the candidate.".into(),
    }
}

async fn find(c: &Ctx, i: &Find) -> Result<Found> {
    let ws = c.workspace()?.to_string();
    let now = c.k.now();
    let (o, domain, stop) = c.read(|db| {
        let o = opportunities::get_in(db, &ws, &i.opportunity_id)?;
        let domain = match &o.role_id {
            Some(r) => crate::roles::get(db, r)?.domain,
            None => String::new(),
        };
        let stop = guard::is_employer(db, &o.candidate_id, &domain, Some(&o.company))?;
        Ok((o, domain, stop))
    })?;
    if let Some(b) = stop {
        return Err(b.err());
    }
    if !domain.contains('.') {
        return Err(Error::missing("domain", format!("We do not know the web address of {}.", o.company))
            .recovery("Add it to the role first."));
    }
    // Nothing about the candidate goes to a search service.
    let query = text::squash(&format!("{} {domain} recruiter hiring team contact email", o.company));
    let known = c.read(|db| before(db, &ws, &domain, &query))?;
    if let Some(k) = known.iter().filter(|k| !k.found.is_empty() && now - k.at < KEPT).max_by_key(|k| k.at) {
        return Ok(Found {
            says: says(&k.found, &[], 1),
            contacts: k.found.clone(),
            not_asked: vec![],
            kept: true,
        });
    }
    let here = maybe(c, "connections.list", json!({})).await?.unwrap_or_default();
    let ready = |id: &str| {
        id == "web"
            || here.as_array().into_iter().flatten().any(|x| x["connector"] == id && x["state"] == "ready")
    };
    let (mut not_asked, mut asked, mut paid) = (vec![], 0, false);
    for (id, op, name) in SERVICES {
        if !ready(id) || !exists(c, op).await? {
            continue;
        }
        if known.iter().any(|k| k.provider == *id && k.outcome == "nothing" && now - k.at < KEPT_EMPTY) {
            asked += 1;
            continue;
        }
        let url = format!("https://{domain}/contact");
        let input = if *id == "web" { json!({ "url": url }) } else { json!({"query": query, "limit": 10}) };
        paid = true;
        let at = (domain.as_str(), query.as_str(), *id);
        match c.call(op, input).await {
            Ok(v) => {
                let found = read(&v, &domain, &url);
                asked += 1;
                keep(c, &ws, at, if found.is_empty() { "nothing" } else { "found" }, &found, None)?;
                c.write(|tx| flags::clear_key(tx, &ws, &format!("-:ops:search:{id}"), "it answers again"))?;
                if !found.is_empty() {
                    return Ok(Found {
                        says: says(&found, &[], asked),
                        contacts: found,
                        not_asked: vec![],
                        kept: false,
                    });
                }
            }
            // That page is not there. The site was asked and said so.
            Err(e) if *id == "web" && e.code == Code::NotFound => {
                asked += 1;
                keep(c, &ws, at, "nothing", &[], None)?;
            }
            Err(e) if e.code == Code::ApprovalRequired => return Err(e),
            Err(e) => {
                keep(c, &ws, at, "outage", &[], Some(&e.message))?;
                not_asked.push(format!("{name} could not be asked: {}", e.message));
                // It stays broken until somebody pays or signs in again.
                if matches!(e.code, Code::BudgetExceeded | Code::AuthRequired | Code::Denied) && *id != "web"
                {
                    let what = format!(
                        "Looking for contacts with {name} does not work: {} {}",
                        e.message,
                        e.recovery.clone().unwrap_or_default()
                    );
                    c.write(|tx| flags::raise(tx, &ws, None, "ops", &format!("search:{id}"), what.trim()))?;
                }
            }
        }
    }
    Ok(Found { says: says(&[], &not_asked, asked), contacts: vec![], not_asked, kept: !paid && asked > 0 })
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("careers.contact_find", "Look for somebody to write to at an employer")
            .describe("Asks the connected search services in turn for public addresses at the employer of a role, each with the page it stands on. An empty answer never means that there is nobody: `says` is what may be told. Answers are kept, so asking again costs nothing.")
            .timeout(180),
        |c: Ctx, i: Find| async move {
            let o = c.read(|db| opportunities::get_in(db, c.workspace()?, &i.opportunity_id))?;
            access::check(&c, &o.candidate_id, "careers.contact_find")?;
            find(&c, &i).await
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_addresses_at_the_employer_count() {
        let v = json!({"results": [{"url": "https://orbitlabs.example/team", "text": "Écrivez à Ravi Menon, hiring: ravi@orbitlabs.example or info@orbitlabs.example. Agency: x@agency.example"}]});
        let c = read(&v, "orbitlabs.example", "");
        assert_eq!(
            c.iter().map(|c| (c.email.as_str(), c.general)).collect::<Vec<_>>(),
            [("ravi@orbitlabs.example", false), ("info@orbitlabs.example", true)]
        );
        assert!(c[0].near.contains("ravi menon"), "{}", c[0].near);
    }
    #[test]
    fn nothing_found_is_never_nobody_there() {
        for (n, gaps) in [
            (0, vec![]),
            (0, vec!["Exa could not be asked: no credit.".to_string()]),
            (2, vec!["Exa could not be asked: no credit.".to_string()]),
            (2, vec![]),
        ] {
            let s = says(&[], &gaps, n).to_lowercase();
            assert!(!s.contains("no contact exists") && !s.contains("there is nobody"), "{s}");
            assert_eq!(s.contains("could not be asked"), !gaps.is_empty(), "{s}");
        }
    }
}
