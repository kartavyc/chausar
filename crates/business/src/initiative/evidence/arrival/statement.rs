//! Deliberately small grammar. Require an explicit day, one clock time,
//! first-person wording and a named place. No geocoding or travel estimates.
use crate::util::Place;
use chausar_kernel::Ms;
use chrono::{Datelike, Days, NaiveDate, NaiveTime, TimeZone, Weekday};

pub(super) enum Statement {
    Known(Plan),
    Unclear,
    Other,
}

pub(super) struct Plan {
    pub meeting: bool,
    pub place: String,
    pub at: Ms,
    pub correction: bool,
    who: String,
}

impl Plan {
    pub fn same_as(&self, other: &Self) -> bool {
        self.place == other.place && self.at == other.at && self.who == other.who
    }
}

pub(super) fn read(text: &str, place: &Place, created: Ms) -> Statement {
    let normalized = text.trim().trim_end_matches(['.', '।']).to_lowercase().replace('’', "'");
    let mut words: Vec<_> = normalized.split_whitespace().collect();
    let correction = words.first().is_some_and(|w| {
        matches!(w.trim_end_matches(['.', ',', ':']), "correction" | "actually" | "update" | "सुधार")
    });
    if correction {
        words.remove(0);
    }
    if let Some(plan) = parse(&mut words, place, created, correction) {
        return Statement::Known(plan);
    }
    // Don't keep an old suggestion through a change we can't interpret.
    if correction
        || normalized.chars().any(|c| c.is_numeric())
        || [
            "cancel",
            "change",
            "move",
            "instead",
            "delay",
            "earlier",
            "later",
            "reschedul",
            "different",
            "wrong",
            "postpone",
            "forget",
            "ignore",
            "can't",
            "won't",
            "not ",
            "arriv",
            "reach",
            "meet",
            "train",
            "flight",
            "tomorrow",
            "today",
            "called off",
            "it's off",
            "scratch that",
            "never mind",
            "no longer",
            "make it",
            "प्लान",
            "रद्द",
            "बदल",
            "नहीं",
            "मीटिंग",
            "पहुँच",
        ]
        .iter()
        .any(|w| normalized.contains(w))
    {
        Statement::Unclear
    } else {
        Statement::Other
    }
}

fn day(word: &str, base: NaiveDate) -> Option<NaiveDate> {
    match word {
        "today" | "आज" => Some(base),
        "tomorrow" | "कल" => base.succ_opt(),
        _ if word.len() == 10 && word.as_bytes()[4] == b'-' => {
            NaiveDate::parse_from_str(word, "%Y-%m-%d").ok()
        }
        _ => {
            let weekday: Weekday = word.parse().ok()?;
            base.checked_add_days(Days::new(weekday.days_since(base.weekday()).into()))
        }
    }
}

