//! A review is an in-memory reference, usable by the local owner once. A
//! running question has its own reference, which expires even while busy.
use super::{OpenApps, Pick, resolve};
use crate::model::{ControlEvent, ControlMachine};
use crate::ops::{control_host, control_id, native};
use crate::platform::{Capture, Computer, Node, Window, WindowReader};
use crate::{capability, desktop, pictures, safety, sessions};
use chausar_kernel::{Actor, Code, Ctx, Error, Kernel, MINUTE, Op, Result, Setup, Tx, new_id};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Deserialize, JsonSchema)]
struct WindowReviewIn {
    instance: String,
    revision: i64,
}

#[derive(Serialize, JsonSchema)]
struct TaskWindowReview {
    instance: String,
    window: Window,
}

#[derive(Clone)]
pub(crate) struct Target {
    pub(crate) window: Window,
    foreground: (i32, u64, u32),
    process_start: u64,
    reader: Arc<dyn WindowReader>,
    revision: i64,
    until: i64,
    began: Instant,
    revoked: Arc<AtomicBool>,
}

#[derive(Clone)]
struct Bound {
    ws: String,
    actor: Actor,
    id: String,
    revision: i64,
}

#[derive(Default)]
struct Running(Mutex<Option<Bound>>);

pub(crate) fn changed() -> Error {
    Error::new(Code::Denied, "The window changed or its temporary access ended.")
        .recovery("Bring the window forward, return to Chausar and review it again.")
}

fn ambiguous() -> Error {
    Error::new(Code::NotAllowedNow, "Chausar could not identify one window for this question.").recovery(
        "Bring a window with a unique title to the front, then return to Chausar and review it again.",
    )
}

pub(crate) fn app_only(c: &Ctx) -> Result<()> {
    if current(c)?.is_some() {
        return Err(Error::new(Code::Denied, "This question only allows reading one window."));
    }
    Ok(())
}

pub(crate) fn current(c: &Ctx) -> Result<Option<Target>> {
    Ok(super::current(c)?.and_then(|p| p.target))
}

// A question starts from Chausar, so pin both the reviewer's foreground
// window and the selected app's foremost window. Never substitute either.
fn observe(n: &dyn Computer, app: &crate::platform::App) -> Result<(Window, (i32, u64, u32))> {
    capability::picture(&n.permissions())?;
    let pid = n.frontmost().ok().flatten().filter(|p| *p > 0).ok_or_else(ambiguous)?;
    let birth = n.process_start(pid).ok_or_else(ambiguous)?;
    let list = n.windows().map_err(|_| ambiguous())?;
    let first = |pid| list.iter().find(|w| w.pid == pid && w.layer == 0);
    let front = first(pid).filter(|w| w.id != 0 && w.unique_in(&list)).ok_or_else(ambiguous)?;
    let w = first(app.pid).filter(|w| w.belongs_to(app) && w.unique_in(&list)).ok_or_else(ambiguous)?;
    let title = w.title.as_deref().unwrap_or_default().trim();
    if title.is_empty()
        || list.iter().any(|other| {
            other.pid == app.pid && other.id != w.id && other.title.as_deref().map(str::trim) == Some(title)
        })
    {
        return Err(ambiguous());
    }
    Ok((w.clone(), (pid, birth, front.id)))
}

impl Target {
    pub(super) fn fresh(&self, now: i64) -> bool {
        now < self.until
            && self.began.elapsed() < Duration::from_secs(60)
            && !self.revoked.load(Ordering::Acquire)
    }

    pub(super) fn verify(&self, c: &Ctx, n: &dyn Computer, app: &crate::platform::App) -> Result<()> {
        if self.fresh(c.k.now())
            && n.process_start(app.pid) == Some(self.process_start)
            && observe(n, app).is_ok_and(|(window, foreground)| {
                window == self.window && foreground == self.foreground && self.reader.current()
            })
        {
            return Ok(());
        }
        self.revoke();
        Err(changed())
    }

    pub(super) fn revoke(&self) {
        self.revoked.store(true, Ordering::Release);
    }

    pub(crate) fn nodes(&self) -> Result<Vec<Node>> {
        let nodes = self.reader.nodes().map_err(|_| {
            self.revoke();
            changed()
        })?;
        if nodes.len() >= 4000 || crate::listing::shows_nothing(&nodes) {
            self.revoke();
            return Err(ambiguous());
        }
        Ok(nodes)
    }

