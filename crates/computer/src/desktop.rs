//! Windows observations belong to one uninterrupted period of desktop access.
//! A blocking input can outlive its caller. Both hold the same exclusive lease,
//! so even a new tree cannot restore access while late input is still possible.
use crate::lists::Lists;
use crate::ops::{Native, blocking};
use crate::platform::{App, windows::Session};
use chausar_kernel::{Code, Ctx, Error, Kernel, Result, new_id};
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

#[derive(Default)]
pub(crate) struct Desktop {
    generation: Mutex<String>,
    input: Arc<AsyncMutex<()>>,
}

pub(crate) fn session_problem(session: Session) -> Error {
    if session == Session::Locked {
        Error::new(Code::NotAllowedNow, "The Windows display on the computer running Chausar is locked. Ask the person at that computer to unlock it.")
            .recovery("Read the app again with computer.tree once the display is unlocked.")
    } else {
        Error::new(
            Code::NotAllowedNow,
            "Chausar cannot verify an unlocked Windows desktop on the machine running it. Check that Chausar is running in a signed-in desktop session.",
        )
    }
}

fn observe() -> Error {
    Error::new(Code::NotAllowedNow, "Windows needs a fresh view of the app before another action.")
        .recovery("Wait for any pending input to finish, then read the app with computer.tree.")
}

pub(crate) fn uncertain() -> Error {
    Error::new(Code::Uncertain, "The action may have reached the Windows app.")
        .recovery("Do not repeat it. Wait for input to finish and check the result with computer.tree.")
}

// A restart must not revive a pre-timeout approval or turn an empty cache
// into permission to act by coordinates. No control metadata goes to disk.
pub(crate) fn restart(k: &Kernel) -> Result<()> {
    if k.ext::<Native>().is_some_and(|n| n.0.windows_session().is_some())
        && k.db().read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM computer_actions WHERE outcome='uncertain')",
                [],
                |r| r.get::<_, bool>(0),
            )?)
        })?
        && let Some(desktop) = k.ext::<Desktop>()
    {
        invalidate(k, &desktop);
    }
    Ok(())
}

fn invalidate(k: &Kernel, desktop: &Desktop) {
    let mut generation = desktop.generation.lock().unwrap_or_else(|p| p.into_inner());
    *generation = new_id("read");
    if let Some(lists) = k.ext::<Lists>() {
        lists.clear();
    }
    crate::view::discard(k);
    crate::task::window::invalidate(k);
}

#[derive(Clone)]
pub(crate) struct Access(Option<(Arc<Desktop>, String)>, Option<String>);

impl Access {
    pub fn start(c: &Ctx) -> Result<Self> {
        let n = c.k.ext::<Native>().ok_or_else(|| Error::internal("missing computer"))?;
        let mac = n.0.mac_session();
        if let Some(session) = mac
            && session != Session::Unlocked
        {
            let desktop = c.k.ext::<Desktop>().ok_or_else(|| Error::internal("missing desktop"))?;
            invalidate(&c.k, &desktop);
            return Err(Error::new(
                Code::NotAllowedNow,
                if session == Session::Locked {
                    "The Mac running Chausar is locked. Unlock it and review the window again."
                } else {
                    "Chausar cannot verify the active Mac desktop. Sign in on that Mac and review the window again."
                },
            ));
        }
        let Some(session) = n.0.windows_session() else {
            let generation = mac
                .and_then(|_| c.k.ext::<Desktop>())
                .map(|d| d.generation.lock().unwrap_or_else(|p| p.into_inner()).clone());
            return Ok(Self(None, generation));
        };
        let desktop = c.k.ext::<Desktop>().ok_or_else(|| Error::internal("missing desktop"))?;
        if session != Session::Unlocked {
            invalidate(&c.k, &desktop);
            return Err(session_problem(session));
        }
        let generation = desktop.generation.lock().unwrap_or_else(|p| p.into_inner()).clone();
        Ok(Self(Some((desktop, generation)), None))
    }

    pub fn check(&self, c: &Ctx) -> Result<()> {
        let current = Self::start(c)?;
        if self.1 != current.1 {
            return Err(crate::task::window::changed());
        }
        if current.generation() != self.generation() {
            return Err(observe());
        }
        Ok(())
    }

    pub fn generation(&self) -> Option<&str> {
        self.0.as_ref().map(|(_, g)| g.as_str())
    }

