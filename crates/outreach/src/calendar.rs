//! Days, working days and quiet hours in someone's own timezone, across clock changes.

use crate::settings::{Settings, minute_of_day};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Error, MINUTE, Ms, Result, base};
use chrono::{
    DateTime, Datelike, Days, LocalResult, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike,
};
use chrono_tz::Tz;

pub fn zone(c: &Connection, ws: &str, name: Option<&str>) -> Result<Tz> {
    if let Some(n) = name.filter(|n| !n.trim().is_empty()) {
        return n.trim().parse().map_err(|_| {
            Error::invalid(format!("\"{n}\" is not a timezone.")).recovery("Use a name like Europe/London.")
        });
    }
    let ws = base::workspace(c, ws)?;
    ws.timezone.parse().map_err(|_| Error::internal(format!("workspace timezone {}", ws.timezone)))
}

pub fn local(t: Ms, tz: Tz) -> DateTime<Tz> {
    DateTime::from_timestamp_millis(t).unwrap_or_default().with_timezone(&tz)
}
/// The moment a wall clock shows this. When clocks go forward the hour may not exist: take the
/// first moment after it. When they go back it happens twice: take the first.
pub fn instant(at: NaiveDateTime, tz: Tz) -> Ms {
    let mut at = at;
    for _ in 0..48 {
        match tz.from_local_datetime(&at) {
            LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => return t.timestamp_millis(),
            LocalResult::None => at += chrono::Duration::minutes(15),
        }
    }
    at.and_utc().timestamp_millis()
}
fn midnight(d: NaiveDate, tz: Tz) -> Ms {
    instant(d.and_time(NaiveTime::MIN), tz)
}
pub fn day_start(now: Ms, tz: Tz) -> Ms {
    midnight(local(now, tz).date_naive(), tz)
}
pub fn next_midnight(now: Ms, tz: Tz) -> Ms {
    midnight(local(now, tz).date_naive() + Days::new(1), tz)
}

pub fn is_working(d: NaiveDate, s: &Settings) -> bool {
    s.working_days.contains(&(d.weekday().number_from_monday() as u8))
        && !s.holidays.iter().any(|h| h.parse() == Ok(d))
}
/// The first working day on or after `d`. Gives up after a year of days off.
fn working_on_or_after(mut d: NaiveDate, s: &Settings) -> NaiveDate {
    for _ in 0..370 {
        if is_working(d, s) {
            return d;
        }
        d = d + Days::new(1);
    }
    d
}

/// When a step is due: so many days, or working days, after the last message, at the same time of
/// day on the recipient's clock.
pub fn due(after: Ms, days: Option<u32>, working_days: Option<u32>, tz: Tz, s: &Settings) -> Ms {
    let from = local(after, tz);
    let mut d = from.date_naive();
    if let Some(n) = working_days {
        for _ in 0..n {
            d = working_on_or_after(d + Days::new(1), s);
        }
    } else {
        d = d + Days::new(days.unwrap_or(0).into());
    }
    if d == from.date_naive() {
        return after;
    }
    if s.skip_days_off {
        d = working_on_or_after(d, s);
    }
    instant(d.and_time(from.time()), tz)
}

/// When the quiet hours we are in end, if we are in them.
pub fn quiet_until(now: Ms, tz: Tz, s: &Settings) -> Option<Ms> {
    let (from, to) = (minute_of_day(&s.quiet_from)?, minute_of_day(&s.quiet_to)?);
    let t = local(now, tz);
    let m = t.hour() * 60 + t.minute();
    let quiet = if from <= to { (from..to).contains(&m) } else { m >= from || m < to };
    if !quiet {
        return None;
    }
    let day = if m >= to { t.date_naive() + Days::new(1) } else { t.date_naive() };
    let end = instant(day.and_hms_opt(to / 60, to % 60, 0)?, tz);
    Some(if end > now { end } else { now + MINUTE })
}

/// How long after its moment a message for a set time may still go.
pub const GRACE: Ms = 30 * MINUTE;
const NO_EARLIER: &str = "Its time fell in quiet hours and there was no earlier moment to send it.";

/// The last minute before the quiet hours that `t` is in began, if it is in them.
pub fn quiet_start_before(t: Ms, tz: Tz, s: &Settings) -> Option<Ms> {
    let (from, to) = (minute_of_day(&s.quiet_from)?, minute_of_day(&s.quiet_to)?);
    let l = local(t, tz);
    let m = l.hour() * 60 + l.minute();
    let quiet = if from <= to { (from..to).contains(&m) } else { m >= from || m < to };
    if !quiet {
        return None;
    }
    let day = if from > to && m < to { l.date_naive() - Days::new(1) } else { l.date_naive() };
    Some(instant(day.and_hms_opt(from / 60, from % 60, 0)?, tz) - MINUTE)
}

