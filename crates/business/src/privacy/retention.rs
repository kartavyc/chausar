//! How long the law says to keep issued invoices, by country, with the text it was checked against.
//! Only rules read in the official text are listed; elsewhere the owner is told to check.

use chausar_kernel::Kept;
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

pub(crate) const BILLING_DETAILS: &str = "The original billing name, address and tax details saved at issue stay on issued invoices and credit notes. A standalone receipt keeps only the payer's name as billing identity.";

/// What stays on issued money records in this workspace, and why.
pub(crate) fn kept(country: Option<&str>, n: usize) -> Kept {
    Kept {
        what: BILLING_DETAILS.into(),
        why: match country.and_then(|c| rules().into_iter().find(|r| r.country == c)) {
            Some(r) => format!(
                "Issued money records kept ({n}). If you are {applies_to}, {law} says to {rule} (source: {source}).",
                applies_to = r.applies_to,
                law = r.law,
                rule = r.rule,
                source = r.source,
            ),
            None => format!(
                "Issued money records kept ({n}). Tax law usually requires keeping them for several years. Check the rule where you are registered."
            ),
        },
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
        assert!(kept(Some("IN"), 1).why.contains("72 months"));
        assert!(kept(Some("BR"), 1).why.contains("Check the rule"));
        assert!(kept(None, 1).why.contains("Check the rule"));
    }
}
