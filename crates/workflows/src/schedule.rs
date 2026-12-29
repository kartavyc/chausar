//! When something recurs. Schedules are read in the owner's time zone, so "every day at 9"
//! stays 9 on the wall when clocks change.

use chausar_kernel::{Error, HOUR, MINUTE, Ms, Result};
use chrono::{DateTime, Datelike, Days, LocalResult, NaiveDateTime, TimeZone, Timelike};
use chrono_tz::Tz;
use croner::Cron;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::str::FromStr;

/// Exactly one of `cron`, `crons`, `every` and `at`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
#[schemars(rename = "WorkflowSchedule")]
pub struct Schedule {
    /// Five fields: minute, hour, day of month, month, day of week. `0 9 * * 1-5` is 9:00 on weekdays.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cron: Option<String>,
    /// One to eight independent cron expressions (up to 256 bytes each) in the same time zone.
    /// If several match at once, the routine runs once.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crons: Option<Vec<String>>,
    /// `15m`, `2h`, `1d` or `1w`, counted from when it was switched on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub every: Option<String>,
    /// Once, at this date and time, for example `2026-03-01T09:00`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// IANA name such as Asia/Kolkata. The workspace's unless set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
}

/// A length of time as people write it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Span {
    /// Exact, in milliseconds.
    Exact(Ms),
    /// Calendar days, which are 23 or 25 hours long when clocks change.
    Days(u32),
}
pub fn span(text: &str) -> Result<Span> {
    let bad = || {
        Error::invalid(format!("\"{}\" is not a length of time.", text.trim()))
            .recovery("Write a number and a unit, such as 30m, 2h, 3d or 1w.")
    };
    let t = text.trim().to_lowercase();
    let split = t.find(|c: char| !c.is_ascii_digit()).ok_or_else(bad)?;
    let n: i64 = t[..split].parse().map_err(|_| bad())?;
    if n <= 0 || n > 100_000 {
        return Err(bad());
    }
    Ok(match t[split..].trim() {
        "s" | "sec" | "secs" | "second" | "seconds" => Span::Exact(n * 1000),
        "m" | "min" | "mins" | "minute" | "minutes" => Span::Exact(n * MINUTE),
        "h" | "hr" | "hrs" | "hour" | "hours" => Span::Exact(n * HOUR),
        "d" | "day" | "days" => Span::Days(n as u32),
        "w" | "week" | "weeks" => Span::Days(n as u32 * 7),
        _ => return Err(bad()),
    })
}
/// `span` after `from`, keeping the time on the wall for days.
pub fn after(from: Ms, s: Span, tz: Tz) -> Result<Ms> {
    match s {
        Span::Exact(ms) => Ok(from + ms),
        Span::Days(d) => {
            let wall = at(from, tz)?
                .naive_local()
                .checked_add_days(Days::new(d.into()))
                .ok_or_else(|| Error::invalid("That is too far away."))?;
            Ok(resolve(wall, tz).timestamp_millis())
        }
    }
}
pub fn zone(name: &str) -> Result<Tz> {
    name.parse().map_err(|_| {
        Error::invalid(format!("\"{name}\" is not a time zone we know."))
            .recovery("Use a name like Asia/Kolkata.")
    })
}
pub fn at(t: Ms, tz: Tz) -> Result<DateTime<Tz>> {
    tz.timestamp_millis_opt(t).single().ok_or_else(|| Error::invalid("That date is out of range."))
}
/// The moment a wall clock shows `wall`. When clocks go back the first of the two is used; when
/// they go forward and skip it, the first moment after the gap.
fn resolve(wall: NaiveDateTime, tz: Tz) -> DateTime<Tz> {
    let mut w = wall;
    loop {
        match tz.from_local_datetime(&w) {
            LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => return t,
            // Gaps start and end on whole minutes in every zone in use.
            LocalResult::None => w = w.with_second(0).unwrap_or(w) + chrono::Duration::minutes(1),
        }
    }
}
/// A moment written as local time, or with an offset, or as Unix milliseconds.
pub fn moment(text: &str, tz: Tz) -> Result<Ms> {
    let t = text.trim();
    if let Ok(ms) = t.parse::<i64>() {
        return Ok(ms);
    }
    if let Ok(d) = DateTime::parse_from_rfc3339(t) {
        return Ok(d.timestamp_millis());
    }
    if let Some(wall) = wall_time(t) {
        return Ok(resolve(wall, tz).timestamp_millis());
    }
    Err(Error::invalid(format!("\"{t}\" is not a date and time."))
        .recovery("Write it like 2026-03-01T09:00."))
}

