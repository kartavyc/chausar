//! What a pairing code looks like, and finding one in words. Only its hash is ever kept.
use rand::Rng;
use regex::Regex;
use sha2::Digest;
use std::ops::Range;
use std::sync::LazyLock;

const PREFIX: &str = "CHAUSAR";
/// No 0/O, 1/I/L or U/V: people type this on a phone.
const LETTERS: &[u8] = b"ABCDEFGHJKMNPQRSTWXYZ23456789";
/// Stands in for a code in anything we keep.
const HIDDEN: &str = "•••• •••• ••••";

/// As we write it. Always hidden, even when this engine no longer knows the code.
static WRITTEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^CHAUSAR-[A-Z0-9]{4}-[A-Z0-9]{4}-[A-Z0-9]{4}$").expect("a fixed pattern")
});
/// As somebody might retype it. Ordinary words fit this too, so it counts only for a known code.
static RETYPED: LazyLock<Regex> = LazyLock::new(|| {
    let gap = r"[\s_.\-\u{2010}-\u{2015}\u{2212}]*";
    let four = "[A-Z0-9]{4}";
    Regex::new(&format!(r"(?i)\b(?:CHAUSAR{gap})?{four}{gap}{four}{gap}{four}")).expect("a fixed pattern")
});
/// A Telegram link hands its code over as `/start <code>`.
static START: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^/start(?:@\w+)?$").expect("a fixed pattern"));

/// A new code as the owner sees it. About 58 bits, for one conversation, for ten minutes.
pub(super) fn fresh() -> String {
    let mut rng = rand::rng();
    let mut out = PREFIX.to_string();
    for _ in 0..3 {
        out.push('-');
        out.extend((0..4).map(|_| char::from(LETTERS[rng.random_range(0..LETTERS.len())])));
    }
    out
}

pub(super) fn hash(code: &str) -> String {
    let plain: String =
        code.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect();
    hex::encode(sha2::Sha256::digest(plain.strip_prefix(PREFIX).unwrap_or(&plain).as_bytes()))
}

#[derive(Debug, PartialEq)]
pub(super) struct Seen {
    at: Range<usize>,
    pub(super) hash: String,
}

/// Every code in these words. `known` says whether a hash is one this engine made.
pub(super) fn find(text: &str, known: impl Fn(&str) -> bool) -> Vec<Seen> {
    let (mut out, mut from) = (vec![], 0);
    while let Some(m) = RETYPED.find_at(text, from) {
        let hash = hash(m.as_str());
        if WRITTEN.is_match(m.as_str()) || known(&hash) {
            out.push(Seen { at: m.range(), hash });
            from = m.end();
        } else {
            // A code can begin with the second word of what looked like one.
            from = m.start() + m.as_str().chars().next().map_or(1, char::len_utf8);
        }
    }
    out
}

/// Whether the message is a code and nothing else.
pub(super) fn alone(text: &str, seen: &[Seen]) -> bool {
    let [only] = seen else { return false };
    let before = text[..only.at.start].trim();
    (before.is_empty() || START.is_match(before)) && text[only.at.end..].trim().is_empty()
}

pub(super) fn hide(text: &str, seen: &[Seen]) -> String {
    let mut out = text.to_string();
    for s in seen.iter().rev() {
        out.replace_range(s.at.clone(), HIDDEN);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_found_however_it_is_typed() {
        let code = fresh();
        let known = |h: &str| h == hash(&code);
        assert!(WRITTEN.is_match(&code), "the shape we write");
        let body = code.strip_prefix("CHAUSAR-").unwrap();
        for typed in [
            code.clone(),
            format!("  {}\n", code.to_lowercase()),
            format!("/start {code}"),
            format!("/start@shop_bot {code}"),
            code.replace('-', " "),
            code.replace('-', ""),
            code.replace('-', "\u{2013}"),
            body.into(),
        ] {
            let seen = find(&typed, known);
            assert!(alone(&typed, &seen), "{typed:?}");
            assert_eq!(seen[0].hash, hash(&code));
            assert!(!hide(&typed, &seen).contains(&body[..4]));
        }
        for around in [format!("My code is {code}, thanks"), format!("this code here {body}")] {
            let seen = find(&around, known);
            assert_eq!(seen.len(), 1, "{around}");
            assert!(!alone(&around, &seen));
            assert!(!hide(&around, &seen).contains(body));
        }
    }

    #[test]
    fn a_code_from_before_a_restart_is_still_hidden_and_ordinary_words_are_not() {
        let code = fresh();
        let nothing = |_: &str| false;
        assert_eq!(find(&code, nothing).len(), 1);
        for words in [
            "Chausar will help this week",
            "Can they come 2026 June",
            "+91 9811 1000 0000",
            "रोहन शर्मा, शुक्रवार को आएँगे",
            "",
        ] {
            assert_eq!(find(words, nothing), vec![], "{words}");
            assert_eq!(hide(words, &[]), words);
        }
    }
}
