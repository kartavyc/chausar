//! Text rules for anything written in a playbook or a package: no stated prices, no promises, no
//! secrets. Prices come from the owner's parameters; outcomes are described, never guaranteed.

use regex::Regex;
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// A literal amount of money.
    Price,
    /// A guarantee, an outcome promise or a time promise to a customer.
    Promise,
    /// Something that looks like a credential.
    Secret,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub rule: Rule,
    /// Line inside the text, from 1.
    pub line: usize,
    pub found: String,
}

static PRICE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(₹|\brs\.?|\binr\b|\$|\busd\b|€|\beur\b|£|\bgbp\b)\s?\d|\d[\d,]*(\.\d+)?\s?(₹|/-|\brupees?\b|\bdollars?\b|\binr\b|\busd\b)")
        .expect("price pattern")
});
static PROMISE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)\b(guarantee[sd]?|guaranteeing|assured|we assure|promise[sd]? (you|to)|we promise|100\s?%|risk[- ]free|no[- ]risk|money[- ]back|",
        r"will definitely|certainly will|you will (get|receive|be paid|recover|win)|",
        r"(within|in) \d+ (minutes?|hours?|days?|working days|business days|weeks?))\b"
    ))
    .expect("promise pattern")
});
static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(sk-[A-Za-z0-9_-]{20,}|AKIA[0-9A-Z]{16}|gh[pous]_[A-Za-z0-9]{30,}|xox[abpr]-[A-Za-z0-9-]{10,}|-----BEGIN [A-Z ]*PRIVATE KEY-----|AIza[0-9A-Za-z_-]{35})")
        .expect("secret pattern")
});

fn scan(text: &str, rule: Rule, re: &Regex, out: &mut Vec<Hit>) {
    for (i, line) in text.lines().enumerate() {
        // Template expressions are data, not stated text.
        let plain = strip_tags(line);
        if rule == Rule::Secret {
            // Never include even the first characters of a suspected key in
            // a finding or its derived Debug representation. Check comments
            // and template expressions too, including hidden URL parameters.
            if re.is_match(line) || chausar_kernel::redact::contains_credential(line) {
                out.push(Hit { rule, line: i + 1, found: "[redacted]".into() });
            }
            continue;
        }
        for m in re.find_iter(&plain) {
            out.push(Hit { rule, line: i + 1, found: m.as_str().trim().to_string() });
        }
    }
}
fn strip_tags(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(i) = rest.find("{{") {
        out.push_str(&rest[..i]);
        match rest[i..].find("}}") {
            Some(j) => {
                out.push_str(" _ ");
                rest = &rest[i + j + 2..];
            }
            None => {
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// Customer-facing text: no prices, no promises, no secrets.
pub fn customer_text(text: &str) -> Vec<Hit> {
    let mut out = Vec::new();
    scan(text, Rule::Price, &PRICE, &mut out);
    scan(text, Rule::Promise, &PROMISE, &mut out);
    scan(text, Rule::Secret, &SECRET, &mut out);
    out
}
/// Text for agents and owners: no prices and no secrets. Instructions may name promises to forbid
/// them.
pub fn internal_text(text: &str) -> Vec<Hit> {
    let mut out = Vec::new();
    scan(text, Rule::Price, &PRICE, &mut out);
    scan(text, Rule::Secret, &SECRET, &mut out);
    out
}
/// Rendered output: amounts from records are data, so only promises and secrets count.
pub fn rendered(text: &str) -> Vec<Hit> {
    let mut out = Vec::new();
    scan(text, Rule::Promise, &PROMISE, &mut out);
    scan(text, Rule::Secret, &SECRET, &mut out);
    out
}
pub fn secrets(text: &str) -> Vec<Hit> {
    let mut out = Vec::new();
    scan(text, Rule::Secret, &SECRET, &mut out);
    out
}

pub fn explain(h: &Hit) -> String {
    match h.rule {
        Rule::Price => format!(
            "\"{}\" states a price. Prices belong to the owner: use a money parameter and {{{{ params.<id> }}}}.",
            h.found
        ),
        Rule::Promise => {
            format!("\"{}\" makes a promise. Describe the work and how it is measured instead.", h.found)
        }
        Rule::Secret => "This line may contain a credential. Remove it before sharing.".into(),
    }
}

#[cfg(test)]
mod t {
    use super::*;

    #[test]
    fn hidden_credentials_are_blocked_without_copying_them_into_findings() {
        for value in [
            "{{ secret=marker_123 }}",
            "https://shop.test/?X-Amz-Signature=marker_123",
            "https://user:marker_123@shop.test/",
            "API_KEY: marker_123",
        ] {
            let found = secrets(value);
            assert_eq!(found.len(), 1);
            assert!(!format!("{found:?} {}", explain(&found[0])).contains("marker_123"));
        }
        let digest = "a".repeat(64);
        assert!(secrets(&format!("sha256: {digest}")).is_empty());
        assert_eq!(secrets(&format!("token: {digest}")).len(), 1);
        assert!(secrets("Use {{ params.order_number }} for the invoice").is_empty());
    }

    #[test]
    fn finds_prices_promises_and_secrets() {
        let h = customer_text(
            "Only ₹4,999 a month.\nWe guarantee you will get paid within 7 days.\nAmount: {{ inv.amount }} INR",
        );
        let rules: Vec<_> = h.iter().map(|x| (x.rule, x.line)).collect();
        assert!(rules.contains(&(Rule::Price, 1)));
        assert!(rules.contains(&(Rule::Promise, 2)));
        assert!(!rules.iter().any(|r| r.1 == 3), "template values are data: {h:?}");
        assert!(internal_text("Never write \"guaranteed\".").is_empty());
        assert_eq!(secrets("key sk-abcdefghijklmnopqrstuvwxyz").len(), 1);
        assert!(customer_text("We check 100 invoices a month and report what we found.").is_empty());
    }
}
