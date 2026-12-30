//! Only automatic cleanup needs proof that the live pages can be discarded.
//! A later sweep can try again if a frame is navigating or Chrome is busy.
use super::*;
use chausar_kernel::kernel::BrowserAgentBusy;
use std::time::Duration;

#[path = "pressure.rs"]
mod pressure;

const NORMAL: i64 = 15 * MINUTE;
const PRESSURE: i64 = 5 * MINUTE;

fn active_run(k: &Kernel, t: &LiveTab) -> bool {
    let (Some(agent), Some(busy)) = (&t.opened_by, k.ext::<BrowserAgentBusy>()) else { return false };
    k.db().read(|db| (busy.0)(db, &t.workspace_id, agent)).unwrap_or(true)
}

fn busy(k: &Kernel, profile: &str, tabs: &[(Arc<LiveTab>, usize)], cutoff: i64) -> bool {
    // The profile timeout must not put a younger agent page or an operation to sleep.
    if tabs.iter().any(|(t, generation)| {
        held(t, *generation)
            || (t.opened_by.is_some()
                && (t.last_used.load(Ordering::SeqCst) > cutoff
                    || Arc::strong_count(t) != 2
                    || active_run(k, t)))
    }) {
        return true;
    }
    k.db()
        .read(|c| {
            Ok(c.query_row(
                "SELECT EXISTS(SELECT 1 FROM browser_tabs t WHERE profile_id=? AND
                (state IN ('person','asked') OR EXISTS (
                    SELECT 1 FROM browser_downloads WHERE tab_id=t.id AND state='saving')))",
                [profile],
                |r| r.get::<_, bool>(0),
            )?)
        })
        .unwrap_or(true)
}

impl Hub {
    pub async fn sweep(&self, k: &Kernel, idle: i64) {
        self.sweep_with_pressure(k, idle, pressure::is_high).await;
    }

    async fn sweep_with_pressure(&self, k: &Kernel, idle: i64, under_pressure: impl FnOnce() -> bool) {
        let now = k.now();
        // Sample once across profiles, only when the reading can change this sweep.
        let sensitive = lock(&self.tabs).values().any(|t| {
            t.opened_by.is_some()
                && (PRESSURE..NORMAL).contains(&now.saturating_sub(t.last_used.load(Ordering::SeqCst)))
        });
        let cutoff = now.saturating_sub(if sensitive && under_pressure() { PRESSURE } else { NORMAL });
        let stop = k.stopping();
        let stale: Vec<_> = lock(&self.running)
            .iter()
            .filter(|(_, r)| {
                r.stopping.is_cancelled() || r.cdp.closed() || now - r.last_used.load(Ordering::SeqCst) > idle
            })
            .map(|(p, r)| (p.clone(), r.clone()))
            .collect();
        for (profile, candidate) in stale {
            let cdp = &candidate.cdp;
            let tabs: Vec<_> = lock(&self.tabs)
                .values()
                .filter(|t| Arc::ptr_eq(&t.cdp, cdp))
                .map(|t| (t.clone(), t.view_generation.load(Ordering::SeqCst)))
                .collect();
            let clean_stop = !cdp.closed() && !candidate.stopping.is_cancelled();
            if clean_stop {
                if busy(k, &profile, &tabs, cutoff) {
                    continue;
                }
                let check = clear_to_close(cdp.as_ref(), &tabs, None);
                let clear = tokio::select! {
                    _ = stop.cancelled() => return,
                    result = tokio::time::timeout(Duration::from_secs(3), check) => matches!(result, Ok(Some(true))),
                };
                if !clear || busy(k, &profile, &tabs, cutoff) {
                    continue;
                }
            }
            // A use, new tab or even a restart could have happened during the probe.
            let Ok(guard) = self.profile_lock(&profile).try_lock_owned() else { continue };
            let session = ProfileSession { hub: self, id: &profile, _lock: guard };
            {
                let running = lock(&self.running);
                let Some(r) = running.get(&profile) else { continue };
                if !Arc::ptr_eq(r, &candidate) {
                    continue;
                }
                if !cdp.closed() && !candidate.stopping.is_cancelled() {
                    let live = lock(&self.tabs);
                    let unchanged = live.values().filter(|t| t.profile_id == profile).count() == tabs.len()
                        && tabs.iter().all(|(t, _)| live.get(&t.id).is_some_and(|l| Arc::ptr_eq(l, t)));
                    if !unchanged || now - r.last_used.load(Ordering::SeqCst) <= idle {
                        continue;
                    }
                }
            }
            // A disconnect during the probe is crash recovery, not a clean sleep.
            let clean_stop = clean_stop && !cdp.closed() && !candidate.stopping.is_cancelled();
            tracing::info!(%profile, "stopping an idle browser");
            if let Err(error) = session.stop().await {
                tracing::warn!(%profile, ?error, "could not stop idle browser");
            } else if clean_stop && candidate.headless {
                for (tab, _) in tabs {
                    if can_restore(k, &tab) {
                        expiry::sleeping(k, &tab);
                    }
                }
            }
        }
        self.unload_idle_pages(k, cutoff).await;
        if let Err(error) = self.expire_sleeping(k, now) {
            tracing::warn!(?error, "could not close unused agent tabs");
        }
    }

