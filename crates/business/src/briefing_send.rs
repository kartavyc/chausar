//! The daily briefing as a notice: at the times the owner chose, in the workspace's time zone,
//! outside their quiet hours, once a day, and only when there is something to say.
//!
//! One row per local day and kind in `briefing_sends` is what keeps it to once a day however often
//! the engine restarts. A briefing whose time passed more than `LATE` ago (the computer was off) is
//! marked missed, never sent late at midnight. The engine keeps the notice; the desktop shell and
//! any open screen show it and mark it shown, whichever is first.

pub mod notices;

use crate::{briefing_text, briefings, util};
use chausar_kernel::machine;
use chausar_kernel::{
    Ctx, Error, JobCtx, JobHandler, Kernel, Ms, NewEvent, NewJob, Op, Outcome, Result, Setup, Tx, new_id,
};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

pub const JOB: &str = "business.briefing";
const MINUTE: Ms = 60_000;
/// How late a briefing may still go out after its time.
pub const LATE: Ms = 3 * 60 * MINUTE;

machine! {
    /// One day's briefing notice.
    BriefingSendMachine: "briefing_send" on "briefing_sends";
    states BriefingSendState {
        Due = "due" ("Its time came; what to do with it is being decided."),
        Ready = "ready" ("Written and waiting to be shown."),
        Shown = "shown" final ("Shown on a screen or as a notification."),
        Nothing = "nothing" final ("Nothing to say that day, so nothing was sent."),
        Missed = "missed" final ("Its time passed while Chausar was not running. It is not sent late."),
        Quiet = "quiet" final ("Its time fell in your quiet hours until it was too late to send."),
    }
    events BriefingSendEvent {
        Write = "write",
        Skip = "skip",
        Miss = "miss",
        Hush = "hush",
        Show = "show",
    }
    Due: Write => Ready, Skip => Nothing, Miss => Missed, Hush => Quiet;
    Ready: Show => Shown;
}

