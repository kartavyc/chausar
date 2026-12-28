//! A calendar client can send only a URL. Accept that capability on this engine's
//! loopback listener, for one workspace and one read-only projection.
use crate::{devices::Reach, guard::DirectHost};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use chausar_kernel::base::{WorkspaceState, workspace};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{
    Code, Ctx, DONE, Effect, Empty, Error, Kernel, Ms, NewEvent, Op, Result, Secret, Setup, hold, mark,
    new_id,
};
use hmac::{Hmac, KeyInit, Mac};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize, Serializer};
use sha2::Sha256;
use std::net::SocketAddr;

/// Workflows supplies the same schedule calculation as the week view. The server
/// has no access to prompts or actions through this interface.
pub struct RoutineCalendar(pub fn(&Connection, &str, Ms) -> Result<String>);

#[derive(Serialize, JsonSchema)]
struct CalendarFeed {
    available: bool,
    enabled: bool,
    revision: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum CalendarChange {
    Create,
    Replace,
    Revoke,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ChangeCalendarFeed {
    action: CalendarChange,
    revision: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ShowCalendarLink {
    revision: String,
}

#[derive(Serialize, JsonSchema)]
struct CalendarLink {
    #[schemars(with = "String")]
    #[serde(serialize_with = "expose")]
    url: Secret,
}

fn expose<S: Serializer>(link: &Secret, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    serializer.serialize_str(link.expose())
}

fn owner(c: &Ctx) -> Result<&str> {
    if !c.is_host_owner() || c.approval().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner on this computer can manage calendar links."));
    }
    c.workspace()
}

fn origin(k: &Kernel) -> Option<String> {
    let url = k.ext::<Reach>()?.url.read().ok()?.clone()?;
    let address = url.strip_prefix("http://").or_else(|| url.strip_prefix("https://"))?;
    let socket = address.parse::<SocketAddr>().ok()?;
    (socket.ip().is_loopback() && socket.port() != 0 && k.ext::<RoutineCalendar>().is_some()).then_some(url)
}

fn active(db: &Connection, ws: &str) -> Result<bool> {
    Ok(workspace(db, ws)?.state == WorkspaceState::Active && !hold::is_held(db, ws)?)
}

// A detected database restore must never resurrect a revoked subscription.
fn name(db: &Connection, ws: &str) -> Result<String> {
    let lineage = mark::lineage(db)?.ok_or_else(unavailable)?;
    Ok(format!("routine-feed:{lineage}:{}", hex::encode(ws)))
}

struct Grant {
    revision: String,
    key: Option<Secret>,
}

impl Grant {
    fn read(k: &Kernel, db: &Connection, ws: &str) -> Result<Self> {
        let Some((secret, _)) = k.vault().versioned_in(db, &name(db, ws)?)? else {
            return Ok(Self { revision: "initial".into(), key: None });
        };
        let (revision, key) =
            secret.expose().split_once(':').ok_or_else(|| Error::internal("calendar grant"))?;
        Ok(Self { revision: revision.into(), key: (!key.is_empty()).then(|| Secret::new(key)) })
    }

    fn check(&self, revision: &str, enabled: bool) -> Result<()> {
        if self.revision != revision || self.key.is_some() != enabled {
            return Err(Error::conflict("The calendar link changed. Check it again."));
        }
        Ok(())
    }

    fn proof(&self, origin: &str, ws: &str) -> Option<Hmac<Sha256>> {
        let mut mac = Hmac::<Sha256>::new_from_slice(self.key.as_ref()?.expose().as_bytes()).ok()?;
        mac.update(origin.as_bytes());
        mac.update(b"/api/routine-calendar/");
        mac.update(ws.as_bytes());
        Some(mac)
    }
}

fn unavailable() -> Error {
    Error::unavailable("Open an active workspace on the local engine to use a calendar link.")
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("routines.calendar_feed", "Check this workspace’s calendar subscription")
            .ui_only()
            .owner_only(),
        |c: Ctx, _: Empty| async move {
            let ws = owner(&c)?;
            c.read(|db| {
                let available = active(db, ws)? && origin(&c.k).is_some();
                let grant = Grant::read(&c.k, db, ws)?;
                Ok(CalendarFeed { available, enabled: grant.key.is_some(), revision: grant.revision })
            })
        },
    );
    s.ops.add(
        Op::new(
            Effect::Admin,
            "routines.change_calendar_feed",
            "Manage this workspace’s calendar subscription",
        )
        .ui_only()
        .owner_only(),
        |c: Ctx, input: ChangeCalendarFeed| async move {
            let ws = owner(&c)?;
            c.write(|tx| {
                let ready = active(tx, ws)? && origin(&c.k).is_some();
                Grant::read(&c.k, tx, ws)?
                    .check(&input.revision, !matches!(input.action, CalendarChange::Create))?;
                let revision = new_id("feed");
                // Retain only a fresh public revision after revocation. A stale
                // create from before the first subscription must also fail.
                let key = if matches!(input.action, CalendarChange::Revoke) {
                    String::new()
                } else {
                    if !ready {
                        return Err(unavailable());
                    }
                    let mut bytes = [0; 32];
                    getrandom::fill(&mut bytes).map_err(|_| Error::internal("calendar key unavailable"))?;
                    hex::encode(bytes)
                };
                c.k.vault().put(tx, &name(tx, ws)?, &Secret::new(format!("{revision}:{key}")))?;
                tx.emit(NewEvent::new(ws, "routines", "calendar_changed", ws, serde_json::json!({})))?;
                Ok(DONE)
            })
        },
    );
    // Never return a bearer URL from a status query or a cached mutation.
    s.ops.add(
        Op::read("routines.calendar_link", "Show the private calendar link").ui_only().owner_only(),
        |c: Ctx, input: ShowCalendarLink| async move {
            let ws = owner(&c)?;
            c.read(|db| {
                let origin = origin(&c.k).ok_or_else(unavailable)?;
                if !active(db, ws)? {
                    return Err(unavailable());
                }
                let grant = Grant::read(&c.k, db, ws)?;
                grant.check(&input.revision, true)?;
                let mac = grant.proof(&origin, ws).ok_or_else(unavailable)?;
                let token = hex::encode(mac.finalize().into_bytes());
                let url =
                    Secret::new(format!("{origin}/api/routine-calendar/{}/{token}.ics", hex::encode(ws)));
                Ok(CalendarLink { url })
            })
        },
    );
}

pub(super) async fn get(
    State(app): State<crate::App>,
    direct: Option<axum::Extension<DirectHost>>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let k = app.k;
    let Some(origin) = origin(&k) else { return StatusCode::NOT_FOUND.into_response() };
    let host = origin.split_once("://").map(|(_, host)| host);
    if direct.is_none()
        || headers.contains_key(header::ORIGIN)
        || headers.contains_key("x-chausar-relay")
        || headers.get(header::HOST).and_then(|h| h.to_str().ok()) != host
        || uri.authority().is_some()
        || uri.query().is_some()
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    // Read the raw path so a malformed escape never gets echoed by a path extractor.
    let Some((space, token)) = uri
        .path()
        .strip_prefix("/api/routine-calendar/")
        .and_then(|p| p.strip_suffix(".ics"))
        .and_then(|p| p.split_once('/'))
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mut bytes = [0; 32];
    let Some(ws) = hex::decode(space).ok().and_then(|b| String::from_utf8(b).ok()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if hex::decode_to_slice(token, &mut bytes).is_err() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let result = tokio::task::spawn_blocking(move || {
        k.db().read(|db| {
            let allowed = || -> Result<bool> {
                Ok(Grant::read(&k, db, &ws)?
                    .proof(&origin, &ws)
                    .is_some_and(|mac| mac.verify_slice(&bytes).is_ok())
                    && active(db, &ws)?)
            };
            if !allowed()? {
                return Ok(None);
            }
            let calendar = k.ext::<RoutineCalendar>().ok_or_else(unavailable)?;
            let body = (calendar.0)(db, &ws, k.now())?;
            Ok(allowed()?.then_some(body))
        })
    })
    .await;
    match result {
        Ok(Ok(Some(body))) => (
            [(header::CONTENT_TYPE, "text/calendar; charset=utf-8"), (header::CACHE_CONTROL, "no-store")],
            body,
        )
            .into_response(),
        Ok(Ok(None)) => StatusCode::NOT_FOUND.into_response(),
        _ => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
}
