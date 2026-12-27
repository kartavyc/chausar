//! Identifiers and secrets that must never leave in a message: card and bank numbers, national ids,
//! one-time codes, passwords and keys. Each needs a checksum or the words around it, because plain
//! digits are nearly always an order number, a price or a phone number.

use super::Finding;
use regex::Regex;
use std::sync::LazyLock;

macro_rules! re {
    ($name:ident, $p:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($p).expect("built-in pattern"));
    };
}

re!(CARD, r"\d(?:[ -]?\d){12,18}");
re!(
    REFERENCE,
    r"(?i)\b(?:order|tracking|awb|consignment|shipment|parcel|reference|ref|invoice|ticket|booking|serial|imei|model|part|sku|id)\b[^.\n]{0,25}$"
);
re!(IBAN, r"\b[A-Z]{2}\d{2}(?: ?[A-Z0-9]{4}){2,7}(?: ?[A-Z0-9]{1,3})?\b");
re!(
    ACCOUNT,
    r"(?i)\b(?:account|acct|a/c)\s*(?:number|no|num|#)?\.?\s*(?:is|:|-|#)?\s*(\d(?:[ -]?\d){5,17})\b"
);
re!(
    BANKING,
    r"(?i)\b(?:bank|ifsc|sort code|routing|swift|bic|iban|beneficiary|branch|wire|neft|rtgs|ach|bsb)\b"
);
re!(ROUTING, r"(?i)\b(?:routing|aba)\b\D{0,20}(\d{9})\b");
re!(SSN, r"\b(\d{3})-(\d{2})-(\d{4})\b");
re!(NINO, r"\b[A-CEGHJ-PR-TW-Z][A-CEGHJ-NPR-TW-Z] ?\d{2} ?\d{2} ?\d{2} ?[A-D]\b");
re!(AADHAAR, r"\b[2-9]\d{3}[ -]?\d{4}[ -]?\d{4}\b");
re!(PAN, r"\b[A-Z]{3}P[A-Z]\d{4}[A-Z]\b");
re!(DNI, r"\b(\d{8})-?([A-HJ-NP-TV-Z])\b");
re!(CPF, r"\b\d{3}\.\d{3}\.\d{3}-\d{2}\b");
re!(NRIC, r"\b[STFG]\d{7}[A-Z]\b");
re!(RRN, r"\b\d{6}-[1-4]\d{6}\b");
re!(CN_ID, r"\b\d{17}[\dXx]\b");
re!(
    NAMED_ID,
    r"(?i)\b(?:national id(?:entity)?|identity (?:card|number)|social security|ssn|nino|aadhaa?r|national insurance|tax file|passport|driving licen[cs]e|driver'?s licen[cs]e|resident id)\s*(?:card)?\s*(?:number|no|num|#)?\.?\s*(?:is|:|-|#)?\s*([a-z0-9][a-z0-9 -]{4,22})"
);
re!(
    CODE_AFTER,
    r"(?i)\b(?:otp|passcode|2fa code|cvv|cvc|(?:one[- ]time|verification|login|log[- ]?in|sign[- ]?in|authentication|auth) (?:code|pin|password|passcode|number)|security (?:code|pin|passcode))\s*(?:for [a-z ]{1,30})?(?:is|:|-|=)?\s*(\d{3}[- ]?\d{3,5}|\d{3,8})\b"
);
re!(
    CODE_BEFORE,
    r"(?i)\b(\d{3}[- ]?\d{3}|\d{4,8}) is (?:your|the) (?:[a-z]+ ){0,3}(?:otp|one[- ]time|verification|login|sign[- ]?in|security|authentication|passcode)"
);
re!(PASSWORD, r"(?i)\b(?:password|passwd|pwd|passphrase)\b\s*(?:is|:|=)\s*(\S{6,})");
re!(GUEST_WIFI, r"(?i)\b(?:wi-?fi|guest network|hotspot|wlan)\b[^.\n]{0,60}$");
re!(
    KEY,
    r"(?x)
    -----BEGIN\ [A-Z\ ]*PRIVATE\ KEY-----
    | \b(?:AKIA|ASIA)[0-9A-Z]{16}\b
    | \b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{30,} | \bgithub_pat_[A-Za-z0-9_]{30,} | \bglpat-[A-Za-z0-9_-]{18,}
    | \b(?:sk|rk|pk)_(?:live|test)_[A-Za-z0-9]{16,} | \bsk-[A-Za-z0-9_-]{20,} | \bwhsec_[A-Za-z0-9]{20,}
    | \bxox[abprse]-[A-Za-z0-9-]{10,} | \bAIza[0-9A-Za-z_-]{35} | \bya29\.[0-9A-Za-z_-]{20,}
    | \bSG\.[A-Za-z0-9_-]{16,}\.[A-Za-z0-9_-]{16,} | \bnpm_[A-Za-z0-9]{30,} | \bhf_[A-Za-z0-9]{30,}
    | \beyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}
    | \b(?:postgres|postgresql|mysql|mongodb(?:\+srv)?|redis|amqp|https?)://[^\s:/@]+:[^\s:/@]+@
    | (?i:\b(?:api|secret|access|private|auth)[\ _-]?(?:key|token)\b\s*(?:is|:|=)\s*[A-Za-z0-9_./+=-]{16,})
    | (?i:\bbearer\s+[A-Za-z0-9_.-]{24,})"
);

