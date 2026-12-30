//! Host-local permissions and receipts for release checks and optional staging. The copy library has
//! its own revision because looking for releases must not change a pinned copy.
use super::{bad, busy, lock::StoreLock, package, release::CodexRelease, stale};
use chausar_kernel::{Clock, HOUR, MINUTE, Ms, Result, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    future::{Future, poll_fn},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    pin::pin,
    sync::LazyLock,
    task::Poll,
    time::Duration,
};
use tokio::sync::watch;

const FILE: &str = "release-checks.json";
const CHECK_LEASE: Ms = MINUTE;
static OPT_OUT: LazyLock<watch::Sender<()>> = LazyLock::new(|| watch::Sender::new(()));

#[cfg(test)]
mod tests;

#[derive(Debug, Serialize, JsonSchema)]
pub(super) struct CheckStatus {
    hourly: bool,
    #[schemars(default)]
    preference: String,
    #[schemars(default)]
    automatic_downloads: bool,
    last_checked_at: Option<Ms>,
    next_check_at: Option<Ms>,
    outcome: CheckOutcome,
}

#[derive(Debug, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum CheckOutcome {
    Never,
    Checking,
    Succeeded,
    Failed,
    Interrupted,
}

#[derive(Default, Deserialize, Serialize)]
pub(super) struct Checks {
    hourly: bool,
    #[serde(default)]
    preference: String,
    #[serde(default)]
    automatic_downloads: bool,
    next_check_at: Option<Ms>,
    active: Option<Attempt>,
    last: Option<Receipt>,
    failures: u8,
}

#[derive(Clone, Deserialize, Serialize)]
struct Attempt {
    id: String,
    hourly: bool,
    until: Ms,
}

struct RunningCheck<'a> {
    root: &'a Path,
    id: &'a str,
    finished: bool,
}

impl Drop for RunningCheck<'_> {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        // A dropped request can be retried immediately. The lease is still the
        // fallback if the process stopped or we could not write the interruption.
        let _ = Checks::change(self.root, |state| {
            let Some(attempt) = state.active.as_mut().filter(|a| a.id == self.id) else { return Ok(None) };
            attempt.until = Ms::MIN;
            Ok(Some(()))
        });
    }
}

#[derive(Deserialize, Serialize)]
struct Receipt {
    at: Ms,
    release: Option<CodexRelease>,
}

#[derive(Clone, Default)]
pub(super) struct Dispatch(Option<Permission>);

#[derive(Clone)]
enum Permission {
    Check { root: PathBuf, id: String, clock: Clock },
    Download { root: PathBuf, preference: String },
}

impl Dispatch {
    // Serialize each network start and final publication with withdrawal.
    // A later opt-in cannot grant permission to work from an older preference.
    pub(super) fn lock(&self) -> Result<Option<StoreLock>> {
        let Some(Permission::Check { root, .. } | Permission::Download { root, .. }) = &self.0 else {
            return Ok(None);
        };
        let lock = Checks::lock(root)?;
        if !self.current()? {
            return Err(stale());
        }
        Ok(Some(lock))
    }

    pub(super) fn automatic(&self) -> bool {
        self.0.is_some()
    }

    pub(super) fn current(&self) -> Result<bool> {
        match &self.0 {
            None => Ok(true),
            Some(Permission::Check { root, id, clock }) => {
                let state = Checks::load(root)?;
                Ok(state.hourly && state.active.is_some_and(|a| a.id == *id && a.until > clock.now()))
            }
            Some(Permission::Download { root, preference }) => {
                let state = Checks::load(root)?;
                Ok(state.hourly && state.automatic_downloads && state.preference == *preference)
            }
        }
    }

    pub(super) async fn revoked(&self) -> Result<()> {
        if !self.automatic() {
            return std::future::pending().await;
        }
        let mut opt_out = OPT_OUT.subscribe();
        while self.current()? {
            tokio::select! {
                _ = opt_out.changed() => {},
                // Another process can edit the same home without an in-process wakeup.
                _ = tokio::time::sleep(Duration::from_secs(1)) => {},
            }
        }
        Ok(())
    }

