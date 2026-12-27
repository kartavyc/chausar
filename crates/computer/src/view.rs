//! Only the reviewing host captures pixels. A paired owner can collect a
//! reviewed picture once, or explicitly request a separate short live view.
mod live;
use crate::desktop::Access;
use crate::model::{ViewEvent, ViewMachine, ViewState};
use crate::{ops, safety, sessions};
use base64::Engine;
use chausar_kernel::kernel::{OwnerDevice, OwnerDevices};
use chausar_kernel::{
    Actor, ById, Code, Ctx, DONE, Effect, Error, Kernel, MINUTE, NewEvent, Op, Result, Setup, Tx, new_id,
};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ViewRole {
    Host,
    Viewer,
    Unavailable,
}

#[derive(Serialize, JsonSchema)]
pub(crate) struct WindowView {
    id: String,
    turn: i64,
    workspace_id: String,
    workspace: String,
    device_id: String,
    device_name: String,
    state: ViewState,
    remaining_ms: i64,
}

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ViewTurn {
    id: String,
    turn: i64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ViewRequest {
    previous: Option<ViewTurn>,
    #[serde(default)]
    live: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ViewPreview {
    request: ViewTurn,
    #[serde(default)]
    live: bool,
    pid: i32,
    window: u32,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ViewApproval {
    request: ViewTurn,
    #[serde(default)]
    live: bool,
    preview: String,
}

#[derive(Clone, Serialize, JsonSchema)]
struct WindowPicture {
    #[serde(skip_serializing_if = "Option::is_none")]
    live_window: Option<String>,
    preview: String,
    base64: String,
}

#[derive(Serialize, JsonSchema)]
struct ViewFrame {
    base64: String,
}

struct Picture {
    request: ViewTurn,
    app_key: String,
    png: WindowPicture,
    target: Option<live::Target>,
}

/// One bounded picture, never in the event feed, activity log or an export.
/// Only the writer can release pixels, in the transaction checking consent.
#[derive(Default)]
struct Display {
    picture: Mutex<Option<Picture>>,
    stream: Mutex<Option<live::Stream>>,
    capture: tokio::sync::Mutex<()>,
    starts: AtomicU64,
}

fn display(k: &Kernel) -> Result<Arc<Display>> {
    k.ext::<Display>().ok_or_else(|| Error::internal("missing host display"))
}

pub(crate) fn discard(k: &Kernel) {
    if let Some(screen) = k.ext::<Display>() {
        screen.picture.lock().unwrap_or_else(|p| p.into_inner()).take();
        screen.stream.lock().unwrap_or_else(|p| p.into_inner()).take();
    }
}

pub(crate) fn host(c: &Ctx) -> Result<()> {
    if !c.is_host_owner() {
        return Err(Error::new(Code::Denied, "Review this on the computer being shared."));
    }
    Ok(())
}

pub(crate) fn live_available(c: &Ctx) -> bool {
    (c.is_host_owner() || viewer(c).is_ok())
        && c.k.ext::<ops::Native>().is_some_and(|n| n.0.live_view().is_some())
}

fn pending(live: bool) -> ViewState {
    if live { ViewState::LiveWaiting } else { ViewState::Waiting }
}

fn viewer(c: &Ctx) -> Result<&str> {
    c.protected_device().filter(|_| c.actor == Actor::Owner).ok_or_else(|| {
        Error::new(Code::Denied, "Only a paired owner can request a window over a secure connection.")
    })
}

fn device(k: &Kernel, db: &Connection, id: &str) -> Result<Option<OwnerDevice>> {
    k.ext::<OwnerDevices>().map_or(Ok(None), |f| (f.0)(db, id))
}

fn changed() -> Error {
    Error::new(Code::Conflict, "This window request changed or expired. Ask again.")
}

struct Session {
    id: String,
    ws: String,
    device: String,
    grant: String,
    turn: i64,
    state: ViewState,
    created: i64,
    updated: i64,
}

fn current(db: &Connection) -> Result<Option<Session>> {
    Ok(db
        .query_row("SELECT * FROM computer_views", [], |r| {
            Ok(Session {
                id: r.get("id")?,
                ws: r.get("workspace_id")?,
                device: r.get("device_id")?,
                grant: r.get("device_grant")?,
                turn: r.get("turn")?,
                state: chausar_kernel::enum_col(r, "state")?,
                created: r.get("created_at")?,
                updated: r.get("updated_at")?,
            })
        })
        .optional()?)
}

fn available(k: &Kernel, db: &Connection, ws: &str) -> Result<bool> {
    let shared =
        k.ext::<chausar_kernel::kernel::SharedWorkspace>().map_or(Ok(false), |f| (f.0)(db, ws, k.now()))?;
    Ok(!shared
        && !chausar_kernel::hold::is_held(db, ws)?
        && db.query_row(
            "SELECT EXISTS(SELECT 1 FROM workspaces WHERE id=?1 AND state='active')
         AND NOT EXISTS(SELECT 1 FROM computer_control
            WHERE state IN ('person','agent') OR (workspace_id=?1 AND state='stopped'))",
            [ws],
            |r| r.get(0),
        )?)
}

impl Session {
    fn deadline(&self) -> i64 {
        let limit = match self.state {
            ViewState::Waiting | ViewState::LiveWaiting => 30_000,
            ViewState::Live => live::DURATION,
            _ => MINUTE,
        };
        (self.created + 5 * MINUTE).min(self.updated + limit)
    }

    fn live(&self, k: &Kernel, db: &Connection) -> Result<Option<OwnerDevice>> {
        if k.now() < self.updated || k.now() >= self.deadline() || !available(k, db, &self.ws)? {
            return Ok(None);
        }
        if self.state == ViewState::Live && !live::valid(k, db, self)? {
            return Ok(None);
        }
        Ok(device(k, db, &self.device)?.filter(|d| d.grant == self.grant))
    }
}

fn check(c: &Ctx, db: &Connection, request: &ViewTurn, state: ViewState) -> Result<Session> {
    let s = current(db)?.ok_or_else(changed)?;
    if s.ws != c.workspace()?
        || s.id != request.id
        || s.turn != request.turn
        || s.state != state
        || (!c.is_host_owner() && s.device != viewer(c)?)
        || s.live(&c.k, db)?.is_none()
    {
        return Err(changed());
    }
    Ok(s)
}

/// Only a local owner sees across workspaces, for the tray and emergency stop.
/// Polling never extends the lifetime.
pub(crate) fn status(c: &Ctx) -> Result<(ViewRole, Option<WindowView>, u64)> {
    let (role, starts) = if c.is_host_owner() {
        (ViewRole::Host, display(&c.k)?.starts.load(Ordering::Relaxed))
    } else if viewer(c).is_ok() {
        (ViewRole::Viewer, 0)
    } else {
        return Ok((ViewRole::Unavailable, None, 0));
    };
    let view = c.read(|db| {
        let Some(s) = current(db)? else { return Ok(None) };
        if !c.is_host_owner()
            && (Some(s.ws.as_str()) != c.workspace_opt().as_deref() || s.device != viewer(c)?)
        {
            return Ok(None);
        }
        let Some(d) = s.live(&c.k, db)? else { return Ok(None) };
        let remaining_ms = s.deadline() - c.k.now();
        let workspace = db.query_row("SELECT name FROM workspaces WHERE id=?", [&s.ws], |r| r.get(0))?;
        Ok(Some(WindowView {
            id: s.id,
            turn: s.turn,
            workspace_id: s.ws,
            workspace,
            device_id: s.device,
            device_name: d.name,
            state: s.state,
            remaining_ms,
        }))
    })?;
    Ok((role, view, starts))
}

fn audit(tx: &Tx, ws: &str, action: &str) -> Result<()> {
    ops::record(tx, ws, "owner", None, &json!({"do":action}), "done")
}

pub(crate) fn stop(k: &Kernel, tx: &Tx, ws: Option<&str>, reason: &str) -> Result<()> {
    let Some(s) = current(tx)? else { return Ok(()) };
    if ws.is_some_and(|ws| ws != s.ws) {
        return Ok(());
    }
    tx.advance::<ViewMachine>(&s.id, ViewEvent::End, Some(reason))?;
    tx.execute("DELETE FROM computer_views WHERE id=?", [&s.id])?;
    discard(k);
    let action = match reason {
        "denied" => "view_denied",
        "expired" => "view_expired",
        _ => "view_ended",
    };
    audit(tx, &s.ws, action)
}

fn stale(k: &Kernel, db: &Connection) -> Result<bool> {
    let Some(s) = current(db)? else { return Ok(false) };
    Ok(s.live(k, db)?.is_none())
}

pub(crate) fn expire(k: &Kernel) -> Result<()> {
    if k.db().read(|db| stale(k, db))? {
        k.db().write(|tx| {
            if stale(k, tx)? {
                stop(k, tx, None, "expired")?;
            }
            Ok(())
        })?;
    }
    Ok(())
}

fn request(c: &Ctx, i: ViewRequest) -> Result<ViewTurn> {
    let id = viewer(c)?;
    if i.live && (i.previous.is_some() || !live_available(c)) {
        return Err(Error::new(
            Code::NotAllowedNow,
            "Live view is unavailable here. Request one picture instead.",
        ));
    }
    let ws = c.workspace()?;
    c.write(|tx| {
        let d = device(&c.k, tx, id)?.ok_or_else(changed)?;
        let next = if let Some(last) = i.previous {
            let s = check(c, tx, &last, ViewState::Viewed)?;
            tx.advance::<ViewMachine>(&s.id, ViewEvent::Request, None)?;
            tx.execute("UPDATE computer_views SET turn=turn+1 WHERE id=?", [&s.id])?;
            ViewTurn { id: s.id, turn: s.turn + 1 }
        } else {
            if stale(&c.k, tx)? {
                stop(&c.k, tx, None, "expired")?;
            }
            if current(tx)?.is_some() || !available(&c.k, tx, ws)? {
                return Err(Error::new(Code::NotAllowedNow, "Window sharing needs an idle computer and an unshared workspace."));
            }
            let session = new_id("view");
            tx.execute("INSERT INTO computer_views(id,workspace_id,device_id,device_grant,turn,state,created_at,updated_at)
                VALUES(?,?,?,?,1,'waiting',?,?)", params![session,ws,id,d.grant,tx.now,tx.now])?;
            tx.emit(NewEvent::new(ws, "computer_views", "requested", &session, json!({})))?;
            ViewTurn { id: session, turn: 1 }
        };
        if i.live {
            tx.advance::<ViewMachine>(&next.id, ViewEvent::AskLive, None)?;
            audit(tx, ws, "live_requested")?;
        } else {
            audit(tx, ws, "view_requested")?;
        }
        Ok(next)
    })
}

async fn preview(c: &Ctx, i: ViewPreview) -> Result<WindowPicture> {
    host(c)?;
    let n = ops::native(c)?;
    let access = Access::start(c)?;
    let guard = c.clone();
    let ViewPreview { request, pid, window, live } = i;
    let waiting = pending(live);
    let pending = request.clone();
    c.read(|db| check(c, db, &pending, waiting))?;
    let (app_key, bytes, target) = crate::desktop::read(c, move || {
        let computer = &*n.0;
        let app = computer.apps()?.into_iter().find(|a| a.pid == pid).ok_or_else(changed)?;
        let app_key = safety::key(&app);
        if let Some(why) = safety::blocked(&app) {
            return Err(Error::new(Code::Denied, why));
        }
        guard.read(|db| {
            let s = check(&guard, db, &pending, waiting)?;
            if !sessions::allowed(db, &s.ws, &app_key)? {
                return Err(Error::new(Code::Denied, "The owner has not allowed that app."));
            }
            Ok(())
        })?;
        let target = live.then(|| live::Target::pin(computer, &app, window)).transpose()?;
        let picture = match &target {
            Some(t) => t.picture(computer, false),
            None => ops::window_picture(computer, &app, Some(window), None),
        };
        computer.put_back();
        let bytes = picture?;
        if bytes.len() > 12 * 1024 * 1024 {
            return Err(Error::invalid("The picture is too large. Make the window smaller and try again."));
        }
        if !computer.apps()?.contains(&app) || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(changed());
        }
        Ok((app_key, bytes, target))
    })
    .await?;
    let png = WindowPicture {
        live_window: target.as_ref().map(live::Target::label),
        preview: new_id("preview"),
        base64: base64::engine::general_purpose::STANDARD.encode(bytes),
    };
    let result = c.write(|tx| {
        let s = check(c, tx, &request, waiting)?;
        if !sessions::allowed(tx, &s.ws, &app_key)? {
            return Err(changed());
        }
        *display(&c.k)?.picture.lock().unwrap_or_else(|p| p.into_inner()) =
            Some(Picture { request, app_key, target, png: png.clone() });
        Ok(png)
    });
    if let Err(e) = access.check(c) {
        discard(&c.k);
        return Err(e);
    }
    result
}

fn reviewed<'a>(slot: &'a Option<Picture>, tx: &Tx, s: &Session) -> Result<&'a Picture> {
    let picture = slot.as_ref().ok_or_else(changed)?;
    if picture.request.id != s.id
        || picture.request.turn != s.turn
        || !sessions::allowed(tx, &s.ws, &picture.app_key)?
    {
        return Err(changed());
    }
    Ok(picture)
}

pub(crate) fn register(s: &mut Setup) {
    s.machine::<ViewMachine>();
    s.provide(Arc::new(Display::default()));
    let o = &mut s.ops;
    o.add(
        Op::write("computer.view_request", "Ask to see a window").ui_only(),
        |c: Ctx, i: ViewRequest| async move { request(&c, i) },
    );
    o.add(
        Op::write("computer.view_preview", "Preview a window on this computer").ui_only(),
        |c: Ctx, i: ViewPreview| async move { preview(&c, i).await },
    );
    o.add(
        Op::new(Effect::Admin, "computer.view_allow", "Allow the reviewed window request").ui_only(),
        |c: Ctx, i: ViewApproval| async move {
            host(&c)?;
            Access::start(&c)?;
            c.write(|tx| {
                let session = check(&c, tx, &i.request, pending(i.live))?;
                let screen = display(&c.k)?;
                let mut slot = screen.picture.lock().unwrap_or_else(|p| p.into_inner());
                if reviewed(&slot, tx, &session)?.png.preview != i.preview {
                    return Err(changed());
                }
                if i.live {
                    let target = slot.take().and_then(|p| p.target).ok_or_else(changed)?;
                    live::allow(&c, tx, &session, target, i.preview)?;
                    return Ok(DONE);
                }
                tx.advance::<ViewMachine>(&session.id, ViewEvent::Allow, None)?;
                audit(tx, &session.ws, "view_allowed")?;
                Ok(DONE)
            })
        },
    );
    o.add(
        Op::write("computer.view_update", "Share the next live window picture").ui_only(),
        |c: Ctx, i: ViewApproval| async move {
            host(&c)?;
            live::update(&c, i).await?;
            Ok(DONE)
        },
    );
    o.add(
        Op::write("computer.view_frame", "Collect a shared window picture").ui_only(),
        |c: Ctx, i: ViewTurn| async move {
            viewer(&c)?;
            let access = Access::start(&c)?;
            // Retire a request whose audience changed, even if that change
            // is undone before the next background expiry check.
            expire(&c.k)?;
            let screen = display(&c.k)?;
            let frame = c.write(|tx| {
                if current(tx)?.is_some_and(|s| s.state == ViewState::Live) {
                    let session = check(&c, tx, &i, ViewState::Live)?;
                    return live::collect(&screen, tx, &session);
                }
                let session = check(&c, tx, &i, ViewState::Ready)?;
                let mut slot = screen.picture.lock().unwrap_or_else(|p| p.into_inner());
                reviewed(&slot, tx, &session)?;
                tx.advance::<ViewMachine>(&session.id, ViewEvent::Collect, None)?;
                audit(tx, &session.ws, "view_collected")?;
                let png = slot.take().ok_or_else(changed)?.png;
                if i.turn == 1 {
                    screen.starts.fetch_add(1, Ordering::Relaxed);
                }
                Ok(ViewFrame { base64: png.base64 })
            });
            access.check(&c)?;
            frame
        },
    );
    o.add(
        Op::write("computer.view_end", "Decline or stop window sharing").ui_only(),
        |c: Ctx, i: ById| async move {
            c.write(|tx| {
                let s = current(tx)?.ok_or_else(changed)?;
                if s.id != i.id || s.ws != c.workspace()? || (!c.is_host_owner() && s.device != viewer(&c)?) {
                    return Err(changed());
                }
                let denied =
                    c.is_host_owner() && matches!(s.state, ViewState::Waiting | ViewState::LiveWaiting);
                stop(&c.k, tx, Some(&s.ws), if denied { "denied" } else { "stopped" })?;
                Ok(DONE)
            })
        },
    );
}
