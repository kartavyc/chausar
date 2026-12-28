//! A paired owner's authority exists only while both people attend one
//! reviewed window. The ordinary control machine keeps the agent paused;
//! the grant, device identity and native window identity stay in memory.
use crate::model::ControlState;
mod actions;
use crate::ops::Native;
use crate::platform::{App, Window};
use crate::{safety, sessions, task, view};
use chausar_kernel::kernel::ClientConnection;
use chausar_kernel::{Actor, Code, Ctx, DONE, Error, Kernel, MINUTE, NewEvent, Result, Setup, Tx};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::sync::{Mutex as Input, OwnedMutexGuard};

const REVIEW_MS: i64 = 30_000;
const CONTROL_MS: i64 = 15_000;
const ATTEND_MS: i64 = 3_000;

#[derive(Clone, Copy)]
struct Tick(i64, Instant);

impl Tick {
    fn now(now: i64) -> Self {
        Self(now, Instant::now())
    }
    fn remaining(self, now: i64, limit: i64) -> i64 {
        if now < self.0 {
            return 0;
        }
        (limit - now.saturating_sub(self.0)).min(limit - self.1.elapsed().as_millis() as i64)
    }
}

// The open operation owns this guard. Aborting a call or losing its
// connection closes attendance even if its caller cannot send an End.
struct Attend(Presence);

#[derive(Clone)]
struct Presence {
    open: Arc<AtomicBool>,
    connection: ClientConnection,
}

impl Presence {
    fn live(&self) -> bool {
        self.open.load(Ordering::SeqCst) && self.connection.is_open()
    }

    fn belongs(&self, c: &Ctx) -> bool {
        c.client_connection().is_some_and(|connection| self.connection.matches(connection))
    }
}

impl Attend {
    fn new(c: &Ctx) -> Result<Self> {
        let connection = c.client_connection().cloned().ok_or_else(changed)?;
        Ok(Self(Presence { open: Arc::new(AtomicBool::new(true)), connection }))
    }
}

impl Drop for Attend {
    fn drop(&mut self) {
        self.0.open.store(false, Ordering::SeqCst);
    }
}

#[derive(Clone)]
struct Task {
    ws: String,
    actor: Actor,
    revision: i64,
}

impl Task {
    fn pick(&self, k: &Kernel, db: &Connection, active: Option<i64>) -> Result<task::Pick> {
        let c = k.ctx(self.actor.clone(), Some(&self.ws));
        sessions::automatic(&c, db, &self.ws)?;
        let pick = task::selected(&c, db, &self.ws)?.ok_or_else(changed)?;
        let (state, revision) =
            active.map_or((ControlState::Agent, self.revision), |rev| (ControlState::Person, rev));
        let current = db
            .prepare_cached(
                "SELECT 1 FROM computer_control c JOIN workspaces w ON w.id=c.workspace_id
             WHERE c.workspace_id=?1 AND w.state='active' AND c.state=?2 AND c.revision=?3
             AND c.agent_id=?4 AND c.app_key=?5 AND (c.state='person' OR c.updated_at>?6)",
            )?
            .exists(params![
                self.ws,
                state.as_str(),
                revision,
                self.actor.agent_id(),
                safety::key(pick.app()),
                k.now() - MINUTE
            ])?;
        if !current || chausar_kernel::hold::is_held(db, &self.ws)? {
            return Err(changed());
        }
        Ok(pick)
    }
}

#[derive(Clone)]
struct Target {
    app: App,
    window: Window,
    generation: u64,
}

impl Target {
    fn current(&self, n: &Native, active: bool) -> bool {
        n.0.window_control().and_then(|v| v.generation(&self.app, &self.window, active))
            == Some(self.generation)
    }

    fn title(&self) -> String {
        format!(
            "{} · {} · #{}",
            self.app.name,
            self.window.title.as_deref().unwrap_or_default(),
            self.window.id
        )
    }
}

struct Review {
    id: String,
    target: Target,
    host: ClientConnection,
}

struct Active {
    review: Review,
    revision: i64,
    started: Tick,
    host_tick: Tick,
    host: Presence,
    next: u32,
}

enum Stage {
    Waiting { nonce: String, review: Option<Review> },
    Active(Active),
}

struct Request {
    id: String,
    task: Task,
    device: String,
    grant: String,
    requested: Tick,
    peer_tick: Tick,
    peer: Presence,
    stage: Stage,
}

