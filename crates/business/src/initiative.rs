//! Private Home suggestions. Only an owner looking at Home can claim slots.
//! Never run an agent, grant access, turn on a schedule or share chat text.
mod evidence;
mod follow_ups;

use crate::{briefing_send, says, util};
use chausar_kernel::{
    Actor, Code, Ctx, Empty, Error, Ms, NewEvent, Op, Result, Setup, Tx, base, hold, machine, new_id,
};
use chrono::{Days, TimeZone};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

machine! {
    /// A suggestion can be dismissed without settling its source.
    HomeUpdateMachine: "home_update" on "briefing_updates";
    states HomeUpdateState {
        Shown = "shown" ("Offered on Home."),
        Dismissed = "dismissed" final ("Hidden on Home for this evidence."),
    }
    events HomeUpdateEvent { Dismiss = "dismiss" }
    Shown: Dismiss => Dismissed;
}

#[derive(Serialize, JsonSchema)]
struct PrimaryAgent {
    /// No choice yet means the existing lead answers new Home chats.
    agent_id: Option<String>,
    available: bool,
    daily: i64,
    snooze_until: Option<Ms>,
    quiet: bool,
    quiet_from: String,
    quiet_to: String,
    revision: i64,
}

#[derive(Deserialize, JsonSchema)]
struct ChoosePrimary {
    expected: i64,
    agent_id: String,
    daily: i64,
    /// True pauses until tomorrow in the workspace. False resumes now.
    /// Leave out to keep the current pause.
    #[serde(default)]
    snooze: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
struct HomeUpdates {
    expected: i64,
}

#[derive(Deserialize, JsonSchema)]
struct DismissHomeUpdate {
    id: String,
    expected: i64,
}

#[derive(Serialize, JsonSchema)]
struct DailyUpdate {
    id: String,
    #[serde(flatten)]
    evidence: evidence::Source,
}

fn owner(c: &Ctx) -> Result<&str> {
    let ws = c.workspace()?;
    if !matches!(c.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can manage daily updates on Home."));
    }
    Ok(ws)
}

fn active(db: &Connection, ws: &str, agent: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM agents WHERE workspace_id=? AND id=? AND state='active' AND hidden=0)",
        [ws, agent],
        |r| r.get(0),
    )?)
}