fn digits(s: &str) -> Vec<u32> {
    s.chars().filter_map(|c| c.to_digit(10)).collect()
}
fn luhn(d: &[u32]) -> bool {
    let sum: u32 = d
        .iter()
        .rev()
        .enumerate()
        .map(|(i, &n)| if i % 2 == 1 { if n > 4 { 2 * n - 9 } else { 2 * n } } else { n })
        .sum();
    sum.is_multiple_of(10)
}
/// Number ranges card networks actually use, with the lengths they use.
fn card(d: &[u32]) -> bool {
    let p = |n: usize| d.iter().take(n).fold(0, |a, b| a * 10 + b);
    let range = match d.len() {
        13 | 19 => p(1) == 4 || (6011..=6011).contains(&p(4)) || p(2) == 62,
        14 => matches!(p(2), 36 | 38 | 39) || (300..=305).contains(&p(3)),
        15 => matches!(p(2), 34 | 37),
        16 => {
            p(1) == 4
                || (51..=55).contains(&p(2))
                || (2221..=2720).contains(&p(4))
                || p(4) == 6011
                || matches!(p(2), 62 | 65 | 60 | 81 | 82)
                || (644..=649).contains(&p(3))
                || (3528..=3589).contains(&p(4))
                || p(3) == 508
        }
        _ => false,
    };
    range && luhn(d) && d.windows(2).any(|w| w[0] != w[1])
}
/// The check digit of an Aadhaar number.
fn verhoeff(d: &[u32]) -> bool {
    const D: [[usize; 10]; 10] = [
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
        [1, 2, 3, 4, 0, 6, 7, 8, 9, 5],
        [2, 3, 4, 0, 1, 7, 8, 9, 5, 6],
        [3, 4, 0, 1, 2, 8, 9, 5, 6, 7],
        [4, 0, 1, 2, 3, 9, 5, 6, 7, 8],
        [5, 9, 8, 7, 6, 0, 4, 3, 2, 1],
        [6, 5, 9, 8, 7, 1, 0, 4, 3, 2],
        [7, 6, 5, 9, 8, 2, 1, 0, 4, 3],
        [8, 7, 6, 5, 9, 3, 2, 1, 0, 4],
        [9, 8, 7, 6, 5, 4, 3, 2, 1, 0],
    ];
    const P: [[usize; 10]; 8] = [
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
        [1, 5, 7, 6, 2, 8, 3, 0, 9, 4],
        [5, 8, 0, 3, 7, 9, 6, 1, 4, 2],
        [8, 9, 1, 6, 0, 4, 3, 5, 2, 7],
        [9, 4, 5, 3, 1, 2, 6, 8, 7, 0],
        [4, 2, 8, 6, 5, 7, 3, 9, 0, 1],
        [2, 7, 9, 3, 8, 0, 6, 4, 1, 5],
        [7, 0, 4, 6, 9, 1, 3, 2, 5, 8],
    ];
    d.iter().rev().enumerate().fold(0, |c, (i, &n)| D[c][P[i % 8][n as usize]]) == 0
}
fn iban(s: &str) -> bool {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if !(15..=34).contains(&s.len()) {
        return false;
    }
    let (head, tail) = s.split_at(4);
    tail.chars().chain(head.chars()).try_fold(0u32, |r, c| {
        let v = c.to_digit(36)?;
        Some(if v > 9 { (r * 100 + v) % 97 } else { (r * 10 + v) % 97 })
    }) == Some(1)
}
fn cpf(d: &[u32]) -> bool {
    let check = |n: usize| {
        let s: u32 = d[..n].iter().enumerate().map(|(i, v)| v * (n as u32 + 1 - i as u32)).sum();
        (s * 10 % 11) % 10 == d[n]
    };
    d.len() == 11 && d.windows(2).any(|w| w[0] != w[1]) && check(9) && check(10)
}
fn nric(s: &str) -> bool {
    let d = digits(&s[1..8]);
    let sum: u32 = d.iter().zip([2, 7, 6, 5, 4, 3, 2]).map(|(a, b)| a * b).sum();
    let (add, table) = match s.as_bytes()[0] {
        b'S' => (0, "JZIHGFEDCBA"),
        b'T' => (4, "JZIHGFEDCBA"),
        b'F' => (0, "XWUTRQPNMLK"),
        _ => (4, "XWUTRQPNMLK"),
    };
    table.as_bytes()[((sum + add) % 11) as usize] == s.as_bytes()[8]
}
fn cn_id(s: &str) -> bool {
    let w = [7, 9, 10, 5, 8, 4, 2, 1, 6, 3, 7, 9, 10, 5, 8, 4, 2];
    let sum: u32 = digits(&s[..17]).iter().zip(w).map(|(a, b)| a * b).sum();
    "10X98765432".as_bytes()[(sum % 11) as usize] == s.as_bytes()[17].to_ascii_uppercase()
}

