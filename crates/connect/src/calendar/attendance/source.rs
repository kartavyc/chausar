use super::super::{Calendar, Event, EventState, RemoteEvent, calendar, event, hub, managed};
use crate::{
    adapters,
    connection::{self, Connection},
    content_hash,
    meetings::{link, recall},
};
use chausar_kernel::{Code, Ctx, Error, Result, rusqlite::Connection as Db};
use serde_json::json;

/// The list connector serializes only this fingerprint. The raw conference
/// URL is available only from the exact calendar read within this module.
pub(crate) fn stamp(ws: &str, event: &mut RemoteEvent) {
    if let Some(link) = event.conference.as_deref().and_then(|link| link::parse(ws, link).ok())
        && let Some(revision) = event.revision.as_deref().filter(|v| !v.is_empty())
        && !event.cancelled
        && !event.all_day
    {
        let mut guests = event.attendees.clone();
        guests.sort_unstable();
        event.conference_digest = Some(content_hash(&json!([
            ws,
            link.url.as_str(),
            revision,
            event.external_id,
            event.series_id,
            event.title,
            event.description,
            event.location,
            event.start_at,
            event.end_at,
            guests,
        ])));
    }
}

pub(super) struct Entry {
    pub event: Event,
    pub series: Option<String>,
    pub conference: Option<String>,
    generation: i64,
}

impl Entry {
    pub fn read(db: &Db, ws: &str, id: &str) -> Result<Self> {
        let event = event(db, ws, id)?;
        let (series, conference, generation) = db.query_row(
            "SELECT series_id,conference_digest,attendance_generation FROM cal_events WHERE id=?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        Ok(Self { event, series, conference, generation })
    }
}

pub(super) struct Source {
    pub entry: Entry,
    row: Connection,
    calendar: String,
    external: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum Finding {
    Scheduled,
    Cancelled,
    Changed,
    Unavailable,
    Revoked,
    TooLate,
    AlreadyRequested,
    Requested,
    Unconfirmed,
}

fn unavailable() -> Error {
    Error::new(Code::NotAllowedNow, "Refresh a connected calendar with an accepted online meeting.")
}

pub(super) fn connected(db: &Db, ws: &str, id: &str) -> Result<(Calendar, Connection)> {
    let cal = calendar(db, ws, id)?;
    let row = connection::get(db, ws, cal.connection_id.as_deref().ok_or_else(unavailable)?)?;
    if !matches!(row.connector.as_str(), "gcal" | "outlook_calendar")
        || row.state != connection::ConnectionState::Ready
        || row.orphaned
        || row.belongs_to.is_some()
        || row.account.as_ref().is_none_or(|a| a.id.trim().is_empty())
    {
        return Err(unavailable());
    }
    Ok((cal, row))
}

impl Source {
    pub fn read(db: &Db, ws: &str, id: &str) -> Result<Self> {
        let entry = Entry::read(db, ws, id)?;
        if entry.event.state != EventState::Scheduled || entry.conference.is_none() {
            return Err(unavailable());
        }
        let (cal, row) = connected(db, ws, &entry.event.calendar_id)?;
        let calendar = managed::external(db, ws, &cal)?;
        let external = entry.event.external_id.clone().ok_or_else(unavailable)?;
        for id in [&calendar, &external] {
            if matches!(id.as_str(), "." | "..") || id.trim().is_empty() || id.chars().any(char::is_control) {
                return Err(unavailable());
            }
        }
        Ok(Self { entry, row, calendar, external })
    }

    pub fn occurrence(&self, ws: &str) -> String {
        content_hash(&json!([ws, self.row.id, self.calendar, self.external]))
    }

    pub fn review(&self, c: &Ctx, db: &Db, recall_id: &str, rule_revision: &str) -> Result<(String, String)> {
        let (api, binding) = recall::account_in(c, db, recall_id)?;
        // Bind to the participant and retention settings too, including across an app update.
        let sample = "https://meet.google.com/abc-defg-hij".parse().expect("fixed meeting URL");
        let token = content_hash(&json!([
            "calendar-meeting-v1",
            self.entry.event,
            self.entry.series,
            self.entry.conference,
            self.entry.generation,
            self.row.connector,
            self.row.id,
            self.row.account,
            self.row.config,
            self.calendar,
            rule_revision,
            binding,
            recall::create(&sample),
        ]));
        Ok((token, api.region))
    }

    pub async fn fetch(&self, c: &Ctx) -> std::result::Result<link::Link, Finding> {
        let conn = hub(c).and_then(|hub| hub.conn(c, self.row.clone())).map_err(|_| Finding::Unavailable)?;
        let result = match self.row.connector.as_str() {
            "gcal" => adapters::google::single_event(&conn, &self.calendar, &self.external).await,
            "outlook_calendar" => adapters::graph::single_event(&conn, &self.calendar, &self.external).await,
            _ => return Err(Finding::Unavailable),
        };
        let found = result.map_err(|_| Finding::Unavailable)?;
        if found.external_id != self.external {
            return Err(Finding::Unavailable);
        }
        if found.cancelled {
            return Err(Finding::Cancelled);
        }
        if found.conference_digest != self.entry.conference {
            return Err(Finding::Changed);
        }
        found
            .conference
            .and_then(|raw| link::parse(&self.row.workspace_id, &raw).ok())
            .ok_or(Finding::Changed)
    }
}