fn primary(db: &Connection, ws: &str, now: Ms) -> Result<PrimaryAgent> {
    let p = util::place(db, ws)?;
    let times = briefing_send::settings(db, ws)?;
    // Use wall time, not minutes since midnight, even when the clocks change.
    let at =
        p.tz.timestamp_millis_opt(now)
            .single()
            .ok_or_else(|| Error::invalid("Check the time on this computer."))?
            .format("%H:%M")
            .to_string();
    let (from, to) = (times.quiet_from, times.quiet_to);
    let quiet = if from < to { at >= from && at < to } else { from != to && (at >= from || at < to) };
    let (agent_id, daily, until, revision): (Option<String>, i64, Option<Ms>, i64) = db
        .query_row(
            "SELECT agent_id,daily,snooze_until,revision FROM briefing_primary WHERE workspace_id=?",
            [ws],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?
        .unwrap_or_default();
    let available = matches!(base::workspace(db, ws)?.state, base::WorkspaceState::Active)
        && !hold::is_held(db, ws)?
        && match &agent_id {
            Some(id) => active(db, ws, id)?,
            None => true,
        };
    Ok(PrimaryAgent {
        agent_id,
        daily,
        revision,
        available,
        quiet,
        quiet_from: from,
        quiet_to: to,
        snooze_until: until.filter(|end| *end > now),
    })
}

fn check(value: &PrimaryAgent, expected: i64) -> Result<()> {
    if value.revision != expected {
        return Err(Error::conflict(
            "The primary agent or daily updates changed. Review your choices again.",
        ));
    }
    Ok(())
}

fn save(tx: &Tx, ws: &str, i: ChoosePrimary) -> Result<PrimaryAgent> {
    let current = primary(tx, ws, tx.now)?;
    check(&current, i.expected)?;
    if !matches!(i.daily, 0 | 1 | 3) {
        return Err(Error::invalid("Choose no updates, one or three a day."));
    }
    if !active(tx, ws, &i.agent_id)? {
        return Err(Error::invalid("Choose an active agent in this workspace."));
    }
    let p = util::place(tx, ws)?;
    let until = match (i.daily, i.snooze) {
        (0, _) | (_, Some(false)) => None,
        (_, Some(true)) => Some(p.start_of(p.day(tx.now) + Days::new(1))),
        (_, None) => current.snooze_until,
    };
    tx.execute(
        "INSERT INTO briefing_primary(workspace_id,agent_id,daily,snooze_until,revision)
         VALUES(?,?,?,?,1) ON CONFLICT(workspace_id) DO UPDATE SET agent_id=excluded.agent_id,
         daily=excluded.daily,snooze_until=excluded.snooze_until,revision=revision+1",
        params![ws, i.agent_id, i.daily, until],
    )?;
    tx.emit(NewEvent::new(ws, "briefings", "primary_changed", ws, json!({})))?;
    primary(tx, ws, tx.now)
}

fn updates(tx: &Tx, ws: &str, expected: i64) -> Result<Vec<DailyUpdate>> {
    let choice = primary(tx, ws, tx.now)?;
    check(&choice, expected)?;
    let Some(agent) = choice.agent_id else { return Ok(vec![]) };
    if !choice.available || choice.daily == 0 || choice.snooze_until.is_some() || choice.quiet {
        return Ok(vec![]);
    }
    let p = util::place(tx, ws)?;
    let today = p.day(tx.now);
    let day = util::fmt_date(today);
    let start = p.start_of(today);
    let next = p.start_of(today + Days::new(1));
    // Count the old local day as well as the new one when time zones overlap.
    // Moving the clock back cannot free a spent slot or reveal a future one.
    let used: i64 = tx.query_row(
        "SELECT COUNT(*) FROM briefing_updates WHERE workspace_id=? AND (day=? OR shown_at>=? OR reset_at>?)",
        params![ws, day, start, tx.now],
        |r| r.get(0),
    )?;
    let mut left = choice.daily - used;
    let mut items = Vec::new();
    let mut unseen = Vec::new();
    let mut seen = tx.prepare_cached(
        "SELECT id, day, shown_at, state, snooze_until, reset_at FROM briefing_updates
         WHERE workspace_id=? AND fingerprint=?",
    )?;
    for source in evidence::fresh(tx, ws, today, &agent, evidence::View::Home)? {
        if items.len() == choice.daily as usize {
            break;
        }
        let fingerprint = source.fingerprint();
        let prior = seen
            .query_row(params![ws, fingerprint], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Ms>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<Ms>>(4)?,
                    r.get::<_, Ms>(5)?,
                ))
            })
            .optional()?;
        match prior {
            Some((id, d, at, state, None, _)) if d == day && at <= tx.now && state == "shown" => {
                items.push(DailyUpdate { id, evidence: source });
            }
            Some((id, d, at, state, Some(until), reset))
                if at <= tx.now && state == "shown" && until <= tx.now =>
            {
                // A slot already counted above (including overlapping local days)
                // costs nothing more. Otherwise wait if today's budget is full.
                if d != day && at < start && reset <= tx.now {
                    if left <= 0 {
                        continue;
                    }
                    left -= 1;
                }
                // Consume even a same-day snooze so it cannot recur tomorrow.
                // Keep the original recipient and the later reset across zone changes.
                tx.execute(
                    "UPDATE briefing_updates SET day=?,shown_at=?,reset_at=max(reset_at,?),
                     snooze_until=NULL,updated_at=? WHERE workspace_id=? AND id=?",
                    params![day, tx.now, next, tx.now, ws, id],
                )?;
                items.push(DailyUpdate { id, evidence: source });
            }
            None if left > 0 => unseen.push((fingerprint, source)),
            _ => {}
        }
    }
    // Give requested reminders priority over new suggestions.
    for (fingerprint, source) in unseen.into_iter().take(left.max(0) as usize) {
        let id = new_id("upd");
        tx.execute(
            "INSERT INTO briefing_updates(id,workspace_id,fingerprint,day,shown_at,reset_at,state,updated_at,agent_id)
            VALUES(?,?,?,?,?,?,'shown',?,?)",
            params![id, ws, fingerprint, day, tx.now, next, tx.now, agent],
        )?;
        items.push(DailyUpdate { id, evidence: source });
    }
    Ok(items)
}

pub fn register(s: &mut Setup) {
    s.machine::<HomeUpdateMachine>();
    follow_ups::register(s);
    s.ops.add(
        Op::read("briefings.primary", "Check the primary agent for Home")
            .facts_in(says::of("briefings.primary"))
            .ui_only(),
        |c: Ctx, _: Empty| async move {
            let ws = owner(&c)?;
            c.read(|db| primary(db, ws, c.k.now()))
        },
    );
    s.ops.add(
        Op::write("briefings.primary_save", "Choose the primary agent and daily updates")
            .facts_in(says::of("briefings.primary_save"))
            .ui_only(),
        |c: Ctx, i: ChoosePrimary| async move {
            let ws = owner(&c)?;
            c.write(|tx| save(tx, ws, i))
        },
    );
    s.ops.add(
        Op::write("briefings.updates", "Show today's updates on Home")
            .facts_in(says::of("briefings.updates"))
            .ui_only()
            .idempotent(),
        |c: Ctx, i: HomeUpdates| async move {
            let ws = owner(&c)?;
            c.write(|tx| updates(tx, ws, i.expected))
        },
    );
    s.ops.add(
        Op::write("briefings.update_dismiss", "Dismiss this update on Home")
            .facts_in(says::of("briefings.update_dismiss"))
            .ui_only(),
        |c: Ctx, i: DismissHomeUpdate| async move {
            let ws = owner(&c)?;
            c.write(|tx| {
                check(&primary(tx, ws, tx.now)?, i.expected)?;
                tx.query_row(
                    "SELECT 1 FROM briefing_updates WHERE id=? AND workspace_id=?",
                    params![i.id, ws],
                    |_| Ok(()),
                )
                .optional()?
                .ok_or_else(|| Error::not_found("update", &i.id))?;
                tx.advance::<HomeUpdateMachine>(&i.id, HomeUpdateEvent::Dismiss, None)?;
                Ok(())
            })
        },
    );
}
