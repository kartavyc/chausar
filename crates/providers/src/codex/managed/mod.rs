//! Optional Chausar-only Codex and OpenCode packages. The selected copy is independent of
//! sign-in, workspace settings and every other program on this Mac. A download
//! never changes the selected program, even when this is the first copy.
mod checks;
mod download;
mod lock;
pub(crate) mod opencode;
mod package;
mod release;
#[cfg(test)]
mod tests;
mod updates;

use super::Codex;
use chausar_kernel::{Clock, Code, Error, Ms, Result, new_id};
use checks::{CheckStatus, Checks, Dispatch};
use download::{DownloadAttempt, DownloadRecovery};
use package::CopyRecord;
use release::CodexRelease;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio_util::sync::CancellationToken;

fn bad() -> Error {
    Error::unavailable(
        "This Codex package did not pass verification. Check for updates or use a different copy.",
    )
}
pub(crate) fn stale() -> Error {
    Error::conflict("The Codex choices changed. Refresh the list before trying again.")
}
pub(crate) fn busy() -> Error {
    Error::conflict("Codex is busy. Finish the current work or sign-in and try again.")
        .data(serde_json::json!({"need":"codex_idle"}))
}
pub(crate) fn denied() -> Error {
    Error::new(Code::Denied, "Only the owner on this Mac can manage Codex copies.")
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum CodexAction {
    /// Without `hourly`, look up the release now. With `hourly`, only save the preference.
    Check {
        hourly: Option<bool>,
        preference: Option<String>,
    },
    AutomaticDownloads {
        enabled: bool,
        preference: String,
        revision: String,
    },
    Download {
        version: String,
        sha256: String,
    },
    Cancel {
        id: String,
    },
    Use {
        revision: String,
        reviewed_connection: Option<String>,
        switch_review: Option<String>,
        sha256: String,
    },
    UseSystem {
        revision: String,
        reviewed_connection: Option<String>,
        switch_review: Option<String>,
    },
    CancelSwitch {
        id: String,
        revision: String,
        switch_review: String,
        reviewed_connection: Option<String>,
    },
    Remove {
        revision: String,
        sha256: String,
    },
}

#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct CodexProgram {
    pub revision: String,
    pub selected: Option<String>,
    copies: Vec<CodexRelease>,
    available: Option<CodexRelease>,
    download: Option<CodexDownload>,
    download_recovery: Option<DownloadRecovery>,
    release_check: CheckStatus,
    pub system_found: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub switch_busy: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub switch_review: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_switch: Option<PendingSwitch>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct PendingSwitch {
    pub id: String,
    pub sha256: Option<String>,
    pub needs_review: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
struct CodexDownload {
    #[schemars(default)]
    automatic: bool,
    id: String,
    version: String,
    total: u64,
    received: u64,
}

struct Progress {
    id: String,
    release: CodexRelease,
    received: AtomicU64,
    stop: CancellationToken,
    dispatch: Dispatch,
}

impl Progress {
    fn new(release: CodexRelease) -> Self {
        Self {
            id: new_id("get"),
            release,
            received: AtomicU64::new(0),
            stop: CancellationToken::new(),
            dispatch: Dispatch::default(),
        }
    }
    fn status(&self) -> CodexDownload {
        CodexDownload {
            automatic: self.dispatch.automatic(),
            id: self.id.clone(),
            version: self.release.version.clone(),
            total: self.release.bytes,
            received: self.received.load(Ordering::Relaxed),
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Library {
    revision: String,
    selected: Option<String>,
    copies: Vec<CopyRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    download_attempt: Option<DownloadAttempt>,
    // A cancellation, failed transfer or deliberate removal must survive newer attempts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reviewed_through: Option<CodexRelease>,
}

impl Library {
    fn get(&self, sha: &str) -> Result<&CopyRecord> {
        self.copies.iter().find(|c| c.release.digest == sha).ok_or_else(stale)
    }
    fn expect(&self, revision: &str) -> Result<()> {
        if self.revision != revision {
            return Err(stale());
        }
        Ok(())
    }
}

pub(crate) struct Copies {
    opencode: Option<opencode::Registry>,
    root: PathBuf,
    job: Mutex<Option<Arc<Progress>>>,
    changing: tokio::sync::Mutex<()>,
}

struct InFlight<'a>(&'a Copies);
impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.0.job.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
}

fn occupied(live: &Option<Arc<super::Server>>) -> bool {
    live.as_ref().is_some_and(|s| !s.peer.is_gone() && (Arc::strong_count(s) > 1 || s.signing_in()))
}

impl Codex {
    // All local sign-ins share the selected executable. Hold each idle server
    // until the switch commits, and only then retire the old process.
    pub(crate) fn pause_for_switch(&self) -> Result<impl FnOnce() + '_> {
        let mut live = self.live.try_lock().map_err(|_| busy())?;
        if occupied(&live) {
            return Err(busy());
        }
        Ok(move || {
            if let Some(server) = live.take() {
                server.peer.stop();
            }
        })
    }

    pub(crate) fn switch_busy(&self) -> bool {
        self.live.try_lock().map_or(true, |live| occupied(&live))
    }
}

impl Copies {
    pub fn new(root: PathBuf) -> Self {
        Self {
            opencode: None,
            root,
            job: Mutex::default(),
            changing: tokio::sync::Mutex::new(()),
        }
    }

    fn library(&self) -> Result<Library> {
        let path = self.root.join("library.json");
        let parent = self.root.parent().ok_or_else(bad)?;
        package::dir(parent)?;
        if let Ok(meta) = self.root.symlink_metadata()
            && !meta.is_dir()
        {
            return Err(bad());
        }
        if path.symlink_metadata().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
            return Ok(Library::default());
        }
        let lib: Library = serde_json::from_slice(&package::json_bytes(&path)?).map_err(|_| bad())?;
        let mut seen = std::collections::HashSet::new();
        if lib.copies.len() > 5
            || lib.copies.iter().any(|c| !self.valid_release(&c.release) || !seen.insert(&c.release.digest))
            || lib.selected.as_ref().is_some_and(|s| lib.get(s).is_err())
            || lib.reviewed_through.as_ref().is_some_and(|r| !self.valid_release(r))
            || lib.download_attempt.as_ref().is_some_and(|a| !a.valid() || !self.valid_release(&a.release))
        {
            return Err(bad());
        }
        Ok(lib)
    }

    fn save(&self, lib: &mut Library) -> Result<()> {
        lib.revision = new_id("copies");
        self.write_library(lib)
    }

    fn write_library(&self, lib: &Library) -> Result<()> {
        let tmp = self.root.join(new_id("copies"));
        let mut out = fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        let written = (|| -> Result<()> {
            out.write_all(&serde_json::to_vec(lib)?)?;
            out.sync_all()?;
            fs::rename(&tmp, self.root.join("library.json"))?;
            Ok(())
        })();
        if written.is_err() {
            let _ = fs::remove_file(tmp);
        }
        written
    }

    pub fn status(&self, now: Ms) -> Result<CodexProgram> {
        let mut lib = self.library()?;
        let checks = Checks::load(&self.root)?;
        let download = self.job.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|j| j.status());
        let download_recovery = if download.is_none()
            && lib.download_attempt.is_some()
            && let Some(_lock) = self.lock_library()?
        {
            // Another manager can be ending its transfer just as we read the library.
            lib = self.library()?;
            lib.download_attempt.as_ref().map(DownloadAttempt::recovery)
        } else {
            None
        };
        Ok(CodexProgram {
            revision: lib.revision,
            release_check: checks.status(now, lib.selected.is_some()),
            selected: lib.selected,
            copies: lib.copies.into_iter().map(|c| c.release).collect(),
            available: checks.offer().filter(|r| self.valid_release(r)).cloned(),
            download,
            download_recovery,
            system_found: if self.opencode.is_some() {
                crate::paths::find("opencode").is_some()
            } else {
                super::system().is_some()
            },
            switch_busy: None,
            switch_review: None,
            pending_switch: None,
        })
    }

    /// Idle discovery only needs to know what is installed. Reading hundreds
    /// of megabytes every five minutes would keep waking a sleeping drive.
    pub fn selected_version(&self) -> Result<Option<String>> {
        let lib = self.library()?;
        let Some(id) = &lib.selected else {
            return Ok(None);
        };
        let record = lib.get(id)?;
        if self.opencode.is_some() {
            opencode::present(&self.root.join(id), record)?;
        } else {
            package::present(&self.root.join(id), record).map_err(|_| bad())?;
        }
        Ok(Some(record.release.version.clone()))
    }

    /// Once selected, require exactly this copy on every process start. A bad
    /// or missing file must not silently transfer a task to the system program.
    pub async fn selected(&self) -> Result<Option<PathBuf>> {
        let lib = self.library()?;
        let Some(id) = &lib.selected else {
            return Ok(None);
        };
        if self.opencode.is_some() {
            return opencode::verify(self.root.join(id), lib.get(id)?.clone()).await.map(Some);
        }
        package::verify(self.root.join(id), lib.get(id)?.clone()).await.map(Some)
    }

    fn offer(&self, version: &str, digest: &str) -> Result<CodexRelease> {
        Checks::load(&self.root)?
            .offer()
            .filter(|r| self.valid_release(r) && r.version == version && r.digest == digest)
            .cloned()
            .ok_or_else(stale)
    }

    fn cancel(&self, id: &str) -> Result<()> {
        let slot = self.job.lock().unwrap_or_else(|e| e.into_inner());
        let job = slot.as_ref().filter(|j| j.id == id).ok_or_else(stale)?;
        job.stop.cancel();
        Ok(())
    }

    fn remove(&self, revision: &str, sha: &str) -> Result<()> {
        let _lock = self.lock_library()?.ok_or_else(busy)?;
        let mut lib = self.library()?;
        lib.expect(revision)?;
        let removed = lib.get(sha)?.release.clone();
        if lib.selected.as_deref() == Some(sha) {
            if self.opencode.is_some() {
                return Err(opencode::stale());
            }
            return Err(Error::conflict("Switch to a different Codex copy before removing this one."));
        }
        let folder = self.root.join(sha);
        if folder.symlink_metadata().is_ok() {
            package::dir(&folder)?;
            fs::remove_dir_all(folder)?;
        }
        lib.remember(&removed);
        lib.copies.retain(|c| c.release.digest != sha);
        self.save(&mut lib)
    }

    #[cfg(test)]
    async fn select(&self, codex: &Codex, revision: &str, sha: Option<String>) -> Result<()> {
        self.select_checked(codex, revision, sha, || Ok(())).await
    }

    #[cfg(test)]
    async fn select_checked(
        &self,
        codex: &Codex,
        revision: &str,
        sha: Option<String>,
        check: impl Fn() -> Result<()>,
    ) -> Result<()> {
        self.switch(codex, revision, sha, None, |save| {
            check()?;
            save()
        })
        .await
    }

    /// Check the reviewed library without starting a process. Hold the same
    /// library lock as a download or an immediate selection until admission.
    pub fn reserve<T>(
        &self,
        revision: &str,
        sha: Option<&str>,
        admit: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let _lock = self.lock_library()?.ok_or_else(busy)?;
        let lib = self.library()?;
        lib.expect(revision)?;
        if lib.selected.as_deref() == sha {
            return Err(stale());
        }
        if let Some(id) = sha {
            lib.get(id)?;
        } else if super::system().is_none() {
            return Err(stale());
        }
        admit()
    }

    pub async fn switch(
        &self,
        codex: &Codex,
        revision: &str,
        sha: Option<String>,
        receipt: Option<&str>,
        checked: impl Fn(&dyn Fn() -> Result<()>) -> Result<()>,
    ) -> Result<()> {
        let _change = self.changing.try_lock().map_err(|_| busy())?;
        // Skip even the temporary verification process if the selection cannot change.
        if codex.switch_busy() {
            return Err(busy());
        }
        checked(&|| Ok(()))?;
        let _lock = self.lock_library()?.ok_or_else(busy)?;
        let mut lib = self.library()?;
        lib.expect(revision)?;
        if lib.selected == sha {
            return Err(stale());
        }
        if let Some(id) = &sha {
            let record = lib.get(id)?.clone();
            let path = package::verify(self.root.join(id), record.clone()).await?;
            package::probe(path, &record.release.version).await?;
        } else if receipt.is_some() && super::system().is_none() {
            return Err(stale());
        }
        // The same lock serializes sign-in, chat and background checks at launch.
        // Do not interrupt anyone. Refuse the switch if they started meanwhile.
        let mut active = codex.live.try_lock().map_err(|_| busy())?;
        if occupied(&active) {
            return Err(busy());
        }
        self.library()?.expect(revision)?;
        lib.selected = sha;
        // A crash after rename but before SQLite commit leaves a receipt.
        lib.revision = receipt.map(str::to_owned).unwrap_or_else(|| new_id("copies"));
        checked(&|| self.write_library(&lib))?;
        if let Some(server) = active.take() {
            server.peer.stop();
        }
        Ok(())
    }

    pub async fn apply(&self, clock: &Clock, input: CodexAction) -> Result<()> {
        if let CodexAction::Cancel { id } = input {
            self.cancel(&id)?;
            return Ok(());
        }
        if let CodexAction::Check { hourly: Some(hourly), preference } = input {
            return Checks::set_hourly(&self.root, clock.now(), hourly, preference.as_deref());
        }
        if let CodexAction::AutomaticDownloads { enabled, preference, revision } = input {
            // Withdrawal stays available during a transfer and after returning to the system copy.
            let _lock = if enabled {
                let lock = self.lock_library()?.ok_or_else(busy)?;
                let lib = self.library()?;
                lib.expect(&revision)?;
                if lib.selected.is_none() {
                    return Err(stale());
                }
                Some(lock)
            } else {
                None
            };
            return Checks::set_downloads(&self.root, &preference, enabled);
        }
        let _lock = self.changing.try_lock().map_err(|_| busy())?;
        match input {
            CodexAction::Check { hourly: None, preference: Some(_) } => return Err(stale()),
            CodexAction::Check { hourly: None, preference: None } => {
                let _library = self.lock_library()?.ok_or_else(busy)?;
                self.library()?;
                Checks::check(&self.root, clock, false, |d| self.check_release(d)).await?;
            }
            CodexAction::Download { version, sha256 } => {
                self.fetch(&version, &sha256, |release, path, progress| async move {
                    self.download_release(&release, &path, &progress).await
                })
                .await?;
            }
            CodexAction::Use { .. } | CodexAction::UseSystem { .. } | CodexAction::CancelSwitch { .. } => {
                unreachable!()
            }
            CodexAction::Remove { revision, sha256 } => self.remove(&revision, &sha256)?,
            CodexAction::Cancel { .. }
            | CodexAction::Check { hourly: Some(_), .. }
            | CodexAction::AutomaticDownloads { .. } => unreachable!(),
        }
        Ok(())
    }
}
