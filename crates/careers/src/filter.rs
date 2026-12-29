//! The free part of matching: rules in code that decide which roles are worth grading. The same
//! rules run wherever a role could surface, so something a candidate excluded cannot come back
//! through another door.

use crate::db::{all, opt};
use crate::machines::*;
use crate::prefs::{self, Prefs};
use crate::roles::{self, Role};
use crate::text::{self, pat};
use crate::{guard, time};
use chausar_connect::adapters::jobboards::evidence::{contract_quote, worldwide};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Error, Ms, Result, Tx};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

const UNVERIFIED: &str = "The last board check failed. Check the listing before choosing it.";
const CONTRACT_UNCONFIRMED: &str =
    "The listing does not confirm freelance or contract work without a full-time requirement.";
const WORLDWIDE_UNCONFIRMED: &str = "The listing does not confirm worldwide remote work.";
const NO_REMOTE: &str = "They do not want remote work.";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Reason {
    /// Such as `city`, `level`, `pay`, `excluded`, `company`, `employer`, `avoided`, `old`.
    pub code: String,
    pub text: String,
}
fn no(code: &str, text: impl Into<String>) -> Option<Reason> {
    Some(Reason { code: code.into(), text: text.into() })
}

pat!(
    ESTATE,
    r"\b(?:real[- ]?estate|realty|realtors?|proptech|prop[- ]tech|property (?:portal|developers?|consultants?|listings?|marketplace|brokers?|sales|advisor)|properties|housing (?:portal|projects?|society)|home ?buyers?|builders? and developers?|builder floors?|residential (?:projects?|plots?)|township)\b"
);
pat!(
    ESTATE_BRANDS,
    r"\b(?:lodha|nobroker|magicbricks|99acres|square ?yards|proptiger|anarock|housing\.com|makaan|dlf|sobha|brigade group|prestige group|godrej properties|puravankara|knight frank|cushman|jll|cbre)\b"
);
pat!(NOT_ESTATE, r"\bintellectual property\b");
pat!(
    BANKING,
    r"\b(?:investment bank(?:ing|er)?|ibd|m&a advisory|equity capital markets|debt capital markets)\b"
);

pat!(
    NEGATION,
    r"^(?:please )?(?:no|not|avoid|never|nothing in|no more|anything but|don't want|do not want)\s+(?:any\s+|in\s+)?"
);

/// Everything the rules need besides the role.
pub struct Judge {
    pub prefs: Prefs,
    employers: guard::Employers,
    /// Levels the candidate turned down as wrong.
    wrong_levels: Vec<i32>,
    unavailable: std::collections::HashSet<String>,
    estate: bool,
    banking: bool,
    phrases: Vec<String>,
}
impl Judge {
    pub fn load(c: &Connection, candidate: &str) -> Result<Judge> {
        let wrong = all(
            c,
            "SELECT DISTINCT r.level FROM careers_opportunities o JOIN careers_roles r ON r.id=o.role_id WHERE o.candidate_id=? AND o.state='declined' AND o.decline_reason='wrong_level' AND r.level IS NOT NULL",
            [candidate],
            |r| r.get::<_, String>(0),
        )?;
        let mut judge = Judge::new(
            prefs::load(c, candidate)?,
            guard::employers(c, candidate)?,
            wrong.iter().filter_map(|l| text::band(l)).collect(),
        );
        // A failed read is neither a withdrawal nor evidence the job is still open.
        judge.unavailable = all(
            c,
            "SELECT s.id FROM careers_sources s JOIN careers_candidates c
            ON c.workspace_id=s.workspace_id WHERE c.id=? AND s.state IN ('failing','blocked')",
            [candidate],
            |r| r.get::<_, String>(0),
        )?
        .into_iter()
        .collect();
        Ok(judge)
    }
    pub fn new(prefs: Prefs, employers: guard::Employers, wrong_levels: Vec<i32>) -> Judge {
        let (mut estate, mut banking, mut phrases) = (false, false, vec![]);
        for p in &prefs.not_these {
            let p = text::squash(p);
            let p = NEGATION.replace(&p, "").trim_matches(['.', ' ']).to_string();
            if p.contains("real estate") || p.contains("realty") || p == "property" {
                estate = true;
            } else if p.contains("investment bank") {
                banking = true;
            } else if p.len() > 2 {
                phrases.push(p);
            }
        }
        Judge { prefs, employers, wrong_levels, estate, banking, phrases, unavailable: Default::default() }
    }

