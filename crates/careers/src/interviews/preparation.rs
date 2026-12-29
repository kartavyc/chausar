//! Check the model's choices against the records again at save and read time.
//! An evidence id alone says nothing about the words written alongside it.
use super::{Fit, Interview, Prep, Sourced};
use crate::{db, evidence, lint, opportunities, roles, text};
use chausar_kernel::{
    Result,
    rusqlite::{Connection, params},
};

pub(super) fn source(f: &Sourced) -> bool {
    if !safe(&f.text) || f.url.contains(char::is_whitespace) || f.url.contains('\\') {
        return false;
    }
    let Ok(url) = chausar_net::Url::parse(&f.url) else { return false };
    let Some(host) = url.host_str() else { return false };
    let host = host.trim_matches(['[', ']']).trim_end_matches('.');
    (f.url.starts_with("https://") || f.url.starts_with("http://"))
        && url.username().is_empty()
        && url.password().is_none()
        && !text::within(host, "localhost")
        && !text::within(host, "local")
        && host.parse().map_or_else(|_| host.contains('.'), |ip| !chausar_net::blocked(ip))
}

fn safe(words: &str) -> bool {
    words.chars().any(char::is_alphanumeric)
        && lint::promises(words).is_none()
        && text::hidden_order(words).is_none()
        && lint::personal_numbers(words).is_empty()
}

// Only coaching prompts can introduce words outside the cited fact. Keep
// substantive words in order in one claim, including single digits and years.
fn supported(line: &str, claim: &str) -> bool {
    let words = text::squash(line);
    let words = words.trim_end_matches(['.', '।']);
    let core = [
        "talk about how you ",
        "talk about ",
        "show your ",
        "show the ",
        "describe your ",
        "explain how you ",
    ]
    .into_iter()
    .find_map(|prefix| words.strip_prefix(prefix))
    .unwrap_or(words);
    let core = core.strip_suffix(" work").unwrap_or(core);
    let claim = text::squash(claim);
    if !core.is_empty() && core == claim.trim_end_matches(['.', '।']) {
        return true;
    }
    let tokens = |s: &str| {
        s.split_whitespace()
            .map(|w| {
                match w.trim_matches(['.', ',', '।']) {
                    "one" => "1",
                    "two" => "2",
                    "three" => "3",
                    "four" => "4",
                    "five" => "5",
                    "running" | "managed" => "managed",
                    x => x,
                }
                .to_owned()
            })
            .collect::<Vec<_>>()
    };
    let wanted = tokens(core);
    let have = tokens(&claim);
    if wanted.is_empty() || wanted.iter().any(String::is_empty) {
        return false;
    }
    // Never drop a qualifier such as "not" to turn a negative into a claim.
    if have.iter().any(|s| matches!(s.as_str(), "not" | "never" | "no" | "without" | "नहीं")) {
        return false;
    }
    let mut rest = have.iter();
    wanted.iter().all(|word| rest.any(|w| w == word))
}

fn backed(fit: &Fit, claims: &[evidence::Evidence]) -> bool {
    let mut supported_by_one = false;
    for id in &fit.evidence_ids {
        let Some(e) = claims.iter().find(|e| &e.id == id) else { return false };
        supported_by_one |= supported(&fit.says, &e.text);
    }
    supported_by_one
}

pub(super) fn sources(c: &Connection, ws: &str, i: &Interview) -> Result<(String, Vec<Sourced>)> {
    let o = opportunities::get(c, &i.opportunity_id)?;
    let Some(id) = o.role_id else { return Ok((String::new(), vec![])) };
    let r = roles::get(c, &id)?;
    let facts = db::opt(
        c,
        "SELECT facts FROM careers_dossiers WHERE company_id=? AND workspace_id=?",
        params![r.company_id, ws],
        |row| chausar_kernel::json_col(row, "facts"),
    )?
    .unwrap_or_default();
    Ok((format!("{} {}", r.title, r.text.unwrap_or_default()), facts))
}

pub(super) fn check(c: &Connection, ws: &str, i: &Interview, mut p: Prep) -> Result<Prep> {
    let (posting, dossier) = sources(c, ws, i)?;
    let claims = evidence::confirmed(c, &i.candidate_id)?;
    let before = p.strengths.len() + p.topics.len() + p.employer.len();
    let quoted = |s: &str| safe(s) && text::quotes(&posting, s);
    p.strengths.retain(|f| safe(&f.says) && quoted(&f.posting_quote) && backed(f, &claims));
    p.topics.retain(|s| quoted(s));
    p.employer.retain(|f| source(f) && dossier.contains(f));
    let after = p.strengths.len() + p.topics.len() + p.employer.len();
    p.dropped = p.dropped.saturating_add((before - after) as u32);
    Ok(p)
}

pub(crate) fn saved(c: &Connection, i: &Interview) -> Result<Option<Prep>> {
    let ws: String =
        c.query_row("SELECT workspace_id FROM careers_interviews WHERE id=?", [&i.id], |r| r.get(0))?;
    let p: Option<Prep> = db::setting(c, &ws, &format!("prep.{}", i.id))?;
    p.filter(|p| p.interview_id == i.id).map(|p| check(c, &ws, i, p)).transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_cited_work_can_be_described() {
        let fact = "Managed the billing product at Orbit Labs for 3 years";
        assert!(supported("Talk about running billing for three years.", fact));
        assert!(supported("Show your billing work.", fact));
        assert!(supported("Show the billing work.", fact));
        assert!(!supported("Tell them you led 500 engineers for a decade.", fact));
        assert!(!supported("Talk about running marketing.", fact));
        assert!(!supported("Managed billing", "I never managed billing"));
    }

    #[test]
    fn a_source_needs_a_public_web_address() {
        let valid = |url: &str| {
            source(&Sourced { url: url.into(), text: "They build software.".into(), seen_on: None })
        };
        assert!(valid("https://orbit.example/about"));
        for url in ["http-not-a-url", "https://127.0.0.1/", "http://localhost", "https://me@orbit.example"] {
            assert!(!valid(url), "{url}");
        }
    }
}