/// The moment of a message timed to the hour (`after_hours` of the one before, or an exact `at`), or
/// why it is left out. A moment in quiet hours moves earlier, never later; one that has passed is
/// left out, not sent late; so is one that cannot move earlier without coming before the thing was
/// arranged (`arranged`), before the message before it (`from`), or within an hour of the last message
/// to the same person (`last`). `None`: not timed to the hour.
pub fn timed(
    st: &crate::sequence::store::Step,
    from: Ms,
    now: Ms,
    arranged: Ms,
    last: Option<Ms>,
    tz: Tz,
    s: &Settings,
) -> Option<std::result::Result<Ms, String>> {
    let raw = match (st.at, st.after_hours) {
        (Some(at), _) => at,
        (None, Some(h)) => from + i64::from(h) * chausar_kernel::HOUR,
        _ => return None,
    };
    let (when, moved) = match quiet_start_before(raw, tz, s) {
        Some(e) => (e, true),
        None => (raw, false),
    };
    let near = last.is_some_and(|l| when < l + chausar_kernel::HOUR);
    if moved && (when < arranged || when < from || near) {
        return Some(Err(NO_EARLIER.into()));
    }
    // Whatever the plan says, never less than an hour after the last message to the same person.
    if near {
        return Some(Err(
            "It would go less than an hour after the last message to them, so it was not sent.".into(),
        ));
    }
    if now > when + GRACE {
        let at = |t: Ms| local(t, tz).format("%H:%M").to_string();
        return Some(Err(format!(
            "It was due at {} and it is now {}; a message for a set time is not sent late.",
            at(when),
            at(now)
        )));
    }
    Some(Ok(when))
}

/// When a message timed to the hour goes, in words, for whoever approves it.
pub fn timed_words(st: &crate::sequence::store::Step, q: &(String, String, Tz)) -> Option<String> {
    let (from, to, tz) = q;
    let rule = match (st.at, st.after_hours) {
        (Some(at), _) => format!("at {}", local(at, *tz).format("%a %-d %b %H:%M")),
        (None, Some(h)) => format!("{h} hour{} after the one before", if h == 1 { "" } else { "s" }),
        _ => return None,
    };
    let lead = st.timing.as_deref().map(|t| format!("{t}, ")).unwrap_or_default();
    Some(format!(
        "{lead}{rule}; if that is between {from} and {to} it goes earlier, before {from}; if the time has passed it is left out"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str, tz: Tz) -> Ms {
        instant(NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap(), tz)
    }
    fn show(t: Ms, tz: Tz) -> String {
        local(t, tz).format("%a %Y-%m-%d %H:%M %z").to_string()
    }
    const LONDON: Tz = chrono_tz::Europe::London;
    const NEW_YORK: Tz = chrono_tz::America::New_York;

    #[test]
    fn working_days_skip_weekends_and_days_off() {
        let mut s = Settings::default();
        let friday = at("2026-01-09 10:30", LONDON);
        assert_eq!(show(due(friday, None, Some(1), LONDON, &s), LONDON), "Mon 2026-01-12 10:30 +0000");
        assert_eq!(show(due(friday, None, Some(5), LONDON, &s), LONDON), "Fri 2026-01-16 10:30 +0000");
        assert_eq!(
            show(due(friday, Some(1), None, LONDON, &s), LONDON),
            "Mon 2026-01-12 10:30 +0000",
            "a day off moves on"
        );
        s.skip_days_off = false;
        assert_eq!(show(due(friday, Some(1), None, LONDON, &s), LONDON), "Sat 2026-01-10 10:30 +0000");
        s.holidays = vec!["2026-01-12".into()];
        assert_eq!(show(due(friday, None, Some(1), LONDON, &s), LONDON), "Tue 2026-01-13 10:30 +0000");
        s.working_days = vec![7, 1, 2, 3, 4];
        let thursday = at("2026-01-08 09:00", LONDON);
        assert_eq!(
            show(due(thursday, None, Some(1), LONDON, &s), LONDON),
            "Sun 2026-01-11 09:00 +0000",
            "a Sunday to Thursday week"
        );
    }

    #[test]
    fn the_clock_time_stays_when_clocks_change() {
        let s = Settings::default();
        let before = at("2026-03-27 09:00", LONDON);
        let after = due(before, None, Some(1), LONDON, &s);
        assert_eq!(show(after, LONDON), "Mon 2026-03-30 09:00 +0100");
        assert_eq!(after - before, 71 * 3_600_000, "one hour less than three days");
        let any = Settings { skip_days_off: false, ..Settings::default() };
        let gap = due(at("2026-03-07 02:30", NEW_YORK), Some(1), None, NEW_YORK, &any);
        assert_eq!(show(gap, NEW_YORK), "Sun 2026-03-08 03:00 -0400", "02:30 does not exist that day");
        let twice = due(at("2026-10-31 01:30", NEW_YORK), Some(1), None, NEW_YORK, &any);
        assert_eq!(show(twice, NEW_YORK), "Sun 2026-11-01 01:30 -0400", "the first of the two");
    }

    #[test]
    fn quiet_hours_cross_midnight() {
        let s = Settings::default();
        let end = |t: &str| quiet_until(at(t, LONDON), LONDON, &s).map(|t| show(t, LONDON));
        assert_eq!(end("2026-01-09 23:15").unwrap(), "Sat 2026-01-10 08:00 +0000");
        assert_eq!(end("2026-01-09 07:59").unwrap(), "Fri 2026-01-09 08:00 +0000");
        assert_eq!(end("2026-01-09 08:00"), None);
        assert_eq!(end("2026-01-09 21:59"), None);
        assert_eq!(end("2026-03-29 00:30").unwrap(), "Sun 2026-03-29 08:00 +0100");
        let none = Settings { quiet_from: "00:00".into(), quiet_to: "00:00".into(), ..Settings::default() };
        assert_eq!(
            quiet_until(at("2026-01-09 03:00", LONDON), LONDON, &none),
            None,
            "the same time twice turns it off"
        );
    }
}