    // Keep raw accessibility paths inside the adapter. After invalidation even
    // an identical path in a new tree must not revive an earlier request.
    pub fn resolve(&self, r: &mut Option<String>) -> Result<()> {
        if let Some(g) = self.generation().filter(|g| !g.is_empty())
            && let Some(path) = r
        {
            *path = path.strip_prefix(g).and_then(|s| s.strip_prefix(':')).ok_or_else(observe)?.into();
        }
        Ok(())
    }

    pub fn label(&self, r: &mut String) {
        if let Some(g) = self.generation().filter(|g| !g.is_empty()) {
            *r = format!("{g}:{r}");
        }
    }

    pub fn lease(&self) -> Result<Option<OwnedMutexGuard<()>>> {
        self.0.as_ref().map(|(d, _)| d.input.clone().try_lock_owned().map_err(|_| observe())).transpose()
    }

    pub fn require(&self, c: &Ctx, pid: Option<i32>, key: Option<&str>) -> Result<()> {
        if self.generation().is_some_and(|g| !g.is_empty()) {
            let ws = c.workspace()?;
            if !c.k.ext::<Lists>().is_some_and(|l| l.observed(ws, pid, key)) {
                return Err(observe());
            }
        }
        Ok(())
    }

    pub fn remember(&self, c: &Ctx, app: &App, nodes: &[crate::platform::Node]) -> Result<Option<String>> {
        self.check(c)?;
        // A concurrent lock must clear this list or prevent it from being added.
        let _generation = if let Some((d, g)) = &self.0 {
            let current = d.generation.lock().unwrap_or_else(|p| p.into_inner());
            if *current != *g {
                return Err(observe());
            }
            Some(current)
        } else {
            None
        };
        let ws = c.workspace()?;
        Ok(c.k.ext::<Lists>().map(|l| l.add(ws, app, nodes)))
    }

    pub async fn input<T: Send + 'static>(
        &self,
        c: &Ctx,
        f: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let handoff_lease = crate::handoff::ordinary_input(c)?;
        let f = move || {
            let _handoff_lease = handoff_lease;
            f()
        };
        let Some((desktop, _)) = &self.0 else { return blocking(f).await };
        let lease = Arc::new(self.lease()?);
        self.check(c)?;
        let mut pending = Pending(Some((c, desktop)));
        let worker = lease.clone();
        let task = blocking(move || {
            let _worker = worker;
            f()
        });
        let answer = tokio::time::timeout(Duration::from_secs(10), task).await;
        let result = match answer {
            Ok(Err(e)) if matches!(e.code, Code::Timeout | Code::Uncertain | Code::Internal) => {
                return Err(uncertain());
            }
            Err(_) => return Err(uncertain()),
            Ok(result) => result,
        };
        if self.check(c).is_err() {
            return Err(uncertain());
        }
        pending.0 = None;
        result
    }
}

// Also covers cancellation or expiry of an enclosing operation.
struct Pending<'a>(Option<(&'a Ctx, &'a Desktop)>);

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        if let Some((c, desktop)) = self.0 {
            invalidate(&c.k, desktop);
        }
    }
}

/// Before asking for permission, including direct send, delete and launch calls.
pub(crate) async fn ready(c: Ctx, v: Value) -> Result<()> {
    let n = crate::ops::native(&c)?;
    let access = Access::start(&c)?;
    let p = blocking(move || Ok(n.0.permissions())).await?;
    access.check(&c)?;
    crate::capability::control(&p)?;
    if crate::task::current(&c)?.is_some() {
        let i = serde_json::from_value::<crate::ops::ActIn>(v.clone())?;
        crate::task::action(&c, crate::ops::do_of(&v), &i)?;
        crate::task::apps(&c, crate::ops::native(&c)?, Some(i.pid)).await?;
    }
    if access.0.is_none() {
        return Ok(());
    }
    let _lease = access.lease()?;
    access.require(&c, v["pid"].as_i64().map(|p| p as i32), v["app"].as_str())?;
    access.resolve(&mut v["ref"].as_str().map(str::to_owned))
}

/// Recheck even on failure: a native error may itself describe a window.
pub(crate) async fn read<T: Send + 'static>(
    c: &Ctx,
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    let access = Access::start(c)?;
    let result = blocking(f).await;
    access.check(c)?;
    result
}