    // A busy profile may have untouched agent pages. Keep their tab IDs and
    // saved addresses so ensure() can load just that page on the next request.
    async fn unload_idle_pages(&self, k: &Kernel, cutoff: i64) {
        let stop = k.stopping();
        let profiles: Vec<_> = lock(&self.running).values().filter(|r| r.headless).cloned().collect();
        for r in profiles {
            if r.cdp.closed() || r.stopping.is_cancelled() {
                continue;
            }
            let tabs: Vec<_> = lock(&self.tabs)
                .values()
                .filter(|t| Arc::ptr_eq(&r.cdp, &t.cdp))
                .map(|t| (t.clone(), t.view_generation.load(Ordering::SeqCst)))
                .collect();
            for (t, generation) in &tabs {
                let last_used = t.last_used.load(Ordering::SeqCst);
                if last_used > cutoff
                    || t.opened_by.is_none()
                    || t.opener.is_some()
                    || Arc::strong_count(t) != 2
                    || held(t, *generation)
                    || !can_restore(k, t)
                    || active_run(k, t)
                {
                    continue;
                }
                let document = lock(&t.refs).document.clone();
                let check = clear_to_close(r.cdp.as_ref(), &tabs, Some(t));
                let clear = tokio::select! {
                    _ = stop.cancelled() => return,
                    result = tokio::time::timeout(Duration::from_secs(3), check) => matches!(result, Ok(Some(true))),
                };
                if !clear || held(t, *generation) || !can_restore(k, t) || active_run(k, t) {
                    continue;
                }
                let Ok(_guard) = self.profile_lock(&t.profile_id).try_lock_owned() else { continue };
                {
                    let live = lock(&self.tabs);
                    if !live.get(&t.id).is_some_and(|l| Arc::ptr_eq(t, l))
                        || Arc::strong_count(t) != 2
                        || t.last_used.load(Ordering::SeqCst) != last_used
                        || !Arc::ptr_eq(&lock(&t.refs).document, &document)
                        || live.values().any(|o| o.opener.as_deref() == Some(&t.id))
                        || held(t, *generation)
                    {
                        continue;
                    }
                    t.unloading.store(true, Ordering::SeqCst);
                }
                // Page.close runs beforeunload. Do not accept a site's prompt on
                // the user's behalf. Only a confirmed destruction means asleep.
                let closed = matches!(
                    tokio::time::timeout(Duration::from_secs(3), close_page(t)).await,
                    Ok(Some(true))
                );
                if closed {
                    lock(&self.tabs).remove(&t.id);
                    expiry::sleeping(k, t);
                    k.signal(Some(&t.workspace_id), &t.id, "sleep", json!({}));
                }
                t.unloading.store(false, Ordering::SeqCst);
            }
        }
    }
}

fn held(t: &LiveTab, generation: usize) -> bool {
    t.watching.load(Ordering::SeqCst) > 0
        || t.view_generation.load(Ordering::SeqCst) != generation
        || t.with_owner()
        || t.protected()
        || crate::checkout::tracking(t)
        || lock(&t.dialog).is_some()
        || !lock(&t.sending).is_empty()
}

fn can_restore(k: &Kernel, t: &LiveTab) -> bool {
    let url = t.address();
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return false;
    }
    k.db()
        .read(|c| {
            Ok(c.query_row(
                "SELECT EXISTS(SELECT 1 FROM browser_tabs t WHERE t.id=?1 AND t.workspace_id=?2
         AND t.state='agent' AND t.agent_id IS NOT NULL AND t.opener IS NULL AND t.url=?3
         AND NOT EXISTS(SELECT 1 FROM browser_tabs WHERE opener=t.id AND state!='closed')
         AND NOT EXISTS(SELECT 1 FROM browser_downloads WHERE tab_id=t.id AND state='saving'))",
                params![t.id, t.workspace_id, url],
                |r| r.get::<_, bool>(0),
            )?)
        })
        .unwrap_or(false)
}

async fn close_page(t: &LiveTab) -> Option<bool> {
    let mut events = t.cdp.events();
    t.cdp.call(Some(&t.session), "Page.close", json!({})).await.ok()?;
    loop {
        let event = events.recv().await.ok()?;
        if event.method == "Target.targetDestroyed" && event.params["targetId"] == t.target {
            return Some(true);
        }
        if event.method == "Page.javascriptDialogOpening" && event.session.as_ref() == Some(&t.session) {
            return Some(false);
        }
    }
}

