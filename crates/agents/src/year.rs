//! A workspace's year, computed from retained activity. No transcript text, titles,
//! personal identifiers or provider names leave this read.
use chausar_kernel::{Ctx, Error, Op, Result, Setup, base};
use chrono::{DateTime, Datelike, NaiveDate};
use chrono_tz::Tz;
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Deserialize, JsonSchema)]
struct ReviewYear {
    #[serde(default)]
    year: Option<i32>,
}

#[derive(Serialize, JsonSchema)]
struct WorkspaceYear {
    year: i32,
    current_year: i32,
    timezone: String,
    through: String,
    /// Human messages in direct, side and group chats, January first.
    monthly: Vec<u64>,
    messages: u64,
    conversations: usize,
    active_days: usize,
    longest_streak: u32,
    peak_day: Option<String>,
    peak_messages: u64,
    replies: u64,
    agents: usize,
    models: usize,
    unlabelled_replies: u64,
    tasks_done: u64,
    runs_done: u64,
    helpers_done: u64,
}

fn date(ms: i64, zone: Tz) -> Result<NaiveDate> {
    Ok(DateTime::from_timestamp_millis(ms)
        .ok_or_else(|| Error::internal("invalid activity date"))?
        .with_timezone(&zone)
        .date_naive())
}

fn review(c: &Ctx, request: ReviewYear) -> Result<WorkspaceYear> {
    let ws = c.workspace()?;
    c.read(|db| compile(db, ws, c.k.now(), request))
}

fn compile(db: &rusqlite::Connection, ws: &str, now: i64, request: ReviewYear) -> Result<WorkspaceYear> {
    let db = db.unchecked_transaction()?;
    let tz = base::workspace(&db, ws)?.timezone;
    let zone =
        tz.parse().map_err(|_| Error::invalid("Check the workspace time zone before reviewing the year."))?;

    let today = date(now, zone)?;
    let year = request.year.unwrap_or(today.year());
    if !(1970..=today.year()).contains(&year) {
        return Err(Error::invalid("Choose a year from 1970 through this year."));
    }
    // UTC bounds admit a day on either side. Check each actual local date so
    // ambiguous or missing midnight and daylight saving require no guesses.
    let jan = |y| {
        NaiveDate::from_ymd_opt(y, 1, 1)
            .and_then(|d| d.and_hms_opt(0, 0, 0))
            .map(|d| d.and_utc().timestamp_millis())
            .ok_or_else(|| Error::internal("invalid activity year"))
    };
    let start = jan(year)? - chausar_kernel::DAY;
    let end = (jan(year + 1)? + chausar_kernel::DAY).min(now);
    let through = if year == today.year() { today.to_string() } else { format!("{year}-12-31") };
    let mut daily = BTreeMap::<NaiveDate, u64>::new();
    let mut monthly = vec![0; 12];
    let (mut chats, mut agents, mut models) = (HashSet::new(), HashSet::new(), HashSet::new());
    let (mut replies, mut unlabelled_replies) = (0, 0);
    // Branches inherit older messages without their original message creation
    // event. A genuine first turn can share the exact millisecond of a branch.
    let mut q = db.prepare(
        "SELECT m.created_at,m.sender,m.conversation_id,m.agent_id,m.model
             FROM conversations c JOIN messages m ON m.conversation_id=c.id
             WHERE c.workspace_id=?1 AND m.workspace_id=?1 AND c.kind IN ('direct','group','side')
             AND m.state='complete' AND m.created_at BETWEEN ?2 AND ?3
             AND (m.sender IN ('owner','person') OR (m.sender='agent' AND m.text<>''))
             AND (c.branched_at IS NULL OR m.created_at>c.created_at OR EXISTS (
                SELECT 1 FROM events e WHERE e.entity_id=m.id AND e.workspace_id=?1
                AND e.topic='messages' AND e.kind='created'))",
    )?;
    let mut rows = q.query(params![ws, start, end])?;
    while let Some(r) = rows.next()? {
        let day = date(r.get(0)?, zone)?;
        if day.year() != year {
            continue;
        }
        if r.get::<_, String>(1)? == "agent" {
            replies += 1;
            if let Some(id) = r.get::<_, Option<String>>(3)? {
                agents.insert(id);
            }
            if let Some(model) = r.get::<_, Option<String>>(4)?.filter(|s| !s.trim().is_empty()) {
                models.insert(model);
            } else {
                unlabelled_replies += 1;
            }
        } else {
            chats.insert(r.get::<_, String>(2)?);
            *daily.entry(day).or_default() += 1;
            monthly[day.month0() as usize] += 1;
        }
    }
    let mut last = None;
    let (mut streak, mut longest_streak, mut peak_day, mut peak_messages) = (0, 0, None, 0);
    for (day, n) in &daily {
        streak = if day.pred_opt() == last { streak + 1 } else { 1 };
        last = Some(*day);
        longest_streak = longest_streak.max(streak);
        if *n > peak_messages {
            peak_messages = *n;
            peak_day = Some(day.to_string());
        }
    }
    let mut q = db.prepare(
        "SELECT ended_at,0 FROM tasks WHERE workspace_id=?1 AND state='done' AND ended_at BETWEEN ?2 AND ?3
             UNION ALL
             SELECT ended_at, CASE WHEN parent_run_id IS NULL THEN 1 ELSE 2 END
             FROM runs WHERE workspace_id=?1 AND state='done' AND ended_at BETWEEN ?2 AND ?3",
    )?;
    let mut rows = q.query(params![ws, start, end])?;
    let (mut tasks_done, mut runs_done, mut helpers_done) = (0, 0, 0);
    while let Some(r) = rows.next()? {
        if date(r.get(0)?, zone)?.year() != year {
            continue;
        }
        match r.get::<_, i32>(1)? {
            0 => tasks_done += 1,
            1 => runs_done += 1,
            _ => {
                runs_done += 1;
                helpers_done += 1;
            }
        }
    }
    Ok(WorkspaceYear {
        year,
        current_year: today.year(),
        timezone: tz,
        through,
        messages: monthly.iter().sum(),
        monthly,
        conversations: chats.len(),
        active_days: daily.len(),
        longest_streak,
        peak_day,
        peak_messages,
        replies,
        agents: agents.len(),
        models: models.len(),
        unlabelled_replies,
        tasks_done,
        runs_done,
        helpers_done,
    })
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("conversations.year", "Review a year of workspace activity").ui_only(),
        |c: Ctx, i: ReviewYear| async move {
            c.workspace()?;
            tokio::task::spawn_blocking(move || review(&c, i))
                .await
                .map_err(|e| Error::internal("year review interrupted").detail(e))?
        },
    );
}
