//! Everything that runs by itself, on one calendar.

pub(crate) mod calendar;

use super::{LogOutcome, list, timezone};
use crate::def::TriggerConfig;
use crate::library;
use crate::machines::RoutineState;
use crate::schedule::{self, Schedule};
use crate::trigger;
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{DAY, Error, Ms, Result, base, db};
use chrono::{Datelike, Days};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WeekQuery {
    pub from: Ms,
    /// 7 unless set, at most 42.
    #[serde(default)]
    pub days: Option<u32>,
    /// When set, start on the Monday containing `from` and count whole
    /// calendar days in this zone. Scheduling still uses the original zone.
    #[serde(default)]
    pub calendar_timezone: Option<String>,
    #[serde(default)]
    pub device_timezone_change: Option<timezone::DeviceTimezoneChange>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WeekView {
    pub timezone: String,
    pub entries: Vec<WeekEntry>,
    /// Runs too often to draw each time: shown as a line of its own.
    pub frequent: Vec<WeekFrequent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timezone_review: Option<timezone::TimezoneReview>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WeekEntry {
    pub at: Ms,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routine_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger_id: Option<String>,
    /// What happened, for times that have passed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<LogOutcome>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WeekFrequent {
    pub title: String,
    pub when: String,
    pub times: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routine_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger_id: Option<String>,
}
/// More than this many times a day is a line, not entries.
const OFTEN: usize = 4;

struct Window {
    from: Ms,
    to: Ms,
    now: Ms,
    most: usize,
}

fn window(q: &WeekQuery, now: Ms) -> Result<Window> {
    let days = q.days.unwrap_or(7);
    if days == 0 || days > 42 {
        return Err(Error::invalid("Choose between 1 and 42 days."));
    }
    let invalid = || Error::invalid("That date is out of range.");
    let (from, to) = if let Some(name) = &q.calendar_timezone {
        let zone = schedule::zone(name)?;
        let here = schedule::at(q.from, zone)?.date_naive();
        let monday = here
            .checked_sub_days(Days::new(here.weekday().num_days_from_monday().into()))
            .ok_or_else(invalid)?;
        let end = monday.checked_add_days(Days::new(days.into())).ok_or_else(invalid)?;
        // Resolve both local midnights. Some weeks have 167 or 169 hours.
        (schedule::moment(&monday.to_string(), zone)?, schedule::moment(&end.to_string(), zone)?)
    } else {
        (q.from, q.from.checked_add(Ms::from(days) * DAY).ok_or_else(invalid)?)
    };
    let utc = chrono_tz::UTC;
    for t in [from, to] {
        if !(1..=9999).contains(&schedule::at(t, utc)?.year()) {
            return Err(invalid());
        }
    }
    Ok(Window { from, to, now, most: OFTEN * days as usize })
}

impl Window {
    fn future(&self, s: &Schedule, zone: &str, anchor: Ms, next: Option<Ms>) -> Result<(Vec<Ms>, usize)> {
        // A missed run may still be pending. Never invent occurrences while
        // the scheduler has postponed a failing job or has finished it.
        let Some(next) = next.filter(|at| *at < self.to) else { return Ok((vec![], 0)) };
        let start = self.from.max(self.now).max(next);
        let (mut times, mut count) = if start < self.to {
            s.between(zone, anchor, start - 1, self.to - 1, self.most + 1)?
        } else {
            (vec![], 0)
        };
        if next < self.now && next >= self.from {
            times.insert(0, next);
            count += 1;
        }
        Ok((times, count))
    }
}

/// Count the whole history in the range, retain at most a calendar of rows.
/// A minute-by-minute routine can have more than 10,000 entries this week.
#[derive(Default)]
struct History {
    times: Vec<(Ms, LogOutcome, Option<String>)>,
    count: usize,
}
fn history(stmt: &mut chausar_kernel::rusqlite::Statement<'_>, id: &str, range: &Window) -> Result<History> {
    let mut rows = stmt.query(params![id, range.from, range.to, range.most as i64])?;
    let mut past = History::default();
    while let Some(row) = rows.next()? {
        past.count = row.get::<_, i64>(3)? as usize;
        past.times.push((row.get(0)?, db::enum_col(row, "outcome")?, row.get(2)?));
    }
    Ok(past)
}

pub fn week(c: &Connection, ws: &str, q: &WeekQuery, now: Ms) -> Result<WeekView> {
    let range = window(q, now)?;
    let tz = base::workspace(c, ws)?.timezone;
    let mut out = WeekView {
        timezone: q.calendar_timezone.clone().unwrap_or_else(|| tz.clone()),
        entries: vec![],
        frequent: vec![],
        timezone_review: None,
    };
    let mut clock = q
        .device_timezone_change
        .as_ref()
        .map(|change| timezone::Review::new(c, ws, &tz, change, now))
        .transpose()?;
    let mut logs = c.prepare_cached(
        "SELECT due_at, outcome, run_id, count(*) OVER() FROM routine_log
         WHERE routine_id=?1 AND due_at>=?2 AND due_at<?3 ORDER BY id DESC LIMIT ?4",
    )?;
    for r in list(c, ws, false)? {
        if let Some(clock) = &mut clock {
            clock.routine(&r)?;
        }
        let past = history(&mut logs, &r.id, &range)?;
        let alive = matches!(r.state, RoutineState::Active | RoutineState::Failing);
        let bounded = Window { to: r.body.ends_at.map_or(range.to, |end| end.min(range.to)), ..range };
        let (times, n) = bounded.future(
            &r.body.schedule,
            &tz,
            r.anchor,
            if alive && bounded.to > now { r.next_at } else { None },
        )?;
        if n + past.count > range.most {
            out.frequent.push(WeekFrequent {
                title: r.title,
                when: r.when,
                times: n + past.count,
                routine_id: Some(r.id),
                workflow_id: None,
                trigger_id: None,
            });
            continue;
        }
        let entry = |at, outcome, run_id| WeekEntry {
            at,
            title: r.title.clone(),
            routine_id: Some(r.id.clone()),
            workflow_id: None,
            trigger_id: None,
            outcome,
            run_id,
        };
        out.entries.extend(past.times.into_iter().map(|(at, o, run)| entry(at, Some(o), run)));
        out.entries.extend(times.into_iter().map(|at| entry(at, None, None)));
    }
    // Only schedule ticks use at:<due time>. Never include a manual run or
    // another trigger just because the same workflow ran that week.
    let mut fires=c.prepare_cached(
        "SELECT cast(substr(f.key,4) AS INTEGER) AS due_at,
         CASE WHEN f.run_id IS NULL THEN 'skipped' WHEN r.state='cancelled' THEN 'stopped'
              WHEN r.state IN ('done','failed') THEN r.state ELSE 'started' END AS outcome,
         r.id, count(*) OVER()
         FROM workflow_fires f JOIN workflow_triggers t ON t.id=f.trigger_id
         LEFT JOIN workflow_runs r ON r.id=f.run_id AND r.workspace_id=t.workspace_id AND r.workflow_id=t.workflow_id
         WHERE f.trigger_id=?1 AND f.key GLOB 'at:[0-9]*' AND due_at>=?2 AND due_at<?3
         AND (f.run_id IS NULL OR r.id IS NOT NULL) ORDER BY f.key LIMIT ?4")?;
    for w in library::list(c, ws, false)? {
        for t in trigger::of_workflow(c, &w.id)? {
            let TriggerConfig::Schedule { schedule, .. } = &t.config else { continue };
            if let Some(clock) = &mut clock {
                clock.workflow(&w, &t)?;
            }
            let past = history(&mut fires, &t.id, &range)?;
            let (times, n) =
                range.future(schedule, &tz, t.anchor, if t.enabled { t.next_at } else { None })?;
            if n + past.count > range.most {
                out.frequent.push(WeekFrequent {
                    title: w.title.clone(),
                    when: schedule.words(),
                    times: n + past.count,
                    routine_id: None,
                    workflow_id: Some(w.id.clone()),
                    trigger_id: Some(t.id),
                });
                continue;
            }
            let entry = |at, outcome, run_id| WeekEntry {
                at,
                title: w.title.clone(),
                routine_id: None,
                workflow_id: Some(w.id.clone()),
                trigger_id: Some(t.id.clone()),
                outcome,
                run_id,
            };
            out.entries.extend(past.times.into_iter().map(|(at, o, run)| entry(at, Some(o), run)));
            out.entries.extend(times.into_iter().map(|at| entry(at, None, None)));
        }
    }
    out.timezone_review = clock.map(timezone::Review::finish).transpose()?;
    out.entries.sort_by_key(|e| e.at);
    Ok(out)
}
