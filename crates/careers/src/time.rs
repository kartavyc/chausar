//! Calendar rules: posting windows, working days and the hours the owner is expected to answer in.

use chausar_kernel::{DAY, HOUR, Ms};
use chrono::{DateTime, Datelike, Days, Months, NaiveDate, NaiveDateTime, TimeZone, Timelike, Utc, Weekday};
use serde_json::Value;

pub const HOT: Ms = 72 * HOUR;
pub const WARM: Ms = 14 * DAY;

fn utc(at: Ms) -> DateTime<Utc> {
    Utc.timestamp_millis_opt(at).single().unwrap_or_default()
}
fn tz(name: &str) -> chrono_tz::Tz {
    name.parse().unwrap_or(chrono_tz::Asia::Kolkata)
}
pub fn local(at: Ms, zone: &str) -> DateTime<chrono_tz::Tz> {
    utc(at).with_timezone(&tz(zone))
}
pub fn day(at: Ms, zone: &str) -> String {
    local(at, zone).format("%Y-%m-%d").to_string()
}
/// Such as `2026-W51`.
pub fn week(at: Ms, zone: &str) -> String {
    let w = local(at, zone).iso_week();
    format!("{}-W{:02}", w.year(), w.week())
}
/// Monday 00:00 and the next Monday 00:00 of the week containing `at`.
pub fn week_bounds(at: Ms, zone: &str) -> (Ms, Ms) {
    let l = local(at, zone);
    let monday = l.date_naive() - Days::new(u64::from(l.weekday().num_days_from_monday()));
    (start_of(monday, zone), start_of(monday + Days::new(7), zone))
}
fn start_of(d: NaiveDate, zone: &str) -> Ms {
    at_hour(d, 0, zone)
}
fn at_hour(d: NaiveDate, hour: u32, zone: &str) -> Ms {
    at_time(d, hour, 0, zone)
}
fn at_time(d: NaiveDate, hour: u32, minute: u32, zone: &str) -> Ms {
    let naive = d.and_hms_opt(hour, minute, 0).unwrap_or_default();
    tz(zone)
        .from_local_datetime(&naive)
        .earliest()
        .map_or_else(|| naive.and_utc().timestamp_millis(), |t| t.timestamp_millis())
}
/// Words for a person: `Tue 6 Jan 2026, 15:30`.
pub fn say(at: Ms, zone: &str) -> String {
    local(at, zone).format("%a %-d %b %Y, %H:%M").to_string()
}
/// Use the zone that actually produced the date, including its offset on the day of the interview.
pub(crate) fn appointment(at: Ms, zone: &str, hi: bool) -> String {
    let local = local(at, zone);
    let when = if hi {
        let months =
            ["जनवरी", "फ़रवरी", "मार्च", "अप्रैल", "मई", "जून", "जुलाई", "अगस्त", "सितंबर", "अक्टूबर", "नवंबर", "दिसंबर"];
        let days = ["सोमवार", "मंगलवार", "बुधवार", "गुरुवार", "शुक्रवार", "शनिवार", "रविवार"];
        let day = days[local.weekday().num_days_from_monday() as usize];
        let month = months[local.month0() as usize];
        format!("{day}, {} {month} {}, {}", local.day(), local.year(), local.format("%H:%M"))
    } else {
        say(at, zone)
    };
    format!("{when} {} ({} · UTC{})", local.format("%Z"), local.timezone(), local.format("%:z"))
}
pub fn iso(at: Ms) -> String {
    utc(at).format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// Any timestamp a job board or the old databases use: ISO with or without zone, a plain date,
/// `2026-12-15 10:26:39 UTC`, or seconds or milliseconds since 1970.
pub fn parse(v: &Value) -> Option<Ms> {
    match v {
        Value::Number(n) => {
            let n = n.as_i64()?;
            Some(if n > 100_000_000_000 { n } else { n.checked_mul(1000)? })
        }
        Value::String(s) => parse_text(s),
        _ => None,
    }
}
pub fn parse_text(s: &str) -> Option<Ms> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if s.len() >= 9 && s.bytes().all(|b| b.is_ascii_digit()) {
        return parse(&Value::from(s.parse::<i64>().ok()?));
    }
    if let Ok(d) =
        DateTime::parse_from_rfc3339(s).or_else(|_| DateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f%z"))
    {
        return Some(d.timestamp_millis());
    }
    let bare = s.trim_end_matches(" UTC").trim_end_matches('Z');
    for f in ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%dT%H:%M"] {
        if let Ok(d) = NaiveDateTime::parse_from_str(bare, f) {
            return Some(d.and_utc().timestamp_millis());
        }
    }
    NaiveDate::parse_from_str(bare, "%Y-%m-%d")
        .ok()
        .map(|d| d.and_hms_opt(0, 0, 0).unwrap_or_default().and_utc().timestamp_millis())
}

/// The oldest posting date still shown: one calendar month back, from midnight UTC.
pub fn posting_cutoff(now: Ms) -> Ms {
    let d = utc(now).date_naive();
    let back = d.checked_sub_months(Months::new(1)).unwrap_or(d);
    back.and_hms_opt(0, 0, 0).unwrap_or_default().and_utc().timestamp_millis()
}
pub fn heat(posted: Ms, now: Ms) -> &'static str {
    match now - posted {
        a if a < HOT => "hot",
        a if a < WARM => "warm",
        _ => "cold",
    }
}
/// How long a role seen outside an employer's own feed may go before its page is checked again.
pub fn recheck_every(heat: &str) -> Ms {
    match heat {
        "hot" => 2 * HOUR,
        "warm" => DAY,
        _ => 7 * DAY,
    }
}

