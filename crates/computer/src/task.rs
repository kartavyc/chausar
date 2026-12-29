//! A run keeps its opaque selection on disk. Only this host can resolve it,
//! while that exact process and its grant still exist. Losing the mapping
//! (including at restart) always denies the run, never widens it.
pub(crate) mod window;
use crate::ops::{AppStatus, Native, native};
use crate::platform::{App, Computer};
use crate::{desktop, safety, sessions};
use chausar_kernel::kernel::{ComputerTask, ComputerTasks};
use chausar_kernel::{Code, Ctx, Error, Kernel, Op, Result, Setup, new_id};
use rusqlite::Connection;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub(crate) struct Pick {
    app: App,
    started: u64,
    target: Option<window::Target>,
    id: String,
}

#[derive(Default)]
struct OpenApps(Mutex<HashMap<String, Vec<Pick>>>);

fn changed() -> Error {
    Error::new(Code::Denied, "This task can only use the open app you selected.")
        .recovery("Start a new computer task and select the app again.")
}

pub(crate) fn revoke(k: &Kernel, ws: &str, key: Option<&str>) {
    if let Some(open) = k.ext::<OpenApps>() {
        let mut all = open.0.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(picks) = all.get_mut(ws) {
            picks.retain(|p| key.is_some_and(|key| key != safety::key(&p.app)));
        }
    }
}

// Only the host sees instance IDs. Never fall back to a PID, path or name.
pub(crate) async fn remember(c: &Ctx, rows: &mut [AppStatus]) -> Result<()> {
    if !c.is_host_owner() {
        return Ok(());
    }
    let ws = c.workspace()?.to_owned();
    let n = native(c)?;
    let allowed: Vec<_> = rows.iter().filter(|r| r.allowed && r.app.pid > 0).map(|r| r.app.clone()).collect();
    let observed = desktop::read(c, move || {
        Ok(allowed.into_iter().filter_map(|app| Some((n.0.process_start(app.pid)?, app))).collect::<Vec<_>>())
    })
    .await?;
    let open = c.k.ext::<OpenApps>().ok_or_else(changed)?;
    let mut all = open.0.lock().unwrap_or_else(|p| p.into_inner());
    let picks = all.entry(ws).or_default();
    picks.retain(|p| {
        p.target.as_ref().is_none_or(|t| t.fresh(c.k.now()))
            && observed.iter().any(|(t, a)| *t == p.started && *a == p.app)
    });
    for (started, app) in observed {
        if !picks.iter().any(|p| p.target.is_none() && p.app == app) {
            picks.push(Pick { app, target: None, started, id: new_id("app") });
        }
    }
    for row in rows {
        row.instance = picks.iter().find(|p| p.target.is_none() && p.app == row.app).map(|p| p.id.clone());
    }
    Ok(())
}

fn resolve(c: &Ctx, db: &Connection, ws: &str, id: &str) -> Result<Pick> {
    let open = c.k.ext::<OpenApps>().ok_or_else(changed)?;
    let pick = open
        .0
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(ws)
        .and_then(|apps| apps.iter().find(|p| p.id == id))
        .cloned()
        .ok_or_else(|| {
            if id.starts_with("window_") || id.starts_with("review_window_") {
                window::changed()
            } else {
                changed()
            }
        })?;
    if pick.target.as_ref().is_some_and(|t| !t.fresh(c.k.now())) {
        return Err(window::changed());
    }
    if !sessions::allowed(db, ws, &safety::key(&pick.app))? {
        return Err(changed());
    }
    Ok(pick)
}

pub(crate) fn selected(c: &Ctx, db: &Connection, ws: &str) -> Result<Option<Pick>> {
    let Some(tasks) = c.k.ext::<ComputerTasks>() else { return Ok(None) };
    (tasks.selection)(db, ws, &c.actor)?
        .map(|id| {
            let pick = resolve(c, db, ws, &id)?;
            window::held(c, db, ws, &pick)?;
            Ok(pick)
        })
        .transpose()
}

pub(crate) fn current(c: &Ctx) -> Result<Option<Pick>> {
    if c.actor.agent_id().is_none() {
        return Ok(None);
    }
    c.read(|db| selected(c, db, c.workspace()?))
}

impl Pick {
    pub(crate) fn can_control(&self) -> bool {
        self.target.is_none()
    }
    pub(crate) fn app(&self) -> &App {
        &self.app
    }

    pub(crate) fn matches(&self, key: &str, pid: Option<i32>) -> bool {
        pid == Some(self.app.pid) && key == safety::key(&self.app)
    }

