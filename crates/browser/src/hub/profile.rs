//! The lifecycle protected by a managed profile’s admission lock.

use super::*;
use crate::chrome::{self, Launch};

impl ProfileSession<'_> {
    /// Start a profile's browser and reopen its tabs while admission is held.
    pub(crate) async fn start(&self, k: &Kernel, ws: &str) -> Result<()> {
        let profile = self.id;
        let (headless, proxy): (bool, Option<String>) = k
            .db()
            .read(|c| {
                Ok(c.query_row(
                    "SELECT headless, network_proxy FROM browser_profiles WHERE id=? AND workspace_id=?",
                    params![profile, ws],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?)
            })?
            .ok_or_else(|| Error::not_found("browser profile", profile))?;
        if self.hub.is_running(profile) {
            self.hub.touch(profile, k);
            return Ok(());
        }
        self.stop().await?;
        #[cfg(test)]
        assert!(!self.hub.forbid_launch.load(Ordering::SeqCst), "synthetic browser tried to launch Chrome");
        let exe = chrome::find().ok_or_else(|| {
            Error::missing("chrome", "Chausar needs Google Chrome or Chromium on this computer to browse.")
                .recovery("Install Google Chrome, then try again. Chausar uses its own profile, never yours.")
        })?;
        let dir = profile_dir(k, profile)?;
        let chrome = chrome::launch_with_network(
            Launch { exe: &exe, profile_dir: &dir, headless, width: VIEW_W, height: VIEW_H },
            proxy.as_deref(),
            crate::language::chosen(k)?,
        )
        .await?;
        let cdp = chrome.cdp.clone();
        // Before anything is opened: nothing this browser sends goes unseen.
        let gate = Gate::load(k, ws, profile)?;
        let asked = cdp.events();
        gate::watch(&cdp).await?;
        let seen = cdp.events();
        cdp.call(None, "Target.setDiscoverTargets", json!({"discover": true})).await?;
        let downloads = k.home().dir("browser")?.join("downloads").join(profile);
        std::fs::create_dir_all(&downloads)?;
        cdp.call(None, "Browser.setDownloadBehavior", json!({"behavior": "allowAndName", "downloadPath": downloads.to_string_lossy(), "eventsEnabled": true})).await?;
        // Even a saved permission from a previous version must never expose the server.
        cdp.call(
            None,
            "Browser.setPermission",
            json!({"permission":{"name":"geolocation"},"setting":"denied"}),
        )
        .await?;
        for (origin, perm, setting) in site_permissions(k, profile)? {
            if perm.eq_ignore_ascii_case("geolocation") {
                continue;
            }
            let _ = cdp
                .call(
                    None,
                    "Browser.setPermission",
                    json!({"permission": {"name": perm}, "setting": setting, "origin": origin}),
                )
                .await;
        }
        let blank: Vec<String> = cdp
            .call(None, "Target.getTargets", json!({}))
            .await?
            .get("targetInfos")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter(|t| t["type"] == "page")
                    .filter_map(|t| t["targetId"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let last_used = AtomicI64::new(k.now());
        let stopping = CancellationToken::new();
        let running = Arc::new(Running {
            chrome: AsyncMutex::new(Some(chrome)),
            cdp: cdp.clone(),
            stopping: stopping.clone(),
            gate_writes: Mutex::default(),
            headless,
            gate,
            workers: Mutex::default(),
            from: Default::default(),
            last_used,
        });
        lock(&self.hub.running).insert(profile.to_string(), running.clone());
        tokio::spawn(guard(k.clone(), Hub::of(k)?, running, asked));
        tokio::spawn(pump(
            k.clone(),
            Hub::of(k)?,
            profile.to_string(),
            ws.to_string(),
            cdp.clone(),
            downloads,
            stopping,
            seen,
        ));
        let open: Vec<(String, String, Option<String>)> = k.db().read(|c| {
            let mut q = c.prepare(
                "SELECT id, url, opener FROM browser_tabs WHERE profile_id=? AND workspace_id=? AND state!='closed' ORDER BY created_at",
            )?;
            Ok(q.query_map(params![profile, ws], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?)
        })?;
        for (id, url, opener) in open {
            if let Err(e) = self.hub.restore(k, ws, profile, &id, &url, opener).await {
                tracing::warn!(tab = %id, error = ?e, "could not restore a tab");
            }
        }
        for t in blank {
            let _ = cdp.call(None, "Target.closeTarget", json!({"targetId": t})).await;
        }
        Ok(())
    }

    /// Create a page for tab `id` and navigate it.
    pub(crate) async fn attach_new(&self, k: &Kernel, ws: &str, id: &str, url: &str) -> Result<Arc<LiveTab>> {
        self.hub.touch(self.id, k);
        self.hub.restore(k, ws, self.id, id, url, None).await
    }

    pub(crate) async fn checkout_blank(
        &self,
        k: &Kernel,
        ws: &str,
        tab: &str,
    ) -> Result<Option<Arc<LiveTab>>> {
        if !self.hub.is_running(self.id) {
            return Ok(None);
        }
        self.attach_new(k, ws, tab, "about:blank").await.map(Some)
    }

    pub(crate) async fn stop(&self) -> Result<()> {
        let running = lock(&self.hub.running).get(self.id).cloned();
        if let Some(running) = &running {
            let _writes = lock(&running.gate_writes);
            running.stopping.cancel();
        }
        lock(&self.hub.tabs).retain(|_, t| t.profile_id != self.id);
        let Some(running) = running else { return Ok(()) };
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(3),
            running.cdp.call(None, "Browser.close", json!({})),
        )
        .await;
        // Leave the stopping process registered until it exits. A cancelled stop can be retried.
        let mut chrome = running.chrome.lock().await;
        if let Some(process) = chrome.as_mut() {
            process.wait_for_exit().await?;
        }
        drop(chrome.take());
        lock(&self.hub.running).remove(self.id);
        Ok(())
    }

    pub(crate) async fn remove_data(&self, k: &Kernel) -> Result<()> {
        let dir = profile_dir(k, self.id)?;
        self.stop().await?;
        match std::fs::remove_dir_all(dir) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
}
