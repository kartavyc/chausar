//! One scheduled check may stage one strictly newer package. Hold the library
//! lock across both steps so a switch cannot invalidate the selected copy or
//! a second manager admit another download using the same receipt.
use super::{Checks, CodexRelease, Copies, Dispatch, Library, Progress};
use chausar_kernel::{Clock, Result};
use std::{future::Future, path::PathBuf, sync::Arc};
use tokio_util::sync::CancellationToken;

impl Library {
    pub(super) fn remember(&mut self, release: &CodexRelease) {
        if self.reviewed_through.as_ref().is_none_or(|old| release.newer_than(old)) {
            self.reviewed_through = Some(release.clone());
        }
    }

    fn can_stage(&self, release: &CodexRelease) -> bool {
        self.selected.is_some()
            && self.copies.len() < 5
            && self
                .copies
                .iter()
                .map(|copy| &copy.release)
                .chain(self.reviewed_through.as_ref())
                .chain(self.download_attempt.iter().map(|a| &a.release))
                .all(|saved| release.digest != saved.digest && release.newer_than(saved))
    }
}

impl Copies {
    pub async fn check_due(
        &self,
        clock: &Clock,
        stopping: &CancellationToken,
        idle: impl Fn() -> Result<bool>,
    ) -> Result<()> {
        tokio::select! {
            biased;
            _ = stopping.cancelled() => Ok(()),
            result = self.hourly_check(clock, idle, |d| self.check_release(d), |release, path, progress| async move {
                self.download_release(&release, &path, &progress).await
            }) => result,
        }
    }

    pub(super) async fn hourly_check<F, D>(
        &self,
        clock: &Clock,
        idle: impl Fn() -> Result<bool>,
        fetch: impl FnOnce(Dispatch) -> F,
        download: impl FnOnce(CodexRelease, PathBuf, Arc<Progress>) -> D + Send,
    ) -> Result<()>
    where
        F: Future<Output = Result<Option<CodexRelease>>>,
        D: Future<Output = Result<()>> + Send,
    {
        let Ok(_change) = self.changing.try_lock() else { return Ok(()) };
        if self.library()?.selected.is_none() {
            return Ok(());
        }
        let checks = Checks::load(&self.root)?;
        if !checks.due(clock.now()) {
            return Ok(());
        }
        let Some(lock) = self.lock_library()? else { return Ok(()) };
        let lib = self.library()?;
        let permission = checks.downloads(&self.root);
        if lib.selected.is_none() || (permission.is_some() && !idle()?) {
            return Ok(());
        }
        let offered = Checks::check(&self.root, clock, true, fetch).await?;
        if let (Some(dispatch), Some(release)) = (permission, offered)
            && lib.can_stage(&release)
            && idle()?
            && dispatch.current()?
        {
            self.fetch_locked(Arc::new(lock), release, dispatch, download).await?;
        }
        Ok(())
    }
}
