//! One local download attempt. A restart needs a new owner review and fresh bytes.
use super::{
    Copies, Dispatch, InFlight, Library, Progress, bad, busy, lock::StoreLock, package,
    release::CodexRelease, stale,
};
use chausar_kernel::{Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    future::Future,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum DownloadOutcome {
    Cancelled,
    Failed,
    Interrupted,
}

#[derive(Deserialize, Serialize)]
pub(super) struct DownloadAttempt {
    id: String,
    pub(super) release: CodexRelease,
    outcome: DownloadOutcome,
}

#[derive(Debug, Serialize, JsonSchema)]
pub(super) struct DownloadRecovery {
    pub(super) release: CodexRelease,
    pub(super) outcome: DownloadOutcome,
}

impl DownloadAttempt {
    pub(super) fn valid(&self) -> bool {
        self.release.valid()
            && self.id.strip_prefix("get_").is_some_and(|id| {
                id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            })
    }

    pub(super) fn recovery(&self) -> DownloadRecovery {
        DownloadRecovery { release: self.release.clone(), outcome: self.outcome }
    }

    fn clean_stage(&self, root: &Path) -> Result<()> {
        let path = root.join(&self.id);
        match path.symlink_metadata() {
            Ok(meta) if meta.is_dir() => Ok(fs::remove_dir_all(path)?),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
            Ok(_) => Err(bad()),
        }
    }
}

struct Stage {
    path: PathBuf,
    // Unpacking can outlive its caller. Keep the lock until the worker stops writing.
    _lock: Arc<StoreLock>,
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

impl Copies {
    pub(super) fn lock_library(&self) -> Result<Option<StoreLock>> {
        package::dir(self.root.parent().ok_or_else(bad)?)?;
        if self.root.symlink_metadata().is_err_and(|e| e.kind() == ErrorKind::NotFound) {
            crate::private::only_ours(&self.root)?;
        }
        StoreLock::acquire(&self.root, "library.lock")
    }

    pub(super) async fn fetch<F>(
        &self,
        version: &str,
        sha256: &str,
        download: impl FnOnce(CodexRelease, PathBuf, Arc<Progress>) -> F + Send,
    ) -> Result<()>
    where
        F: Future<Output = Result<()>> + Send,
    {
        let lock = Arc::new(self.lock_library()?.ok_or_else(busy)?);
        let r = self.offer(version, sha256)?;
        self.fetch_locked(lock, r, Dispatch::default(), download).await
    }

    pub(super) async fn fetch_locked<F>(
        &self,
        lock: Arc<StoreLock>,
        r: CodexRelease,
        dispatch: Dispatch,
        download: impl FnOnce(CodexRelease, PathBuf, Arc<Progress>) -> F + Send,
    ) -> Result<()>
    where
        F: Future<Output = Result<()>> + Send,
    {
        if !self.valid_release(&r) {
            return Err(bad());
        }
        let mut lib = self.library()?;
        if lib.get(&r.digest).is_ok()
            || (self.opencode.is_some() && lib.copies.iter().any(|c| c.release.version == r.version))
        {
            return Err(stale());
        }
        if lib.copies.len() >= 5 {
            if self.opencode.is_some() {
                return Err(Error::conflict("Remove an unused OpenCode copy before downloading another."));
            }
            return Err(Error::conflict("Remove an unused Codex copy before downloading another."));
        }
        crate::private::only_ours(&self.root)?;
        if let Some(previous) = &lib.download_attempt {
            previous.clean_stage(&self.root)?;
        }
        let progress = Arc::new(Progress { dispatch, ..Progress::new(r.clone()) });
        lib.remember(&r);
        // Record before transfer. A successful publication clears the attempt in the same save.
        lib.download_attempt = Some(DownloadAttempt {
            id: progress.id.clone(),
            release: r,
            outcome: DownloadOutcome::Interrupted,
        });
        self.write_library(&lib)?;
        *self.job.lock().unwrap_or_else(|e| e.into_inner()) = Some(progress.clone());
        let _running = InFlight(self);
        let result = tokio::select! {
            biased;
            revoked = progress.dispatch.revoked() => revoked.map(|()| false),
            result = self.transfer(&mut lib, lock.clone(), &progress, download) => result,
        };
        if matches!(result, Ok(true)) {
            return Ok(());
        }
        let cancelled = {
            let mut job = self.job.lock().unwrap_or_else(|e| e.into_inner());
            job.take();
            progress.stop.is_cancelled() || matches!(result, Ok(false)) || !progress.dispatch.current()?
        };
        let mut lib = self.library()?;
        if let Some(attempt) = &mut lib.download_attempt {
            attempt.outcome = if cancelled { DownloadOutcome::Cancelled } else { DownloadOutcome::Failed };
            self.write_library(&lib)?;
        }
        if cancelled { Ok(()) } else { result.map(|_| ()) }
    }

    async fn transfer<F>(
        &self,
        lib: &mut Library,
        lock: Arc<StoreLock>,
        progress: &Arc<Progress>,
        download: impl FnOnce(CodexRelease, PathBuf, Arc<Progress>) -> F,
    ) -> Result<bool>
    where
        F: Future<Output = Result<()>>,
    {
        let path = self.root.join(&progress.id);
        fs::create_dir(&path)?;
        let stage = Stage { path, _lock: lock };
        let archive = stage.path.join("download");
        let r = progress.release.clone();
        let stop = &progress.stop;
        tokio::select! {
            biased;
            _ = stop.cancelled() => return Ok(false),
            result = download(r.clone(), archive.clone(), progress.clone()) => result?,
        }
        let opencode = self.opencode.is_some();
        let (stage, record) = tokio::task::spawn_blocking(move || {
            let folder = stage.path.join("package");
            let record = if opencode {
                super::opencode::unpack(&archive, &folder, r)?
            } else {
                package::unpack(&archive, &folder, r).map_err(|_| bad())?
            };
            Ok::<_, Error>((stage, record))
        })
        .await??;
        let folder = stage.path.join("package");
        // The hourly grant covers transfer and file verification only. The reviewed
        // switch verifies the files again and runs the isolated probe before use.
        if !opencode && !progress.dispatch.automatic() {
            tokio::select! {
                biased;
                _ = stop.cancelled() => return Ok(false),
                result = package::probe(folder.join("bin/codex"), &record.release.version) => result?,
            }
        }
        let _permission = progress.dispatch.lock()?;
        // Cancellation is valid until publication starts. Claim the slot under the cancel lock.
        {
            let mut job = self.job.lock().unwrap_or_else(|e| e.into_inner());
            if stop.is_cancelled() {
                return Ok(false);
            }
            job.take();
        }
        self.library()?.expect(&lib.revision)?;
        let target = self.root.join(&record.release.digest);
        // A crash after rename can leave an unselected package. Replace it only after verification.
        if target.symlink_metadata().is_ok() {
            package::dir(&target)?;
            fs::rename(&target, stage.path.join("orphan"))?;
        }
        fs::rename(folder, &target)?;
        lib.copies.push(record);
        lib.download_attempt = None;
        if let Err(e) = self.save(lib) {
            let _ = fs::rename(target, stage.path.join("unused"));
            return Err(e);
        }
        Ok(true)
    }
}