    pub(super) async fn send<Request, Response, F>(
        self,
        resolve: impl Future<Output = Result<Request>>,
        send: impl FnOnce(Request) -> F,
    ) -> Result<Option<Response>>
    where
        F: Future<Output = Result<Response>>,
    {
        let Some(request) = self.start(resolve).await? else { return Ok(None) };
        self.start(async { send(request).await }).await
    }

    async fn start<T>(&self, work: impl Future<Output = Result<T>>) -> Result<Option<T>> {
        let mut work = pin!(work);
        let mut started = false;
        poll_fn(|cx| {
            let _lock = if started {
                None
            } else {
                started = true;
                match self.lock() {
                    Ok(lock) => lock,
                    Err(_) if !self.current()? => return Poll::Ready(Ok(None)),
                    Err(e) => return Poll::Ready(Err(e)),
                }
            };
            work.as_mut().poll(cx).map(|result| result.map(Some))
        })
        .await
    }
}

impl Checks {
    pub fn load(root: &Path) -> Result<Self> {
        let path = root.join(FILE);
        if path.symlink_metadata().is_err_and(|e| e.kind() == ErrorKind::NotFound) {
            return Ok(Self::default());
        }
        let state: Self = serde_json::from_slice(&package::json_bytes(&path)?).map_err(|_| bad())?;
        if state.last.as_ref().and_then(|r| r.release.as_ref()).is_some_and(|r| !r.valid()) {
            return Err(bad());
        }
        Ok(state)
    }

    pub fn offer(&self) -> Option<&CodexRelease> {
        if self.active.is_some() {
            return None;
        }
        self.last.as_ref()?.release.as_ref()
    }

    pub fn status(&self, now: Ms, managed: bool) -> CheckStatus {
        let outcome = match (&self.active, &self.last) {
            (Some(a), _) if a.until > now => CheckOutcome::Checking,
            (Some(_), _) => CheckOutcome::Interrupted,
            (None, Some(r)) if r.release.is_some() => CheckOutcome::Succeeded,
            (None, Some(_)) => CheckOutcome::Failed,
            (None, None) => CheckOutcome::Never,
        };
        CheckStatus {
            hourly: self.hourly,
            automatic_downloads: self.hourly && self.automatic_downloads,
            preference: self.preference.clone(),
            last_checked_at: self.last.as_ref().map(|r| r.at),
            next_check_at: self.next_check_at.filter(|_| self.hourly && managed),
            outcome,
        }
    }

    pub fn downloads(&self, root: &Path) -> Option<Dispatch> {
        (self.hourly && self.automatic_downloads).then(|| {
            Dispatch(Some(Permission::Download {
                root: root.to_owned(),
                preference: self.preference.clone(),
            }))
        })
    }

    pub fn set_downloads(root: &Path, preference: &str, enabled: bool) -> Result<()> {
        Self::change(root, |state| {
            if !state.hourly || state.preference != preference || state.automatic_downloads == enabled {
                return Err(stale());
            }
            state.automatic_downloads = enabled;
            state.preference = new_id("release");
            Ok(Some(()))
        })?;
        if !enabled {
            OPT_OUT.send_replace(());
        }
        Ok(())
    }

    pub fn set_hourly(root: &Path, now: Ms, hourly: bool, preference: Option<&str>) -> Result<()> {
        let changed = Self::change(root, |state| {
            if preference.is_some_and(|seen| seen != state.preference) {
                return Err(stale());
            }
            if state.hourly == hourly {
                return Ok(None);
            }
            state.hourly = hourly;
            state.preference = new_id("release");
            state.automatic_downloads = false;
            if hourly {
                let first = now.saturating_add(HOUR);
                state.next_check_at = Some(state.next_check_at.map_or(first, |at| at.max(first)));
            } else if state.active.as_ref().is_some_and(|a| a.hourly) {
                state.active = None;
            }
            Ok(Some(()))
        })?;
        if changed.is_some() && !hourly {
            OPT_OUT.send_replace(());
        }
        Ok(())
    }

