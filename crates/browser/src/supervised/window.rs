//! Native owner window, separate from the agent browser hub. No signals, tab
//! history, control leases, cookie reads or download routes are attached to it.
use crate::cdp::{Cdp, CdpEvent};
use crate::chrome::{self, Chrome, Launch};
use chausar_kernel::{Kernel, Result, new_id};
use serde_json::json;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;

use super::{origin, stale};

pub(super) fn profile_dir(k: &Kernel, profile: &str) -> Result<PathBuf> {
    Ok(k.home().dir("browser")?.join("supervised").join(profile))
}

pub(super) struct Window {
    _process: Option<Chrome>,
    cdp: Arc<dyn Cdp>,
    target: String,
    session: String,
    pub id: String,
    pub workspace: String,
    changes: Mutex<Changes>,
}

struct Changes {
    events: broadcast::Receiver<CdpEvent>,
    generation: u64,
    invalid: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Document {
    origin: String,
    generation: u64,
    digest: String,
}

impl Window {
    pub async fn open(k: &Kernel, workspace: &str, profile: &str, address: &str) -> Result<Arc<Self>> {
        let exe = chrome::find().ok_or_else(|| {
            chausar_kernel::Error::missing(
                "chrome",
                "Chausar needs Google Chrome or Chromium on this computer to browse.",
            )
            .recovery("Install Google Chrome, then try again. Chausar uses its own profile, never yours.")
        })?;
        let dir = profile_dir(k, profile)?;
        let chrome = chrome::launch_with_network(
            Launch { exe: &exe, profile_dir: &dir, headless: false, width: 1280, height: 800 },
            None,
            crate::language::chosen(k)?,
        )
        .await
        .map_err(|_| stale())?;
        let events = chrome.cdp.events();
        let command = |name, input| chrome.cdp.call(None, name, input);
        command("Browser.setDownloadBehavior", json!({"behavior":"deny"})).await.map_err(|_| stale())?;
        command("Target.setDiscoverTargets", json!({"discover":true})).await.map_err(|_| stale())?;
        let targets = command("Target.getTargets", json!({})).await.map_err(|_| stale())?;
        let target = targets["targetInfos"]
            .as_array()
            .and_then(|all| all.iter().find(|p| p["type"] == "page" && p["url"] == "about:blank"))
            .and_then(|p| p["targetId"].as_str())
            .ok_or_else(stale)?
            .to_owned();
        let attached = command("Target.attachToTarget", json!({"targetId":target,"flatten":true}))
            .await
            .map_err(|_| stale())?;
        let session = attached["sessionId"].as_str().filter(|s| !s.is_empty()).ok_or_else(stale)?.to_owned();
        let cdp = chrome.cdp.clone();
        let window = Arc::new(Self::new(Some(chrome), cdp, events, workspace, target, session));
        window.call("Page.enable", json!({})).await?;
        window.call("DOM.enable", json!({})).await?;
        let response = window.call("Page.navigate", json!({"url":address})).await?;
        if response["errorText"].is_string() {
            return Err(stale());
        }
        Ok(window)
    }

    pub(super) fn new(
        process: Option<Chrome>,
        cdp: Arc<dyn Cdp>,
        events: broadcast::Receiver<CdpEvent>,
        workspace: &str,
        target: String,
        session: String,
    ) -> Self {
        Self {
            _process: process,
            cdp,
            target,
            session,
            id: new_id("window"),
            workspace: workspace.into(),
            changes: Mutex::new(Changes { events, generation: 0, invalid: false }),
        }
    }

    async fn call(&self, method: &str, input: serde_json::Value) -> Result<serde_json::Value> {
        self.cdp.call(Some(&self.session), method, input).await.map_err(|_| stale())
    }

    pub fn closed(&self) -> bool {
        self.cdp.closed()
    }

    pub async fn stop(&self) -> Result<()> {
        if !self.closed() {
            let _ = tokio::time::timeout(
                std::time::Duration::from_secs(3),
                self.cdp.call(None, "Browser.close", json!({})),
            )
            .await;
            for _ in 0..50 {
                if self.closed() {
                    return Ok(());
                }
                tokio::time::sleep(std::time::Duration::from_millis(60)).await;
            }
        }
        if self.closed() { Ok(()) } else { Err(stale()) }
    }

    fn generation(&self) -> Result<u64> {
        let mut state = self.changes.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            match state.events.try_recv() {
                Ok(event) => {
                    let p = event.params;
                    if (event.method == "Target.targetDestroyed" && p["targetId"] == self.target)
                        || (event.method == "Target.detachedFromTarget" && p["sessionId"] == self.session)
                    {
                        state.invalid = true;
                    }
                    if event.session.as_deref() == Some(&self.session)
                        && ((event.method == "Page.frameNavigated" && p["frame"]["id"] == self.target)
                            || (event.method == "Page.navigatedWithinDocument"
                                && p["frameId"] == self.target))
                    {
                        state.generation += 1;
                    }
                }
                Err(broadcast::error::TryRecvError::Lagged(_)) => state.generation += 1,
                Err(broadcast::error::TryRecvError::Closed) => {
                    state.invalid = true;
                    break;
                }
                Err(broadcast::error::TryRecvError::Empty) => break,
            }
        }
        if state.invalid || self.closed() { Err(stale()) } else { Ok(state.generation) }
    }

    async fn document(&self, expected: &str) -> Result<(Document, String)> {
        let generation = self.generation()?;
        let tree = self.call("Page.getFrameTree", json!({})).await?;
        let (frame, loader, url) = crate::reader::frame_identity(&tree).map_err(|_| stale())?;
        let security_origin = tree["frameTree"]["frame"]["securityOrigin"].as_str().ok_or_else(stale)?;
        if frame != self.target
            || origin(&url).as_deref() != Some(expected)
            || security_origin != expected
            || self.generation()? != generation
        {
            return Err(stale());
        }
        // Keep neither the path/query nor the browser loader in the review.
        let digest = crate::ops::content_hash(&[&self.id, &frame, &loader, &url]);
        Ok((Document { origin: expected.into(), generation, digest }, frame))
    }

    pub fn still_current(&self, doc: &Document) -> Result<()> {
        if self.generation()? != doc.generation {
            return Err(stale());
        }
        Ok(())
    }

    pub async fn excerpts(&self, origin: &str) -> Result<(Document, Vec<(String, String)>)> {
        let (doc, frame) = self.document(origin).await?;
        let items = crate::elements::supervised_text(self.cdp.as_ref(), &self.session, &frame)
            .await
            .map_err(|_| stale())?;
        if self.document(origin).await?.0 != doc {
            return Err(stale());
        }
        let items = items
            .into_iter()
            .map(|(id, text)| (crate::ops::content_hash(&[&doc.digest, &id.to_string(), &text]), text))
            .collect();
        Ok((doc, items))
    }
}