/// Text just before a match, for its context.
fn before(t: &str, at: usize) -> &str {
    let mut from = at.saturating_sub(70);
    while !t.is_char_boundary(from) {
        from += 1;
    }
    &t[from..at]
}
fn nearby(t: &str, at: usize, end: usize) -> &str {
    let (mut a, mut b) = (at.saturating_sub(120), (end + 120).min(t.len()));
    while !t.is_char_boundary(a) {
        a += 1;
    }
    while !t.is_char_boundary(b) {
        b -= 1;
    }
    &t[a..b]
}
/// Part of a longer run of letters, digits or a web address, so not a number in its own right.
fn embedded(t: &str, at: usize, end: usize) -> bool {
    let prev = t[..at].chars().next_back();
    let next = t[end..].chars().next();
    let joins = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || "/_=+".contains(c));
    joins(prev) || next.is_some_and(|c| c.is_alphanumeric() || "/_=".contains(c))
}

pub fn find(t: &str, out: &mut Vec<Finding>) {
    let mut add = |code: &'static str, at: usize, end: usize, what: &str| {
        let d = digits(&t[at..end]);
        let tail: String = d.iter().rev().take(4).rev().map(u32::to_string).collect();
        let shown = if d.len() >= 8 { format!("{what} ending {tail}") } else { what.to_string() };
        out.push(Finding { code: code.into(), at, end, shown });
    };
    for m in CARD.find_iter(t) {
        let d = digits(m.as_str());
        if !card(&d) || embedded(t, m.start(), m.end()) {
            continue;
        }
        // Written in one run after "order" or "tracking", it is far more likely to be exactly that.
        let reference = d.len() == m.len() && REFERENCE.is_match(before(t, m.start()));
        add(if reference { "maybe_card" } else { "card_number" }, m.start(), m.end(), "a card number");
    }
    for m in IBAN.find_iter(t).filter(|m| iban(m.as_str())) {
        add("bank_details", m.start(), m.end(), "a bank account number");
    }
    for c in ACCOUNT.captures_iter(t) {
        let m = c.get(1).expect("group");
        if BANKING.is_match(nearby(t, m.start(), m.end())) {
            add("bank_details", m.start(), m.end(), "a bank account number");
        }
    }
    for c in ROUTING.captures_iter(t) {
        let m = c.get(1).expect("group");
        let d = digits(m.as_str());
        if (3 * (d[0] + d[3] + d[6]) + 7 * (d[1] + d[4] + d[7]) + d[2] + d[5] + d[8]).is_multiple_of(10) {
            add("bank_details", m.start(), m.end(), "a bank routing number");
        }
    }
    for c in SSN.captures_iter(t) {
        let m = c.get(0).expect("match");
        let area = &c[1];
        if !embedded(t, m.start(), m.end())
            && area != "000"
            && area != "666"
            && !area.starts_with('9')
            && &c[2] != "00"
            && &c[3] != "0000"
        {
            add("national_id", m.start(), m.end(), "a US social security number");
        }
    }
    for m in NINO.find_iter(t) {
        add("national_id", m.start(), m.end(), "a UK national insurance number");
    }
    for m in AADHAAR.find_iter(t) {
        // Twelve digits in one run are often a phone number or an order, unless the text says otherwise.
        let grouped = m.as_str().contains([' ', '-']);
        let named = before(t, m.start()).to_lowercase().contains("aadha");
        if !embedded(t, m.start(), m.end())
            && verhoeff(&digits(m.as_str()))
            && (grouped || named)
            && !t[m.end()..].trim_start_matches([' ', '-']).starts_with(|c: char| c.is_ascii_digit())
        {
            add("national_id", m.start(), m.end(), "an Aadhaar number");
        }
    }
    for m in PAN.find_iter(t) {
        add("national_id", m.start(), m.end(), "an Indian tax number (PAN)");
    }
    for c in DNI.captures_iter(t) {
        let m = c.get(0).expect("match");
        if c[1]
            .parse::<usize>()
            .is_ok_and(|n| "TRWAGMYFPDXBNJZSQVHLCKE".as_bytes()[n % 23] == c[2].as_bytes()[0])
        {
            add("national_id", m.start(), m.end(), "a Spanish identity number");
        }
    }
    for m in CPF.find_iter(t).filter(|m| cpf(&digits(m.as_str()))) {
        add("national_id", m.start(), m.end(), "a Brazilian tax number (CPF)");
    }
    for m in NRIC.find_iter(t).filter(|m| nric(m.as_str())) {
        add("national_id", m.start(), m.end(), "a Singapore identity number");
    }
    for m in RRN.find_iter(t) {
        add("national_id", m.start(), m.end(), "a Korean resident number");
    }
    for m in CN_ID.find_iter(t).filter(|m| cn_id(m.as_str())) {
        add("national_id", m.start(), m.end(), "a Chinese identity number");
    }
    for c in NAMED_ID.captures_iter(t) {
        let m = c.get(1).expect("group");
        // The number itself: words up to the first one without a digit.
        let mut end = m.start();
        for w in m.as_str().split_inclusive([' ', '-']) {
            if !w.contains(|c: char| c.is_ascii_digit()) {
                break;
            }
            end += w.len();
        }
        if digits(&t[m.start()..end]).len() >= 5 {
            add("national_id", m.start(), end, "an identity document number");
        }
    }
    for c in CODE_AFTER.captures_iter(t).chain(CODE_BEFORE.captures_iter(t)) {
        let m = c.get(1).expect("group");
        add("one_time_code", m.start(), m.end(), "a one-time code");
    }
    for c in PASSWORD.captures_iter(t) {
        let m = c.get(1).expect("group");
        let v = m.as_str().trim_end_matches(['.', ',', ')', '"', '\'']);
        if v.len() >= 6
            && v.contains(|c: char| c.is_ascii_digit())
            && !v.starts_with("http")
            && !GUEST_WIFI.is_match(before(t, c.get(0).expect("match").start()))
        {
            add("secret", m.start(), m.end(), "a password");
        }
    }
    for m in KEY.find_iter(t) {
        out.push(Finding {
            code: "secret".into(),
            at: m.start(),
            end: m.end(),
            shown: "a key or access token".into(),
        });
    }
}
