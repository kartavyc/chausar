//! Deterministic messaging rules: opt-out words, quiet hours, the WhatsApp service window, and
//! whether a group message is addressed to us.

use chausar_kernel::{HOUR, MINUTE, Ms};
use chrono::{TimeZone, Timelike};

/// Whole-message words that mean "stop contacting me". Matched after trimming and lowercasing.
const STOP_WORDS: &[&str] = &[
    "stop",
    "stopall",
    "stop all",
    "unsubscribe",
    "cancel",
    "end",
    "quit",
    "optout",
    "opt out",
    "opt-out",
    "remove",
    "remove me",
    "no more",
    "रुकें",
    "रोकें",
    "बंद",
    "बंद करो",
    "बंद करें",
];
/// Phrases that mean the same anywhere near the start of a longer message.
const STOP_PHRASES: &[&str] = &[
    "unsubscribe",
    "remove me from",
    "do not contact",
    "don't contact",
    "dont contact",
    "stop messaging",
    "stop emailing",
    "stop sending",
    "stop texting",
    "take me off",
    "opt me out",
];

/// Whether a message asks us to stop. Short exact words count anywhere they stand alone; longer
/// phrases count in the first 400 characters (the Switchkar rule).
/// The sender's own words: quoted lines and everything from an "On ... wrote:" line or a forwarded
/// or original-message marker onwards are dropped, so our own footer quoted back never counts.
pub fn own_words(text: &str) -> String {
    let mut out = Vec::new();
    for line in text.lines() {
        let l = line.trim();
        let low = l.to_lowercase();
        let quote_head = (low.starts_with("on ") && low.ends_with("wrote:"))
            || low.starts_with("-----original message")
            || low.starts_with("---------- forwarded message")
            || (low.starts_with("from:") && !out.is_empty());
        if quote_head {
            break;
        }
        if l.starts_with('>') {
            continue;
        }
        out.push(line);
    }
    out.join("\n")
}

pub fn is_opt_out(text: &str) -> bool {
    let t = own_words(text).trim().to_lowercase();
    // Stripping non-alphanumeric characters also removes Hindi vowel and nasal marks.
    if STOP_WORDS.contains(&t.trim_matches(|c: char| c.is_ascii_punctuation() || c == '।').trim()) {
        return true;
    }
    let bare: String =
        t.chars().filter(|c| c.is_alphanumeric() || c.is_whitespace() || *c == '-' || *c == '\'').collect();
    let bare = bare.split_whitespace().collect::<Vec<_>>().join(" ");
    if STOP_WORDS.contains(&bare.as_str()) {
        return true;
    }
    let head: String = t.chars().take(400).collect();
    STOP_PHRASES.iter().any(|p| head.contains(p))
}

/// Quiet hours as local hours `[from, to)`, wrapping midnight when `from > to`.
#[derive(Debug, Clone, Copy)]
pub struct Quiet {
    pub from: u32,
    pub to: u32,
}
impl Quiet {
    pub fn contains(&self, tz: &str, at: Ms) -> bool {
        let h = local(tz, at).hour();
        if self.from == self.to {
            return false;
        }
        if self.from < self.to { (self.from..self.to).contains(&h) } else { h >= self.from || h < self.to }
    }
    /// The first moment at or after `at` outside quiet hours.
    pub fn next_open(&self, tz: &str, at: Ms) -> Ms {
        let mut t = at;
        // Step forward to the top of each hour; at most a day.
        for _ in 0..25 {
            if !self.contains(tz, t) {
                return t;
            }
            let l = local(tz, t);
            let into = (l.minute() as i64) * MINUTE + (l.second() as i64) * 1000 + (t.rem_euclid(1000));
            t = t - into + HOUR;
        }
        at
    }
}

fn local(tz: &str, at: Ms) -> chrono::DateTime<chrono_tz::Tz> {
    let tz: chrono_tz::Tz = tz.parse().unwrap_or(chrono_tz::Asia::Kolkata);
    tz.timestamp_millis_opt(at).single().unwrap_or_else(|| tz.timestamp_millis_opt(0).unwrap())
}

/// WhatsApp lets businesses send free text only within 24 hours of the person's last message.
pub fn in_service_window(last_inbound: Option<Ms>, now: Ms) -> bool {
    last_inbound.is_some_and(|t| now - t < 24 * HOUR)
}

/// Channels with a service window.
pub fn has_service_window(channel: &str) -> bool {
    channel == "whatsapp"
}

/// Whether a group message should reach agents.
pub fn addressed(group: bool, mentioned: bool, mode: &str) -> bool {
    match mode {
        "off" => !group,
        "all" => true,
        _ => !group || mentioned,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_words() {
        for t in [
            "STOP",
            " stop. ",
            "Unsubscribe",
            "please remove me from your list",
            "Opt out",
            "बंद करो",
            "बंद करें।",
        ] {
            assert!(is_opt_out(t), "{t}");
        }
        for t in ["Don't stop now, this is great", "The meeting will end at 5", "cancel my order 123 please"]
        {
            assert!(!is_opt_out(t), "{t}");
        }
    }

    #[test]
    fn quiet_hours_wrap_midnight() {
        let q = Quiet { from: 22, to: 8 };
        // 2026-01-05 10:00 Kolkata.
        let ten = chausar_kernel::testkit::START;
        assert!(!q.contains("Asia/Kolkata", ten));
        let eleven_pm = ten + 13 * HOUR;
        assert!(q.contains("Asia/Kolkata", eleven_pm));
        let open = q.next_open("Asia/Kolkata", eleven_pm);
        assert_eq!(open, ten + 22 * HOUR, "opens at 08:00 next day");
    }
}

#[cfg(test)]
mod quoted {
    use super::*;

    #[test]
    fn a_quoted_footer_is_not_an_opt_out() {
        let reply = "Yes please, call me Friday.\n\nOn Mon, 5 Jan 2026, Desk wrote:\n> Our offer.\n> Reply stop to unsubscribe.";
        assert!(!is_opt_out(reply));
        assert!(!is_opt_out("Sounds good\n> reply STOP to unsubscribe"));
        assert!(is_opt_out("STOP"));
        assert!(is_opt_out("Please unsubscribe me.\n\nOn Mon, Desk wrote:\n> hello"));
    }
}