impl Request {
    fn remaining(&self, k: &Kernel) -> i64 {
        let now = k.now();
        if k.stopping().is_cancelled() || !self.peer.live() {
            return 0;
        }
        let remaining = self.peer_tick.remaining(now, ATTEND_MS);
        match &self.stage {
            Stage::Waiting { .. } => remaining.min(self.requested.remaining(now, REVIEW_MS)),
            Stage::Active(a) if a.host.live() => {
                remaining.min(a.started.remaining(now, CONTROL_MS)).min(a.host_tick.remaining(now, ATTEND_MS))
            }
            Stage::Active(_) => 0,
        }
    }

    fn valid(
        &self,
        k: &Kernel,
        db: &Connection,
    ) -> Result<(chausar_kernel::kernel::OwnerDevice, task::Pick)> {
        let n = adapter(k)?;
        if self.remaining(k) <= 0 {
            return Err(changed());
        }
        let revision = match &self.stage {
            Stage::Active(a) if a.review.target.current(&n, true) => Some(a.revision),
            Stage::Active(_) => return Err(changed()),
            Stage::Waiting { .. } => None,
        };
        let pick = self.task.pick(k, db, revision)?;
        let device =
            view::device(k, db, &self.device)?.filter(|d| d.grant == self.grant).ok_or_else(changed)?;
        Ok((device, pick))
    }

    fn belongs(&self, c: &Ctx, id: &str) -> bool {
        self.id == id
            && c.workspace_opt().as_deref() == Some(&self.task.ws)
            && (c.is_host_owner()
                || (self.peer.belongs(c) && view::viewer(c).is_ok_and(|device| device == self.device)))
    }
}

#[derive(Default)]
struct State {
    task: Option<Task>,
    request: Option<Request>,
}

#[derive(Default)]
struct Handoffs {
    state: Mutex<State>,
    input: Arc<Input<()>>,
}

impl Handoffs {
    fn lock(&self) -> Result<MutexGuard<'_, State>> {
        self.state.lock().map_err(|_| changed())
    }

    fn input(&self) -> Result<OwnedMutexGuard<()>> {
        self.input.clone().try_lock_owned().map_err(|_| changed())
    }
}

fn handoffs(k: &Kernel) -> Result<Arc<Handoffs>> {
    k.ext::<Handoffs>().ok_or_else(changed)
}

fn changed() -> Error {
    Error::new(Code::NotAllowedNow, "The window handoff changed or ended. Ask again on the paired device.")
}

fn adapter(k: &Kernel) -> Result<Arc<Native>> {
    k.ext::<Native>()
        .filter(|n| n.0.window_control().is_some())
        .ok_or_else(|| Error::unavailable("This host cannot hand off window control."))
}

fn event(tx: &Tx, request: &Request, name: &str) -> Result<()> {
    tx.emit(NewEvent::new(&request.task.ws, "computer_control", name, &request.id, json!({})))?;
    Ok(())
}

pub(crate) fn observe(c: &Ctx, tx: &Tx, ws: &str, revision: i64, selected: bool) -> Result<()> {
    if adapter(&c.k).is_err() {
        return Ok(());
    }
    let handoffs = handoffs(&c.k)?;
    let mut state = handoffs.lock()?;
    let task = (selected && c.actor.agent_id().is_some()).then(|| Task {
        ws: ws.into(),
        revision,
        actor: c.actor.clone(),
    });
    if let Some(request) = &state.request
        && !task.as_ref().is_some_and(|t| {
            t.ws == request.task.ws && t.revision == request.task.revision && t.actor == request.task.actor
        })
    {
        event(tx, request, "handoff_ended")?;
        state.request = None;
    }
    state.task = task;
    Ok(())
}

pub(crate) fn end(k: &Kernel, tx: &Tx, ws: Option<&str>) -> Result<()> {
    let handoffs = handoffs(k)?;
    let mut state = handoffs.lock()?;
    if let Some(request) = &state.request
        && ws.is_none_or(|ws| ws == request.task.ws)
    {
        event(tx, request, "handoff_ended")?;
        state.request = None;
    }
    if state.task.as_ref().is_some_and(|task| ws.is_none_or(|ws| ws == task.ws)) {
        state.task = None;
    }
    Ok(())
}