    /// The first rule a role breaks, or `None` when it passes them all.
    pub fn against(&self, r: &Role, now: Ms) -> Option<Reason> {
        if r.state != RoleState::Open || r.posted_at > now || r.posted_at < time::posting_cutoff(now) {
            return no("old", "It is no longer advertised, or was posted more than a month ago.");
        }
        if r.origin.as_deref().is_some_and(|o| self.unavailable.contains(o.trim_end_matches(":fallback"))) {
            return no("unverified", UNVERIFIED);
        }
        self.mismatch(r)
    }

    /// What the candidate wants, independent of a posting's age and the last board read.
    pub(crate) fn mismatch(&self, r: &Role) -> Option<Reason> {
        let p = &self.prefs;
        let key = text::company_key(&r.company);
        if p.excluded_companies.iter().any(|x| {
            text::company_key(x) == key || (x.contains('.') && text::within(&r.domain, &text::domain(x)))
        }) {
            return no("company", format!("They do not want {}.", r.company));
        }
        if self.employers.domains.iter().any(|e| {
            text::within(&r.domain, &e.domain)
                || e.name.as_deref().is_some_and(|n| text::company_key(n) == key)
        }) {
            return no("employer", format!("They work at {} now.", r.company));
        }
        let about = text::squash(&format!(
            "{} {} {} {}",
            r.company,
            r.domain,
            r.title,
            r.field.as_deref().unwrap_or("")
        ));
        let body = r.text.as_deref().map(|t| text::squash(&text::clip(t, 1500))).unwrap_or_default();
        if self.estate && estate(&about, &body) {
            return no("excluded", "They do not want real estate.");
        }
        if self.banking && (BANKING.is_match(&about) || BANKING.is_match(&body)) {
            return no("excluded", "They do not want investment banking.");
        }
        if let Some(x) = self.phrases.iter().find(|x| has(&about, x)) {
            return no("excluded", format!("They said no to \"{x}\"."));
        }
        if let Some(x) = self.place(r) {
            return Some(x);
        }
        if let Some(b) = r.level.as_deref().and_then(text::band) {
            let wanted: Vec<i32> = p.levels.iter().filter_map(|l| text::band(l)).collect();
            if !wanted.is_empty() && !wanted.iter().any(|w| (w - b).abs() <= 1) {
                return no("level", "It is at the wrong level.");
            }
            if self.wrong_levels.contains(&b) && !wanted.contains(&b) {
                return no("level", "They turned down similar roles at this level.");
            }
        }
        if let (Some(min), Some(max)) = (&p.salary_min, &r.salary_max)
            && min.currency == max.currency
            && max.minor < min.minor
        {
            return no("pay", "It pays less than they need.");
        }
        if p.freelance_only && contract_quote(None, &r.title, r.text.as_deref().unwrap_or("")).is_none() {
            return no("contract", CONTRACT_UNCONFIRMED);
        }
        if !(p.roles.is_empty() && p.keywords.is_empty()) && !self.wanted(&about, &r.title) {
            return no("work", "The job title does not match what they want.");
        }
        None
    }
    /// Something they said no to that only the body of the posting mentions.
    pub fn mentions(&self, r: &Role) -> Option<&str> {
        let body = text::squash(r.text.as_deref()?);
        self.phrases.iter().find(|x| has(&body, x)).map(String::as_str)
    }
    fn place(&self, r: &Role) -> Option<Reason> {
        let p = &self.prefs;
        let remote = r.remote.as_deref() == Some("remote");
        if remote && p.remote_ok == Some(false) {
            return no("city", NO_REMOTE);
        }
        if p.worldwide_remote_only {
            if !worldwide(remote, &r.city, &r.title, r.text.as_deref().unwrap_or("")) {
                return no("worldwide", WORLDWIDE_UNCONFIRMED);
            }
            return None;
        }
        if remote && p.remote_ok == Some(true) {
            return None;
        }
        let city = text::city(&r.city);
        // A posting that says nothing about place stays in; the gap is shown to the candidate.
        if p.cities.is_empty() && p.remote_ok != Some(true) || city.is_empty() && r.remote.is_none() {
            return None;
        }
        if r.remote.as_deref() == Some("remote") && city.is_empty() {
            return no("city", "It is remote, and they want to work in a set place.");
        }
        if !city.is_empty() && p.cities.iter().any(|c| text::city(c) == city) {
            None
        } else {
            no(
                "city",
                format!(
                    "It is in {}, which is not one of their cities.",
                    if r.city.is_empty() { "another place" } else { &r.city }
                ),
            )
        }
    }
    fn wanted(&self, about: &str, title: &str) -> bool {
        const RANK: &[&str] = &[
            "intern",
            "junior",
            "senior",
            "lead",
            "principal",
            "staff",
            "head",
            "of",
            "director",
            "vp",
            "the",
            "and",
            "associate",
        ];
        let t = format!(" {} ", text::title(title));
        let role = |w: &String| {
            let w = text::title(w);
            let core: Vec<&str> = w.split(' ').filter(|x| !x.is_empty() && !RANK.contains(x)).collect();
            t.contains(&format!(" {w} "))
                || (!core.is_empty() && core.iter().all(|x| t.contains(&format!(" {x} "))))
        };
        self.prefs.roles.iter().any(role) || self.prefs.keywords.iter().any(|k| has(about, &text::squash(k)))
    }
}
fn estate(about: &str, body: &str) -> bool {
    let clean = |s: &str| NOT_ESTATE.replace_all(s, " ").into_owned();
    ESTATE_BRANDS.is_match(about) || ESTATE.is_match(&clean(about)) || ESTATE.is_match(&clean(body))
}
/// Whole words only: "sales" is not in "salesforce".
pub(crate) fn has(text: &str, phrase: &str) -> bool {
    let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    !phrase.is_empty()
        && text
            .match_indices(phrase)
            .any(|(i, m)| edge(text[..i].chars().next_back()) && edge(text[i + m.len()..].chars().next()))
}

