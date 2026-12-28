//! What the page itself says is being agreed to, for the question the owner reads before a send, a
//! publication or a payment (safety finding 51).
//!
//! Pages are written by strangers. Everything here assumes a page that tries to make a small total
//! look like the total, or to hide the real one: text that cannot be seen (not displayed, clear,
//! tiny, off the page, the colour of what is behind it, covered) is read too but never counted as
//! what the page says; every amount anywhere on the page is listed and tied to the yes; and one total
//! is only called the total when every total the page holds agrees. Whatever cannot be read for
//! certain is said so, in words, and is never given an amount.

use chausar_kernel::shown::Shown;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// What was done on each site in each browser profile, so that anything done there after a question,
/// in any tab and by anybody, takes the yes back: a basket changed in another tab changes what the
/// shop will take, and the page in this tab does not show it.
#[derive(Default)]
pub struct Activity(Mutex<BTreeMap<(String, String), u64>>);
/// One count for the whole process: profile ids are never reused, so nothing is shared by accident.
pub static ACTIVITY: std::sync::LazyLock<Activity> = std::sync::LazyLock::new(Activity::default);
impl Activity {
    pub fn bump(&self, profile: &str, url: &str) {
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        *m.entry((profile.into(), site_of(url))).or_default() += 1;
    }
    pub fn count(&self, profile: &str, url: &str) -> u64 {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&(profile.into(), site_of(url)))
            .copied()
            .unwrap_or(0)
    }
}

/// The site a page belongs to: its host without a port, `www.` or a shop's own subdomain
/// (`pay.shop.example` and `shop.example` are one site).
pub fn site_of(url: &str) -> String {
    let host = url.split("://").nth(1).and_then(|r| r.split(['/', '?', '#']).next()).unwrap_or(url);
    let host = host.rsplit('@').next().unwrap_or(host);
    let host =
        host.rsplit_once(':').filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit())).map_or(host, |h| h.0);
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() <= 2 || host.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ':') {
        return host.to_lowercase();
    }
    let second = ["co", "com", "org", "net", "gov", "ac", "edu"];
    let keep = if labels.len() >= 3
        && second.contains(&labels[labels.len() - 2])
        && labels[labels.len() - 1].len() == 2
    {
        3
    } else {
        2
    };
    labels[labels.len() - keep..].join(".").to_lowercase()
}

/// One piece of text on the page, and whether a person looking at it would see it.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Piece {
    pub text: String,
    pub seen: bool,
    #[serde(default)]
    pub why: String,
    #[serde(default)]
    pub block: u32,
}
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Field {
    pub name: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub value: String,
    /// Whether the field is on the page for a person to see and change.
    #[serde(default)]
    pub seen: bool,
    /// The words beside it, for what it is a field of.
    #[serde(default)]
    pub near: String,
}
/// What the page script found around the control. Require every part of the
/// checkout reading on the wire. An omitted risk list is not an empty one.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Reading {
    /// In words: what was read ("the order form and the summary beside it").
    #[serde(default)]
    pub scope: String,
    pub pieces: Vec<Piece>,
    /// Every piece of the whole page that holds a digit, seen or not.
    pub page: Vec<Piece>,
    pub fields: Vec<Field>,
    /// Things at the total that are drawn and not written (a picture, a canvas, a font of the
    /// page's own): what they show cannot be read.
    pub risks: Vec<String>,
    /// Part of the page was not read: a limit was reached.
    pub cut: bool,
    /// Every field on the page, in the form or not.
    pub controls: Vec<Field>,
    /// Other sites that take part in it: a frame from another host, a form that goes to another.
    pub hosts: Vec<String>,
    #[serde(default)]
    pub mailto: Vec<String>,
    /// What is written in the field or editor being sent from.
    #[serde(default)]
    pub typed: String,
}

/// The script, run on the control (`this`) or, without one, on the page.
pub const SCRIPT: &str = include_str!("page_reading.js");

/// The lines of a reading. The page script has already put together what touches on the screen,
/// whatever elements hold it, so a piece is a line: nothing is joined here.
fn lines(pieces: &[Piece]) -> Vec<(String, bool, String)> {
    pieces.iter().map(|p| (p.text.clone(), p.seen, p.why.clone())).collect()
}

// ---- What the owner reads ---------------------------------------------------------------------

fn recipient_field(f: &Field) -> bool {
    let n = f.name.to_lowercase();
    f.kind == "email"
        || f.kind == "tel"
        || [
            "to",
            "cc",
            "bcc",
            "email",
            "e-mail",
            "recipient",
            "phone",
            "mobile",
            "tel",
            "whatsapp",
            "address",
            "channel",
            "audience",
        ]
        .iter()
        .any(|w| {
            n == *w
                || n.starts_with(&format!("{w}["))
                || n.starts_with(&format!("{w}_"))
                || n.ends_with(&format!("_{w}"))
        })
}
fn text_field(f: &Field) -> bool {
    let n = f.name.to_lowercase();
    [
        "message",
        "body",
        "text",
        "content",
        "comment",
        "post",
        "subject",
        "title",
        "note",
        "caption",
        "description",
        "reply",
    ]
    .iter()
    .any(|w| n.contains(w))
}

fn sha256_hex(s: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(s.as_bytes()))
}

/// A place the reading could not understand, as the owner reads it.
fn plain(s: &str) -> String {
    s.replace('¦', " [unclear] ")
}

fn cut(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}

/// The question for a send, a publication or a payment: everything the page says is being agreed to.
/// Every item is tied to the yes in full.
pub fn shown(verb: &str, pays: bool, control: &str, site: &str, r: &Reading, activity: u64) -> Vec<Shown> {
    review(verb, pays, control, site, r, activity).0
}

