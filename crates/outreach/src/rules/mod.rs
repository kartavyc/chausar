//! What may not be in a message. The built-in checks find things by shape (a card number, a blank
//! nobody filled in); rules are data the owner or a playbook adds on top, to stop, warn about or
//! allow particular wording. `corpus.json` holds messages with the answers we expect, so a change
//! to a rule can be measured before it is used.

pub mod links;
pub mod secrets;
pub mod wording;

use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Error, NewEvent, Result, Tx, new_id};
use regex::{Regex, RegexBuilder};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::ops::Range;
use unicode_normalization::UnicodeNormalization;

pub const CORPUS: &str = include_str!("corpus.json");

/// Codes a rule may allow. The rest protect someone from a leak and cannot be allowed by wording.
pub const ALLOWABLE: &[&str] = &[
    "promise",
    "bank_details",
    "link_not_allowed",
    "odd_link",
    "placeholder",
    "unproven_number",
    "maybe_card",
];

#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub code: String,
    pub at: usize,
    pub end: usize,
    /// What to show a person. Never the secret itself.
    pub shown: String,
}
impl Finding {
    pub fn new(code: &str, r: Range<usize>, shown: &str) -> Self {
        Finding { code: code.into(), at: r.start, end: r.end, shown: shown.chars().take(80).collect() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RuleAction {
    /// Messages with this wording are not sent.
    Block,
    /// They are sent, and the warning is shown.
    Warn,
    /// Wording you approve, so the built-in check named in `code` leaves it alone.
    Allow,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "MessageRule")]
pub struct Rule {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub action: RuleAction,
    /// A short name for what it finds. For `allow`, the built-in check it relaxes: `promise`,
    /// `bank_details`, `link_not_allowed`, `placeholder` or `unproven_number`.
    pub code: String,
    /// Words or phrases, in any case.
    #[serde(default)]
    pub words: Vec<String>,
    /// A regular expression, for what words cannot say.
    #[serde(default)]
    pub pattern: Option<String>,
    /// Shown to the person whose message is stopped.
    #[serde(default)]
    pub message: Option<String>,
    /// Only for these purposes. Empty means all.
    #[serde(default)]
    pub purposes: Vec<String>,
    /// Only on these channels. Empty means all.
    #[serde(default)]
    pub channels: Vec<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
}
fn yes() -> bool {
    true
}

/// A rule ready to run.
#[derive(Debug, Clone)]
pub struct Ready {
    pub rule: Rule,
    find: Vec<Regex>,
}
impl Ready {
    pub fn new(rule: Rule) -> Result<Ready> {
        let no = |m: &str| Err(Error::invalid(m));
        if rule.name.trim().is_empty() {
            return no("Give the rule a name.");
        }
        let code_ok = !rule.code.is_empty()
            && rule.code.len() <= 40
            && rule.code.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if !code_ok {
            return no("The code of a rule is a short name in lower case, such as no_discounts.");
        }
        if rule.action == RuleAction::Allow && !ALLOWABLE.contains(&rule.code.as_str()) {
            return no(
                "Only wording checks can be relaxed. Card numbers, identity numbers, one-time codes and passwords are always stopped.",
            );
        }
        let words: Vec<&str> = rule.words.iter().map(|w| w.trim()).filter(|w| !w.is_empty()).collect();
        if words.is_empty() && rule.pattern.as_ref().is_none_or(|p| p.trim().is_empty()) {
            return no("Say which words or pattern the rule looks for.");
        }
        let mut find = vec![];
        if !words.is_empty() {
            // Word edges only where the phrase itself starts or ends with a letter or digit.
            let alt: Vec<String> = words
                .iter()
                .map(|w| {
                    let n: String = w.nfkc().collect();
                    let edge =
                        |c: Option<char>| if c.is_some_and(char::is_alphanumeric) { r"\b" } else { "" };
                    let body = n.split_whitespace().map(regex::escape).collect::<Vec<_>>().join(r"\s+");
                    format!("{}{body}{}", edge(n.chars().next()), edge(n.chars().next_back()))
                })
                .collect();
            find.push(build(&alt.join("|"))?);
        }
        if let Some(p) = rule.pattern.as_ref().filter(|p| !p.trim().is_empty()) {
            let r = build(p)?;
            if r.is_match("") {
                return no("That pattern matches everything. Make it more particular.");
            }
            find.push(r);
        }
        Ok(Ready { rule, find })
    }
    fn applies(&self, purpose: &str, channel: &str) -> bool {
        let has = |l: &[String], v: &str| l.is_empty() || l.iter().any(|x| x.eq_ignore_ascii_case(v));
        has(&self.rule.purposes, purpose)
            && (has(&self.rule.channels, channel)
                || has(&self.rule.channels, &crate::address::consent_channel(channel)))
    }
    fn hits<'a>(&'a self, t: &'a str) -> impl Iterator<Item = regex::Match<'a>> {
        self.find.iter().flat_map(move |r| r.find_iter(t))
    }
}
fn build(p: &str) -> Result<Regex> {
    RegexBuilder::new(p)
        .case_insensitive(true)
        .size_limit(1 << 20)
        .build()
        .map_err(|e| Error::invalid("That pattern cannot be read.").detail(e))
}

/// The same text with the tricks taken out: look-alike digits, invisible characters.
pub fn plain(t: &str) -> String {
    t.chars()
        .filter(|c| !matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}'))
        .map(|c| if matches!(c, '\u{2018}' | '\u{2019}') { '\'' } else { c })
        .nfkc()
        .collect()
}

pub struct Found {
    pub findings: Vec<Finding>,
    /// Findings from the owner's own rules, with the rule.
    pub custom: Vec<(RuleAction, Finding, Option<String>)>,
}

pub fn run(
    text: &str,
    purpose: &str,
    channel: &str,
    links: Option<&[String]>,
    facts: &[String],
    rules: &[Ready],
) -> Found {
    let mut findings = vec![];
    secrets::find(text, &mut findings);
    wording::find(text, &mut findings);
    links::find(text, links, &mut findings);
    findings.extend(wording::unproven(text, facts));
    let mut custom = vec![];
    for r in rules.iter().filter(|r| r.rule.enabled && r.applies(purpose, channel)) {
        match r.rule.action {
            RuleAction::Allow => {
                let spans: Vec<Range<usize>> = r.hits(text).map(|m| m.range()).collect();
                findings.retain(|f| {
                    f.code != r.rule.code || !spans.iter().any(|s| s.start < f.end && f.at < s.end)
                });
            }
            action => custom.extend(r.hits(text).take(5).map(|m| {
                (action, Finding::new(&r.rule.code, m.range(), m.as_str()), r.rule.message.clone())
            })),
        }
    }
    findings.sort_by_key(|f| f.at);
    Found { findings, custom }
}

pub fn list(c: &Connection, ws: &str) -> Result<Vec<Rule>> {
    let mut q = c.prepare_cached(
        "SELECT id, body, enabled FROM outreach_rules WHERE workspace_id=? ORDER BY created_at, id",
    )?;
    let rows =
        q.query_map([ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?)))?;
    rows.map(|r| {
        let (id, body, enabled) = r?;
        let mut rule: Rule = serde_json::from_str(&body)?;
        (rule.id, rule.enabled) = (Some(id), enabled);
        Ok(rule)
    })
    .collect()
}
pub fn ready(c: &Connection, ws: &str) -> Result<Vec<Ready>> {
    list(c, ws)?.into_iter().map(Ready::new).collect()
}
pub fn save(tx: &Tx, ws: &str, mut rule: Rule, origin: &str) -> Result<Rule> {
    Ready::new(rule.clone())?;
    let id = match rule.id.take() {
        Some(id) => {
            let n = tx.execute(
                "UPDATE outreach_rules SET body=?, enabled=?, updated_at=? WHERE id=? AND workspace_id=?",
                params![serde_json::to_string(&rule)?, rule.enabled, tx.now, id, ws],
            )?;
            if n == 0 {
                return Err(Error::not_found("rule", &id));
            }
            id
        }
        None => {
            let id = new_id("rul");
            tx.execute(
                "INSERT INTO outreach_rules(id,workspace_id,body,enabled,origin,created_at,updated_at) VALUES(?,?,?,?,?,?,?)",
                params![id, ws, serde_json::to_string(&rule)?, rule.enabled, origin, tx.now, tx.now],
            )?;
            id
        }
    };
    tx.emit(NewEvent::new(ws, "outreach", "rules", &id, json!({})))?;
    rule.id = Some(id);
    Ok(rule)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "RuleExample")]