    pub(crate) fn picture(
        &self,
        c: &Ctx,
        n: &dyn Computer,
        app: &crate::platform::App,
        region: Option<[f64; 4]>,
    ) -> Result<Vec<u8>> {
        let bounds = self.window.bounds;
        if region.is_some_and(|r| !crate::ops::inside(r, bounds)) {
            return Err(Error::invalid("The region must lie inside the app's window."));
        }
        let check = || {
            self.verify(c, n, app)?;
            desktop::Access::start(c)?;
            sessions::check(c)
        };
        let result = pictures::reviewed(
            bounds,
            || self.nodes(),
            || {
                check()?;
                let bytes = capability::capture(n, Capture::Window(app, &self.window))?;
                check()?;
                Ok(bytes)
            },
        )
        .inspect_err(|_| self.revoke())?;
        check()?;
        match region {
            Some(r) => pictures::crop(&result, bounds, r),
            None => Ok(result),
        }
    }
}

pub(super) fn held(c: &Ctx, db: &Connection, ws: &str, pick: &Pick) -> Result<()> {
    let Some(t) = &pick.target else { return Ok(()) };
    if !t.fresh(c.k.now()) || !db.prepare_cached(
        "SELECT 1 FROM computer_control WHERE workspace_id=? AND state='agent' AND revision=? AND agent_id=?"
    )?.exists(params![ws, t.revision, c.actor.agent_id()])? {
        t.revoke();
        return Err(changed());
    }
    Ok(())
}

// Reserve the visible Stop control in the same transaction as the run.
// A consumed review can never start a second run, even after Release.
pub(super) fn bind(
    c: &Ctx,
    tx: &Tx,
    ws: &str,
    mut pick: Pick,
    agent: String,
    run_id: String,
    id: String,
) -> Result<()> {
    let target = pick.target.as_mut().ok_or_else(changed)?;
    let control = control_id(ws);
    crate::view::stop(&c.k, tx, None, "control")?;
    tx.advance::<ControlMachine>(&control, ControlEvent::Start, None)?;
    tx.execute(
        "UPDATE computer_control SET app=?,app_key=?,agent_id=?,updated_at=? WHERE id=?",
        params![pick.app.name, safety::key(&pick.app), agent, tx.now, control],
    )?;
    tx.emit(chausar_kernel::NewEvent::new(
        ws,
        "computer_control",
        "started",
        &control,
        serde_json::json!({"app":pick.app.name, "reading_window":true}),
    ))?;
    target.revision =
        tx.query_row("SELECT revision FROM computer_control WHERE id=?", [&control], |r| r.get(0))?;
    let open = c.k.ext::<OpenApps>().ok_or_else(changed)?;
    let mut all = open.0.lock().unwrap_or_else(|p| p.into_inner());
    let picks = all.get_mut(ws).ok_or_else(changed)?;
    let slot = picks.iter_mut().find(|p| p.id == pick.id).ok_or_else(changed)?;
    if !target.fresh(tx.now) {
        return Err(changed());
    }
    target.until = tx.now + MINUTE;
    target.began = Instant::now();
    let bound = Bound {
        ws: ws.into(),
        actor: Actor::Agent { agent_id: agent, run_id },
        id: id.clone(),
        revision: target.revision,
    };
    pick.id = id;
    *slot = pick;
    drop(all);
    *c.k.ext::<Running>().ok_or_else(changed)?.0.lock().unwrap_or_else(|p| p.into_inner()) = Some(bound);
    Ok(())
}

pub(super) fn revision(pick: &Pick, revision: i64) -> Result<()> {
    if pick.target.as_ref().is_some_and(|t| t.revision != revision || !pick.id.starts_with("review_window_"))
    {
        return Err(changed());
    }
    Ok(())
}

pub(crate) fn reading(k: &Kernel, ws: &str, revision: i64) -> bool {
    k.ext::<Running>().is_some_and(|running| {
        running
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
            .is_some_and(|b| b.ws == ws && b.revision == revision)
    })
}

// Another chat with the same agent is a different principal. It cannot
// share the reservation even if the process was separately allowed.
pub(crate) fn exclusive(c: &Ctx, db: &Connection, ws: &str) -> Result<()> {
    let Some(running) = c.k.ext::<Running>() else { return Ok(()) };
    let active = running.0.lock().unwrap_or_else(|p| p.into_inner()).clone();
    if let Some(bound) = active
        && bound.ws == ws
        && bound.actor != c.actor
        && db
            .prepare_cached(
                "SELECT 1 FROM computer_control WHERE workspace_id=? AND revision=? AND state='agent'",
            )?
            .exists(params![ws, bound.revision])?
    {
        return Err(Error::new(
            Code::NotAllowedNow,
            "Another task is using the computer running Chausar. Wait for it to finish.",
        ));
    }
    Ok(())
}