pub(crate) fn review(
    verb: &str,
    pays: bool,
    control: &str,
    site: &str,
    r: &Reading,
    activity: u64,
) -> (Vec<Shown>, chausar_kernel::Result<Option<chausar_kernel::Money>>) {
    let quote = if pays { crate::checkout::quote(r, control) } else { Ok(None) };
    let mut out = vec![Shown::new(
        "Where",
        format!(
            "{verb} on {site}: press {control}. Read from {}, as the page shows it now.",
            if r.scope.is_empty() { "the page" } else { &r.scope }
        ),
    )];
    let seen_lines: Vec<String> = lines(&r.pieces).into_iter().filter(|l| l.1).map(|l| plain(&l.0)).collect();
    if pays {
        // No price is stated here: what a page costs is only what a person reads on it. Every line of
        // the page with a digit or a word about money or a total, whole, in the page's own order.
        let mut says: Vec<String> = lines(&r.page).into_iter().filter(|l| l.1).map(|l| plain(&l.0)).collect();
        says.extend(
            r.controls
                .iter()
                .chain(&r.fields)
                .filter(|f| f.seen && !f.value.trim().is_empty())
                .map(|f| format!("[field {}] {}", f.name, f.value)),
        );
        let whole = says.join("\n");
        let mut item = Shown::new(
            "The page says",
            if says.is_empty() {
                "No line with a number or a word about money could be read.".into()
            } else {
                whole.clone()
            },
        );
        // Bind the exact denomination to the owner's reading, without turning
        // page text into a trusted spending amount or changing the page's words.
        item.digest = Some(match &quote {
            Ok(Some(m)) => crate::ops::content_hash(&[&whole, &m.currency, &m.minor.to_string()]),
            _ => sha256_hex(&whole),
        });
        out.push(item);
        let mut unread: Vec<String> = r.risks.clone();
        if let Err(e) = &quote {
            unread.push(e.message.clone());
        }
        if r.cut {
            unread.push("part of the page was not read, because it is too long".into());
        }
        unread.extend(r.hosts.iter().map(|h| format!("a part of this payment is on another site, {h}")));
        if !unread.is_empty() {
            out.push(Shown::new("What could not be read", unread.join("; ")));
        }
    } else {
        let typed: Vec<String> = r
            .fields
            .iter()
            .filter(|f| text_field(f) && !f.value.is_empty())
            .map(|f| f.value.clone())
            .collect();
        let text = if !r.typed.trim().is_empty() { r.typed.clone() } else { typed.join("\n\n") };
        out.push(Shown::new(
            "Text",
            if text.trim().is_empty() { "No text could be read from this page.".into() } else { text },
        ));
        let mut to: Vec<String> = r
            .fields
            .iter()
            .filter(|f| recipient_field(f) && !f.value.is_empty())
            .map(|f| format!("{}: {}", f.name, f.value))
            .collect();
        to.extend(r.mailto.iter().cloned());
        out.push(Shown::new(
            "To",
            if to.is_empty() { "No recipient could be read from this page.".into() } else { to.join("\n") },
        ));
    }
    let fields: Vec<String> = r
        .fields
        .iter()
        .map(|f| format!("{} = {}{}", f.name, f.value, if f.seen { "" } else { " (not shown on the page)" }))
        .collect();
    out.push(Shown::new("Form fields", if fields.is_empty() { "None.".into() } else { fields.join("\n") }));
    let whole = seen_lines.join("\n");
    let mut page = Shown::new(
        "Page text",
        if seen_lines.is_empty() { "No text could be read.".into() } else { cut(&whole, 4000) },
    );
    // What is shortened on screen is still all in the yes.
    page.digest = Some(sha256_hex(&whole));
    out.push(page);
    let hidden: Vec<String> = lines(if pays { &r.page } else { &r.pieces })
        .into_iter()
        .filter(|l| !l.1)
        .map(|l| format!("{} ({})", cut(&l.0, 120), l.2))
        .take(20)
        .collect();
    if !hidden.is_empty() {
        out.push(Shown::new(
            "Text you cannot see",
            format!(
                "The page holds text that cannot be seen. It is not counted as what the page says: {}",
                hidden.join("; ")
            ),
        ));
    }
    // No counter is shown (rule 12); it is tied to the yes all the same, so that anything done on the
    // site before the press takes the yes back.
    let mut before = Shown::new(
        "Before the press",
        format!(
            "Anything done on {site} in this browser before the press, in any tab and by anybody, takes your yes back."
        ),
    );
    before.digest = Some(sha256_hex(&format!("{site} {activity}")));
    out.push(before);
    (out, quote)
}

/// Whether what was read at the question is still what is there: the first difference, in words.
pub fn first_change(agreed: &[Shown], now: &[Shown]) -> Option<String> {
    let find = |l: &str, s: &[Shown]| s.iter().find(|x| x.label == l).cloned();
    // What the agent wrote is not read from the page.
    for a in agreed.iter().filter(|a| !a.written) {
        match find(&a.label, now).map(|n| (n.digest == a.digest, n.text)) {
            Some((true, n)) if n == a.text => {}
            Some((false, n)) if n == a.text => {
                return Some(format!("{} has changed: something was done on the site since", a.label));
            }
            Some((_, n)) => {
                return Some(format!(
                    "{} was \"{}\", and is now \"{}\"",
                    a.label,
                    cut(&a.text, 160),
                    cut(&n, 160)
                ));
            }
            None => return Some(format!("{} was \"{}\", and is gone", a.label, cut(&a.text, 160))),
        }
    }
    now.iter()
        .find(|n| !agreed.iter().any(|a| a.label == n.label))
        .map(|n| format!("{} is now \"{}\"", n.label, cut(&n.text, 160)))
}
#[cfg(test)]
#[path = "agreement_tests.rs"]
mod tests;
