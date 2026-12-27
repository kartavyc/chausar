//! An observation of a single booking, never a reschedule or a source of approval.
use super::{Event, EventState, RemoteEvent, calendar, event, hub, managed};
use crate::{
    adapters,
    connection::{self, Connection},
    content_hash,
};
use chausar_kernel::{
    Actor, Code, Ctx, Effect, Error, Ms, NewEvent, Op, Result, Setup,
    rusqlite::{Connection as Db, OptionalExtension, params},
};
use managed::BookingConcern;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Deserialize, JsonSchema)]
struct BookingIds {
    ids: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
struct BookingRequest {
    id: String,
    /// The version shown to this owner by calendar.booking_status.
    version: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum BookingFinding {
    Matches,
    Changed,
    Cancelled,
    Unavailable,
}

// Nothing learned from the provider other than its time and how the booking differs.
#[derive(Serialize, Deserialize, JsonSchema)]
struct BookingObservation {
    checked_at: Ms,
    finding: BookingFinding,
    all_day: bool,
    moved_start: Option<Ms>,
    moved_end: Option<Ms>,
    guests_changed: bool,
    details_changed: bool,
}

#[derive(Serialize, JsonSchema)]
struct BookingStatus {
    id: String,
    version: Option<String>,
    /// The synced copy already differs from the service's confirmed reservation.
    saved_mismatch: bool,
    last: Option<BookingObservation>,
}

fn owner(c: &Ctx) -> Result<&str> {
    if !matches!(c.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can check a calendar booking."));
    }
    c.workspace()
}

fn guests(items: &[String]) -> Vec<String> {
    let mut emails: Vec<_> = items.iter().map(|s| s.trim().to_lowercase()).collect();
    emails.sort_unstable();
    emails
}

fn compare(saved: &Event, found: &RemoteEvent, now: Ms) -> BookingObservation {
    let mut out = BookingObservation {
        checked_at: now,
        finding: BookingFinding::Matches,
        all_day: false,
        moved_start: None,
        moved_end: None,
        guests_changed: false,
        details_changed: false,
    };
    if found.cancelled {
        out.finding = BookingFinding::Cancelled;
        return out;
    }
    let moved =
        saved.start_at != found.start_at || saved.end_at != found.end_at || saved.all_day != found.all_day;
    out.all_day = found.all_day;
    if moved && !found.all_day {
        out.moved_start = Some(found.start_at);
        out.moved_end = Some(found.end_at);
    }
    out.guests_changed = guests(&saved.attendees) != guests(&found.attendees);
    out.details_changed = saved.title != found.title
        || saved.all_day != found.all_day
        || saved.busy != found.busy
        || saved.description.as_deref().unwrap_or_default()
            != found.description.as_deref().unwrap_or_default()
        || saved.location.as_deref().unwrap_or_default() != found.location.as_deref().unwrap_or_default();
    if moved || out.guests_changed || out.details_changed {
        out.finding = BookingFinding::Changed;
    }
    out
}

impl BookingObservation {
    fn concern(&self) -> Option<BookingConcern> {
        Some(match self.finding {
            BookingFinding::Matches => return None,
            BookingFinding::Cancelled => BookingConcern::Cancelled,
            BookingFinding::Unavailable => BookingConcern::Unavailable,
            BookingFinding::Changed if self.all_day || self.moved_start.is_some() => BookingConcern::Moved,
            BookingFinding::Changed if self.guests_changed => BookingConcern::Guests,
            BookingFinding::Changed => BookingConcern::Details,
        })
    }
}

struct Target {
    version: String,
    row: Connection,
    calendar: String,
    external: String,
    expected: Event,
    saved_mismatch: bool,
}

// A service-owned event has a separate confirmed time. A previous calendar
// sync must never erase a discrepancy by changing the copy we compare to.
fn target(c: &Ctx, db: &Db, ws: &str, saved: &Event) -> Result<Target> {
    let cal = calendar(db, ws, &saved.calendar_id)?;
    let dst = managed::destination(db, ws, &saved.calendar_id)?;
    let row = connection::get(db, ws, cal.connection_id.as_deref().ok_or_else(managed::changed)?)?;
    let calendar = managed::external(db, ws, &cal)?;
    let external = saved.external_id.clone().ok_or_else(managed::changed)?;
    for id in [&calendar, &external] {
        if matches!(id.as_str(), "." | "..") || id.trim().is_empty() || id.chars().any(char::is_control) {
            return Err(managed::changed());
        }
    }
    let expected = if managed::managed(saved) {
        let source = c.k.ext::<managed::CalendarReview>().ok_or_else(managed::changed)?;
        (source.0)(db, ws, saved, &dst)?
    } else {
        saved.clone()
    };
    let saved_mismatch = saved.state == EventState::Cancelled
        || saved.title != expected.title
        || saved.start_at != expected.start_at
        || saved.end_at != expected.end_at
        || saved.all_day != expected.all_day
        || saved.busy != expected.busy
        || saved.attendees != expected.attendees
        || saved.location.as_deref().unwrap_or_default() != expected.location.as_deref().unwrap_or_default()
        || saved.description.as_deref().unwrap_or_default()
            != expected.description.as_deref().unwrap_or_default();
    let version = content_hash(&json!([
        ws,
        saved,
        expected,
        dst.fingerprint,
        row.account,
        row.updated_at,
        row.config,
        cal.timezone
    ]));
    Ok(Target { version, row, calendar, external, expected, saved_mismatch })
}

fn status(c: &Ctx, db: &Db, ws: &str, id: String) -> Result<BookingStatus> {
    let saved = event(db, ws, &id)?;
    let Ok(t) = target(c, db, ws, &saved) else {
        return Ok(BookingStatus {
            id,
            version: None,
            saved_mismatch: saved.state == EventState::Cancelled,
            last: None,
        });
    };
    let raw: Option<String> = db
        .query_row(
            "SELECT observation FROM cal_booking_checks WHERE event_id=? AND version=?",
            params![id, t.version],
            |r| r.get(0),
        )
        .optional()?;
    let last = raw.and_then(|s| serde_json::from_str(&s).ok());
    Ok(BookingStatus { id, version: Some(t.version), saved_mismatch: t.saved_mismatch, last })
}

pub(super) fn existing_concern(c: &Ctx, db: &Db, ws: &str, id: &str) -> Result<Option<BookingConcern>> {
    let saved = match event(db, ws, id) {
        Err(e) if e.code == Code::NotFound => return Ok(Some(BookingConcern::Recheck)),
        other => other?,
    };
    if !managed::managed(&saved) {
        return Ok(Some(BookingConcern::Recheck));
    }
    let current = status(c, db, ws, id.to_owned())?;
    if let Some(last) = current.last {
        return Ok(last.concern());
    }
    Ok(if current.version.is_none() {
        Some(BookingConcern::Recheck)
    } else if saved.state == EventState::Cancelled {
        Some(BookingConcern::Cancelled)
    } else if current.saved_mismatch
        || db.query_row("SELECT EXISTS(SELECT 1 FROM cal_booking_checks WHERE event_id=?)", [id], |r| {
            r.get::<_, bool>(0)
        })?
    {
        // A legacy check survived but its version is no longer trusted.
        Some(BookingConcern::Recheck)
    } else {
        None
    })
}

/// Sync is allowed to flag a discrepancy. It is not a deliberate recheck.
pub(super) fn synced(
    c: &Ctx,
    tx: &chausar_kernel::Tx,
    ws: &str,
    id: &str,
    found: &RemoteEvent,
) -> Result<()> {
    let Some(record) = c.k.ext::<managed::CalendarFinding>() else { return Ok(()) };
    let saved = event(tx, ws, id)?;
    if !managed::managed(&saved) {
        return Ok(());
    }
    let concern = match target(c, tx, ws, &saved) {
        Ok(t) => compare(&t.expected, found, tx.now).concern(),
        Err(_) => Some(BookingConcern::Recheck),
    };
    if concern.is_some() {
        (record.0)(tx, ws, &saved, concern)?;
    }
    Ok(())
}

async fn check(c: Ctx, i: BookingRequest) -> Result<BookingStatus> {
    let ws = owner(&c)?;
    let load = |db: &Db| {
        let saved = event(db, ws, &i.id)?;
        let t = target(&c, db, ws, &saved)?;
        if t.version != i.version {
            return Err(managed::changed());
        }
        Ok(t)
    };
    let t = c.read(load)?;
    let hub = hub(&c)?;
    let _guard = hub
        .refresh_lock(&format!("booking:{}", i.id))
        .try_lock_owned()
        .map_err(|_| Error::conflict("This booking is already being checked."))?;
    let conn = hub.conn(&c, t.row)?;
    let result = match conn.row.connector.as_str() {
        "gcal" => adapters::google::single_event(&conn, &t.calendar, &t.external).await,
        "outlook_calendar" => adapters::graph::single_event(&conn, &t.calendar, &t.external).await,
        _ => return Err(managed::changed()),
    };
    c.write(|tx| {
        load(tx)?;
        let observed = match result {
            Ok(ref e)
                if e.external_id == t.external
                    && (e.cancelled || (e.start_at != 0 && e.end_at > e.start_at)) =>
            {
                Some(compare(&t.expected, e, tx.now))
            }
            Err(ref e) if e.code == Code::NotFound => Some(BookingObservation {
                checked_at: tx.now,
                finding: BookingFinding::Unavailable,
                all_day: false,
                moved_start: None,
                moved_end: None,
                guests_changed: false,
                details_changed: false,
            }),
            _ => None,
        };
        tx.execute("DELETE FROM cal_booking_checks WHERE event_id=?", [&i.id])?;
        if let Some(o) = &observed {
            tx.execute(
                "INSERT INTO cal_booking_checks(event_id,version,observation) VALUES(?,?,?)",
                params![i.id, i.version, serde_json::to_string(o)?],
            )?;
        }
        if managed::managed(&t.expected)
            && let Some(record) = c.k.ext::<managed::CalendarFinding>()
        {
            let concern = match &observed {
                Some(o) => o.concern(),
                None => Some(BookingConcern::Recheck),
            };
            (record.0)(tx, ws, &t.expected, concern)?;
        }
        tx.emit(NewEvent::new(ws, "calendar", "booking_checked", &i.id, json!({})))?;
        Ok(observed)
    })?
    .ok_or_else(managed::changed)?;
    c.read(|db| status(&c, db, ws, i.id))
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("calendar.booking_status", "See saved booking checks").ui_only(),
        |c: Ctx, i: BookingIds| async move {
            let ws = owner(&c)?;
            if i.ids.len() > 100 {
                return Err(Error::invalid("Choose up to 100 calendar entries."));
            }
            c.read(|db| i.ids.into_iter().map(|id| status(&c, db, ws, id)).collect::<Result<Vec<_>>>())
        },
    );
    s.ops.add(
        Op::new(Effect::Fetch, "calendar.check_booking", "Check one booking on its original calendar")
            .ui_only(),
        check,
    );
}
