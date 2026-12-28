//! A reader's own activity in the open workspace. Never aggregate a chat before
//! checking its readers and the grants for all its past and present agents.
use crate::{access, conversation, run::RunState};
use chausar_kernel::base::{WorkspaceState, workspace};
use chausar_kernel::people::{agents::AgentLevel, nothing_here};
use chausar_kernel::{Actor, Ctx, DAY, Error, Op, Result, Setup, enum_col};
use chausar_server::devices::workspace_reader;
use chrono::{DateTime, Datelike, Days, NaiveDate};
use chrono_tz::Tz;
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RecapPeriod {
    /// One to 366 local calendar days.
    days: u32,
    /// Inclusive YYYY-MM-DD, defaulting to today in this workspace.
    through: Option<String>,
}

#[derive(Default, Serialize, JsonSchema)]
struct Outcomes {
    runs: u64,
    done: u64,
    failed: u64,
    /// Stopped by request or at a budget limit.
    stopped: u64,
    /// Includes blocked work and work waiting for a reply.
    open: u64,
    replies: u64,
}

impl Outcomes {
    fn record(&mut self, state: RunState, replies: u64) {
        self.runs += 1;
        self.replies += replies;
        match state {
            RunState::Done => self.done += 1,
            RunState::Failed => self.failed += 1,
            RunState::Stopped | RunState::OverBudget => self.stopped += 1,
            RunState::Queued
            | RunState::Working
            | RunState::Waiting
            | RunState::Checking
            | RunState::Blocked => {
                self.open += 1;
            }
        }
    }
}

#[derive(Serialize, JsonSchema)]
struct RecapAgent {
    agent_id: String,
    name: String,
    #[serde(flatten)]
    outcomes: Outcomes,
}

#[derive(Serialize, JsonSchema)]
struct Recap {
    start: String,
    through: String,
    today: String,
    timezone: String,
    /// This reader's complete messages, oldest day first.
    daily: Vec<u64>,
    messages: u64,
    active_days: usize,
    active_agents: usize,
    /// The busiest twenty. Totals include all visible agents.
    agents: Vec<RecapAgent>,
    #[serde(flatten)]
    outcomes: Outcomes,
}

fn local_day(ms: i64, zone: Tz) -> Result<NaiveDate> {
    Ok(DateTime::from_timestamp_millis(ms)
        .ok_or_else(|| Error::internal("invalid activity date"))?
        .with_timezone(&zone)
        .date_naive())
}

impl RecapPeriod {
    fn dates(&self, today: NaiveDate) -> Result<(NaiveDate, NaiveDate)> {
        if !(1..=366).contains(&self.days) {
            return Err(Error::invalid("Choose between 1 and 366 days."));
        }
        let invalid = || Error::invalid("Choose an end date up to today using YYYY-MM-DD.");
        let end = match &self.through {
            None => today,
            Some(raw) => {
                if raw.len() != 10 {
                    return Err(invalid());
                }
                let day = raw.parse::<NaiveDate>().map_err(|_| invalid())?;
                if day > today || day.to_string() != *raw {
                    return Err(invalid());
                }
                day
            }
        };
        let start = end.checked_sub_days(Days::new(u64::from(self.days - 1))).ok_or_else(invalid)?;
        if start.year() < 1970 {
            return Err(Error::invalid("Choose a period starting on or after January 1, 1970."));
        }
        Ok((start, end))
    }
}

// Count a group post once, even if it starts several runs. Only the initial
// message attributes a run. A later instruction cannot claim somebody else's
// work. Branch copies have no creation event of their own.
const ACTIVITY: &str = "
    WITH mine AS MATERIALIZED (
        SELECT m.id,m.conversation_id,m.created_at,m.device_id
        FROM conversations c JOIN messages m ON m.conversation_id=c.id
        WHERE c.workspace_id=?1 AND m.workspace_id=?1 AND c.kind IN ('direct','group','side')
          AND m.state='complete' AND m.created_at BETWEEN ?2 AND ?3
          AND ((?4 AND m.sender='owner' AND m.device_id IS NULL)
            OR (m.sender='person' AND m.device_id IN (SELECT value FROM json_each(?5))))
          AND (c.branched_at IS NULL OR m.created_at>c.created_at OR EXISTS (
              SELECT 1 FROM events e WHERE e.workspace_id=?1 AND e.entity_id=m.id
              AND e.topic='messages' AND e.kind='created'))
    )
    SELECT conversation_id,created_at,NULL AS run_id,NULL AS started,NULL AS state,NULL,NULL FROM mine
    UNION ALL
    SELECT m.conversation_id,m.created_at,r.id,r.created_at,r.state,a.id,substr(a.name,1,120)
    FROM runs r JOIN agents a ON a.id=r.agent_id AND a.workspace_id=?1 AND NOT a.hidden
    JOIN mine m ON m.conversation_id=r.conversation_id AND m.id=(
        SELECT i.ref FROM run_inputs i WHERE i.run_id=r.id AND i.kind='message'
        ORDER BY i.id LIMIT 1)
    WHERE r.workspace_id=?1 AND r.created_at BETWEEN ?2 AND ?3
      AND r.kind='chat' AND r.parent_run_id IS NULL AND r.root_run_id=r.id AND json_valid(r.actor)
      AND ((?4 AND r.actor->>'$.kind'='owner')
        OR (r.actor->>'$.kind'='person' AND r.actor->>'$.device_id'=m.device_id))";

#[derive(PartialEq)]
struct Reader {
    grant: Option<String>,
    devices: Vec<String>,
}

