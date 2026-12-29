//! Conservative signals shared by one-off searches and the candidate shortlist.
//! These are words the employer published. They cannot establish legal eligibility.
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

static CONTRACT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:freelanc(?:e|er)|independent contractor|contract(?:or|ual)?|फ़्रीलांस|फ्रीलांस|अनुबंध|संविदा)\b",
    )
    .unwrap()
});
static STAFF: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:full[-_ ]?time|permanent|internship|पूर्णकालिक|स्थायी|no (?:contracts?|contractors?|freelance|freelancers?)|not (?:a )?(?:contract|freelance))\b").unwrap()
});
static OFFER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:this is (?:a |an )?|employment type: |engagement: |hiring (?:a |an )?)(?:freelance|(?:independent )?contractor|contract(?:ual)? (?:position|role|job))\b").unwrap()
});
static RESTRICTED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:must (?:be based|reside|live|be located)|only (?:in|open to|available in)|(?:us|usa|uk|eu|india|canada)[- ]only|authorized to work in|right to work in|except|excluding|केवल भारत)\b").unwrap()
});

/// Keep structured terms in the role text, so a change invalidates a reviewed
/// application and the original wording remains available with the source.
pub fn with_employment(kind: &Value, body: String) -> String {
    match labels(kind) {
        Some(value) => format!("Employment type: {value}\n{body}"),
        None => body,
    }
}

pub fn labels(value: &Value) -> Option<String> {
    let label = |v: &Value| {
        v.as_str().or_else(|| v["name"].as_str()).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
    };
    if let Some(a) = value.as_array() {
        let values = a.iter().map(label).collect::<Option<Vec<_>>>()?;
        return (!values.is_empty()).then(|| values.join(", "));
    }
    label(value)
}

/// Return a quote, never a guess from a company name, benefits or a team name.
pub fn contract_quote<'a>(kind: Option<&'a str>, title: &'a str, body: &'a str) -> Option<&'a str> {
    let kind = kind.or_else(|| body.lines().next()?.strip_prefix("Employment type: "));
    if STAFF.is_match(title) || STAFF.is_match(body) || kind.is_some_and(|k| STAFF.is_match(k)) {
        return None;
    }
    if let Some(k) = kind {
        return CONTRACT.is_match(&k.replace('_', " ")).then_some(k);
    }
    // "Contract manager" and "contract specialist" can be permanent job titles.
    let t = title.to_lowercase();
    if ![
        "contract management",
        "contract manager",
        "contract administrator",
        "contract specialist",
        "contract law",
    ]
    .iter()
    .any(|p| t.contains(p))
        && CONTRACT.is_match(title)
    {
        return Some(title);
    }
    OFFER.find(body).map(|m| m.as_str())
}

pub fn remote_location(location: &str) -> bool {
    let place = location.to_lowercase();
    !["not remote", "no remote", "non-remote", "hybrid", "on-site", "onsite"]
        .iter()
        .any(|w| place.contains(w))
        && place.split(|c: char| !c.is_alphabetic()).any(|w| w == "remote")
}

/// A remote flag, a global team or an employer abroad is insufficient. Restrict
/// this filter to explicit worldwide locations and surface the actual wording.
pub fn worldwide(remote: bool, location: &str, title: &str, body: &str) -> bool {
    if !remote || RESTRICTED.is_match(title) || RESTRICTED.is_match(body) {
        return false;
    }
    let place = location.to_lowercase();
    let words = place
        .split(|c: char| !c.is_alphanumeric() && !('\u{0900}'..='\u{097f}').contains(&c))
        .filter(|s| !s.is_empty() && !matches!(*s, "fully" | "remote" | "100" | "रिमोट"))
        .collect::<Vec<_>>()
        .join(" ");
    matches!(
        words.as_str(),
        "worldwide" | "anywhere" | "work from anywhere" | "anywhere in the world" | "दुनिया भर" | "पूरी दुनिया"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arrangement_has_to_be_for_this_role() {
        for (title, body) in [
            ("Consultant", "Manage contractor payments."),
            ("Accountant", "Part-time. Review freelance invoices."),
            ("Contract Manager", "Negotiate terms."),
            ("Freelance analyst", "Full-time commitment required."),
            ("Analyst", "No freelance work."),
        ] {
            assert_eq!(contract_quote(None, title, body), None);
        }
        assert_eq!(contract_quote(Some("FULL_TIME"), "Freelance writer", ""), None);
        assert!(contract_quote(None, "Analyst", "This is a contract role.").is_some());
        assert!(contract_quote(None, "फ्रीलांस लेखक", "").is_some());
        assert!(worldwide(true, "Remote - Worldwide", "", ""));
        assert!(worldwide(true, "पूरी दुनिया", "", ""));
        assert!(!remote_location("Hybrid, not remote"));
        assert!(remote_location("Remote, Canada"));
        assert!(!worldwide(true, "Remote, US", "", "Our team works worldwide."));
        assert!(!worldwide(true, "Anywhere", "", "Must be based in Canada."));
    }
}
