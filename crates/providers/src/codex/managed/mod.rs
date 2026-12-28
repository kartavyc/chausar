//! Optional Chausar-only Codex packages. The selected copy is independent of
//! sign-in, workspace settings and every other program on this Mac. A download
//! never changes the selected program, even when this is the first copy.
mod checks;
mod package;
mod release;
#[cfg(test)]
mod tests;

use super::Codex;
use chausar_kernel::{Clock, Code, Error, Ms, Result, new_id};
use checks::{CheckStatus, Checks, Dispatch};
use package::CopyRecord;
use release::CodexRelease;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    future::Future,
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
fn stale() -> Error {
    Error::conflict("The Codex choices changed. Refresh the list before trying again.")
}
fn busy() -> Error {
    Error::conflict("Codex is busy. Finish the current work or sign-in and try again.")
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
        sha256: String,
    },
    UseSystem {
        revision: String,
    },
    Remove {
        revision: String,
        sha256: String,
    },
}

#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct CodexProgram {
    revision: String,
    selected: Option<String>,
    copies: Vec<CodexRelease>,
    available: Option<CodexRelease>,
    download: Option<CodexDownload>,
    release_check: CheckStatus,
    pub system_found: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
struct CodexDownload {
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
}

impl Progress {
    fn new(release: CodexRelease) -> Self {
        Self { id: new_id("get"), release, received: AtomicU64::new(0), stop: CancellationToken::new() }
    }
    fn status(&self) -> CodexDownload {
        CodexDownload {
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
}

impl Library {
    fn get(&self, sha: &str) -> Result<&CopyRecord> {
        self.copies.iter().find(|c| c.release.sha256 == sha).ok_or_else(stale)
    }
    fn expect(&self, revision: &str) -> Result<()> {
        if self.revision != revision {
            return Err(stale());
        }
        Ok(())
    }
}

pub(crate) struct Copies {
    root: PathBuf,
    job: Mutex<Option<Arc<Progress>>>,
    changing: tokio::sync::Mutex<()>,
}

struct Stage(PathBuf);
impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct InFlight<'a>(&'a Copies);
impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.0.job.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
}

impl Copies {
    pub fn new(root: PathBuf) -> Self {
        Self { root, job: Mutex::default(), changing: tokio::sync::Mutex::new(()) }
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
        if lib.copies.iter().any(|c| !c.release.valid())
            || lib.selected.as_ref().is_some_and(|s| lib.get(s).is_err())
        {
            return Err(bad());
        }
        Ok(lib)
    }

    fn save(&self, lib: &mut Library) -> Result<()> {
        lib.revision = new_id("copies");
        let tmp = self.root.join(&lib.revision);
        let mut out = fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        out.write_all(&serde_json::to_vec(&lib)?)?;
        out.sync_all()?;
        fs::rename(&tmp, self.root.join("library.json"))?;
        Ok(())
    }

