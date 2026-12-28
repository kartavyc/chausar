//! Host-local permission and receipts for metadata checks. The copy library has
//! its own revision because looking for releases must not change a pinned copy.
use super::{bad, busy, package, release::CodexRelease};
use chausar_kernel::{Clock, HOUR, MINUTE, Ms, Result, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, TryLockError},
    future::Future,
    io::{ErrorKind, Write},
    path::Path,
};

const FILE: &str = "release-checks.json";
const CHECK_LEASE: Ms = MINUTE;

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

#[derive(Deserialize, Serialize)]
struct Receipt {
    at: Ms,
    release: Option<CodexRelease>,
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
        Self::change(root, |state| {
            if state.hourly == hourly {
                return Ok(None);
            }
            state.hourly = hourly;
            if hourly {
                let first = now.saturating_add(HOUR);
                state.next_check_at = Some(state.next_check_at.map_or(first, |at| at.max(first)));
            } else if state.active.as_ref().is_some_and(|a| a.hourly) {
                // A request already dispatched may finish. Its response can no longer publish an offer.
                state.active = None;
            }
            Ok(Some(()))
        })?;
        Ok(())
    }

    fn due(&self, now: Ms) -> bool {
        self.hourly && self.next_check_at.is_some_and(|t| t <= now)
    }

    pub async fn check<F>(root: &Path, clock: &Clock, hourly: bool, fetch: impl FnOnce() -> F) -> Result<()>
    where
        F: Future<Output = Result<CodexRelease>>,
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
        let result = fetch().await;
        Self::change(root, |state| {
            if state.active.as_ref().is_none_or(|a| a.id != attempt.id) {
                return Ok(None);
            }
            let at = clock.now();
            state.failures = if result.is_ok() { 0 } else { state.failures.saturating_add(1) };
            let delay = (HOUR << state.failures.min(5)).min(24 * HOUR);
            state.next_check_at = Some(at.saturating_add(delay));
            state.active = None;
            state.last = Some(Receipt { at, release: result.as_ref().ok().cloned() });
            Ok(Some(()))
        })?;
        result.map(|_| ())
    }

    fn change<T>(root: &Path, edit: impl FnOnce(&mut Self) -> Result<Option<T>>) -> Result<Option<T>> {
        package::dir(root.parent().ok_or_else(bad)?)?;
        if root.symlink_metadata().is_err_and(|e| e.kind() == ErrorKind::NotFound) {
            crate::private::only_ours(root)?;
        }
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
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(busy()),
            Err(TryLockError::Error(e)) => return Err(e.into()),
        }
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