    pub fn due(&self, now: Ms) -> bool {
        self.hourly && self.next_check_at.is_some_and(|t| t <= now)
    }

    pub async fn check<F>(
        root: &Path,
        clock: &Clock,
        hourly: bool,
        fetch: impl FnOnce(Dispatch) -> F,
    ) -> Result<Option<CodexRelease>>
    where
        F: Future<Output = Result<Option<CodexRelease>>>,
    {
        if hourly && !Self::load(root)?.due(clock.now()) {
            return Ok(None);
        }
        let attempt = Self::change(root, |state| {
            let now = clock.now();
            if hourly && !state.due(now) {
                return Ok(None);
            }
            if state.active.as_ref().is_some_and(|a| a.until > now) {
                return if hourly { Ok(None) } else { Err(busy()) };
            }
            let attempt = Attempt { id: new_id("check"), hourly, until: now.saturating_add(CHECK_LEASE) };
            // A restart or cancellation after dispatch must not immediately repeat the request.
            state.next_check_at = Some(now.saturating_add(HOUR));
            state.active = Some(attempt.clone());
            Ok(Some(attempt))
        })?;
        let Some(attempt) = attempt else { return Ok(None) };
        let mut running = RunningCheck { root, id: &attempt.id, finished: false };
        let dispatch = Dispatch(hourly.then(|| Permission::Check {
            root: root.to_owned(),
            id: attempt.id.clone(),
            clock: clock.clone(),
        }));
        let result = tokio::select! {
            biased;
            result = dispatch.revoked() => return result.map(|()| None),
            result = async { fetch(dispatch.clone()).await } => result,
        };
        let result = match result {
            Ok(Some(release)) => Ok(release),
            Ok(None) => return Ok(None),
            Err(error) => Err(error),
        };
        let completed = Self::change(root, |state| {
            let at = clock.now();
            if state.active.as_ref().is_none_or(|a| a.id != attempt.id || a.until <= at) {
                return Ok(None);
            }
            state.failures = if result.is_ok() { 0 } else { state.failures.saturating_add(1) };
            let delay = (HOUR << state.failures.min(5)).min(24 * HOUR);
            state.next_check_at = Some(at.saturating_add(delay));
            state.active = None;
            state.last = Some(Receipt { at, release: result.as_ref().ok().cloned() });
            Ok(Some(()))
        })?;
        running.finished = true;
        if completed.is_none() { Ok(None) } else { result.map(Some) }
    }

    fn lock(root: &Path) -> Result<StoreLock> {
        StoreLock::acquire(root, "release-checks.lock")?.ok_or_else(busy)
    }

    fn change<T>(root: &Path, edit: impl FnOnce(&mut Self) -> Result<Option<T>>) -> Result<Option<T>> {
        package::dir(root.parent().ok_or_else(bad)?)?;
        if root.symlink_metadata().is_err_and(|e| e.kind() == ErrorKind::NotFound) {
            crate::private::only_ours(root)?;
        }
        let _lock = Self::lock(root)?;
        let mut state = Self::load(root)?;
        let Some(value) = edit(&mut state)? else { return Ok(None) };
        let tmp = root.join(new_id("release-checks"));
        let save = || -> Result<()> {
            let mut out = File::options().write(true).create_new(true).open(&tmp)?;
            out.write_all(&serde_json::to_vec(&state)?)?;
            out.sync_all()?;
            fs::rename(&tmp, root.join(FILE))?;
            #[cfg(unix)]
            File::open(root)?.sync_all()?;
            Ok(())
        };
        if let Err(e) = save() {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        Ok(Some(value))
    }
}