    pub fn status(&self, now: Ms) -> Result<CodexProgram> {
        let lib = self.library()?;
        let checks = Checks::load(&self.root)?;
        let download = self.job.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|j| j.status());
        Ok(CodexProgram {
            revision: lib.revision,
            release_check: checks.status(now, lib.selected.is_some()),
            selected: lib.selected,
            copies: lib.copies.into_iter().map(|c| c.release).collect(),
            available: checks.offer().cloned(),
            download,
            system_found: super::system().is_some(),
        })
    }

    /// Idle discovery only needs to know what is installed. Reading hundreds
    /// of megabytes every five minutes would keep waking a sleeping drive.
    pub fn selected_version(&self) -> Result<Option<String>> {
        let lib = self.library()?;
        let Some(id) = &lib.selected else {
            return Ok(None);
        };
        let dir = self.root.join(id);
        package::dir(&dir).map_err(|_| bad())?;
        package::dir(&dir.join("bin")).map_err(|_| bad())?;
        if !dir.join("bin/codex").symlink_metadata().is_ok_and(|m| m.is_file()) {
            return Err(bad());
        }
        Ok(Some(lib.get(id)?.release.version.clone()))
    }

    /// Once selected, require exactly this copy on every process start. A bad
    /// or missing file must not silently transfer a task to the system program.
    pub async fn selected(&self) -> Result<Option<PathBuf>> {
        let lib = self.library()?;
        let Some(id) = &lib.selected else {
            return Ok(None);
        };
        package::verify(self.root.join(id), lib.get(id)?.clone()).await.map(Some)
    }

    fn offer(&self, version: &str, sha256: &str) -> Result<CodexRelease> {
        Checks::load(&self.root)?
            .offer()
            .filter(|r| r.version == version && r.sha256 == sha256)
            .cloned()
            .ok_or_else(stale)
    }

    async fn fetch(&self, r: CodexRelease) -> Result<()> {
        let mut lib = self.library()?;
        if lib.get(&r.sha256).is_ok() {
            return Err(stale());
        }
        if lib.copies.len() >= 5 {
            return Err(Error::conflict("Remove an unused Codex copy before downloading another."));
        }
        crate::private::only_ours(&self.root)?;
        let progress = Arc::new(Progress::new(r.clone()));
        *self.job.lock().unwrap_or_else(|e| e.into_inner()) = Some(progress.clone());
        let _running = InFlight(self);
        let stage = Stage(self.root.join(&progress.id));
        fs::create_dir(&stage.0)?;
        let archive = stage.0.join("download");
        tokio::select! {
            biased;
            _ = progress.stop.cancelled() => return Ok(()),
            result = release::download(&r, &archive, &progress) => result?,
        }
        self.install(&mut lib, stage, r, &progress.stop).await
    }

    async fn install(
        &self,
        lib: &mut Library,
        stage: Stage,
        r: CodexRelease,
        stop: &CancellationToken,
    ) -> Result<()> {
        let (stage, record) = tokio::task::spawn_blocking(move || {
            let record =
                package::unpack(&stage.0.join("download"), &stage.0.join("package"), r).map_err(|_| bad())?;
            Ok::<_, Error>((stage, record))
        })
        .await??;
        let folder = stage.0.join("package");
        tokio::select! {
            biased;
            _ = stop.cancelled() => return Ok(()),
            result = package::probe(folder.join("bin/codex"), &record.release.version) => result?,
        }
        // Cancellation is valid until the atomic publication starts. Take the
        // slot under the same lock as cancel so the two cannot both succeed.
        let mut job = self.job.lock().unwrap_or_else(|e| e.into_inner());
        if stop.is_cancelled() {
            return Ok(());
        }
        job.take();
        drop(job);
        self.library()?.expect(&lib.revision)?;
        let target = self.root.join(&record.release.sha256);
        // A crash after the final rename but before the receipt was saved leaves
        // an unselected package. Keep it until a replacement has passed its checks.
        if target.symlink_metadata().is_ok() {
            package::dir(&target)?;
            fs::rename(&target, stage.0.join("orphan"))?;
        }
        fs::rename(folder, &target)?;
        lib.copies.push(record);
        if let Err(e) = self.save(lib) {
            let _ = fs::rename(target, stage.0.join("unused"));
            return Err(e);
        }
        Ok(())
    }

    fn cancel(&self, id: &str) -> Result<()> {
        let slot = self.job.lock().unwrap_or_else(|e| e.into_inner());
        let job = slot.as_ref().filter(|j| j.id == id).ok_or_else(stale)?;
        job.stop.cancel();
        Ok(())
    }

    fn remove(&self, revision: &str, sha: &str) -> Result<()> {
        let mut lib = self.library()?;
        lib.expect(revision)?;
        lib.get(sha)?;
        if lib.selected.as_deref() == Some(sha) {
            return Err(Error::conflict("Switch to a different Codex copy before removing this one."));
        }
        let folder = self.root.join(sha);
        if folder.symlink_metadata().is_ok() {
            package::dir(&folder)?;
            fs::remove_dir_all(folder)?;
        }
        lib.copies.retain(|c| c.release.sha256 != sha);
        self.save(&mut lib)
    }

    async fn select(&self, codex: &Codex, revision: &str, sha: Option<String>) -> Result<()> {
        let mut lib = self.library()?;
        lib.expect(revision)?;
        if lib.selected == sha {
            return Err(stale());
        }
        if let Some(id) = &sha {
            let record = lib.get(id)?.clone();
            let path = package::verify(self.root.join(id), record.clone()).await?;
            package::probe(path, &record.release.version).await?;
        }
        // The same lock serializes sign-in, chat and background checks at launch.
        // Do not interrupt anyone. Refuse the switch if they started meanwhile.
        let mut active = codex.live.try_lock().map_err(|_| busy())?;
        if active.as_ref().is_some_and(|s| !s.peer.is_gone() && (Arc::strong_count(s) > 1 || s.signing_in()))
        {
            return Err(busy());
        }
        self.library()?.expect(revision)?;
        lib.selected = sha;
        self.save(&mut lib)?;
        if let Some(server) = active.take() {
            server.peer.stop();
        }
        Ok(())
    }

    pub async fn check_due(&self, clock: &Clock, stopping: &CancellationToken) -> Result<()> {
        tokio::select! {
            biased;
            _ = stopping.cancelled() => Ok(()),
            result = self.hourly_check(clock, release::check) => result,
        }
    }

    async fn hourly_check<F>(&self, clock: &Clock, fetch: impl FnOnce(Dispatch) -> F) -> Result<()>
    where
        F: Future<Output = Result<Option<CodexRelease>>>,
    {
        let Ok(_lock) = self.changing.try_lock() else { return Ok(()) };
        if self.library()?.selected.is_none() {
            return Ok(());
        }
        Checks::check(&self.root, clock, true, fetch).await
    }

    pub async fn apply(&self, codex: &Codex, clock: &Clock, input: CodexAction) -> Result<CodexProgram> {
        if let CodexAction::Cancel { id } = input {
            self.cancel(&id)?;
            return self.status(clock.now());
        }
        if let CodexAction::Check { hourly: Some(hourly) } = input {
            Checks::set_hourly(&self.root, clock.now(), hourly)?;
            return self.status(clock.now());
        }
        let _lock = self.changing.try_lock().map_err(|_| busy())?;
        match input {
            CodexAction::Check { hourly: None } => {
                self.library()?;
                Checks::check(&self.root, clock, false, release::check).await?;
            }
            CodexAction::Download { version, sha256 } => self.fetch(self.offer(&version, &sha256)?).await?,
            CodexAction::Use { revision, sha256 } => self.select(codex, &revision, Some(sha256)).await?,
            CodexAction::UseSystem { revision } => self.select(codex, &revision, None).await?,
            CodexAction::Remove { revision, sha256 } => self.remove(&revision, &sha256)?,
            CodexAction::Cancel { .. } | CodexAction::Check { hourly: Some(_) } => unreachable!(),
        }
        self.status(clock.now())
    }
}