pub(crate) fn invalidate(k: &Kernel) {
    if let Some(open) = k.ext::<OpenApps>() {
        for picks in open.0.lock().unwrap_or_else(|p| p.into_inner()).values() {
            for target in picks.iter().filter_map(|p| p.target.as_ref()) {
                target.revoke();
            }
        }
    }
}

// Check between calls too. A slow or finished model must not keep a window
// available. Release only our own reservation, never a later session.
pub(crate) async fn watch(k: &Kernel) -> Result<()> {
    if let Some(open) = k.ext::<OpenApps>() {
        let now = k.now();
        for picks in open.0.lock().unwrap_or_else(|p| p.into_inner()).values_mut() {
            picks.retain(|p| p.target.as_ref().is_none_or(|t| t.fresh(now)));
        }
    }
    let Some(running) = k.ext::<Running>() else { return Ok(()) };
    let Some(bound) = running.0.lock().unwrap_or_else(|p| p.into_inner()).clone() else { return Ok(()) };
    let c = k.ctx(bound.actor, Some(&bound.ws));
    if tokio::time::timeout(Duration::from_secs(2), super::after_read(&c)).await.is_ok_and(|v| v.is_ok())
        && current(&c).is_ok_and(|t| t.is_some())
    {
        return Ok(());
    }
    k.db().write(|tx| {
        let mut slot = running.0.lock().unwrap_or_else(|p| p.into_inner());
        if slot.as_ref().is_none_or(|b| b.id != bound.id) {
            return Ok(());
        }
        let id = control_id(&bound.ws);
        if tx
            .prepare_cached("SELECT 1 FROM computer_control WHERE id=? AND revision=? AND state='agent'")?
            .exists(params![id, bound.revision])?
        {
            tx.advance::<ControlMachine>(&id, ControlEvent::Release, Some("window"))?;
            sessions::clear(tx, &id)?;
        }
        if let Some(open) = k.ext::<OpenApps>()
            && let Some(picks) = open.0.lock().unwrap_or_else(|p| p.into_inner()).get_mut(&bound.ws)
        {
            picks.retain(|p| p.id != bound.id);
        }
        *slot = None;
        Ok(())
    })
}

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(Running::default()));
    s.ops.add(
        Op::read("computer.review_window", "Review one window for a question").ui_only(),
        |c: Ctx, i: WindowReviewIn| async move {
            control_host(&c)?;
            let ws = c.workspace()?;
            let get = |db: &Connection| {
                capability::sharing(&c, db, ws)?;
                let p = resolve(&c, db, ws, &i.instance)?;
                if p.target.is_some() || !db.prepare_cached(
                    "SELECT 1 FROM computer_control WHERE workspace_id=? AND state='idle' AND revision=?"
                )?.exists(params![ws, i.revision])? { return Err(changed()); }
                Ok(p)
            };
            let mut pick = c.read(get)?;
            let n = native(&c)?;
            let guard = c.clone();
            let selected = pick.clone();
            let target = desktop::read(&c, move || {
                let n = &*n.0;
                selected.verify(&guard, n)?;
                let (window, foreground) = observe(n, &selected.app)?;
                let reader = n.window_reader(&window).ok_or_else(ambiguous)?;
                let target = Target {
                    window,
                    foreground,
                    process_start: selected.started,
                    reader,
                    revision: i.revision,
                    until: guard.k.now() + MINUTE,
                    began: Instant::now(),
                    revoked: Arc::default(),
                };
                target.verify(&guard, n, &selected.app)?;
                Ok(target)
            })
            .await?;
            let window = target.window.clone();
            pick.id = new_id("review_window");
            pick.target = Some(target);
            c.read(|db| {
                get(db)?;
                let open = c.k.ext::<OpenApps>().ok_or_else(changed)?;
                let mut all = open.0.lock().unwrap_or_else(|p| p.into_inner());
                let picks = all.get_mut(ws).ok_or_else(changed)?;
                picks.retain(|p| !p.id.starts_with("review_window_"));
                picks.push(pick.clone());
                Ok(())
            })?;
            Ok(TaskWindowReview { instance: pick.id, window })
        },
    );
}
