//! Opt-in, in-app reminders for the owner. The calendar is a read-only source.
mod refresh;

use super::{calendar, managed};
use crate::{connection, content_hash};
use chausar_kernel::{
    Actor, Code, Ctx, Effect, Empty, Error, MINUTE, Migration, Ms, Op, Result, Setup, hold, new_id,
    rusqlite::{Connection as Db, OptionalExtension, params},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

pub(crate) use refresh::schedule_all;

pub(crate) const MIGRATION: Migration =
    Migration { module: "calendar", version: 1, sql: include_str!("reminders.sql") };

const RECENT: Ms = 30 * MINUTE;

#[derive(Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Issue {
    Access,
    Connection,
}

struct Source {
    calendar_id: String,
    binding: String,
    revision: String,
    selected_at: Ms,
    checked_at: Option<Ms>,
    issue: Option<Issue>,
}

fn sources(db: &Db, ws: &str) -> Result<Vec<Source>> {
    let mut q = db.prepare_cached(
        "SELECT calendar_id,binding,revision,selected_at,checked_at,issue FROM cal_reminder_sources
         WHERE workspace_id=? ORDER BY calendar_id",
    )?;
    Ok(q.query_map([ws], |r| {
        Ok(Source {
            calendar_id: r.get(0)?,
            binding: r.get(1)?,
            revision: r.get(2)?,
            selected_at: r.get(3)?,
            checked_at: r.get(4)?,
            issue: r
                .get::<_, Option<String>>(5)?
                .map(|s| if s == "access" { Issue::Access } else { Issue::Connection }),
        })
    })?
    .collect::<chausar_kernel::rusqlite::Result<_>>()?)
}

struct Target {
    account: connection::Connection,
    external_id: String,
    binding: String,
}

