//! How long the law says to keep issued invoices, by country, with the text it was checked against.
//! Only rules read in the official text are listed; elsewhere the owner is told to check.

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct Rule {
    pub country: String,
    pub applies_to: String,
    pub law: String,
    pub rule: String,
    pub source: String,
    /// When the rule was read against `source`.
    pub checked: String,
}

pub fn rules() -> Vec<Rule> {
    serde_json::from_str(include_str!("retention.json")).unwrap_or_default()
}

/// Why issued money records stay, for a workspace in `country`.
pub fn why(country: Option<&str>) -> String {
    let after = "An invoice shows who it was for, so their name and tax registration stay. Email, phone, notes and history are gone.";
    match country.and_then(|c| rules().into_iter().find(|r| r.country == c)) {
        Some(r) => format!(
            "If you are {}, {} says to {} (source: {}). {after}",
            r.applies_to, r.law, r.rule, r.source
        ),
        None => format!(
            "Tax law usually requires issued invoices and payment records to be kept for several years; check the rule where you are registered. {after}"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_rule_names_its_source_and_when_it_was_checked() {
        let r = rules();
        assert!(!r.is_empty());
        for x in &r {
            assert!(x.source.starts_with("https://") && x.checked.len() == 10, "{x:?}");
        }
        assert!(why(Some("IN")).contains("72 months"));
        assert!(why(Some("BR")).contains("check the rule"));
        assert!(why(None).contains("check the rule"));
    }
}
