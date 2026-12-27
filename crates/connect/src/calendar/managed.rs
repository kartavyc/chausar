//! A service may reserve time without inviting people. Its original authority is
//! checked again on the exact account after any approval and provider lookups.
use super::{Book, Calendar, Event, RemoteCalendar, RemoteEvent, calendar, hub};
use crate::connection::{Connection, ConnectionState};
use chausar_kernel::{
    Code, Ctx, Error, NewEvent, Result, new_id,
    rusqlite::{self, params},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct DirectCalendar {
    pub id: String,
    pub name: String,
    pub connector: String,
    pub account: String,
    /// A change of account or remote calendar invalidates a saved choice.
    pub fingerprint: String,
}

pub enum Change<'a> {
    Book(&'a Book),
    Cancel(&'a Event),
}
pub struct CalendarGuard(pub fn(&Ctx, &str, &DirectCalendar, Change<'_>) -> Result<()>);

fn unavailable() -> Error {
    Error::new(Code::NotAllowedNow, "The selected calendar is no longer available for writing.")
        .recovery("Check the account and refresh its calendar list.")
}

pub(super) fn direct(row: &Connection) -> bool {
    matches!(row.connector.as_str(), "gcal" | "outlook_calendar")
        && row.state == ConnectionState::Ready
        && row.belongs_to.is_none()
        && !row.orphaned
        && row.account.as_ref().is_some_and(|a| !a.id.trim().is_empty())
}

pub fn destination(db: &rusqlite::Connection, ws: &str, id: &str) -> Result<DirectCalendar> {
    let cal = calendar(db, ws, id)?;
    let conn = cal.connection_id.as_deref().ok_or_else(unavailable)?;
    let row = crate::connection::get(db, ws, conn)?;
    if !direct(&row) || !cal.writable {
        return Err(unavailable());
    }
    let ext = external(db, ws, &cal)?;
    Ok(DirectCalendar {
        id: cal.id,
        name: cal.name,
        account: crate::who::account_name(&row),
        fingerprint: crate::content_hash(&json!([
            ws,
            row.id,
            row.connector,
            row.account.as_ref().map(|a| &a.id),
            ext,
            row.config["base_url"]
        ])),
        connector: row.connector,
    })
}

pub fn choices(db: &rusqlite::Connection, ws: &str) -> Result<Vec<DirectCalendar>> {
    Ok(super::calendars(db, ws)?.into_iter().filter_map(|cal| destination(db, ws, &cal.id).ok()).collect())
}

pub(super) fn external(db: &rusqlite::Connection, ws: &str, cal: &Calendar) -> Result<String> {
    let id: Option<String> = db.query_row(
        "SELECT external_id FROM cal_calendars WHERE workspace_id=? AND id=?",
        params![ws, cal.id],
        |r| r.get(0),
    )?;
    id.filter(|v| !v.trim().is_empty()).ok_or_else(unavailable)
}

pub(super) async fn list(ctx: &Ctx, row: &Connection) -> Result<Vec<RemoteCalendar>> {
    let hub = hub(ctx)?;
    let mut pages = super::ingest::Pages::default();
    let mut calendars = Vec::new();
    loop {
        super::verify_sync_read(ctx, row)?;
        let input = pages.cursor().map_or_else(|| json!({}), |cursor| json!({"cursor":cursor}));
        let mut page = crate::tools::run(ctx, &hub, row.clone(), "calendars", input).await?;
        let cals: Vec<RemoteCalendar> =
            serde_json::from_value(page["calendars"].take()).map_err(|_| unavailable())?;
        if cals.iter().any(|c| c.external_id.trim().is_empty()) {
            return Err(unavailable());
        }
        calendars.extend(cals);
        pages.advance(&page["next"])?;
        if pages.complete() {
            return Ok(calendars);
        }
    }
}

/// Discover only the names on one explicitly chosen account. No inbox, no event import.
pub(super) async fn discover(ctx: &Ctx, id: &str) -> Result<Vec<DirectCalendar>> {
    let ws = ctx.workspace()?;
    let row = ctx.read(|c| crate::connection::get(c, ws, id))?;
    if !direct(&row) {
        return Err(unavailable());
    }
    let available = list(ctx, &row).await?;
    ctx.write(|tx|{
        let current=crate::connection::get(tx,ws,id)?;
        if !direct(&current)||current.connector!=row.connector||current.config["base_url"]!=row.config["base_url"]||current.account.as_ref().map(|a|&a.id)!=row.account.as_ref().map(|a|&a.id){return Err(unavailable())}
        tx.execute("UPDATE cal_calendars SET writable=0 WHERE workspace_id=? AND connection_id=?",params![ws,id])?;
        for rc in available {
            let tz=rc.timezone.unwrap_or_else(||crate::inbox::timezone(tx,ws));
            tx.execute(
                "INSERT INTO cal_calendars(id,workspace_id,connection_id,external_id,name,timezone,color,is_primary,writable,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?10)
                 ON CONFLICT(workspace_id,connection_id,external_id) WHERE connection_id IS NOT NULL DO UPDATE SET name=?5, timezone=?6, color=?7, is_primary=?8, writable=?9, updated_at=?10",
                params![new_id("cal"),ws,id,rc.external_id,rc.name,tz,rc.color,rc.primary,rc.writable,tx.now])?;
        }
        tx.emit(NewEvent::new(ws,"calendar","refreshed",id,json!({})))?;
        choices(tx,ws)
    })
}

pub(super) fn managed(e: &Event) -> bool {
    e.origin.starts_with("key:managed:")
}

pub(super) fn check(ctx: &Ctx, cal: &Calendar, change: Change<'_>) -> Result<Option<DirectCalendar>> {
    let key = match &change {
        Change::Book(i) => i.key.as_str(),
        Change::Cancel(e) => e.origin.strip_prefix("key:").unwrap_or_default(),
    };
    let Some(key) = key.strip_prefix("managed:") else { return Ok(None) };
    let ws = ctx.workspace()?;
    let target = ctx.read(|db| destination(db, ws, &cal.id))?;
    let guard = ctx.k.ext::<CalendarGuard>().ok_or_else(unavailable)?;
    (guard.0)(ctx, key, &target, change)?;
    Ok(Some(target))
}

pub(crate) fn changed() -> Error {
    Error::conflict(
        "The calendar entry changed or could not be verified. Check it in the calendar before trying again.",
    )
}

/// Never rely on yesterday's sync to decide today's availability or guest list.
/// No network calls happen when rendering a card or considering an approval.
pub(super) async fn verify(ctx: &Ctx, row: &Connection, external: &str, change: Change<'_>) -> Result<()> {
    let calendars = list(ctx, row).await?;
    if !calendars.iter().any(|c| c.external_id == external && c.writable) {
        return Err(unavailable());
    }
    let (from, to, expected) = match change {
        Change::Book(i) => (i.start_at, i.ends(), None),
        Change::Cancel(e) => (e.start_at, e.end_at, Some(e)),
    };
    let mut cursor = None;
    let mut seen = false;
    for _ in 0..20 {
        let mut input = json!({"calendar_id":external,"from":from,"to":to});
        if let Some(next) = cursor {
            input["cursor"] = Value::String(next)
        }
        let mut page = crate::tools::run(ctx, &hub(ctx)?, row.clone(), "events", input).await?;
        let events: Vec<RemoteEvent> =
            serde_json::from_value(page["events"].take()).map_err(|_| changed())?;
        for e in events {
            if let Some(was) = expected {
                if Some(e.external_id.as_str()) == was.external_id.as_deref() {
                    if seen
                        || !e.attendees.is_empty()
                        || e.cancelled
                        || e.start_at != from
                        || e.end_at != to
                        || e.title != was.title
                        || e.location.as_deref().is_some_and(|s| !s.is_empty())
                        || e.description.as_deref().is_some_and(|s| !s.is_empty())
                        || e.all_day
                    {
                        return Err(changed());
                    }
                    seen = true;
                }
            } else if !e.cancelled
                && e.busy
                && (e.start_at >= e.end_at || e.all_day || (e.start_at < to && e.end_at > from))
            {
                return Err(Error::conflict(
                    "The selected calendar is busy at that time. Choose another time or clear the overlap.",
                ));
            }
        }
        match &page["next"] {
            Value::Null => return if expected.is_none() || seen { Ok(()) } else { Err(changed()) },
            Value::String(s) if !s.is_empty() => cursor = Some(s.clone()),
            _ => return Err(changed()),
        }
    }
    Err(changed())
}

/// Returns the original confirmed time only for a still-linked reservation.
pub type ReviewSource = fn(&rusqlite::Connection, &str, &Event, &DirectCalendar) -> Result<Event>;
pub struct CalendarReview(pub ReviewSource);

/// Only the reason a linked reservation needs review. No provider text, guest
/// identities or suggested times leave the booking comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BookingConcern {
    Cancelled,
    Moved,
    Guests,
    Details,
    Unavailable,
    Recheck,
}

/// Only a fresh direct check on the original account can report a clean match.
/// Ordinary sync may flag a difference but cannot clear one.
pub type RecordReview = fn(&chausar_kernel::Tx, &str, &Event, Option<BookingConcern>) -> Result<()>;
pub struct CalendarFinding(pub RecordReview);

/// For services upgrading from before reviews were tracked, or for an event
/// synced between booking and the service attaching the event ID.
pub fn existing_concern(
    c: &Ctx,
    db: &rusqlite::Connection,
    ws: &str,
    id: &str,
) -> Result<Option<BookingConcern>> {
    super::check::existing_concern(c, db, ws, id)
}
