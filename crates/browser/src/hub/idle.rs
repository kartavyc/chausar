//! Only automatic cleanup needs proof that the live pages can be discarded.
//! A later sweep can try again if a frame is navigating or Chrome is busy.
use super::*;
use std::time::Duration;

fn busy(k: &Kernel, profile: &str, tabs: &[(Arc<LiveTab>, usize)]) -> bool {
    if tabs.iter().any(|(t, generation)| {
        t.watching.load(Ordering::SeqCst) > 0
            || t.view_generation.load(Ordering::SeqCst) != *generation
            || t.with_owner()
    }) {
        return true;
    }
    k.db()
        .read(|c| {
            Ok(c.query_row(
                "SELECT EXISTS(SELECT 1 FROM browser_tabs WHERE profile_id=? AND state IN ('person','asked'))",
                [profile], |r| r.get::<_, bool>(0),
            )?)
        })
        .unwrap_or(true)
}

impl Hub {
    pub async fn sweep(&self, k: &Kernel, idle: i64) {
        let now = k.now();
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
            if !cdp.closed() && !candidate.stopping.is_cancelled() {
                if busy(k, &profile, &tabs) {
                    continue;
                }
                let check = clear_to_close(cdp.as_ref(), &tabs);
                let clear = tokio::select! {
                    _ = stop.cancelled() => return,
                    result = tokio::time::timeout(Duration::from_secs(3), check) => matches!(result, Ok(Some(true))),
                };
                if !clear || busy(k, &profile, &tabs) {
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
            tracing::info!(%profile, "stopping an idle browser");
            if let Err(error) = session.stop().await {
                tracing::warn!(%profile, ?error, "could not stop idle browser");
            }
        }
    }
}

async fn clear_to_close(cdp: &dyn Cdp, tabs: &[(Arc<LiveTab>, usize)]) -> Option<bool> {
    let mut targets = HashSet::new();
    let mut complete = true;
    for (tab, _) in tabs {
        let mut sessions = vec![tab.session.clone()];
        targets.insert(tab.target.clone());
        for frame in lock(&tab.frames).iter() {
            sessions.push(frame.session.clone());
            targets.insert(frame.target.clone());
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
            .all(|info| info["targetId"].as_str().is_some_and(|id| targets.contains(id))),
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