fn target(db: &Db, ws: &str, id: &str) -> Result<Option<Target>> {
    let cal = calendar(db, ws, id)?;
    let Some(connection_id) = &cal.connection_id else { return Ok(None) };
    let account = match connection::get(db, ws, connection_id) {
        Ok(row) if managed::direct(&row) => row,
        Ok(_) => return Ok(None),
        Err(e) if e.code == Code::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let external_id = managed::external(db, ws, &cal)?;
    if matches!(external_id.as_str(), "." | "..") || external_id.chars().any(char::is_control) {
        return Ok(None);
    }
    let binding = content_hash(&json!([
        ws,
        id,
        account.id,
        account.connector,
        account.account.as_ref().map(|a| &a.id),
        account.config["base_url"],
        external_id,
    ]));
    Ok(Some(Target { account, external_id, binding }))
}

#[derive(Serialize, JsonSchema)]
struct ReminderCalendar {
    id: String,
    name: String,
    account: Option<String>,
    selected: bool,
    available: bool,
    checking: bool,
    issue: Option<Issue>,
}

#[derive(Serialize, JsonSchema)]
struct CalendarReminder {
    id: String,
    calendar_id: String,
    title: String,
    starts_at: Ms,
    due: bool,
    untrusted: bool,
}

#[derive(Serialize, JsonSchema)]
struct CalendarReminders {
    calendars: Vec<ReminderCalendar>,
    reminders: Vec<CalendarReminder>,
}

fn view(c: &Ctx) -> Result<CalendarReminders> {
    let ws = owner(c)?;
    c.read(|db| {
        let selected = sources(db, ws)?;
        let held = hold::is_held(db, ws)?;
        let now = c.k.now();
        let mut rows = db.prepare_cached(
            "SELECT id,name FROM cal_calendars WHERE workspace_id=? AND connection_id IS NOT NULL ORDER BY name,id",
        )?;
        let mut meetings = db.prepare_cached(
            "SELECT id,title,starts_at,starts_at<=?3 FROM cal_reminders
             WHERE workspace_id=?1 AND calendar_id=?2 AND starts_at IS NOT NULL
             AND (starts_at>?3 OR (starts_at>?4 AND alerted_at>=starts_at))",
        )?;
        let mut calendars = Vec::new();
        let mut reminders = Vec::new();
        for row in rows.query_map([ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (id, name) = row?;
            let source = selected.iter().find(|s| s.calendar_id == id);
            let target = target(db, ws, &id)?;
            if source.is_none() && target.is_none() { continue; }
            let available = target.as_ref().is_some_and(|t| source.is_none_or(|s| s.binding == t.binding));
            let issue = if available { source.and_then(|s| s.issue) } else { Some(Issue::Access) };
            if !held && source.is_some() && issue.is_none() {
                for row in meetings.query_map(params![ws, id, now, now - RECENT], |r| {
                    Ok(CalendarReminder { id: r.get(0)?, calendar_id: id.clone(), title: r.get(1)?,
                        starts_at: r.get(2)?, due: r.get(3)?, untrusted: true })
                })? {
                    reminders.push(row?);
                }
            }
            let account = target.as_ref().map(|t| crate::who::account_name(&t.account));
            let checking = available && source.is_some_and(|s| s.checked_at.is_none());
            calendars.push(ReminderCalendar { id, name, account, selected: source.is_some(), available, checking, issue });
        }
        reminders.sort_by(|a,b| (a.starts_at, &a.id).cmp(&(b.starts_at, &b.id)));
        Ok(CalendarReminders { calendars, reminders })
    })
}

#[derive(Deserialize, JsonSchema)]
struct SetReminderCalendar {
    calendar_id: String,
    enabled: bool,
}

fn set(c: &Ctx, i: SetReminderCalendar) -> Result<CalendarReminders> {
    let ws = owner(c)?;
    c.write(|tx| {
        let selected = sources(tx, ws)?;
        let old = selected.iter().find(|s| s.calendar_id == i.calendar_id);
        if !i.enabled {
            if old.is_some() {
                tx.execute("DELETE FROM cal_reminder_sources WHERE workspace_id=? AND calendar_id=?", params![ws,i.calendar_id])?;
                refresh::remove_missing(tx, ws, &i.calendar_id, &[])?;
            }
            return Ok(());
        }
        let unavailable = || Error::new(Code::NotAllowedNow, "Refresh the calendar list or reconnect the calendar account.");
        if hold::is_held(tx, ws)? { return Err(unavailable()); }
        let target = target(tx, ws, &i.calendar_id)?.ok_or_else(unavailable)?;
        if let Some(old) = old {
            if target.binding != old.binding { return Err(unavailable()); }
            return refresh::enqueue(tx, ws, &old.revision);
        }
        if selected.len() >= 20 {
            return Err(Error::invalid("Choose up to 20 calendars for private reminders."));
        }
        let revision = new_id("reminder_source");
        tx.execute(
            "INSERT INTO cal_reminder_sources(calendar_id,workspace_id,binding,revision,selected_at) VALUES(?,?,?,?,?)",
            params![i.calendar_id,ws,target.binding,revision,tx.now],
        )?;
        refresh::enqueue(tx, ws, &revision)
    })?;
    view(c)
}

fn owner(c: &Ctx) -> Result<&str> {
    if c.actor != Actor::Owner {
        return Err(Error::new(Code::Denied, "Only the owner can manage private calendar reminders."));
    }
    c.workspace()
}

pub(super) fn register(s: &mut Setup) {
    refresh::register_job(s);
    s.ops.add(
        Op::read("calendar.private_reminders", "See private meeting reminders").ui_only(),
        |c: Ctx, _: Empty| async move { view(&c) },
    );
    s.ops.add(
        Op::write("calendar.private_reminder_source", "Choose a calendar for private meeting reminders")
            .ui_only(),
        |c: Ctx, i: SetReminderCalendar| async move { set(&c, i) },
    );
    s.ops.add(
        Op::new(Effect::Fetch, "calendar.refresh_private_reminders", "Refresh private meeting reminders")
            .ui_only(),
        |c: Ctx, _: Empty| async move {
            let ws = owner(&c)?;
            for source in c.read(|db| sources(db, ws))? {
                refresh::check(&c, ws, &source.revision).await?;
            }
            view(&c)
        },
    );
}
