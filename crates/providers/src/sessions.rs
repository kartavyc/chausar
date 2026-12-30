//! A local runtime may publish a session id before it finishes writing the
//! conversation. Hold that id through shutdown, even if the caller goes away.
use chausar_kernel::{Error, Result};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub(crate) struct Sessions(Arc<Mutex<HashSet<String>>>);

pub(crate) struct Claim {
    sessions: Arc<Mutex<HashSet<String>>>,
    ids: Vec<String>,
    busy: fn() -> Error,
    gone: Option<CancellationToken>,
}

impl Sessions {
    pub(crate) fn claim(&self, id: Option<&str>, busy: fn() -> Error) -> Result<Claim> {
        let mut claim = Claim { sessions: self.0.clone(), ids: vec![], busy, gone: None };
        if let Some(id) = id {
            claim.include(id)?;
        }
        Ok(claim)
    }
}

impl Claim {
    pub(crate) fn include(&mut self, id: &str) -> Result<()> {
        if !self.ids.iter().any(|held| held == id) {
            if !self.sessions.lock().unwrap_or_else(|p| p.into_inner()).insert(id.into()) {
                return Err((self.busy)());
            }
            self.ids.push(id.into());
        }
        Ok(())
    }

    pub(crate) fn until_exit(&mut self, gone: CancellationToken) {
        self.gone = Some(gone);
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        if self.ids.is_empty() {
            return;
        }
        let ids = std::mem::take(&mut self.ids);
        let sessions = self.sessions.clone();
        let release = move || {
            let mut held = sessions.lock().unwrap_or_else(|p| p.into_inner());
            for id in ids {
                held.remove(&id);
            }
        };
        if let Some(gone) = self.gone.take().filter(|g| !g.is_cancelled())
            && let Ok(rt) = tokio::runtime::Handle::try_current()
        {
            rt.spawn(async move {
                gone.cancelled().await;
                release();
            });
        } else {
            release();
        }
    }
}
