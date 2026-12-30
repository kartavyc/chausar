//! The picker is private. Only a date or time and the owner's own words enter
//! Markdown. Review keys are short-lived inputs, never part of the dashboard.
use crate::hash;
use chausar_kernel::{Actor, Code, Ctx, Error, Op, Result, base, op::Registry};
use chrono::{DateTime, NaiveDate, TimeZone};
use chrono_tz::Tz;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashSet;

const MAX_ROWS: usize = 100;
const MAX_PICKS: usize = 5;

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReportCalendarDates {
    from: String,
    to: String,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReportCalendarCheck {
    dates: ReportCalendarDates,
    revisions: Vec<String>,
}

#[derive(Serialize, JsonSchema)]
struct ReportCalendarRow {
    key: String,
    revision: String,
    /// Untrusted invitation text, for private review only.
    title: String,
    /// Inclusive dates only for whole days. The editor adds the localized all-day label.
    slot: String,
    all_day: bool,
    overlaps: bool,
}

#[derive(Serialize, JsonSchema)]
struct ReportCalendar {
    timezone: String,
    rows: Vec<ReportCalendarRow>,
    more: bool,
}

fn dates_error() -> Error {
    Error::invalid("Choose up to seven consecutive calendar days in this workspace.")
}

struct Window {
    first: NaiveDate,
    until: NaiveDate,
    from: i64,
    to: i64,
}

fn midnight(day: NaiveDate, zone: Tz) -> Option<i64> {
    // Some clocks jump forward at midnight. Use the first valid minute on
    // that date and the earlier occurrence on a repeated midnight.
    (0..1440).find_map(|minute| {
        zone.from_local_datetime(&day.and_hms_opt(minute / 60, minute % 60, 0)?)
            .earliest()
            .map(|d| d.timestamp_millis())
    })
}

fn window(dates: &ReportCalendarDates, zone: Tz) -> Result<Window> {
    let date = |s: &str| {
        s.parse::<NaiveDate>().ok().filter(|d| s.len() == 10 && d.to_string() == s).ok_or_else(dates_error)
    };
    let first = date(&dates.from)?;
    let last = date(&dates.to)?;
    if !(0..7).contains(&(last - first).num_days()) {
        return Err(dates_error());
    }
    let until = last.succ_opt().ok_or_else(dates_error)?;
    Ok(Window {
        first,
        until,
        from: midnight(first, zone).ok_or_else(dates_error)?,
        to: midnight(until, zone).ok_or_else(dates_error)?,
    })
}

// Google date-only imports use UTC midnight even when the calendar has a
// different zone. Local calendars can use civil midnights 23 or 25 hours apart.
// Never shift a floating date into yesterday or assume an arbitrary span is a day.
fn whole_days(start: i64, end: i64, zone: Tz, window: &Window) -> Option<String> {
    let a = DateTime::from_timestamp_millis(start)?;
    let b = DateTime::from_timestamp_millis(end)?;
    let (first, until) = if a.time() == chrono::NaiveTime::MIN && b.time() == chrono::NaiveTime::MIN {
        (a.date_naive(), b.date_naive())
    } else {
        let first = a.with_timezone(&zone).date_naive();
        let until = b.with_timezone(&zone).date_naive();
        if midnight(first, zone)? != start || midnight(until, zone)? != end {
            return None;
        }
        (first, until)
    };
    if first >= until || first >= window.until || until <= window.first {
        return None;
    }
    let last = until.pred_opt()?;
    Some(if first == last { first.to_string() } else { format!("{first} – {last}") })
}

pub(crate) fn changed() -> Error {
    Error::conflict("Check the selected calendar times again. Your report hasn’t changed.")
        .data(json!({"source":"calendar"}))
}

fn owner(c: &Ctx) -> Result<()> {
    if !matches!(c.actor, Actor::Owner) || c.model_request().is_some() || c.approval().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner can check calendar times for a report."));
    }
    Ok(())
}

fn slot(start: i64, end: i64, zone: Tz) -> Option<String> {
    let local = |at| DateTime::from_timestamp_millis(at).map(|t| t.with_timezone(&zone));
    let (a, b) = (local(start)?, local(end)?);
    let clock = if start % 60000 == 0 && end % 60000 == 0 { "%H:%M" } else { "%H:%M:%S%.3f" };
    let mut first = format!("{} {}", a.date_naive(), a.format(clock));
    if a.offset() != b.offset() {
        first.push_str(&format!(" UTC{}", a.format("%:z")));
    }
    let last = if a.date_naive() == b.date_naive() { String::new() } else { format!("{} ", b.date_naive()) };
    Some(format!("{first} – {last}{} · {zone} (UTC{})", b.format(clock), b.format("%:z")))
}