async fn clear_to_close(
    cdp: &dyn Cdp,
    tabs: &[(Arc<LiveTab>, usize)],
    only: Option<&LiveTab>,
) -> Option<bool> {
    let mut targets = HashSet::new();
    let mut complete = true;
    for (tab, _) in tabs {
        let mut sessions = vec![tab.session.clone()];
        targets.insert(tab.target.clone());
        for frame in lock(&tab.frames).iter() {
            sessions.push(frame.session.clone());
            targets.insert(frame.target.clone());
        }
        if only.is_some_and(|t| t.id != tab.id) {
            continue;
        }
        for session in sessions {
            match session_has_text(cdp, &session).await {
                Some(true) => return Some(false),
                Some(false) => {}
                None => complete = false,
            }
        }
    }
    if !complete {
        return None;
    }
    // Include newly opened windows and remote frames still being attached.
    let current = cdp.call(None, "Target.getTargets", json!({})).await.ok()?;
    Some(
        current["targetInfos"]
            .as_array()?
            .iter()
            .filter(|info| matches!(info["type"].as_str(), Some("page" | "iframe")))
            .all(|info| {
                info["targetId"].as_str().is_some_and(|id| targets.contains(id))
                    && !only.is_some_and(|t| info["openerId"] == t.target)
            }),
    )
}

// The event cache can contain old frame IDs. Ask each renderer for its live
// tree, including same-process descendants of remote frames.
async fn session_has_text(cdp: &dyn Cdp, session: &str) -> Option<bool> {
    let before = documents(cdp, session).await?;
    let mut complete = true;
    for (id, _) in &before {
        match has_text(cdp, session, id).await {
            Some(true) => return Some(true),
            Some(false) => {}
            None => complete = false, // A lost sibling says nothing about the others.
        }
    }
    (complete && documents(cdp, session).await? == before).then_some(false)
}

async fn documents(cdp: &dyn Cdp, session: &str) -> Option<Vec<(String, String)>> {
    let tree = cdp.call(Some(session), "Page.getFrameTree", json!({})).await.ok()?;
    let mut pending = vec![&tree["frameTree"]];
    let mut result = Vec::new();
    while let Some(node) = pending.pop() {
        let frame = &node["frame"];
        result.push((frame["id"].as_str()?.into(), frame["loaderId"].as_str()?.into()));
        if let Some(children) = node.get("childFrames") {
            pending.extend(children.as_array()?);
        }
    }
    Some(result)
}

async fn has_text(cdp: &dyn Cdp, session: &str, frame: &str) -> Option<bool> {
    let world = cdp
        .call(Some(session), "Page.createIsolatedWorld", json!({"frameId":frame, "worldName":"chausar-idle"}))
        .await
        .ok()?;
    let context = world["executionContextId"].as_u64()?;
    let result = cdp
        .call(
            Some(session),
            "Runtime.evaluate",
            json!({
                "contextId": context, "expression": include_str!("idle.js"),
                "returnByValue": true, "silent": true, "timeout": 300,
            }),
        )
        .await
        .ok()?;
    if result.get("exceptionDetails").is_some() {
        return None;
    }
    result["result"]["value"].as_bool()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct LosingFrame {
        draft: bool,
        checked: Mutex<Vec<String>>,
    }

    #[async_trait::async_trait]
    impl Cdp for LosingFrame {
        async fn call(&self, _: Option<&str>, method: &str, params: Value) -> Result<Value> {
            match method {
                "Page.getFrameTree" => Ok(json!({"frameTree":{
                    "frame":{"id":"top","loaderId":"a"},
                    "childFrames":[
                        {"frame":{"id":"survivor","loaderId":"b"}},
                        {"frame":{"id":"lost","loaderId":"c"}}
                    ]
                }})),
                "Page.createIsolatedWorld" => {
                    let id = params["frameId"].as_str().unwrap();
                    lock(&self.checked).push(id.into());
                    if id == "lost" {
                        return Err(Error::unavailable("Detached frame"));
                    }
                    Ok(json!({"executionContextId": if id == "top" { 1 } else { 2 }}))
                }
                "Runtime.evaluate" => {
                    let draft = params["contextId"] == 2 && self.draft;
                    Ok(json!({"result":{"value":draft}}))
                }
                _ => panic!("unexpected probe command {method}"),
            }
        }
        fn events(&self) -> tokio::sync::broadcast::Receiver<CdpEvent> {
            unreachable!()
        }
        fn closed(&self) -> bool {
            false
        }
    }

    #[tokio::test]
    async fn detachment_during_a_probe_never_means_clean_and_does_not_mask_a_sibling() {
        for draft in [false, true] {
            let cdp = LosingFrame { draft, checked: Mutex::default() };
            assert_eq!(session_has_text(&cdp, "page").await, draft.then_some(true));
            assert_eq!(*lock(&cdp.checked), ["top", "lost", "survivor"]);
        }
    }
}

#[cfg(test)]
#[path = "idle_tests.rs"]
mod chromium;