/// Monday to Friday days after `from`, up to and including the day of `to`.
pub fn working_days(from: Ms, to: Ms, zone: &str) -> u32 {
    let (mut d, end) = (local(from, zone).date_naive(), local(to, zone).date_naive());
    let mut n = 0;
    while d < end {
        d = d + Days::new(1);
        n += u32::from(!matches!(d.weekday(), Weekday::Sat | Weekday::Sun));
    }
    n
}

/// Midnight where they are, at the start of the day `at` is in.
pub fn day_start(at: Ms, zone: &str) -> Ms {
    start_of(local(at, zone).date_naive(), zone)
}
/// The first and last minute of the day in which somebody may be written to without having asked.
const MORNING: (u32, u32) = (8, 30);
const NIGHT: u32 = 22;
pub fn quiet(at: Ms, zone: &str) -> bool {
    let t = local(at, zone);
    (t.hour(), t.minute()) < MORNING || t.hour() >= NIGHT
}
/// When a message nobody is waiting for may go: between 08:30 and 22:00 where they are, and on the
/// next day when this one already had its message.
pub fn may_write_at(now: Ms, zone: &str, spent: bool) -> Ms {
    let t = local(now, zone);
    let morning = |d| at_time(d, MORNING.0, MORNING.1, zone);
    if spent || t.hour() >= NIGHT {
        morning(t.date_naive() + Days::new(1))
    } else if quiet(now, zone) {
        morning(t.date_naive())
    } else {
        now
    }
}

/// When the owner should have answered: four hours inside 08:00 to 22:00, otherwise 10:00 on the
/// next morning.
pub fn answer_by(created: Ms, zone: &str) -> Ms {
    let t = local(created, zone);
    if t.hour() < 8 {
        return at_hour(t.date_naive(), 10, zone);
    }
    let due = local(created + 4 * HOUR, zone);
    if t.hour() >= 22 || due.hour() >= 22 || due.date_naive() != t.date_naive() {
        return at_hour(t.date_naive() + Days::new(1), 10, zone);
    }
    created + 4 * HOUR
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const IST: &str = "Asia/Kolkata";
    fn at(s: &str) -> Ms {
        parse_text(s).unwrap()
    }

    #[test]
    fn dates_from_every_board() {
        let want = at("2026-12-15T10:26:39Z");
        for v in [
            json!("2026-12-15T10:26:39+00:00"),
            json!("2026-12-15 10:26:39 UTC"),
            json!("2026-12-15T15:56:39+05:30"),
            json!("2026-12-15T10:26:39.000+0000"),
            json!(want),
            json!(want / 1000),
        ] {
            assert_eq!(parse(&v), Some(want), "{v}");
        }
        assert_eq!(parse(&json!("2026-12-15")), Some(at("2026-12-15T00:00:00Z")));
        assert_eq!(parse(&json!("yesterday")), None);
    }
    #[test]
    fn the_window_is_a_calendar_month() {
        assert_eq!(iso(posting_cutoff(at("2026-12-16T05:00:00Z"))), "2026-11-16T00:00:00Z");
        assert_eq!(iso(posting_cutoff(at("2026-03-31T05:00:00Z"))), "2026-02-28T00:00:00Z");
    }
    #[test]
    fn working_days_skip_weekends() {
        // Monday to Friday of one week.
        assert_eq!(working_days(at("2026-12-14T05:00:00Z"), at("2026-12-18T05:00:00Z"), IST), 4);
        assert_eq!(working_days(at("2026-12-18T05:00:00Z"), at("2026-12-21T05:00:00Z"), IST), 1);
    }
    #[test]
    fn owners_answer_in_daytime() {
        assert_eq!(answer_by(at("2026-12-14T05:00:00Z"), IST), at("2026-12-14T09:00:00Z"));
        assert_eq!(
            answer_by(at("2026-12-14T14:00:00Z"), IST),
            at("2026-12-15T04:30:00Z"),
            "19:30 rolls over"
        );
        assert_eq!(
            answer_by(at("2026-12-14T01:00:00Z"), IST),
            at("2026-12-14T04:30:00Z"),
            "06:30 waits for 10:00"
        );
    }
    #[test]
    fn nobody_is_written_to_at_night_or_twice_a_day() {
        let next = |s: &str, spent| iso(may_write_at(at(s), IST, spent));
        assert_eq!(next("2026-12-14T17:40:00Z", false), "2026-12-15T03:00:00Z", "23:10 waits for 08:30");
        assert_eq!(next("2026-12-14T00:40:00Z", false), "2026-12-14T03:00:00Z", "06:10 waits for 08:30");
        assert_eq!(next("2026-12-14T02:45:00Z", false), "2026-12-14T03:00:00Z", "08:15 waits for 08:30");
        assert_eq!(next("2026-12-14T03:00:00Z", false), "2026-12-14T03:00:00Z", "08:30 goes");
        assert_eq!(next("2026-12-14T16:29:00Z", false), "2026-12-14T16:29:00Z", "21:59 goes");
        assert_eq!(next("2026-12-14T06:00:00Z", true), "2026-12-15T03:00:00Z", "the day had its message");
        assert_eq!(iso(day_start(at("2026-12-14T20:00:00Z"), IST)), "2026-12-14T18:30:00Z");
    }
    #[test]
    fn weeks() {
        let (a, b) = week_bounds(at("2026-12-16T05:00:00Z"), IST);
        assert_eq!((iso(a).as_str(), b - a), ("2026-12-13T18:30:00Z", 7 * DAY));
        assert_eq!(week(at("2026-12-16T05:00:00Z"), IST), "2026-W51");
    }
}
