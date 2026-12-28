//! Reading addresses so that one person is one person, however their address was typed.
//!
//! Two forms matter, and they differ on purpose:
//! - `text()` is the exact address: what we send to, and what a consent was given for.
//! - `key()` is who it reaches: what the do-not-contact list, withdrawals and "one first message
//!   ever" compare. It ignores `+tags` (`a+news@x.com` and `a@x.com` land in one mailbox on almost
//!   every provider), dots at Gmail, and national quirks in phone numbers.
//!
//! So a tag can never be used to get round a "stop", and consent given for a tagged address never
//! stretches to the plain one.

mod place;
pub use place::{calling_code, calling_code_of, country, national};

use crate::{Error, Result};
use unicode_normalization::UnicodeNormalization;

/// Local inbox checks for an address-bound workflow. The connection fingerprint is
/// pinned at publication. Both callbacks use the caller's transaction, never the network.
pub struct BotMail {
    pub binding: fn(&crate::Kernel, &rusqlite::Connection, &str, &str, &str) -> Result<Option<String>>,
    pub accepts: fn(&crate::Kernel, &rusqlite::Connection, &crate::Event, &str, &str) -> Result<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Address {
    Email {
        local: String,
        /// Lower case, punycode.
        domain: String,
    },
    /// E.164: `+` and 8 to 15 digits.
    Phone(String),
    /// A chat id or user name that only means something on its own channel.
    Handle { channel: String, id: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Email,
    Phone,
    Other,
}

/// Connector names that store an email address as their destination.
pub const EMAIL_CHANNELS: &[&str] =
    &["email", "mail", "e-mail", "gmail", "outlook", "smtp", "imap", "exchange", "office365", "microsoft365"];
const SMS: &[&str] = &["sms", "mms", "rcs", "text", "sendblue", "linq"];
const CALL: &[&str] = &["call", "phone", "voice"];
const PHONE: &[&str] = &["whatsapp", "signal", "twilio", "imessage"];

/// What kind of address a channel uses. Channels are connector ids such as `gmail` or `whatsapp`.
pub fn family(channel: &str) -> Family {
    let c = channel.trim().to_lowercase();
    let is = |l: &[&str]| l.contains(&c.as_str());
    if is(EMAIL_CHANNELS) {
        Family::Email
    } else if is(SMS) || is(CALL) || is(PHONE) {
        Family::Phone
    } else {
        Family::Other
    }
}

/// The name consent uses for a channel: every mailbox is `email`, whichever service carries it.
pub fn consent_channel(channel: &str) -> String {
    let c = channel.trim().to_lowercase();
    let is = |l: &[&str]| l.contains(&c.as_str());
    if is(EMAIL_CHANNELS) {
        "email".into()
    } else if is(SMS) {
        "sms".into()
    } else if is(CALL) {
        "call".into()
    } else {
        c
    }
}

/// Mailboxes people get for themselves. Used for a warning, never to refuse.
const PERSONAL: &[&str] = &[
    "gmail.com",
    "googlemail.com",
    "yahoo.com",
    "yahoo.co.uk",
    "yahoo.co.in",
    "yahoo.fr",
    "ymail.com",
    "rocketmail.com",
    "outlook.com",
    "hotmail.com",
    "hotmail.co.uk",
    "hotmail.fr",
    "live.com",
    "msn.com",
    "icloud.com",
    "me.com",
    "mac.com",
    "aol.com",
    "proton.me",
    "protonmail.com",
    "pm.me",
    "gmx.com",
    "gmx.de",
    "gmx.net",
    "web.de",
    "t-online.de",
    "mail.com",
    "mail.ru",
    "yandex.com",
    "yandex.ru",
    "zoho.com",
    "zohomail.com",
    "rediffmail.com",
    "fastmail.com",
    "hey.com",
    "tutanota.com",
    "tuta.com",
    "qq.com",
    "163.com",
    "126.com",
    "naver.com",
    "orange.fr",
    "free.fr",
    "libero.it",
    "uol.com.br",
    "comcast.net",
];
pub fn is_personal_domain(domain: &str) -> bool {
    PERSONAL.contains(&domain)
}

fn bad(message: &str, recovery: &str) -> Error {
    Error::invalid(message).recovery(recovery)
}

/// Characters nobody can see. They are dropped, so they cannot make one address look like two.
fn invisible(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

/// Undo what copying and pasting does: spaces, `mailto:`, `Name <address>`.
fn clean(raw: &str) -> String {
    let s: String = raw.chars().filter(|c| !invisible(*c)).nfc().collect();
    let mut s = s.trim();
    if let Some((_, rest)) = s.rsplit_once('<')
        && let Some((inner, _)) = rest.split_once('>')
    {
        s = inner.trim();
    }
    let lower = s.to_lowercase();
    for p in ["mailto:", "tel:", "sms:", "whatsapp:"] {
        if lower.starts_with(p) && s.is_char_boundary(p.len()) {
            s = &s[p.len()..];
            if let Some((a, _)) = s.split_once('?') {
                s = a;
            }
        }
    }
    s.trim().to_string()
}

/// A host name in lower case punycode, or an error if it cannot receive anything.
pub fn domain(raw: &str) -> Result<String> {
    let no = || bad("That is not a usable domain.", "Use a form like example.com.");
    let s = clean(raw);
    let ascii = idna::domain_to_ascii(&s).map_err(|_| no())?.to_lowercase();
    let d = ascii.strip_suffix('.').unwrap_or(&ascii);
    let labels: Vec<&str> = d.split('.').collect();
    let good = |l: &&str| {
        (1..=63).contains(&l.len())
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    let last_is_number = labels.last().is_some_and(|l| l.bytes().all(|b| b.is_ascii_digit()));
    if labels.len() < 2 || d.len() > 253 || !labels.iter().all(good) || last_is_number {
        return Err(no());
    }
    Ok(d.to_string())
}

fn email(s: &str) -> Result<Address> {
    let no = || bad("That is not a usable email address.", "Use a form like name@example.com.");
    let (local, host) = s.rsplit_once('@').ok_or_else(no)?;
    let local: String = local.to_lowercase().nfc().collect();
    let odd = |c: char| c.is_whitespace() || c.is_control() || "\"(),:;<>[]\\@".contains(c);
    if local.is_empty()
        || local.len() > 64
        || local.contains(odd)
        || local.starts_with('.')
        || local.ends_with('.')
        || local.contains("..")
        || local.starts_with('+')
    {
        return Err(no());
    }
    Ok(Address::Email { local, domain: domain(host).map_err(|_| no())? })
}

/// Countries whose national numbers start with a 0 that is never dialled from abroad. People still
/// write it (`+44 020 ...`), so it is dropped. Italy and others that keep theirs are not here.
const TRUNK_ZERO: &[&str] = &[
    "20", "27", "31", "32", "33", "40", "41", "43", "44", "46", "49", "60", "61", "62", "63", "64", "66",
    "81", "82", "84", "86", "90", "91", "92", "93", "94", "95", "98", "212", "213", "233", "234", "250",
    "251", "254", "255", "256", "260", "263", "353", "355", "358", "359", "373", "374", "380", "381", "385",
    "386", "387", "389", "421", "880", "886", "961", "962", "963", "964", "966", "967", "971", "972", "977",
    "995",
];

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

/// `country` is the calling code to assume for a number written without one, such as `91`.
fn phone(s: &str, country: Option<&str>) -> Result<Address> {
    let no = || {
        bad(
            "That is not a usable phone number.",
            "Use the full number with its country code, such as +44 20 7946 0958.",
        )
    };
    let s = s.replace('\u{ff0b}', "+");
    // `+44 (0)20 ...`: the bracketed zero is only for calls inside the country.
    let s = if s.starts_with('+') || s.starts_with("00") { s.replace("(0)", "") } else { s };
    let mut digits = String::new();
    let mut plus = false;
    for (i, c) in s.chars().enumerate() {
        match c {
            '+' if i == 0 => plus = true,
            _ if digit(c).is_some() => digits.extend(digit(c)),
            ' ' | '\u{a0}' | '\u{202f}' | '-' | '.' | '(' | ')' | '/' | '\u{2010}'..='\u{2015}' => {}
            _ => return Err(no()),
        }
    }
    let country: Option<String> =
        country.map(|c| c.chars().filter(char::is_ascii_digit).collect()).filter(|c: &String| !c.is_empty());
    let mut full = if plus {
        digits
    } else if let Some(rest) = digits.strip_prefix("00") {
        rest.to_string()
    } else if let Some(cc) = country {
        // Already international without its plus, or a national number, with or without the 0.
        if digits.starts_with(&cc) && digits.len() >= 11 {
            digits
        } else {
            format!("{cc}{}", digits.strip_prefix('0').unwrap_or(&digits))
        }
    } else if (11..=15).contains(&digits.len()) && !digits.starts_with('0') {
        // How chat services write numbers: international, without the plus.
        digits
    } else {
        return Err(bad(
            "That phone number has no country code.",
            "Write it in full, such as +44 20 7946 0958.",
        ));
    };
    // All of them: no number in these countries starts with a zero, so one that still did would
    // read differently the next time.
    if let Some(cc) = TRUNK_ZERO.iter().find(|cc| full.starts_with(**cc)) {
        full = format!("{cc}{}", full[cc.len()..].trim_start_matches('0'));
    }
    if !(8..=15).contains(&full.len()) || full.starts_with('0') {
        return Err(no());
    }
    Ok(Address::Phone(format!("+{full}")))
}

fn looks_like_phone(s: &str) -> bool {
    s.chars().filter(|c| digit(*c).is_some()).count() >= 6
        && s.chars().all(|c| {
            digit(c).is_some()
                || c.is_whitespace()
                || "+-.()/\u{ff0b}".contains(c)
                || ('\u{2010}'..='\u{2015}').contains(&c)
        })
}

impl Address {
    pub fn parse(raw: &str, channel: Option<&str>) -> Result<Address> {
        Self::parse_in(raw, channel, None)
    }
    pub fn parse_in(raw: &str, channel: Option<&str>, country: Option<&str>) -> Result<Address> {
        let s = clean(raw);
        if s.is_empty() {
            return Err(bad(
                "There is no address.",
                "Give an email address or a phone number with its country code.",
            ));
        }
        match channel.map(family) {
            Some(Family::Email) => email(&s),
            Some(Family::Phone)
                if channel.is_some_and(|c| c.eq_ignore_ascii_case("imessage")) && s.contains('@') =>
            {
                email(&s)
            }
            Some(Family::Phone) => phone(&s, country),
            // A linked phone must respect the same do-not-contact key as any
            // other phone channel. Opaque WhatsApp IDs remain separate handles.
            Some(Family::Other) if channel == Some("whatsapp_device") && s.starts_with('+') => {
                phone(&s, country)
            }
            Some(Family::Other) => {
                let id: String = s.to_lowercase().nfc().collect();
                if id.chars().any(|c| c.is_whitespace() || c.is_control()) || id.len() > 200 {
                    return Err(bad(
                        "That is not a usable address for this channel.",
                        "Copy it exactly as the service shows it.",
                    ));
                }
                Ok(Address::Handle { channel: channel.unwrap_or_default().trim().to_lowercase(), id })
            }
            None if s.contains('@') => email(&s),
            None if looks_like_phone(&s) => phone(&s, country),
            None => Err(bad(
                "That is neither an email address nor a phone number.",
                "Use a form like name@example.com or +44 20 7946 0958.",
            )),
        }
    }

    /// The exact address.
    pub fn text(&self) -> String {
        match self {
            Address::Email { local, domain } => format!("{local}@{domain}"),
            Address::Phone(p) => p.clone(),
            Address::Handle { id, .. } => id.clone(),
        }
    }
    /// The exact address, unambiguous across channels. What consent is stored under.
    pub fn exact(&self) -> String {
        match self {
            Address::Handle { channel, id } => format!("{channel}:{id}"),
            _ => self.text(),
        }
    }
    /// Who it reaches. Equal keys mean the same person for every rule that protects them.
    pub fn key(&self) -> String {
        match self {
            Address::Email { local, domain } => {
                let base = local.split('+').next().unwrap_or(local);
                if matches!(domain.as_str(), "gmail.com" | "googlemail.com") {
                    format!("{}@gmail.com", base.replace('.', ""))
                } else {
                    format!("{base}@{domain}")
                }
            }
            Address::Phone(p) => phone_key(p),
            Address::Handle { .. } => self.exact(),
        }
    }
    pub fn domain(&self) -> Option<&str> {
        match self {
            Address::Email { domain, .. } => Some(domain),
            _ => None,
        }
    }
    pub fn is_personal(&self) -> bool {
        self.domain().is_some_and(is_personal_domain)
    }
}

/// The same mobile is written two ways in a few countries, and chat services use the other one:
/// Mexico's old `1`, Argentina's mobile `9`, Brazil's ninth digit.
fn phone_key(p: &str) -> String {
    let d = &p[1..];
    if d.len() == 13 {
        if let Some(rest) = d.strip_prefix("521") {
            return format!("+52{rest}");
        }
        if let Some(rest) = d.strip_prefix("549") {
            return format!("+54{rest}");
        }
        if d.starts_with("55") && d.as_bytes()[4] == b'9' {
            return format!("+{}{}", &d[..4], &d[5..]);
        }
    }
    p.to_string()
}

/// `example.com` covers `example.com`; with `subdomains` also `mail.example.com`.
pub fn domain_covers(rule: &str, host: &str, subdomains: bool) -> bool {
    host == rule
        || (subdomains
            && host.len() > rule.len()
            && host.ends_with(rule)
            && host.as_bytes()[host.len() - rule.len() - 1] == b'.')
}

/// Who an address reaches, for permission rules, the do-not-contact list and hashes: an email, a
/// phone number in E.164, or a chat account as `channel:id` (such as `telegram:702`).
/// `calling_code` reads a national number someone typed; leave it out when the result is stored or
/// hashed, so a bare number is never taken for a stranger's.
pub fn key_in(raw: &str, calling_code: Option<&str>) -> Result<String> {
    match Address::parse_in(raw, None, calling_code) {
        Ok(a) => Ok(a.key()),
        Err(e) => {
            let chat = raw.trim().split_once(':').filter(|(ch, id)| {
                !ch.is_empty()
                    && ch.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                    && !id.trim().is_empty()
            });
            match chat {
                Some((ch, id)) => Address::parse_in(id, Some(ch), calling_code).map(|a| a.key()),
                None => Err(e),
            }
        }
    }
}
pub fn key(raw: &str) -> Result<String> {
    key_in(raw, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn key(raw: &str) -> String {
        Address::parse(raw, None).unwrap().key()
    }
    fn text(raw: &str) -> String {
        Address::parse(raw, None).unwrap().text()
    }

    #[test]
    fn emails_typed_many_ways_are_one_person() {
        for raw in [
            "asha@example.com",
            " Asha@Example.COM ",
            "Asha Rao <asha@example.com>",
            "mailto:asha@example.com?subject=hi",
            "asha+news@example.com",
            "as\u{200b}ha@example.com",
            "asha@example.com.",
            "asha@ｅxample.com",
        ] {
            assert_eq!(key(raw), "asha@example.com", "{raw}");
        }
        assert_eq!(
            text("asha+news@example.com"),
            "asha+news@example.com",
            "we still send to the address they gave"
        );
        assert_eq!(key("a.sha+x@googlemail.com"), key("Asha@gmail.com"));
        assert_ne!(key("a.sha@example.com"), key("asha@example.com"), "dots only vanish at Gmail");
        assert_eq!(text("ravi@bücher.example"), "ravi@xn--bcher-kva.example");
        assert_eq!(key("ravi@XN--BCHER-KVA.example"), key("ravi@bücher.example"));
    }

    #[test]
    fn unusable_emails_are_refused() {
        for raw in [
            "",
            "asha",
            "asha@",
            "@example.com",
            "asha@localhost",
            "asha@10.0.0.1",
            "asha@example..com",
            "a b@example.com",
            ".asha@example.com",
            "asha..x@example.com",
            "\"asha\"@example.com",
            "asha@-x.com",
            "asha@exa_mple.com",
            "+tag@example.com",
        ] {
            assert!(Address::parse(raw, Some("gmail")).is_err(), "{raw}");
        }
    }

    #[test]
    fn linked_numbers_use_the_phone_suppression_key_but_lids_are_not_numbers() {
        let linked = |s| Address::parse(s, Some("whatsapp_device")).unwrap().key();
        assert_eq!(linked("+12025550102"), key("+1 202 555 0102"));
        assert_ne!(linked("12025550102@lid"), linked("+12025550102"));
    }

    #[test]
    fn phones_typed_many_ways_are_one_number() {
        for raw in [
            "+44 20 7946 0958",
            "+44 (0)20 7946 0958",
            "0044 20 7946 0958",
            "+44-20-7946-0958",
            "+44 020 7946 0958",
            "442079460958",
            "tel:+442079460958",
            "+٤٤ ٢٠ ٧٩٤٦ ٠٩٥٨",
            "＋44 20 7946 0958",
        ] {
            assert_eq!(text(raw), "+442079460958", "{raw}");
        }
        assert_eq!(text("+39 06 6982 0000"), "+390669820000", "Italy keeps its zero");
        assert!(Address::parse("020 7946 0958", None).is_err(), "a national number needs a country");
        let near = |raw: &str, cc: &str| Address::parse_in(raw, None, Some(cc)).unwrap().text();
        assert_eq!(near("020 7946 0958", "44"), "+442079460958");
        assert_eq!(
            near("9123456789", "+91"),
            "+919123456789",
            "a national number may start like its country code"
        );
        assert_eq!(near("919123456789", "91"), "+919123456789");
        assert_eq!(near("(415) 555-2671", "1"), "+14155552671");
        assert_eq!(near("1 415 555 2671", "1"), "+14155552671");
        for (a, b) in [
            ("+5215512345678", "+525512345678"),
            ("+5491112345678", "+541112345678"),
            ("+5511912345678", "+551112345678"),
        ] {
            assert_eq!(key(a), key(b));
            assert_ne!(text(a), text(b), "we still dial what they gave");
        }
        assert!(Address::parse("+12", None).is_err());
        assert!(Address::parse("+1234567890123456", None).is_err());
    }

    #[test]
    fn chat_ids_belong_to_their_channel() {
        let a = Address::parse("123456789", Some("telegram")).unwrap();
        let b = Address::parse("123456789", Some("discord")).unwrap();
        assert_ne!(a.key(), b.key());
        assert_eq!(a.text(), "123456789");
        assert!(Address::parse("123456789", None).is_err());
    }

    #[test]
    fn subdomains_only_when_asked() {
        assert!(domain_covers("acme.com", "acme.com", false));
        assert!(!domain_covers("acme.com", "mail.acme.com", false));
        assert!(domain_covers("acme.com", "eu.mail.acme.com", true));
        assert!(!domain_covers("acme.com", "notacme.com", true));
    }

    #[test]
    fn chat_accounts_and_national_numbers() {
        assert_eq!(key_in("telegram:702", None).unwrap(), "telegram:702");
        assert_eq!(key_in("Slack:Alice", None).unwrap(), "slack:alice");
        assert_ne!(key_in("slack:alice", None).unwrap(), key_in("slack:bob", None).unwrap());
        assert!(key_in("slack:", None).is_err() && key_in("", None).is_err());
        let full = "+919812398123";
        for typed in [
            "+91 98123 98123",
            "919812398123",
            "0091 98123-98123",
            "whatsapp:+919812398123",
            "tel:+91-98123-98123",
        ] {
            assert_eq!(key_in(typed, None).unwrap(), full, "{typed}");
        }
        let cc = calling_code(None, "Asia/Kolkata");
        for typed in ["98123 98123", "09812398123", "(0) 98123 98123"] {
            assert_eq!(key_in(typed, cc).unwrap(), full, "{typed}");
            assert!(key_in(typed, None).is_err(), "{typed} alone could be anyone's");
        }
        assert_eq!(calling_code(Some("gb"), "Asia/Kolkata"), Some("44"));
    }

    proptest! {
        /// Reading never panics, and reading what we wrote changes nothing.
        #[test]
        fn reading_is_total_and_stable(raw in "\\PC{0,60}", ch in prop::option::of(prop::sample::select(vec!["gmail", "whatsapp", "telegram", "sms"]))) {
            if let Ok(a) = Address::parse(&raw, ch) {
                let again = Address::parse(&a.text(), ch).unwrap();
                prop_assert_eq!(&again, &a);
                prop_assert_eq!(again.key(), a.key());
            }
        }
        #[test]
        fn decoration_never_changes_who_it_is(local in "[a-z][a-z0-9]{0,12}", host in "[a-z][a-z0-9]{0,10}", tag in "[a-z0-9]{1,8}", upper in any::<bool>(), pad in "[ \\t]{0,3}", hide in 0usize..8) {
            let plain = format!("{local}@{host}.example");
            let mut s = format!("{local}+{tag}@{host}.example");
            if upper { s = s.to_uppercase(); }
            s.insert(hide.min(s.len()), '\u{200b}');
            let s = format!("{pad}Some One <{s}>{pad}");
            prop_assert_eq!(key(&s), key(&plain));
        }
        /// Written differently, it is the same number, or refused in the same way.
        #[test]
        fn phone_punctuation_never_changes_the_number(n in "[1-9][0-9]{8,13}", sep in prop::sample::select(vec![" ", "-", ".", "\u{a0}", ""]), at in 1usize..8, zeros in any::<bool>()) {
            let read = |s: &str| Address::parse(s, None).map(|a| a.text()).ok();
            let (a, b) = n.split_at(at);
            let lead = if zeros { "00" } else { "+" };
            prop_assert_eq!(read(&format!("{lead}{a}{sep}{b}")), read(&format!("+{n}")));
        }
        /// The key of a key is itself, so stored keys can be compared with fresh ones.
        #[test]
        fn keys_are_fixed_points(local in "[a-z0-9.+]{1,20}", host in prop::sample::select(vec!["gmail.com", "googlemail.com", "x.example"]), n in "[1-9][0-9]{7,13}") {
            if let Ok(a) = Address::parse(&format!("{local}@{host}"), None)
                && let Ok(k) = Address::parse(&a.key(), None) {
                prop_assert_eq!(k.key(), a.key());
            }
            if let Ok(p) = Address::parse(&format!("+{n}"), None) {
                let k = p.key();
                prop_assert_eq!(Address::parse(&k, None).unwrap().key().len(), k.len());
            }
        }
    }
}