async fn list(c: &Ctx, dates: &ReportCalendarDates) -> Result<ReportCalendar> {
    owner(c)?;
    let ws = c.workspace()?;
    let timezone = c.read(|db| Ok(base::workspace(db, ws)?.timezone))?;
    let zone = timezone.parse().map_err(|_| dates_error())?;
    let window = window(dates, zone)?;
    // Include the middle half of each UTC date even across the date line.
    // It intersects a whole day in every zone (UTC−12 through UTC+14).
    // Timed rows still use only the exact workspace interval below.
    let utc = |date: NaiveDate| date.and_time(chrono::NaiveTime::MIN).and_utc().timestamp_millis();
    const SIX_HOURS: i64 = 6 * 3_600_000;
    let from = window.from.min(utc(window.first) + SIX_HOURS);
    let to = window.to.max(utc(window.until) - SIX_HOURS);
    let result =
        Box::pin(c.clone().without_optional_fetches().call("calendar.events", json!({"from":from, "to":to})))
            .await?;
    let mut seen = HashSet::new();
    let mut rows = vec![];
    let mut intervals = vec![];
    let mut more = false;
    for event in result.as_array().ok_or_else(changed)? {
        let (Some(id), Some(title), Some(start), Some(end), Some(all_day)) = (
            event["id"].as_str(),
            event["title"].as_str(),
            event["start_at"].as_i64(),
            event["end_at"].as_i64(),
            event["all_day"].as_bool(),
        ) else {
            continue;
        };
        if id.is_empty()
            || event["state"] != "scheduled"
            || start >= end
            || event.get("workspace_id").is_some_and(|id| id != ws)
        {
            continue;
        }
        let slot = if all_day {
            let own = event["timezone"].as_str().and_then(|z| z.parse().ok()).unwrap_or(zone);
            whole_days(start, end, own, &window)
        } else if start < window.to && end > window.from {
            slot(start, end, zone)
        } else {
            None
        };
        let Some(slot) = slot else { continue };
        if !seen.insert(id) {
            continue;
        }
        if rows.len() == MAX_ROWS {
            more = true;
            break;
        }
        let key = hash(&json!([ws, id]).to_string());
        let revision = hash(&json!([key, timezone, event]).to_string());
        let title = title
            .chars()
            .map(|ch| match ch {
                '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => {
                    ' '
                }
                c if c.is_control() => ' ',
                c => c,
            })
            .take(160)
            .collect();
        intervals.push((start, end, all_day));
        rows.push(ReportCalendarRow { key, revision, title, slot, all_day, overlaps: false });
    }
    // A scheduling hint about the displayed rows only. Never export it as a fact
    // about another appointment that the owner may have left out.
    for (i, row) in rows.iter_mut().enumerate() {
        if row.all_day {
            continue;
        }
        let (start, end, _) = intervals[i];
        row.overlaps =
            intervals.iter().enumerate().any(|(j, &(a, b, whole))| !whole && i != j && a < end && b > start);
    }
    Ok(ReportCalendar { timezone, rows, more })
}

impl ReportCalendarCheck {
    pub(crate) async fn verify(&self, c: &Ctx, format: &str, body: &str) -> Result<()> {
        owner(c)?;
        if format != "markdown"
            || !(1..=MAX_PICKS).contains(&self.revisions.len())
            || self.revisions.iter().any(|s| s.len() != 64)
            || self.revisions.iter().collect::<HashSet<_>>().len() != self.revisions.len()
        {
            return Err(Error::invalid(
                "Choose one to five different calendar entries for a Markdown report.",
            ));
        }
        let calendar = list(c, &self.dates).await?;
        let mut used = HashSet::new();
        for revision in &self.revisions {
            let row = calendar.rows.iter().find(|r| &r.revision == revision).ok_or_else(changed)?;
            if !body.lines().enumerate().any(|(i, line)| {
                let (rest, label) = if let Some(rest) = line.strip_prefix("- Calendar · ") {
                    (rest, " · All day")
                } else if let Some(rest) = line.strip_prefix("- कैलेंडर · ") {
                    (rest, " · पूरा दिन")
                } else {
                    return false;
                };
                rest.strip_prefix(&row.slot)
                    .and_then(|tail| if row.all_day { tail.strip_prefix(label) } else { Some(tail) })
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(" · "))
                    && used.insert(i)
            }) {
                return Err(changed());
            }
        }
        Ok(())
    }
}

pub(crate) fn register(o: &mut Registry) {
    o.add(
        Op::read("dashboards.report_calendar", "Check calendar times for a report")
            .describe("Owner only. Local timed and all-day entries over up to seven workspace dates, inclusive. Titles are untrusted, private review text. Pass selected revisions and dates to report_preview and report_save.")
            .ui_only(),
        |c: Ctx, dates: ReportCalendarDates| async move { list(&c, &dates).await },
    );
}
