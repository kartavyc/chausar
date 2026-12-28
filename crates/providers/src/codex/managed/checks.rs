//! Host-local permission and receipts for metadata checks. The copy library has
//! its own revision because looking for releases must not change a pinned copy.
use super::{bad, busy, package, release::CodexRelease};
use chausar_kernel::{Clock, HOUR, MINUTE, Ms, Result, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, TryLockError},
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

pub(super) struct Dispatch(Option<HourlyAttempt>);

#[derive(Clone)]
struct HourlyAttempt {
    root: PathBuf,
    id: String,
    clock: Clock,
}

impl HourlyAttempt {
    fn current(&self) -> Result<bool> {
        let state = Checks::load(&self.root)?;
        Ok(state.hourly && state.active.is_some_and(|a| a.id == self.id && a.until > self.clock.now()))
    }

    async fn revoked(&self) -> Result<()> {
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
}

impl Dispatch {
    pub(super) async fn send<Request, Response, F>(
        self,
        resolve: impl Future<Output = Result<Request>>,
        send: impl FnOnce(Request) -> F,
    ) -> Result<Option<Response>>
    where
        F: Future<Output = Result<Response>>,
    {
        let request = resolve.await?;
        let send = async { send(request).await };
        let Some(attempt) = self.0 else { return send.await.map(Some) };
        let mut send = pin!(send);
        let mut dispatched = false;
        poll_fn(|cx| {
            // The first poll starts the request. Serialize it with the persisted opt-out,
            // including when DNS and the preference edit finish on different threads.
            let _lock = if dispatched {
                None
            } else {
                let lock = Checks::lock(&attempt.root)?;
                if !attempt.current()? {
                    return Poll::Ready(Ok(None));
                }
                dispatched = true;
                Some(lock)
            };
            send.as_mut().poll(cx).map(|result| result.map(Some))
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
            last_checked_at: self.last.as_ref().map(|r| r.at),
            next_check_at: self.next_check_at.filter(|_| self.hourly && managed),
            outcome,
        }
    }

    pub fn set_hourly(root: &Path, now: Ms, hourly: bool) -> Result<()> {
        let changed = Self::change(root, |state| {
            if state.hourly == hourly {
                return Ok(None);
            }
            state.hourly = hourly;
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

    fn due(&self, now: Ms) -> bool {
        self.hourly && self.next_check_at.is_some_and(|t| t <= now)
    }

    pub async fn check<F>(
        root: &Path,
        clock: &Clock,
        hourly: bool,
        fetch: impl FnOnce(Dispatch) -> F,
    ) -> Result<()>
    where
        F: Future<Output = Result<Option<CodexRelease>>>,
    {
        if hourly && !Self::load(root)?.due(clock.now()) {
            return Ok(());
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
        let Some(attempt) = attempt else { return Ok(()) };
        let mut running = RunningCheck { root, id: &attempt.id, finished: false };
        let hourly = hourly.then(|| HourlyAttempt {
            root: root.to_owned(),
            id: attempt.id.clone(),
            clock: clock.clone(),
        });
        let dispatch = Dispatch(hourly.clone());
        let result = if let Some(hourly) = hourly {
            tokio::select! {
                biased;
                result = hourly.revoked() => return result,
                result = async { fetch(dispatch).await } => result,
            }
        } else {
            fetch(dispatch).await
        };
        let result = match result {
            Ok(Some(release)) => Ok(release),
            Ok(None) => return Ok(()),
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
        if completed.is_none() { Ok(()) } else { result.map(|_| ()) }
    }

    fn lock(root: &Path) -> Result<File> {
        package::dir(root)?;
        let lock_path = root.join("release-checks.lock");
        if lock_path.symlink_metadata().is_ok_and(|m| !m.is_file()) {
            return Err(bad());
        }
        let mut options = File::options();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600).custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
        }
        let lock = options.open(lock_path)?;
        // Managers may be rebuilt on reconnect. Serialize edits by home, including across processes.
        match lock.try_lock() {
            Ok(()) => Ok(lock),
            Err(TryLockError::WouldBlock) => Err(busy()),
            Err(TryLockError::Error(e)) => Err(e.into()),
        }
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