fn reader(c: &Ctx, db: &Connection, ws: &str) -> Result<Reader> {
    match &c.actor {
        Actor::Owner if c.is_host_owner() || c.authenticated_device().is_some() => {}
        Actor::Person { device_id, .. } if c.authenticated_device().is_none_or(|id| id == device_id) => {}
        _ => return Err(nothing_here()),
    }
    let grant = workspace_reader(c, db, ws)?;
    // Viewers have no author grant, even on a device that used to be a member.
    let mut devices = match &grant {
        Some(_) => conversation::reader(c, db)?.map(|r| r.devices).unwrap_or_default(),
        None => vec![],
    };
    devices.sort();
    Ok(Reader { grant, devices })
}

fn compile(c: &Ctx, db: &Connection, ws: &str, who: &Reader, period: RecapPeriod) -> Result<Recap> {
    let workspace = workspace(db, ws)?;
    if workspace.state != WorkspaceState::Active {
        return Err(nothing_here());
    }
    let zone = workspace
        .timezone
        .parse::<Tz>()
        .map_err(|_| Error::invalid("Check the workspace time zone before opening your recap."))?;
    let now = c.k.now();
    let today = local_day(now, zone)?;
    let (start, end) = period.dates(today)?;
    let mut daily = vec![0; period.days as usize];
    let mut agents = HashMap::<String, RecapAgent>::new();
    let mut outcomes = Outcomes::default();
    let scope = match &c.actor {
        Actor::Person { device_id, .. } => c.k.scope_in(db, device_id, ws)?,
        _ => None,
    };
    let mut visibility = HashMap::new();
    let mut visible = |chat: &str| -> Result<bool> {
        if let Some(readable) = visibility.get(chat) {
            return Ok(*readable);
        }
        let readable = c.k.reader_can_see(db, &c.actor, chat)?
            && access::chat_readers(db, ws, chat)?
                .is_some_and(|ids| scope.as_ref().is_none_or(|s| s.least(&ids) >= AgentLevel::View));
        visibility.insert(chat.to_owned(), readable);
        Ok(readable)
    };

    // Pad UTC bounds, then test each local day. Midnight can be missing or
    // repeated, and a calendar day need not be 24 hours long.
    let midnight = |date: NaiveDate| date.and_time(chrono::NaiveTime::MIN).and_utc().timestamp_millis();
    let first = midnight(start) - DAY;
    let last = (midnight(end) + 2 * DAY).min(now);
    let inside = |at| Ok::<_, Error>((start..=end).contains(&local_day(at, zone)?));
    let mut activity = db.prepare(ACTIVITY)?;
    let mut rows = activity.query(params![
        ws,
        first,
        last,
        c.actor == Actor::Owner,
        serde_json::to_string(&who.devices)?
    ])?;
    let mut replies = db.prepare_cached(
        "SELECT created_at FROM messages WHERE workspace_id=?1 AND conversation_id=?2
         AND run_id=?3 AND agent_id=?4 AND sender='agent' AND state='complete'
         AND text<>'' AND created_at BETWEEN ?5 AND ?6",
    )?;
    while let Some(row) = rows.next()? {
        let day = local_day(row.get(1)?, zone)?;
        let chat: String = row.get(0)?;
        if !(start..=end).contains(&day) || !visible(&chat)? {
            continue;
        }
        let Some(run) = row.get::<_, Option<String>>(2)? else {
            daily[(day - start).num_days() as usize] += 1;
            continue;
        };
        if !inside(row.get(3)?)? {
            continue;
        }
        let state = enum_col(row, "state")?;
        let agent_id: String = row.get(5)?;
        let mut times = replies.query(params![ws, chat, run, agent_id, first, last])?;
        let mut count = 0;
        while let Some(time) = times.next()? {
            if inside(time.get(0)?)? {
                count += 1;
            }
        }
        outcomes.record(state, count);
        agents
            .entry(agent_id.clone())
            .or_insert(RecapAgent { agent_id, name: row.get(6)?, outcomes: Outcomes::default() })
            .outcomes
            .record(state, count);
    }
    let mut agents: Vec<_> = agents.into_values().collect();
    let active_agents = agents.len();
    agents.sort_by(|a, b| b.outcomes.runs.cmp(&a.outcomes.runs).then(a.agent_id.cmp(&b.agent_id)));
    agents.truncate(20);
    Ok(Recap {
        start: start.to_string(),
        through: end.to_string(),
        today: today.to_string(),
        timezone: workspace.timezone,
        messages: daily.iter().sum(),
        active_days: daily.iter().filter(|&&n| n > 0).count(),
        daily,
        active_agents,
        agents,
        outcomes,
    })
}

fn review(c: &Ctx, period: RecapPeriod) -> Result<Recap> {
    let ws = c.workspace()?;
    if c.model_request().is_some() || c.approval().is_some() {
        return Err(nothing_here());
    }
    c.read(|db| {
        let snapshot = db.unchecked_transaction()?;
        let who = reader(c, &snapshot, ws)?;
        let recap = compile(c, &snapshot, ws, &who, period)?;
        drop(snapshot);
        // Recheck linked devices and the continuous grant after a long read.
        // The kernel separately checks the agent grant on the way out.
        let current = db.unchecked_transaction()?;
        if reader(c, &current, ws)? != who {
            return Err(nothing_here());
        }
        Ok(recap)
    })
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("conversations.recap", "Review your activity across agents").ui_only(),
        |c: Ctx, period: RecapPeriod| async move {
            c.workspace()?;
            tokio::task::spawn_blocking(move || review(&c, period))
                .await
                .map_err(|e| Error::internal("recap interrupted").detail(e))?
        },
    );
}