/// When the owner wants it. Times are `HH:MM` in the workspace's time zone.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct BriefingTimes {
    pub morning: bool,
    pub morning_at: String,
    pub evening: bool,
    pub evening_at: String,
    /// No notice from this time until `quiet_to`. Equal times mean no quiet hours.
    pub quiet_from: String,
    pub quiet_to: String,
}
impl Default for BriefingTimes {
    fn default() -> Self {
        BriefingTimes {
            morning: true,
            morning_at: "08:00".into(),
            evening: false,
            evening_at: "18:00".into(),
            quiet_from: "21:00".into(),
            quiet_to: "07:00".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BriefingTimesView {
    #[serde(flatten)]
    pub settings: BriefingTimes,
    /// The workspace's time zone, which the times are in.
    pub timezone: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BriefingNotice {
    pub id: String,
    pub day: String,
    /// `today` or `end_of_day`.
    pub kind: String,
    /// In the workspace's language, like `summary`: a native notice has no screen to translate it.
    pub title: String,
    pub summary: String,
    pub at: Ms,
    /// Which workspace it is about, so a notice from one of several says whose it is.
    pub workspace_id: String,
    pub workspace: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct NoticeId {
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WasShown {
    /// False when another screen or device showed it first.
    pub shown: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct HomeSince {
    /// When the owner last looked, to say what happened since.
    #[serde(default)]
    pub since: Option<Ms>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct HomeBriefing {
    #[serde(flatten)]
    pub briefing: briefings::Briefing,
    /// The figure that decides the morning or evening version: the evening time when it is on, six
    /// in the evening otherwise.
    pub evening_from: String,
}

fn minutes(hhmm: &str) -> Option<i64> {
    let (h, m) = hhmm.split_once(':')?;
    let (h, m): (i64, i64) = (h.parse().ok()?, m.parse().ok()?);
    ((0..24).contains(&h) && (0..60).contains(&m) && hhmm.len() == 5).then_some(h * 60 + m)
}

pub fn settings(c: &Connection, ws: &str) -> Result<BriefingTimes> {
    let v: Option<String> = c
        .query_row("SELECT value FROM briefing_settings WHERE workspace_id=?", [ws], |r| r.get(0))
        .optional()?;
    Ok(v.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default())
}

fn save(tx: &Tx, ws: &str, s: &BriefingTimes) -> Result<()> {
    if minutes(&s.morning_at).is_none() {
        return Err(Error::invalid("The morning time needs to be a time like 08:00."));
    }
    if minutes(&s.evening_at).is_none() {
        return Err(Error::invalid("The evening time needs to be a time like 18:00."));
    }
    if minutes(&s.quiet_from).is_none() || minutes(&s.quiet_to).is_none() {
        return Err(Error::invalid("Quiet hours need times like 21:00 and 07:00."));
    }
    tx.execute(
        "INSERT INTO briefing_settings(workspace_id, value, updated_at) VALUES(?,?,?)
         ON CONFLICT(workspace_id) DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at",
        params![ws, serde_json::to_string(s)?, tx.now],
    )?;
    // Look again now: a time moved earlier, or a briefing switched on, counts from today.
    let id = schedule(tx, ws)?;
    tx.execute("UPDATE jobs SET run_at=min(run_at, ?) WHERE id=? AND state='queued'", params![tx.now, id])?;
    tx.emit(NewEvent::new(ws, "briefings", "settings", ws, json!({})))?;
    Ok(())
}

pub fn schedule(tx: &Tx, ws: &str) -> Result<String> {
    tx.enqueue(NewJob::new(ws, JOB, json!({})).dedupe(format!("{JOB}:{ws}")).attempts(3))
}

/// When the quiet hours that `now` is in end, if it is in them.
fn quiet_until(p: &util::Place, s: &BriefingTimes, now: Ms) -> Option<Ms> {
    let (from, to) = (minutes(&s.quiet_from)?, minutes(&s.quiet_to)?);
    if from == to {
        return None;
    }
    let day = p.day(now);
    let m = (now - p.start_of(day)) / MINUTE;
    let quiet = if from < to { (from..to).contains(&m) } else { m >= from || m < to };
    if !quiet {
        return None;
    }
    let end_day = if from > to && m >= from { day + chrono::Days::new(1) } else { day };
    Some(p.start_of(end_day) + to * MINUTE)
}

fn kinds(s: &BriefingTimes) -> [(&'static str, bool, i64); 2] {
    [
        ("today", s.morning, minutes(&s.morning_at).unwrap_or(8 * 60)),
        ("end_of_day", s.evening, minutes(&s.evening_at).unwrap_or(18 * 60)),
    ]
}

/// Write what is due for this workspace at `now` and say when to look next. Safe to run any number
/// of times: a day and kind is decided once.
pub fn tick(tx: &Tx, ws: &str, now: Ms) -> Result<Ms> {
    let p = util::place(tx, ws)?;
    let s = settings(tx, ws)?;
    let today = p.day(now);
    let day = util::fmt_date(today);
    let mut next = p.start_of(today + chrono::Days::new(1)) + 24 * 60 * MINUTE;
    for (kind, on, at) in kinds(&s) {
        let due = p.start_of(today) + at * MINUTE;
        let tomorrow = p.start_of(today + chrono::Days::new(1)) + at * MINUTE;
        if !on {
            continue;
        }
        if now < due {
            next = next.min(due);
            continue;
        }
        next = next.min(tomorrow);
        let decided: bool = tx
            .query_row(
                "SELECT 1 FROM briefing_sends WHERE workspace_id=? AND day=? AND kind=?",
                params![ws, day, kind],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        if decided {
            continue;
        }
        let state = if now >= due + LATE {
            "missed"
        } else if let Some(end) = quiet_until(&p, &s, now) {
            if end < due + LATE {
                next = next.min(end);
                continue;
            }
            "quiet"
        } else {
            "ready"
        };
        let summary = if state == "ready" {
            briefing_text::notice_in(&briefings::facts(tx, ws, now, kind)?, &workspace_words(tx, ws)?.1)
        } else {
            None
        };
        let state = if state == "ready" && summary.is_none() { "nothing" } else { state };
        let id = new_id("brf");
        tx.execute(
            "INSERT INTO briefing_sends(id, workspace_id, day, kind, state, summary, created_at, updated_at) VALUES(?,?,?,?,'due',?,?,?)",
            params![id, ws, day, kind, summary, now, now],
        )?;
        // One row a day and kind, and the transition says why it went the way it did.
        let (event, why) = match state {
            "ready" => (BriefingSendEvent::Write, "written for its time"),
            "missed" => (BriefingSendEvent::Miss, "more than three hours late, as when the computer was off"),
            "quiet" => (BriefingSendEvent::Hush, "in quiet hours until it was too late"),
            _ => (BriefingSendEvent::Skip, "nothing to say"),
        };
        tx.advance::<BriefingSendMachine>(&id, event, Some(why))?;
        if state == "ready" {
            tx.emit(NewEvent::new(ws, "briefings", "ready", &id, json!({"kind": kind, "day": day})))?;
        }
    }
    Ok(next)
}

/// Notices of today not yet shown anywhere.
pub fn waiting(c: &Connection, ws: &str, now: Ms) -> Result<Vec<BriefingNotice>> {
    let day = util::fmt_date(util::place(c, ws)?.day(now));
    let (name, language) = workspace_words(c, ws)?;
    let mut q = c.prepare(
        "SELECT id, day, kind, summary, created_at FROM briefing_sends WHERE workspace_id=? AND day=? AND state='ready' ORDER BY created_at",
    )?;
    Ok(q.query_map(params![ws, day], |r| {
        let kind: String = r.get(2)?;
        Ok(BriefingNotice {
            id: r.get(0)?,
            day: r.get(1)?,
            title: briefing_text::notice_title(&kind, &language).into(),
            kind,
            summary: r.get(3)?,
            at: r.get(4)?,
            workspace_id: ws.into(),
            workspace: name.clone(),
        })
    })?
    .collect::<rusqlite::Result<_>>()?)
}

/// The workspace's name and language (`en` or `hi`).
fn workspace_words(c: &Connection, ws: &str) -> Result<(String, String)> {
    Ok(c.query_row("SELECT name, language FROM workspaces WHERE id=?", [ws], |r| Ok((r.get(0)?, r.get(1)?)))?)
}

struct Job;
#[async_trait::async_trait]
impl JobHandler for Job {
    async fn run(&self, j: JobCtx) -> Result<Outcome> {
        let ws = j.workspace()?.to_string();
        let now = j.k.now();
        let next = j.write(|tx| tick(tx, &ws, now))?;
        Ok(Outcome::Again { at: next.max(now + MINUTE) })
    }
}

/// Start the briefing job for every active workspace.
pub fn schedule_all(k: &Kernel) -> Result<()> {
    let ids: Vec<String> = k.db().read(|c| {
        let mut q = c.prepare("SELECT id FROM workspaces WHERE state='active'")?;
        Ok(q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    })?;
    for ws in ids {
        k.db().write(|tx| schedule(tx, &ws).map(|_| ()))?;
    }
    Ok(())
}

pub fn register(s: &mut Setup) {
    s.machine::<BriefingSendMachine>();
    s.job(JOB, Job);
    let o = &mut s.ops;
    o.add(
        Op::read("briefings.home", "Today on Home").facts_in(crate::says::of("briefings.home"))
            .describe("The morning briefing, or the end of the day after the evening time, with what happened since `since`. Figures only, never a written summary."),
        |c: Ctx, i: HomeSince| async move {
            let ws = c.workspace()?.to_string();
            let now = c.k.now();
            let (s, p) = c.read(|db| Ok((settings(db, &ws)?, util::place(db, &ws)?)))?;
            let evening_from = if s.evening { s.evening_at.clone() } else { "18:00".into() };
            let after = (now - p.start_of(p.day(now))) / MINUTE >= minutes(&evening_from).unwrap_or(18 * 60);
            let kind = if after { "end_of_day" } else { "today" };
            // Home shows the figures themselves, each linked to its records; no model is asked here.
            let briefing = c.read(|db| briefings::facts_since(db, &ws, now, kind, i.since))?;
            Ok(HomeBriefing { briefing, evening_from })
        },
    );
    o.add(
        Op::read("notices.list", "What the computer may tell you by itself")
            .facts_in(crate::says::of("notices.list"))
            .describe("One notice per open thing in this workspace: requests waiting for a yes (several at once are one), the daily briefing, a flood of enquiries, a watched thing that changed. A settled thing is no longer listed. Says whether it is the quiet hours.")
            .ui_only(),
        |c: Ctx, i: notices::NoticesAsk| async move { notices::now(&c, i).await },
    );
    o.add(
        Op::write("notices.claim", "Claim an AI sign-in notice").ui_only(),
        |c: Ctx, i: NoticeId| async move { Ok(notices::claim(&c, &i.id)?.map(|shown| WasShown { shown })) },
    );
    o.add(
        Op::read("briefings.settings", "When the daily briefing comes")
            .facts_in(crate::says::of("briefings.settings"))
            .ui_only(),
        |c: Ctx, _: chausar_kernel::Empty| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| {
                Ok(BriefingTimesView {
                    settings: settings(db, &ws)?,
                    timezone: util::place(db, &ws)?.tz.name().to_string(),
                })
            })
        },
    );
    o.add(
        Op::write("briefings.settings_save", "Change when the daily briefing comes")
            .facts_in(crate::says::of("briefings.settings_save"))
            .ui_only(),
        |c: Ctx, i: BriefingTimes| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| save(tx, &ws, &i))?;
            c.read(|db| {
                Ok(BriefingTimesView {
                    settings: settings(db, &ws)?,
                    timezone: util::place(db, &ws)?.tz.name().to_string(),
                })
            })
        },
    );
    o.add(
        Op::read("briefings.notices", "Briefings waiting to be shown")
            .facts_in(crate::says::of("briefings.notices"))
            .ui_only(),
        |c: Ctx, _: chausar_kernel::Empty| async move {
            let ws = c.workspace()?.to_string();
            let now = c.k.now();
            c.read(|db| waiting(db, &ws, now))
        },
    );
    o.add(
        Op::write("briefings.notice_shown", "Mark a briefing as shown")
            .facts_in(crate::says::of("briefings.notice_shown"))
            .ui_only()
            .idempotent(),
        |c: Ctx, i: NoticeId| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                let state: Option<String> = tx
                    .query_row(
                        "SELECT state FROM briefing_sends WHERE workspace_id=? AND id=?",
                        params![ws, i.id],
                        |r| r.get(0),
                    )
                    .optional()?;
                match state.as_deref() {
                    None => Err(Error::not_found("briefing", &i.id)),
                    Some("ready") => {
                        tx.advance::<BriefingSendMachine>(&i.id, BriefingSendEvent::Show, None)?;
                        Ok(WasShown { shown: true })
                    }
                    Some(_) => Ok(WasShown { shown: false }),
                }
            })
        },
    );
}
