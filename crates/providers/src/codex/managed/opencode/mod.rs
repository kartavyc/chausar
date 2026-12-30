//! OpenCode uses the same library lock, cancellation, recovery and opt-in scheduler
//! as Codex. It has a separate store, release authority, layout and launch protocol.
mod files;
mod npm;
pub(super) use npm::Registry;
#[cfg(all(test, unix))]
mod tests;

use super::{
    CheckStatus, CodexAction, CodexDownload, CodexRelease, Copies, CopyRecord, Dispatch, Progress,
    download::DownloadOutcome, release,
};
use chausar_kernel::{Clock, Error, Ms, Result};
pub(crate) use files::managed_launch;
pub(super) use files::{present, unpack, verify};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub(crate) fn bad() -> Error {
    Error::unavailable("OpenCode could not be verified. Check for updates or choose another copy.")
}
pub(crate) fn busy() -> Error {
    Error::conflict("OpenCode is busy. Finish the current work or check and try again.")
}
pub(crate) fn stale() -> Error {
    Error::conflict("The OpenCode choices changed. Refresh the list and try again.")
}

pub(crate) fn explain(error: Error) -> Error {
    // Translate errors from the common store without changing access or connection errors.
    if error.message == super::busy().message {
        busy()
    } else if error.message == super::stale().message {
        stale()
    } else if error.message == super::bad().message {
        bad()
    } else if error.message == release::network().message {
        npm::network()
    } else {
        error
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum OpenCodeAction {
    Check { hourly: Option<bool>, preference: Option<String> },
    AutomaticDownloads { enabled: bool, preference: String, revision: String },
    Download { version: String, digest: String, bytes: u64 },
    Cancel { id: String },
    Use { revision: String, digest: String, reviewed_connection: Option<String> },
    UseSystem { revision: String },
    Remove { revision: String, digest: String },
}

#[derive(Serialize, JsonSchema)]
pub(crate) struct OpenCodeProgram {
    revision: String,
    selected: Option<String>,
    copies: Vec<OpenCodeRelease>,
    baseline: OpenCodeRelease,
    available: Option<OpenCodeRelease>,
    download: Option<CodexDownload>,
    download_recovery: Option<OpenCodeRecovery>,
    release_check: CheckStatus,
    system_found: bool,
    switch_busy: bool,
}

#[derive(Serialize, JsonSchema)]
struct OpenCodeRelease {
    version: String,
    bytes: u64,
    digest: String,
}

impl From<CodexRelease> for OpenCodeRelease {
    fn from(r: CodexRelease) -> Self {
        Self { version: r.version, bytes: r.bytes, digest: r.digest }
    }
}

#[derive(Serialize, JsonSchema)]
struct OpenCodeRecovery {
    release: OpenCodeRelease,
    outcome: DownloadOutcome,
}

impl Copies {
    pub(crate) fn opencode(root: PathBuf) -> Self {
        Self { opencode: Some(Registry::default()), ..Self::new(root) }
    }

    pub(super) fn valid_release(&self, r: &CodexRelease) -> bool {
        if self.opencode.is_some() { npm::allowed(r) } else { r.valid() && release::digest(&r.digest) }
    }

    pub(super) async fn check_release(&self, dispatch: Dispatch) -> Result<Option<CodexRelease>> {
        if let Some(registry) = &self.opencode {
            registry.check(dispatch).await
        } else {
            release::check(dispatch).await
        }
    }
    pub(super) async fn download_release(
        &self,
        r: &CodexRelease,
        archive: &Path,
        job: &Progress,
    ) -> Result<()> {
        if let Some(registry) = &self.opencode {
            registry.download(r, archive, job).await
        } else {
            release::download(r, archive, job).await
        }
    }

    pub(crate) fn opencode_status(&self, now: Ms, switch_busy: bool) -> Result<OpenCodeProgram> {
        let s = self.status(now).map_err(explain)?;
        Ok(OpenCodeProgram {
            revision: s.revision,
            selected: s.selected,
            copies: s.copies.into_iter().map(Into::into).collect(),
            baseline: npm::pinned().into(),
            available: s.available.filter(npm::allowed).map(Into::into),
            download: s.download,
            download_recovery: s
                .download_recovery
                .map(|r| OpenCodeRecovery { release: r.release.into(), outcome: r.outcome }),
            release_check: s.release_check,
            system_found: s.system_found,
            switch_busy,
        })
    }

    pub(crate) async fn change_opencode(&self, clock: &Clock, input: OpenCodeAction) -> Result<()> {
        let action = match input {
            OpenCodeAction::Check { hourly, preference } => {
                if hourly.is_some() != preference.is_some() {
                    return Err(stale());
                }
                CodexAction::Check { hourly, preference }
            }
            OpenCodeAction::AutomaticDownloads { enabled, preference, revision } => {
                CodexAction::AutomaticDownloads { enabled, preference, revision }
            }
            OpenCodeAction::Cancel { id } => CodexAction::Cancel { id },
            OpenCodeAction::Remove { revision, digest } => CodexAction::Remove { revision, sha256: digest },
            OpenCodeAction::Download { version, digest, bytes } => {
                let _change = self.changing.try_lock().map_err(|_| busy())?;
                let lock = self.lock_library()?.ok_or_else(busy)?;
                let r = CodexRelease { version, digest, bytes };
                if !npm::allowed(&r) || (r != npm::pinned() && self.offer(&r.version, &r.digest)? != r) {
                    return Err(stale());
                }
                return self
                    .fetch_locked(lock.into(), r, Dispatch::default(), |r, path, progress| async move {
                        self.download_release(&r, &path, &progress).await
                    })
                    .await;
            }
            OpenCodeAction::Use { .. } | OpenCodeAction::UseSystem { .. } => return Err(stale()),
        };
        self.apply(clock, action).await
    }

    pub(crate) async fn switch_opencode(
        &self,
        revision: &str,
        digest: Option<String>,
        checked: impl Fn(bool, &dyn Fn() -> Result<()>) -> Result<()>,
    ) -> Result<()> {
        let _change = self.changing.try_lock().map_err(|_| busy())?;
        let _lock = self.lock_library()?.ok_or_else(busy)?;
        let mut lib = self.library()?;
        lib.expect(revision)?;
        if lib.selected == digest {
            return Err(stale());
        }
        let changing_home = lib.selected.is_some() != digest.is_some();
        checked(changing_home, &|| Ok(()))?;
        if let Some(id) = &digest {
            let record = lib.get(id)?.clone();
            let path = verify(self.root.join(id), record.clone()).await?;
            files::probe(path, &record.release.version).await.map_err(|_| bad())?;
            verify(self.root.join(id), record).await?;
        }
        self.library()?.expect(revision)?;
        lib.selected = digest;
        lib.revision = chausar_kernel::new_id("copies");
        checked(changing_home, &|| self.write_library(&lib))
    }
}