/// Why the employer itself is out, whoever the candidate is.
pub fn employer_out(c: &Connection, company_id: &str, now: Ms) -> Result<Option<Reason>> {
    if opt(c, "SELECT 1 FROM careers_companies WHERE id=? AND do_not_use=1", [company_id], |_| Ok(()))?
        .is_some()
    {
        return Ok(no("do_not_contact", "You asked not to use this employer."));
    }
    Ok(roles::avoided(c, company_id, now)?.and_then(|w| no("avoided", format!("Recent news: {w}"))))
}

pub(crate) fn blocked(tx: &Tx, candidate: &str, role: &Role) -> Result<Option<Reason>> {
    Ok(Judge::load(tx, candidate)?.against(role, tx.now).or(employer_out(tx, &role.company_id, tx.now)?))
}

/// A role held for a candidate: the row, its state and its grade.
type Held = (String, OpportunityState, Option<String>, Role);
fn open(c: &Connection, candidate: &str, states: &str) -> Result<Vec<Held>> {
    let sql = format!(
        "SELECT o.id AS oid, o.state AS ostate, o.grade AS ograde, r.*, c.name AS company, c.domain AS domain FROM careers_opportunities o JOIN careers_roles r ON r.id=o.role_id JOIN careers_companies c ON c.id=r.company_id WHERE o.candidate_id=? AND o.state IN ({states})"
    );
    all(c, &sql, [candidate], |r| {
        Ok((r.get("oid")?, chausar_kernel::enum_col(r, "ostate")?, r.get("ograde")?, roles::row(r)?))
    })
}
/// Judge every undecided role again. Returns how many left the candidate's shortlist.
pub fn recheck(tx: &Tx, ws: &str, candidate: &str) -> Result<usize> {
    let j = Judge::load(tx, candidate)?;
    let out = |r: &Role| Ok::<_, Error>(j.against(r, tx.now).or(employer_out(tx, &r.company_id, tx.now)?));
    let mut removed = 0;
    for (id, state, _, role) in open(tx, candidate, "'found','eligible','shown'")? {
        if let Some(why) = out(&role)? {
            tx.advance::<OpportunityMachine>(&id, OpportunityEvent::Drop, Some(&why.text))?;
            tx.execute(
                "UPDATE careers_opportunities SET fit=? WHERE id=?",
                params![serde_json::to_string(&why)?, id],
            )?;
            removed += usize::from(state == OpportunityState::Shown);
        }
    }
    for (id, _, grade, role) in open(tx, candidate, "'unsuitable'")? {
        if grade.as_deref() != Some("no") && out(&role)?.is_none() {
            tx.advance::<OpportunityMachine>(
                &id,
                OpportunityEvent::Reconsider,
                Some("nothing rules it out any more"),
            )?;
            tx.execute("UPDATE careers_opportunities SET fit=NULL WHERE id=?", [&id])?;
            if grade.is_some() {
                tx.advance::<OpportunityMachine>(&id, OpportunityEvent::Grade, None)?;
            }
        }
    }
    // A decision remains part of the history. Retire pending work so that changing back
    // later cannot revive a review link, a queued handoff or an old approval.
    let mut retired = false;
    for (id, _, _, role) in open(tx, candidate, "'accepted','working','replied'")? {
        if j.mismatch(&role).is_some() {
            crate::applications::retire_for_preferences(tx, ws, &id)?;
            retired = true;
        }
    }
    if retired || removed > 0 {
        crate::due::tidy(tx, candidate)?;
    }
    Ok(removed)
}
/// Shortlisted or accepted roles that break a rule now.
pub fn conflicts(c: &Connection, candidate: &str, _p: &Prefs) -> Result<Vec<(String, String)>> {
    let j = Judge::load(c, candidate)?;
    Ok(open(c, candidate, "'shown','accepted','working','replied'")?
        .into_iter()
        .filter_map(|(_, _, _, r)| j.mismatch(&r).map(|w| (format!("{} at {}", r.title, r.company), w.text)))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::adapters::Platform;
    use chausar_kernel::{DAY, Money, testkit::START};

    fn role(title: &str, company: &str, city: &str) -> Role {
        Role {
            id: "r".into(),
            company_id: "c".into(),
            company: company.into(),
            domain: format!("{}.example", company.to_lowercase().replace(' ', "")),
            title: title.into(),
            city: city.into(),
            remote: None,
            level: text::level_of(title).map(Into::into),
            salary_min: None,
            salary_max: None,
            field: None,
            url: "https://x.example/1".into(),
            posting_key: "k".into(),
            platform: Platform::Other,
            posted_at: START - DAY,
            first_seen_at: START,
            last_seen_at: START,
            checked_at: None,
            state: RoleState::Open,
            revision: 1,
            origin: None,
            text: None,
        }
    }
    fn judge(p: Prefs) -> Judge {
        Judge::new(p, guard::Employers { known: true, none: true, domains: vec![] }, vec![])
    }
    fn code(j: &Judge, r: &Role) -> Option<String> {
        j.against(r, START).map(|x| x.code)
    }
    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn sectors_phrases_and_whole_words() {
        let j =
            judge(Prefs { not_these: s(&["No real estate", "telecalling", "sales"]), ..Default::default() });
        let mut portal = role("Product Manager", "Griha Homes", "Pune");
        assert_eq!(code(&j, &portal), None);
        portal.text = Some("We run a property portal used by home buyers.".into());
        assert_eq!(code(&j, &portal).as_deref(), Some("excluded"));
        assert_eq!(code(&j, &role("PM", "Lodha", "Mumbai")).as_deref(), Some("excluded"));
        let mut ip = role("Counsel", "Orbit", "Pune");
        ip.text = Some("Lead our intellectual property practice.".into());
        assert_eq!(code(&j, &ip), None);
        assert_eq!(code(&j, &role("Sales Manager", "Orbit", "Pune")).as_deref(), Some("excluded"));
        assert_eq!(code(&j, &role("Salesforce Admin", "Orbit", "Pune")), None);
    }
    #[test]
    fn place_pay_and_title() {
        let j = judge(Prefs {
            roles: s(&["Product Manager"]),
            cities: s(&["Bangalore"]),
            remote_ok: Some(false),
            salary_min: Some(Money::new(300_000_000, "INR").unwrap()),
            ..Default::default()
        });
        assert_eq!(code(&j, &role("Sr. Product Manager", "Orbit", "Bengaluru, India")), None);
        assert_eq!(code(&j, &role("Product Manager", "Orbit", "Pune")).as_deref(), Some("city"));
        assert_eq!(code(&j, &role("Product Manager", "Orbit", "")), None, "silent about place");
        assert_eq!(code(&j, &role("Accountant", "Orbit", "Bengaluru")).as_deref(), Some("work"));
        let mut low = role("Product Manager", "Orbit", "Bengaluru");
        low.salary_max = Some(Money::new(200_000_000, "INR").unwrap());
        assert_eq!(code(&j, &low).as_deref(), Some("pay"));
        low.salary_max = Some(Money::new(1, "USD").unwrap());
        assert_eq!(code(&j, &low), None, "another currency is not compared");
    }
    #[test]
    fn levels_within_one_step() {
        let j = judge(Prefs { levels: s(&["senior"]), ..Default::default() });
        assert_eq!(code(&j, &role("Director of Product", "Orbit", "")), None);
        assert_eq!(code(&j, &role("VP Product", "Orbit", "")).as_deref(), Some("level"));
        assert_eq!(code(&j, &role("Product Intern", "Orbit", "")).as_deref(), Some("level"));
        assert_eq!(code(&j, &role("Product Person", "Orbit", "")), None, "unknown level passes");
    }
}