fn wall_time(text: &str) -> Option<NaiveDateTime> {
    for format in ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%d %H:%M"] {
        if let Ok(wall) = NaiveDateTime::parse_from_str(text, format) {
            return Some(wall);
        }
    }
    chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").ok().map(|day| day.and_time(chrono::NaiveTime::MIN))
}

fn same_clock(left: Tz, right: Tz) -> bool {
    // Device runtimes can report these names for the default and UTC clocks.
    let name = |zone: Tz| match zone.name() {
        "Asia/Calcutta" => "Asia/Kolkata",
        "Etc/UTC" | "Etc/GMT" | "GMT" => "UTC",
        other => other,
    };
    name(left) == name(right)
}

/// A slot already handled must not run again at the same wall time in another zone.
pub(crate) fn after_move(now: Ms, last: Option<Ms>, from: Tz, to: Tz) -> Result<Ms> {
    let Some(last) = last else { return Ok(now) };
    let same_wall = resolve(at(last, from)?.naive_local(), to).timestamp_millis();
    Ok(now.max(last).max(same_wall))
}

impl Schedule {
    pub fn zone(&self, workspace: &str) -> Result<Tz> {
        zone(self.timezone.as_deref().unwrap_or(workspace))
    }
    pub(crate) fn move_clock(&self, workspace: &str, from: Tz, to: Tz) -> Result<Option<Self>> {
        // Intervals keep their rhythm. A one-off with an offset names a fixed moment.
        if same_clock(from, to)
            || !same_clock(self.zone(workspace)?, from)
            || !(self.cron.is_some()
                || self.crons.is_some()
                || self.at.as_ref().is_some_and(|a| wall_time(a.trim()).is_some()))
        {
            return Ok(None);
        }
        Ok(Some(Self { timezone: Some(to.name().into()), ..self.clone() }))
    }
    // Keep the original field and its serialized form for existing routine hashes.
    fn cron_texts(&self) -> Result<&[String]> {
        let Some(entries) = &self.crons else {
            if self.cron.as_ref().is_some_and(|text| text.len() > 256) {
                return Err(Error::invalid("Each cron expression can be at most 256 bytes long."));
            }
            return Ok(self.cron.as_slice());
        };
        if self.cron.is_some() || self.every.is_some() || self.at.is_some() {
            return Err(Error::invalid("Use the list of recurring times on its own."));
        }
        if !(1..=8).contains(&entries.len()) {
            return Err(Error::invalid("Choose between 1 and 8 recurring times."));
        }
        if entries.iter().any(|text| text.len() > 256) {
            return Err(Error::invalid("Each cron expression can be at most 256 bytes long."));
        }
        Ok(entries)
    }
    fn cron(text: &str) -> Result<Cron> {
        let bad = |why: String| {
            Error::invalid(format!("\"{text}\" is not a schedule we can read."))
                .recovery("Use five fields, such as 0 9 * * 1-5 for 9:00 on weekdays.")
                .detail(why)
        };
        if text.split_whitespace().count() != 5 && !text.trim().starts_with('@') {
            return Err(bad("needs five fields".into()));
        }
        Cron::from_str(text.trim()).map_err(|e| bad(e.to_string()))
    }
    pub fn check(&self, workspace_tz: &str, now: Ms) -> Result<()> {
        let tz = self.zone(workspace_tz)?;
        match (self.cron_texts()?, &self.every, &self.at) {
            (entries @ [_, ..], None, None) => {
                let now = at(now, tz)?;
                for text in entries {
                    Self::cron(text)?
                        .find_next_occurrence(&now, false)
                        .map_err(|e| Error::invalid("That schedule never comes round.").detail(e))?;
                }
            }
            ([], Some(e), None) => {
                if matches!(span(e)?, Span::Exact(ms) if ms < MINUTE) {
                    return Err(Error::invalid("Once a minute is the most often it can run."));
                }
            }
            ([], None, Some(a)) => {
                let time = moment(a, tz)?;
                if time > 253_402_300_799_999 || at(time, tz).is_err() {
                    return Err(Error::invalid("That date is out of range.")
                        .recovery("Write it like 2026-03-01T09:00."));
                }
            }
            _ => return Err(Error::invalid("Choose one: at set times, every so often, or once.")),
        }
        Ok(())
    }
    /// The first time strictly after `now`. `anchor` is when it was switched on; `every` counts
    /// from there. `None` when there is nothing more to come.
    pub fn next(&self, workspace_tz: &str, anchor: Ms, now: Ms) -> Result<Option<Ms>> {
        let tz = self.zone(workspace_tz)?;
        if let Some(mut clock) = self.cron_clock(tz)? {
            return clock.next(now);
        }
        if let Some(e) = &self.every {
            return Ok(Some(match span(e)? {
                Span::Exact(step) => {
                    let gone = (now - anchor).div_euclid(step) + 1;
                    anchor + step * gone.max(1)
                }
                Span::Days(d) => {
                    // Jump close, then step: a day is not always 24 hours.
                    let wall = at(anchor, tz)?.naive_local();
                    let days = (at(now, tz)?.naive_local().num_days_from_ce() - wall.num_days_from_ce())
                        .max(0) as u32;
                    let mut n = (days / d).max(1);
                    loop {
                        let w = wall
                            .checked_add_days(Days::new(u64::from(n) * u64::from(d)))
                            .ok_or_else(|| Error::invalid("That is too far away."))?;
                        let t = resolve(w, tz).timestamp_millis();
                        if t > now {
                            break t;
                        }
                        n += 1;
                    }
                }
            }));
        }
        let Some(a) = &self.at else { return Ok(None) };
        Ok(Some(moment(a, tz)?).filter(|t| *t > now))
    }
    /// Every time in `(from, to]`, oldest first, keeping only the latest `keep`. Also says how many
    /// there were (counting stops at 10,000).
    pub fn between(
        &self,
        workspace_tz: &str,
        anchor: Ms,
        from: Ms,
        to: Ms,
        keep: usize,
    ) -> Result<(Vec<Ms>, usize)> {
        if from >= to {
            return Ok((vec![], 0));
        }
        // A long sleep must give the *latest* slot, even when counting stops.
        // Minute and hour intervals can jump straight there.
        if let Some(e) = &self.every
            && let Span::Exact(step) = span(e)?
        {
            let Some(first) = self.next(workspace_tz, anchor, from)?.filter(|&next| next <= to) else {
                return Ok((vec![], 0));
            };
            let count = ((to - first) / step + 1) as usize;
            let slots = (count.saturating_sub(keep)..count).map(|i| first + i as Ms * step).collect();
            return Ok((slots, count.min(10_000)));
        }
        let mut clock = self.cron_clock(self.zone(workspace_tz)?)?;
        let mut next = |t| match &mut clock {
            Some(c) => c.next(t),
            None => self.next(workspace_tz, anchor, t),
        };
        let (mut out, mut n, mut t) = (std::collections::VecDeque::new(), 0, from);
        while let Some(slot) = next(t)?.filter(|&x| x <= to) {
            if n == 10_000 {
                // Search with the same forward clock so gaps and repeated
                // hours have exactly the meaning they have at normal speed.
                let mut end = to;
                out.clear();
                for _ in 0..keep.min(n) {
                    let (mut low, mut high) = (from, end);
                    while high - low > 1 {
                        let mid = low + (high - low) / 2;
                        if next(mid)?.is_some_and(|s| s <= end) {
                            low = mid;
                        } else {
                            high = mid;
                        }
                    }
                    out.push_front(high);
                    end = high - 1;
                }
                break;
            }
            n += 1;
            out.push_back(slot);
            if out.len() > keep {
                out.pop_front();
            }
            t = slot;
        }
        Ok((out.into(), n))
    }
    fn cron_clock(&self, zone: Tz) -> Result<Option<CronClock>> {
        let mut times = Vec::new();
        for text in self.cron_texts()? {
            times.push((Self::cron(text)?, None));
        }
        Ok((!times.is_empty()).then_some(CronClock { zone, times, previous: None }))
    }
    /// Show the clock as well as the times when reviewing a recurring wall-clock schedule.
    pub(crate) fn review(&self) -> String {
        let words = self.words();
        match &self.timezone {
            Some(zone) => format!("{words} ({zone})"),
            _ => words,
        }
    }
    /// In words, for people: `Weekdays at 09:00`.
    pub fn words(&self) -> String {
        let entries = match self.cron_texts() {
            Ok(entries) => entries,
            Err(e) => return e.message,
        };
        if !entries.is_empty() {
            let mut words = Vec::new();
            for text in entries {
                let pattern = match Self::cron(text) {
                    Ok(pattern) => pattern,
                    Err(e) => return e.message,
                };
                words.push(
                    plain(text)
                        .unwrap_or_else(|| pattern.describe().to_string().trim_end_matches('.').to_string()),
                );
            }
            return words.join(" · ");
        }
        if let Some(e) = &self.every {
            return match span(e) {
                Ok(Span::Exact(ms)) if ms % HOUR == 0 => plural(ms / HOUR, "hour"),
                Ok(Span::Exact(ms)) if ms % MINUTE == 0 => plural(ms / MINUTE, "minute"),
                Ok(Span::Exact(ms)) => plural(ms / 1000, "second"),
                Ok(Span::Days(d)) if d % 7 == 0 => plural(i64::from(d / 7), "week"),
                Ok(Span::Days(d)) => plural(i64::from(d), "day"),
                Err(e) => e.message,
            };
        }
        self.at.as_deref().map_or_else(|| "Never".into(), |a| format!("Once, on {}", a.replace('T', " ")))
    }
}