pub(crate) fn expire(k: &Kernel) -> Result<()> {
    let handoffs = handoffs(k)?;
    if handoffs.lock()?.request.is_none() {
        return Ok(());
    }
    let due =
        k.db().read(|db| Ok(handoffs.lock()?.request.as_ref().is_some_and(|s| s.valid(k, db).is_err())))?;
    if due {
        k.db().write(|tx| {
            let mut state = handoffs.lock()?;
            if let Some(request) = &state.request
                && request.valid(k, tx).is_err()
            {
                if tx.prepare_cached("SELECT 1 FROM workspaces WHERE id=?")?.exists([&request.task.ws])? {
                    event(tx, request, "handoff_ended")?;
                }
                state.request = None;
            }
            Ok(())
        })?;
    }
    Ok(())
}

/// Ordinary input and approval use the same lease. An already dispatched
/// agent action must finish before a remote grant can take effect.
pub(crate) fn ordinary_input(c: &Ctx) -> Result<Option<OwnedMutexGuard<()>>> {
    if adapter(&c.k).is_err() {
        return Ok(None);
    }
    let lease = handoffs(&c.k)?.input()?;
    c.read(|db| sessions::available(c, db, c.workspace()?))?;
    Ok(Some(lease))
}

#[derive(Serialize, JsonSchema)]
pub(crate) struct HandoffStatus {
    available: bool,
    can_request: bool,
    request: Option<Status>,
}

#[derive(Serialize, JsonSchema)]
struct Status {
    id: String,
    workspace_id: String,
    device_id: String,
    device_name: String,
    active: bool,
    remaining_ms: i64,
    pid: Option<i32>,
    window: Option<String>,
    next: Option<u32>,
}

pub(crate) fn status(c: &Ctx) -> Result<HandoffStatus> {
    let host = c.is_host_owner();
    let device = view::viewer(c).ok();
    let available = (host || device.is_some()) && c.client_connection().is_some() && adapter(&c.k).is_ok();
    let mut out = HandoffStatus { available, can_request: false, request: None };
    if !available {
        return Ok(out);
    }
    let handoffs = handoffs(&c.k)?;
    c.read(|db| {
        let state = handoffs.lock()?;
        let ws = c.workspace_opt();
        let live = state.request.as_ref().and_then(|s| s.valid(&c.k, db).ok().map(|d| (s, d)));
        if let Some((s, (d, pick))) = live {
            if host
                || (device == Some(s.device.as_str())
                    && ws.as_deref() == Some(&s.task.ws)
                    && s.peer.belongs(c))
            {
                let (window, next, remaining_ms) = match &s.stage {
                    Stage::Active(a) => (
                        host.then(|| a.review.target.title()),
                        (!host).then_some(a.next),
                        a.started.remaining(c.k.now(), CONTROL_MS),
                    ),
                    Stage::Waiting { .. } => (None, None, s.requested.remaining(c.k.now(), REVIEW_MS)),
                };
                out.request = Some(Status {
                    id: s.id.clone(),
                    workspace_id: s.task.ws.clone(),
                    device_id: s.device.clone(),
                    device_name: d.name,
                    active: next.is_some() || window.is_some(),
                    remaining_ms,
                    pid: host.then_some(pick.app().pid),
                    window,
                    next,
                });
            }
        } else if let (Some(device), Some(task)) = (device, state.task.as_ref()) {
            out.can_request = ws.as_deref() == Some(&task.ws)
                && view::device(&c.k, db, device)?.is_some()
                && task.pick(&c.k, db, None).is_ok();
        }
        Ok(out)
    })
}

async fn attend(c: &Ctx, id: &str, guard: Attend) -> Result<chausar_kernel::Done> {
    let handoffs = handoffs(&c.k)?;
    loop {
        let current = c.read(|db| {
            Ok(handoffs.lock()?.request.as_ref().is_some_and(|s| s.id == id && s.valid(&c.k, db).is_ok()))
        })?;
        if !current {
            drop(guard);
            return Ok(DONE);
        }
        tokio::select! {
            _ = c.cancel.cancelled() => return Err(changed()),
            _ = tokio::time::sleep(Duration::from_millis(250)) => {}
        }
    }
}

fn checked_request<'a>(state: &'a mut State, c: &Ctx, db: &Connection, id: &str) -> Result<&'a mut Request> {
    let request = state.request.as_mut().filter(|s| s.belongs(c, id)).ok_or_else(changed)?;
    request.valid(&c.k, db)?;
    Ok(request)
}

pub(crate) fn register(s: &mut Setup) {
    s.provide(Arc::new(Handoffs::default()));
    actions::register(s);
}