    pub(crate) fn verify(&self, c: &Ctx, n: &dyn Computer) -> Result<()> {
        let pid = self.app.pid;
        if n.open_app(pid).ok().flatten().as_ref() != Some(&self.app)
            || n.process_start(pid) != Some(self.started)
            || safety::blocked(&self.app).is_some()
        {
            revoke(&c.k, c.workspace()?, Some(&safety::key(&self.app)));
            return Err(changed());
        }
        if let Some(t) = &self.target {
            t.verify(c, n, &self.app)?;
        }
        Ok(())
    }
}

// Shared by discovery, approval facts, confirmation text and ordinary reads.
// A wrong PID must not even reach the adapter's accessibility methods.
pub(crate) async fn apps(c: &Ctx, n: Arc<Native>, pid: Option<i32>) -> Result<Vec<App>> {
    let pick = current(c)?;
    if pick.as_ref().is_some_and(|p| pid.is_some_and(|pid| pid != p.app.pid)) {
        return Err(changed());
    }
    let guard = c.clone();
    let apps = desktop::read(c, move || {
        // On macOS app discovery also lets the owner choose apps before
        // granting Accessibility. A Linux host needs a usable display even for discovery.
        let permissions = n.0.permissions();
        if permissions.platform == "linux" {
            crate::capability::control(&permissions)?;
        }
        if let Some(p) = pick {
            p.verify(&guard, &*n.0)?;
            return Ok(vec![p.app]);
        }
        n.0.apps()
    })
    .await?;
    sessions::check(c)?;
    Ok(apps)
}

/// Do not deliver data from a process that changed during a native read.
pub(crate) async fn after_read(c: &Ctx) -> Result<()> {
    if let Some(p) = current(c)? {
        let guard = c.clone();
        let n = native(c)?;
        desktop::read(c, move || p.verify(&guard, &*n.0)).await?;
        sessions::check(c)?;
    }
    Ok(())
}

pub(crate) fn before_input(c: &Ctx, n: &dyn Computer, pid: i32) -> Result<()> {
    if let Some(p) = current(c)? {
        if p.app.pid != pid {
            return Err(changed());
        }
        p.verify(c, n)?;
    }
    Ok(())
}

// Desktop-wide mouse events and simulated typing into whichever window
// has focus cannot be confined to one process. Use app controls by ref.
pub(crate) fn action(c: &Ctx, kind: &str, i: &crate::ops::ActIn) -> Result<()> {
    window::app_only(c)?;
    if current(c)?.is_some()
        && (i.x.is_some()
            || i.y.is_some()
            || kind == "scroll"
            || (matches!(kind, "key" | "type") && !native(c)?.0.targets_keyboard()))
    {
        return Err(Error::new(Code::Denied, "Choose a button or field in the selected app."));
    }
    Ok(())
}

pub(crate) fn unscoped(c: &Ctx) -> Result<()> {
    if current(c)?.is_some() {
        return Err(changed());
    }
    Ok(())
}

pub(crate) fn register(s: &mut Setup) {
    s.provide(Arc::new(OpenApps::default()));
    window::register(s);
    s.ops.add(Op::write("computer.start_task", "Start a task in the selected app").ui_only(),
        |c: Ctx, mut i: ComputerTask| async move {
            crate::ops::control_host(&c)?;
            let n = native(&c)?;
            let ws = c.workspace()?;
            let tasks = c.k.ext::<ComputerTasks>().ok_or_else(changed)?;
            let pick = c.read(|db| resolve(&c, db, ws, &i.instance))?;
            window::revision(&pick, i.revision)?;
            if pick.app.pid != i.pid { return Err(changed()); }
            let window_only = pick.target.is_some();
            let guard = c.clone();
            desktop::read(&c, move || {
                if !window_only {
                    crate::capability::control(&n.0.permissions())?;
                }
                // Verifying a window checks both grants and permanently
                // invalidates this review if either has been withdrawn.
                pick.verify(&guard, &*n.0)
            }).await?;
            let sent = c.write(|tx| {
                let pick = resolve(&c, tx, ws, &i.instance)?;
                window::revision(&pick, i.revision)?;
                let idle: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM computer_control WHERE workspace_id=? AND state='idle' AND revision=?)
                     AND NOT EXISTS(SELECT 1 FROM computer_control WHERE state IN ('agent','person'))",
                    rusqlite::params![ws, i.revision], |r| r.get(0))?;
                if !idle || sessions::shared(&c, tx, ws)? { return Err(changed()); }
                if pick.target.is_none() { return (tasks.start)(tx, ws, i); }
                let id = new_id("window");
                i.instance = id.clone();
                let agent = i.agent_id.clone();
                let started = (tasks.start)(tx, ws, i)?;
                window::bind(&c, tx, ws, pick, agent, started.run_id.clone(), id)?;
                Ok(started)
            })?;
            if window_only { sessions::started(&c, ws); }
            Ok(sent)
        });
}