struct CronClock {
    zone: Tz,
    times: Vec<(Cron, Option<Ms>)>,
    previous: Option<Ms>,
}

impl CronClock {
    // Advance every expression tied at the previous instant. Keep more distant
    // matches during a forward scan, but recompute them if catch-up seeks back.
    fn next(&mut self, after: Ms) -> Result<Option<Ms>> {
        let start = at(after, self.zone)?;
        let rewind = self.previous.replace(after).is_some_and(|t| after < t);
        for (pattern, time) in &mut self.times {
            if rewind || time.is_none_or(|t| t <= after) {
                *time = pattern.find_next_occurrence(&start, false).ok().map(|t| t.timestamp_millis());
            }
        }
        Ok(self.times.iter().filter_map(|(_, t)| *t).min())
    }
}

fn plural(n: i64, unit: &str) -> String {
    if n == 1 { format!("Every {unit}") } else { format!("Every {n} {unit}s") }
}
/// The schedules people actually choose, said the way they would say them.
fn plain(cron: &str) -> Option<String> {
    let f: Vec<&str> = cron.split_whitespace().collect();
    let [minute, hour, day, "*", week] = f[..] else { return None };
    let (m, h) = (minute.parse::<u8>().ok()?, hour.parse::<u8>().ok()?);
    let time = format!("{h:02}:{m:02}");
    const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    Some(match (day, week) {
        ("*", "*") => format!("Every day at {time}"),
        ("*", "1-5") => format!("Weekdays at {time}"),
        ("*", w) => {
            let names = w
                .split(',')
                .map(|d| d.parse::<usize>().ok().filter(|d| *d <= 7).map(|d| DAYS[d % 7]))
                .collect::<Option<Vec<_>>>()?;
            format!("{} at {time}", names.join(", "))
        }
        (d, "*") => format!("On day {} of every month at {time}", d.parse::<u8>().ok()?),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const NY: &str = "America/New_York";
    fn cron(c: &str) -> Schedule {
        Schedule { cron: Some(c.into()), timezone: Some(NY.into()), ..Default::default() }
    }
    fn every(e: &str) -> Schedule {
        Schedule { every: Some(e.into()), timezone: Some(NY.into()), ..Default::default() }
    }
    fn ms(t: &str) -> Ms {
        DateTime::parse_from_rfc3339(t).unwrap().timestamp_millis()
    }
    fn run(s: &Schedule, from: &str, n: usize) -> Vec<String> {
        let (tz, start) = (zone(NY).unwrap(), ms(from));
        let mut t = start;
        (0..n)
            .map(|_| {
                t = s.next("UTC", start, t).unwrap().unwrap();
                at(t, tz).unwrap().format("%m-%d %H:%M %z").to_string()
            })
            .collect()
    }

    #[test]
    fn nine_in_the_morning_stays_nine_when_clocks_change() {
        assert_eq!(
            run(&cron("0 9 * * *"), "2026-03-06T12:00:00-05:00", 3),
            ["03-07 09:00 -0500", "03-08 09:00 -0400", "03-09 09:00 -0400"]
        );
        assert_eq!(
            run(&cron("0 9 * * *"), "2026-10-31T12:00:00-04:00", 2),
            ["11-01 09:00 -0500", "11-02 09:00 -0500"]
        );
        assert_eq!(
            run(&every("1d"), "2026-03-06T09:00:00-05:00", 3),
            ["03-07 09:00 -0500", "03-08 09:00 -0400", "03-09 09:00 -0400"]
        );
    }
    #[test]
    fn a_skipped_hour_runs_once_and_a_repeated_hour_runs_once() {
        // 02:30 does not exist on 8 March: it runs at the first moment after the gap, not never.
        assert_eq!(
            run(&cron("30 2 * * *"), "2026-03-07T12:00:00-05:00", 2),
            ["03-08 03:00 -0400", "03-09 02:30 -0400"]
        );
        assert_eq!(
            run(&every("1d"), "2026-03-07T02:30:00-05:00", 2),
            ["03-08 03:00 -0400", "03-09 02:30 -0400"]
        );
        // 01:30 happens twice on 1 November: a daily job runs the first time only.
        assert_eq!(
            run(&cron("30 1 * * *"), "2026-10-31T12:00:00-04:00", 2),
            ["11-01 01:30 -0400", "11-02 01:30 -0500"]
        );
        // Hours are hours: every two hours keeps going through both.
        assert_eq!(
            run(&every("2h"), "2026-11-01T00:00:00-04:00", 2),
            ["11-01 01:00 -0500", "11-01 03:00 -0500"]
        );
    }
    #[test]
    fn missed_times_are_counted_and_only_the_latest_kept() {
        let s = cron("0 * * * *");
        let (from, to) = (ms("2026-06-01T00:00:00Z"), ms("2026-06-03T00:00:00Z"));
        let (times, n) = s.between("UTC", from, from, to, 24).unwrap();
        assert_eq!((times.len(), n, *times.last().unwrap()), (24, 48, to));
    }
    #[test]
    fn a_long_sleep_counts_up_to_the_limit_but_keeps_the_right_end() {
        let start = ms("2026-01-01T12:00:00Z");
        let to = start + 15_000 * MINUTE + 400;
        for s in [every("1m"), cron("* * * * *")] {
            let (tail, n) = s.between("UTC", start, start, to, 3).unwrap();
            assert_eq!(n, 10_000);
            assert_eq!(tail, [to - 400 - 2 * MINUTE, to - 400 - MINUTE, to - 400]);
        }
    }
    #[test]
    fn one_off_happens_once() {
        let s = Schedule { at: Some("2026-03-01T09:00".into()), ..Default::default() };
        let t = s.next("Asia/Kolkata", 0, 0).unwrap().unwrap();
        assert_eq!(t, ms("2026-03-01T09:00:00+05:30"));
        assert_eq!(s.next("Asia/Kolkata", 0, t).unwrap(), None);
    }
    #[test]
    fn unreadable_schedules_say_so() {
        for s in ["61 9 * * *", "* * *", "0 0 31 2 *", "*/5 * * * * *"] {
            assert!(cron(s).check("UTC", 0).is_err(), "{s}");
        }
        for e in ["10s", "0m", "soon", "5", ""] {
            assert!(every(e).check("UTC", 0).is_err(), "{e}");
        }
        assert!(Schedule::default().check("UTC", 0).is_err());
        assert!(Schedule { every: Some("1h".into()), ..cron("0 9 * * *") }.check("UTC", 0).is_err());
        assert!(cron("0 9 * * 1-5").check("UTC", 0).is_ok());
    }
    #[test]
    fn schedules_read_as_sentences() {
        assert_eq!(cron("0 9 * * MON").words(), "At 09:00, on Monday");
        assert_eq!(every("1d").words(), "Every day");
        assert_eq!(every("90m").words(), "Every 90 minutes");
        assert_eq!(cron("30 8 * * *").words(), "Every day at 08:30");
        assert_eq!(cron("0 9 * * 1-5").words(), "Weekdays at 09:00");
        assert_eq!(cron("0 9 * * 1,4").words(), "Monday, Thursday at 09:00");
        assert_eq!(cron("0 10 1 * *").words(), "On day 1 of every month at 10:00");
    }
}
