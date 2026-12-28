//! Hold the model's verdict after it received evidence through the reviewer tool host.

mod common;

use chausar_kernel::{Code, Error, Result};
use chausar_providers::ProviderHub;
use chausar_providers::runtime::{Capabilities, Ended, ModelInfo, Runtime, TurnEvent, TurnRequest};
use chausar_providers::testkit::{PROVIDER, Scripted};
use common::{Desk, id, text};
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;

const DEADLINE: Duration = Duration::from_secs(8);
const SAMPLE: &str = "The sample record confirms the result.";

struct HeldVerdict {
    read: mpsc::UnboundedSender<oneshot::Sender<()>>,
    reviewed: AtomicBool,
}

#[async_trait::async_trait]
impl Runtime for HeldVerdict {
    fn capabilities(&self) -> Capabilities {
        Capabilities { sessions: false, ..Scripted::echo().capabilities() }
    }

    async fn models(&self) -> Result<Vec<ModelInfo>> {
        Scripted::echo().models().await
    }

    async fn turn(&self, req: TurnRequest, _: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        if !req.system.contains("You check finished work") {
            if self.reviewed.load(Ordering::SeqCst) {
                // Leave the committed report observable while the worker retries.
                req.cancel.cancelled().await;
                return Err(Error::new(Code::Cancelled, "Sample work stopped."));
            }
            return Ok(Ended { text: "Sample answer.".into(), ..Default::default() });
        }
        let read = req.tools.call("tools.call", json!({"name": "fixture.page", "input": {}})).await?;
        assert!(read.as_str().is_some_and(|value| value.contains(SAMPLE)), "{read}");
        self.reviewed.store(true, Ordering::SeqCst);
        let (release, wait) = oneshot::channel();
        self.read.send(release).unwrap();
        wait.await.unwrap();
        let data = json!({"findings": [{"number": 1, "met": true, "evidence": SAMPLE}]});
        Ok(Ended { text: data.to_string(), data: Some(data), ..Default::default() })
    }
}

async fn check_after_edits(edits: &[&[&str]], revoked: bool) {
    let (read, mut delivered) = mpsc::unbounded_channel();
    let hub = ProviderHub::empty();
    hub.add(
        PROVIDER,
        "Held sample verdict",
        Arc::new(HeldVerdict { read, reviewed: AtomicBool::new(false) }),
    );
    let d = Desk::on(hub, Scripted::echo()).await;
    *d.world.page.lock().unwrap() = SAMPLE.into();
    let agent = id(&d
        .ok(
            "agents.create",
            json!({
                "name": "Sample worker", "provider_id": PROVIDER, "autonomy": "autonomous",
                "tools": ["fixture.page", "fixture.find"], "plan_first": false
            }),
        )
        .await);
    let task = d
        .ok("tasks.create", json!({
            "title": "Check the sample", "agent_id": agent,
            "criteria": [
                {"text": "The answer names the sample", "check": {"kind": "says", "text": "Sample answer"}},
                "The record confirms the result"
            ]
        }))
        .await;
    let run = text(&task, "run_id");
    let release = timeout(DEADLINE, delivered.recv()).await.unwrap().unwrap();
    assert_eq!(d.run(&run).await["state"], "checking");
    for tools in edits {
        d.ok("agents.update", json!({"id": agent, "tools": tools})).await;
    }
    release.send(()).unwrap();

    let state = if revoked { "working" } else { "done" };
    let current = timeout(DEADLINE, d.until(&run, state)).await.unwrap();
    assert_eq!(current["checks"], 1);
    let report = &current["report"];
    assert_eq!(report["met"], !revoked);
    assert_eq!(report["findings"][0]["met"], true);
    assert_eq!(report["findings"][1]["met"], !revoked);
    if revoked {
        assert!(report["reviewer"].is_null(), "{report}");
        assert_eq!(report["findings"][1]["by"], "check");
        assert!(!report.to_string().contains(SAMPLE), "{report}");
    } else {
        assert_eq!(report["reviewer"]["provider"], PROVIDER);
        assert_eq!(report["findings"][1]["evidence"], SAMPLE);
    }
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_verdict_loses_evidence_when_its_read_grant_is_revoked() {
    check_after_edits(&[&["fixture.find"]], true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn restoring_a_used_grant_does_not_restore_the_held_verdict() {
    check_after_edits(&[&["fixture.find"], &["fixture.page", "fixture.find"]], true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_an_unused_grant_keeps_the_held_verdict() {
    check_after_edits(&[&["fixture.page"]], false).await;
}