pub struct Example {
    pub text: String,
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default)]
    pub purpose: Option<String>,
    /// Codes that must stop it. Empty: it must be allowed.
    #[serde(default)]
    pub blocks: Vec<String>,
    #[serde(default)]
    pub note: String,
}
pub fn corpus() -> Vec<Example> {
    serde_json::from_str(CORPUS).expect("corpus.json is checked by a test")
}

/// What a rule would change, measured before anyone relies on it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "RuleTrial")]
pub struct Trial {
    pub checked: u32,
    /// Messages it would newly stop.
    pub stops: Vec<String>,
    /// Messages it would newly let through.
    pub allows: Vec<String>,
    /// Messages it would add a warning to.
    pub warns: Vec<String>,
    /// Of the examples shipped with Chausar, how many ordinary messages it would stop.
    pub ordinary_stopped: u32,
}
pub fn try_rule(rule: Rule, sent: &[String], now: &[Ready]) -> Result<Trial> {
    let new = Ready::new(rule.clone())?;
    let with: Vec<Ready> =
        now.iter().filter(|r| rule.id.is_none() || r.rule.id != rule.id).cloned().chain([new]).collect();
    let mut t = Trial::default();
    let examples = corpus();
    let all =
        examples.iter().map(|e| (e.text.as_str(), Some(e))).chain(sent.iter().map(|s| (s.as_str(), None)));
    for (text, example) in all {
        t.checked += 1;
        let text = plain(text);
        let codes = |rules: &[Ready]| {
            let f = run(&text, "direct", "email", None, &[], rules);
            let stops = f.findings.iter().filter(|x| crate::preflight::stops(&x.code)).count()
                + f.custom.iter().filter(|c| c.0 == RuleAction::Block).count();
            (stops > 0, f.custom.iter().filter(|c| c.0 == RuleAction::Warn).count())
        };
        let ((was, _), (is, warned)) = (codes(now), codes(&with));
        let short = || text.chars().take(160).collect::<String>();
        if is && !was {
            t.stops.push(short());
            t.ordinary_stopped += u32::from(example.is_some_and(|e| e.blocks.is_empty()));
        } else if was && !is {
            t.allows.push(short());
        }
        if warned > 0 && rule.action == RuleAction::Warn {
            t.warns.push(short());
        }
    }
    Ok(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stopping(text: &str, rules: &[Ready], allowed: Option<&[String]>) -> Vec<String> {
        let f = run(&plain(text), "direct", "email", allowed, &[], rules);
        let mut codes: Vec<String> = f
            .findings
            .iter()
            .filter(|x| crate::preflight::stops(&x.code))
            .map(|x| x.code.clone())
            .chain(f.custom.iter().filter(|c| c.0 == RuleAction::Block).map(|c| c.1.code.clone()))
            .collect();
        codes.sort();
        codes.dedup();
        codes
    }
    fn rule(action: RuleAction, code: &str, words: &[&str]) -> Rule {
        Rule {
            id: None,
            name: "A rule".into(),
            action,
            code: code.into(),
            words: words.iter().map(|w| w.to_string()).collect(),
            pattern: None,
            message: None,
            purposes: vec![],
            channels: vec![],
            enabled: true,
        }
    }

    /// Every example gives the answer written next to it. Change a rule and this says what else
    /// changed, in both directions.
    #[test]
    fn the_corpus_replays() {
        let all = corpus();
        let wrong: Vec<String> = all
            .iter()
            .filter_map(|e| {
                let (mut want, got) = (e.blocks.clone(), stopping(&e.text, &[], None));
                want.sort();
                (want != got).then(|| format!("{:?}: wanted {want:?}, got {got:?} {}", e.text, e.note))
            })
            .collect();
        assert!(wrong.is_empty(), "{} of {} wrong:\n{}", wrong.len(), all.len(), wrong.join("\n"));
        assert!(all.iter().filter(|e| e.blocks.is_empty()).count() >= 50, "over-blocking is measured too");
    }

    /// Written here in pieces, so no scanner mistakes this file for a leak.
    #[test]
    fn keys_of_many_kinds_are_found() {
        let long = "a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8";
        let keys = [
            format!("gh{}_{long}", "p"),
            format!("sk{}live_{long}", "_"),
            format!("sk-{long}"),
            format!("xox{}-1234567890-{long}", "b"),
            format!("AI{}{}", "za", &long[..35]),
            format!("-----BEGIN {} KEY-----", "PRIVATE"),
            format!("api_key = {long}"),
            format!("Authorization: Bearer {long}"),
        ];
        for k in keys {
            assert_eq!(stopping(&format!("Here it is: {k} thanks"), &[], None), ["secret"], "{k}");
        }
    }

    #[test]
    fn what_is_shown_never_repeats_the_secret() {
        let f = run(
            "Card 4111 1111 1111 1111, password is Tr0ub4dor&3, OTP is 482913",
            "direct",
            "email",
            None,
            &[],
            &[],
        );
        assert_eq!(f.findings.len(), 3);
        for x in f.findings {
            assert!(
                !x.shown.contains("4111 1111") && !x.shown.contains("Tr0") && !x.shown.contains("482913"),
                "{x:?}"
            );
        }
    }

    #[test]
    fn allowed_links_include_their_subdomains_and_nothing_that_looks_alike() {
        let allowed = vec!["studio.example".to_string(), "example.com".to_string()];
        let go = |t: &str| stopping(t, &[], Some(&allowed)).is_empty();
        assert!(go("See https://studio.example/plans and www.example.com."));
        assert!(go("See https://book.studio.example/x"));
        assert!(!go("See https://studio.example.evil.com"));
        assert!(!go("See https://evilstudio.example"));
        assert!(!go("See evil.com/studio.example"));
        assert!(!go("See https://203.0.113.9/x"));
        assert!(go("Write to asha@gmail.com"), "an address is not a link");
    }

    #[test]
    fn the_owner_can_approve_wording_but_never_a_leak() {
        let allow = Ready::new(rule(RuleAction::Allow, "promise", &["money back within 30 days"])).unwrap();
        let t = "You get your money back within 30 days.";
        assert_eq!(stopping(t, &[], None), ["promise"]);
        assert!(stopping(t, std::slice::from_ref(&allow), None).is_empty());
        let more = "You get your money back within 30 days. We guarantee it.";
        assert_eq!(stopping(more, &[allow], None), ["promise"], "only the approved wording");
        for code in ["card_number", "national_id", "one_time_code", "secret"] {
            assert!(Ready::new(rule(RuleAction::Allow, code, &["card"])).is_err(), "{code}");
        }
        let mut wide = rule(RuleAction::Allow, "promise", &[]);
        wide.pattern = Some(".*".into());
        assert!(Ready::new(wide).is_err(), "a pattern that matches nothing at all matches everything");
    }

    #[test]
    fn trying_a_rule_measures_what_it_would_cost() {
        let t = try_rule(rule(RuleAction::Block, "no_orders", &["order"]), &[], &[]).unwrap();
        assert!(t.ordinary_stopped >= 3, "{t:?}");
        let t = try_rule(
            rule(RuleAction::Block, "no_rivals", &["Acme Rockets"]),
            &["We beat acme  rockets".into()],
            &[],
        )
        .unwrap();
        assert_eq!((t.stops.len(), t.ordinary_stopped), (1, 0));
    }

    #[test]
    fn claims_are_checked_against_the_evidence_given() {
        let facts = vec!["We finished 120 projects in 2025, 30% of them abroad".to_string()];
        let f = |t: &str| wording::unproven(t, &facts).len();
        assert_eq!(f("We finished 120 projects, 30% abroad."), 0);
        assert_eq!(f("We finished 500 projects, 45% abroad."), 2);
    }

    #[test]
    fn an_amount_needs_no_currency_sign_to_be_a_claim() {
        let invoice = vec!["Invoice 41, total 5,000, due 5 March 2026".to_string()];
        let f = |t: &str| wording::unproven(t, &invoice).len();
        assert_eq!(f("Please pay 5,000 in cash."), 0, "the invoice says so");
        assert_eq!(f("Please pay 6,500 in cash."), 1);
        assert_eq!(f("The fee is 1,20,000 for the year."), 1, "grouped the Indian way");
        for fine in [
            "Please pay by 5 March.",
            "You can pay in 3 parts.",
            "The total is below.",
            "Your chair is ready in room 204.",
        ] {
            assert_eq!(f(fine), 0, "{fine}");
        }
    }
}