fn clock(token: &str, meridiem: Option<&str>) -> Option<NaiveTime> {
    let (digits, suffix) = if let Some(hour) = token.strip_suffix("am") {
        (hour, Some("am"))
    } else if let Some(hour) = token.strip_suffix("pm") {
        (hour, Some("pm"))
    } else {
        (token, meridiem)
    };
    if token != digits && meridiem.is_some() {
        return None;
    }
    let (hour, minute) = match digits.split_once(':') {
        Some((h, m)) if m.len() == 2 => (h, m),
        None if suffix.is_some() => (digits, "00"),
        _ => return None,
    };
    if hour.len() > 2 || !hour.bytes().chain(minute.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut h: u32 = hour.parse().ok()?;
    if let Some(s) = suffix {
        if !(1..=12).contains(&h) {
            return None;
        }
        h = h % 12 + if s == "pm" { 12 } else { 0 };
    }
    NaiveTime::from_hms_opt(h, minute.parse().ok()?, 0)
}

fn parse(words: &mut Vec<&str>, zone: &Place, created: Ms, correction: bool) -> Option<Plan> {
    // Dates refer to the message's local day, never the day Home reopened.
    let base = zone.day(created);
    let (i, date) =
        words.iter().enumerate().find_map(|(i, w)| day(w.trim_end_matches(','), base).map(|d| (i, d)))?;
    if date < base || date > base + Days::new(6) {
        return None;
    }
    let on = i > 0 && words[i - 1] == "on";
    words.drain(i - usize::from(on)..=i);
    if words.iter().any(|w| day(w, base).is_some()) {
        return None;
    }
    let i = words.iter().position(|w| w.starts_with(|c: char| c.is_ascii_digit()))?;
    let suffix = words.get(i + 1).copied().filter(|w| matches!(*w, "am" | "pm"));
    let time = clock(words[i], suffix)?;
    let at = zone.tz.from_local_datetime(&date.and_time(time)).single()?.timestamp_millis();
    let hindi = words.get(i + 1) == Some(&"बजे");
    if hindi {
        words.drain(i..=i + 1);
    } else {
        if i == 0 || words[i - 1] != "at" {
            return None;
        }
        words.drain(i - 1..=i + usize::from(suffix.is_some()));
    }
    let (meeting, who, name) = if hindi {
        match words.as_slice() {
            ["मेरी", "मीटिंग", name @ .., "में" | "पर", "है"] => {
                (true, "", name)
            }
            ["मैं", name @ .., "में" | "पर", "पहुँचूँगा" | "पहुँचूँगी"] => {
                (false, "", name)
            }
            _ => return None,
        }
    } else {
        english(words)?
    };
    if name.is_empty() || name.len() > 5 || !name.iter().all(|w| label(w)) {
        return None;
    }
    let place = name.join(" ");
    if matches!(place.as_str(), "station" | "airport" | "office" | "home" | "here" | "there" | "वहाँ" | "यहाँ")
    {
        return None;
    }
    Some(Plan { meeting, place, at, correction, who: who.to_owned() })
}

fn label(word: &str) -> bool {
    word.chars().next().is_some_and(char::is_alphabetic)
        && word.chars().all(|c| c.is_alphabetic() || matches!(c, '-' | '\u{0900}'..='\u{0963}'))
        && !matches!(
            word,
            "at" | "in"
                | "on"
                | "or"
                | "and"
                | "not"
                | "if"
                | "maybe"
                | "around"
                | "by"
                | "before"
                | "after"
                | "about"
                | "instead"
                | "now"
                | "cancelled"
                | "canceled"
                | "next"
                | "yesterday"
                | "utc"
                | "ist"
                | "est"
                | "pst"
                | "gmt"
                | "नहीं"
        )
}

fn english<'a>(words: &'a [&'a str]) -> Option<(bool, &'a str, &'a [&'a str])> {
    let name = match words {
        ["i", "have", "a", "meeting", rest @ ..] | ["my", "meeting", rest @ ..] => {
            return match rest {
                ["at" | "in", place @ ..] => Some((true, "", place)),
                ["with", who, "at" | "in", place @ ..] if label(who) => Some((true, who, place)),
                _ => None,
            };
        }
        ["i", "agreed", "to", "meet", rest @ ..]
        | ["i", "will", "meet", rest @ ..]
        | ["i", "am", "meeting", rest @ ..]
        | ["i'll", "meet", rest @ ..]
        | ["i'm", "meeting", rest @ ..]
        | ["i", "meet", rest @ ..] => {
            return match rest {
                [who, "at" | "in", place @ ..] | ["with", who, "at" | "in", place @ ..] if label(who) => {
                    Some((true, who, place))
                }
                _ => None,
            };
        }
        ["i", "reach", place @ ..]
        | ["i", "will", "reach", place @ ..]
        | ["i'll", "reach", place @ ..]
        | ["my", "train" | "bus", "reaches", place @ ..] => place,
        ["i", "arrive", "at" | "in", place @ ..]
        | ["i", "will", "arrive", "at" | "in", place @ ..]
        | ["i'll", "arrive", "at" | "in", place @ ..]
        | ["i'm", "arriving", "at" | "in", place @ ..]
        | ["i", "am", "arriving", "at" | "in", place @ ..]
        | ["my", "train" | "bus" | "flight", "arrives", "at" | "in", place @ ..]
        | ["my", "flight", "lands", "at" | "in", place @ ..] => place,
        _ => return None,
    };
    Some((false, "", name))
}
