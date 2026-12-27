//! A national number, saved without its country, where the country cannot be known.
//!
//! Where the workspace's country is known (or the owner named a calling code), such a number is
//! read as a full one and nothing here is needed. Where it is not, the full number a message goes to
//! might be theirs or a stranger's. We hold the message: a number that ends in their digits, behind
//! a calling code of one to three digits, counts as theirs.
//!
//! Such a number is kept as `tail:<digits>`, with leading zeros left off.

use crate::address;
use chausar_kernel::Result;
use chausar_kernel::rusqlite::{Connection, OptionalExtension};

pub const PREFIX: &str = "tail:";

fn digit(c: char) -> Option<char> {
    let base = match c {
        '0'..='9' => '0',
        '\u{660}'..='\u{669}' => '\u{660}',
        '\u{6f0}'..='\u{6f9}' => '\u{6f0}',
        '\u{966}'..='\u{96f}' => '\u{966}',
        '\u{ff10}'..='\u{ff19}' => '\u{ff10}',
        _ => return None,
    };
    char::from_digit(c as u32 - base as u32, 10)
}

/// The key of a number written without any country, or `None` for anything else (an international
/// number, an address of another kind, something too short to mean one person).
pub fn key_of(raw: &str) -> Option<String> {
    let s = raw.trim();
    let phone_like = s.chars().all(|c| {
        digit(c).is_some() || c.is_whitespace() || "-.()/\u{2010}\u{2011}\u{2012}\u{2013}".contains(c)
    });
    // A plus or a leading 00 is a country code, written or not understood: never a bare number.
    let digits: String = s.chars().filter_map(digit).collect();
    if !phone_like || digits.starts_with("00") || digits.len() < 6 || address::key(s).is_ok() {
        return None;
    }
    let tail = digits.trim_start_matches('0');
    (tail.len() >= 6).then(|| format!("{PREFIX}{tail}"))
}

/// What a full number's national part could be, behind a calling code of one to three digits.
pub fn candidates(key: &str) -> Vec<String> {
    let Some(d) = key.strip_prefix('+') else { return vec![] };
    let mut out: Vec<String> = (1..=3)
        .filter_map(|n| d.get(n..))
        .flat_map(|rest| [rest, rest.trim_start_matches('0')])
        .filter(|t| t.len() >= 6)
        .map(|t| format!("{PREFIX}{t}"))
        .collect();
    out.sort();
    out.dedup();
    out
}

pub fn is_tail(key: &str) -> bool {
    key.starts_with(PREFIX)
}

/// Whether anyone here was forgotten under a number without a country.
pub fn any_forgotten(c: &Connection, ws: &str) -> Result<bool> {
    Ok(c.query_row("SELECT 1 FROM outreach_unplaced WHERE workspace_id=?", [ws], |_| Ok(()))
        .optional()?
        .is_some())
}
