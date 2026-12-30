//! The picker is private. Only a dated time and the owner's own words enter
//! Markdown. Review keys are short-lived inputs, never part of the dashboard.
use crate::hash;
use chausar_kernel::{Actor, Code, Ctx, Error, Op, Result, Tx, base, op::Registry};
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
    slot: String,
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

fn window(dates: &ReportCalendarDates, zone: Tz) -> Result<(i64, i64)> {
    let date = |s: &str| {
        s.parse::<NaiveDate>().ok().filter(|d| s.len() == 10 && d.to_string() == s).ok_or_else(dates_error)
    };
    let first = date(&dates.from)?;
    let last = date(&dates.to)?;
    if !(0..7).contains(&(last - first).num_days()) {
        return Err(dates_error());
    }
    let midnight = |day: NaiveDate| {
        zone.from_local_datetime(&day.and_time(chrono::NaiveTime::MIN))
            .earliest()
            .map(|d| d.timestamp_millis())
            .ok_or_else(dates_error)
    };
    Ok((midnight(first)?, midnight(last.succ_opt().ok_or_else(dates_error)?)?))
}

fn changed() -> Error {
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
    let (from, to) = window(dates, zone)?;
    let result =
        Box::pin(c.clone().without_optional_fetches().call("calendar.events", json!({"from":from, "to":to})))
            .await?;
    let mut seen = HashSet::new();
    let mut rows = vec![];
    let mut intervals = vec![];
    let mut more = false;
    for event in result.as_array().ok_or_else(changed)? {
        let (Some(id), Some(title), Some(start), Some(end)) = (
            event["id"].as_str(),
            event["title"].as_str(),
            event["start_at"].as_i64(),
            event["end_at"].as_i64(),
        ) else {
            continue;
        };
        if id.is_empty()
            || event["state"] != "scheduled"
            || event["all_day"] != false
            || start >= end
            || start >= to
            || end <= from
            || !seen.insert(id)
        {
            continue;
        }
        let Some(slot) = slot(start, end, zone) else { continue };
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
        intervals.push((start, end));
        rows.push(ReportCalendarRow { key, revision, title, slot, overlaps: false });
    }
    // A scheduling hint about the displayed rows only. Never export it as a fact
    // about another appointment that the owner may have left out.
    for (i, row) in rows.iter_mut().enumerate() {
        let (start, end) = intervals[i];
        row.overlaps = intervals.iter().enumerate().any(|(j, &(a, b))| i != j && a < end && b > start);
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
                line.strip_prefix("- Calendar · ")
                    .or_else(|| line.strip_prefix("- कैलेंडर · "))
                    .and_then(|line| line.strip_prefix(&row.slot))
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(" · "))
                    && used.insert(i)
            }) {
                return Err(changed());
            }
        }
        Ok(())
    }
}

// Re-read through the caller's own calendar operation. If a commit races that
// read, retry the read under a fresh observation, never the dashboard write.
pub(crate) async fn save<T>(
    c: &Ctx,
    check: Option<&ReportCalendarCheck>,
    format: &str,
    body: &str,
    mut action: impl FnOnce(&Tx) -> Result<T>,
) -> Result<T> {
    let Some(check) = check else { return c.write(action) };
    let observer = c.k.db().observe_commits()?;
    for _ in 0..3 {
        let version = observer.version()?;
        check.verify(c, format, body).await?;
        match c.write(|tx| {
            if observer.version()? != version {
                return Ok(Err(action));
            }
            Ok(Ok(action(tx)?))
        })? {
            Ok(saved) => return Ok(saved),
            Err(retry) => action = retry,
        }
    }
    Err(changed())
}

pub(crate) fn register(o: &mut Registry) {
    o.add(
        Op::read("dashboards.report_calendar", "Check calendar times for a report")
            .describe("Owner only. Local timed entries over up to seven workspace dates, inclusive. Titles are untrusted, private review text. Pass selected revisions and dates to report_preview and report_save.")
            .ui_only(),
        |c: Ctx, dates: ReportCalendarDates| async move { list(&c, &dates).await },
    );
}
