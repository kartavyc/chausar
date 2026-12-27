//! No transport, screen or actual agents. The test registry supplies the
//! team lookup and the fake desktop provides a single fictional window.
use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Default)]
pub(super) struct Revision(AtomicU64);

impl Revision {
    pub(super) fn value(&self) -> String {
        self.0.load(Ordering::Relaxed).to_string()
    }
}

fn task(seconds: u32) -> Value {
    json!({"agent_id":"agent_mira","purpose":"Check the example total","seconds":seconds})
}

async fn begin(viewer: &Ctx, host: &Ctx, seconds: u32) -> (Value, Value) {
    let r = viewer.call("computer.view_request", json!({"task":task(seconds)})).await.unwrap();
    let p = host.call("computer.view_preview", preview(&r)).await.unwrap();
    (r.clone(), json!({"request":r,"preview":p["preview"],"task":task(seconds)}))
}

#[tokio::test]
async fn one_reviewed_window_to_one_device_only_with_explicit_consent() {
    let (k, local, app) = host().await;
    let viewer = paired(&k, &local);
    let other = local.clone().with_device(Some("dev_other"), true);
    for input in [
        json!({"task":task(0)}),
        json!({"task":task(61)}),
        json!({"task":task(30),"live":true}),
        json!({"task":{"agent_id":"wrong","seconds":30,"purpose":"Example"}}),
        json!({"task":{"agent_id":"agent_mira","seconds":30,"purpose":" "}}),
    ] {
        assert!(viewer.call("computer.view_request", input).await.is_err());
    }
    assert!(app.did().is_empty());
    let (r, yes) = begin(&viewer, &local, 60).await;
    let v = sessions(&local).await;
    assert_eq!(v["view"]["team"]["name"], "Mira");
    assert_eq!(v["view"]["team"]["task"], task(60));
    assert_eq!(v["view"]["device_id"], "dev_mira");
    assert!(sessions(&other).await["view"].is_null());
    for invalid in [Value::Null, task(30), json!({"agent_id":"agent_mira","seconds":60,"purpose":"Changed"})]
    {
        let mut wrong = yes.clone();
        wrong["task"] = invalid;
        assert!(local.call("computer.view_allow", wrong).await.is_err());
    }
    assert!(viewer.call("computer.view_allow", yes.clone()).await.is_err());
    assert!(viewer.call("computer.view_frame", r.clone()).await.is_err());
    local.call("computer.view_allow", yes).await.unwrap();
    assert_eq!(sessions(&local).await["view"]["reviewed_window"], "Fixture Mail · #1");
    assert!(sessions(&viewer).await["view"]["reviewed_window"].is_null());
    assert!(other.call("computer.view_frame", r.clone()).await.is_err());
    assert!(viewer.call("computer.view_frame", r.clone()).await.unwrap()["base64"].is_string());
    assert!(viewer.call("computer.view_frame", r.clone()).await.is_err());
    assert!(viewer.call("computer.view_request", json!({"previous":r})).await.is_err());
    assert_eq!(app.did(), ["picture"]);
    let events = serde_json::to_string(&k.db().events_after(0, 500).unwrap()).unwrap();
    assert!(
        !events.contains("example total") && !events.contains("New message") && !events.contains("iVBOR")
    );
    k.shutdown().await;
}

#[tokio::test]
async fn denial_stop_deadline_and_restart_end_the_named_request() {
    let (k, local, app) = host().await;
    let viewer = paired(&k, &local);
    let r = viewer.call("computer.view_request", json!({"task":task(60)})).await.unwrap();
    local.call("computer.view_end", json!({"id":r["id"]})).await.unwrap();
    assert_eq!(sessions(&viewer).await["last_view_end"], "denied");
    assert!(sessions(&local.clone().with_device(Some("dev_other"), true)).await["last_view_end"].is_null());
    assert!(app.did().is_empty());
    let (r, yes) = begin(&viewer, &local, 30).await;
    k.clock().advance(25_000);
    local.call("computer.view_allow", yes).await.unwrap();
    assert_eq!(sessions(&viewer).await["view"]["remaining_ms"], 5000);
    k.clock().advance(5000);
    assert!(viewer.call("computer.view_frame", r).await.is_err());
    assert_eq!(sessions(&viewer).await["last_view_end"], "expired");
    let (r, yes) = begin(&viewer, &local, 60).await;
    local.call("computer.view_allow", yes).await.unwrap();
    local.call("computer.stop_all", json!({})).await.unwrap();
    assert!(viewer.call("computer.view_frame", r).await.is_err());
    local.call("computer.reset", json!({})).await.unwrap();
    let (r, yes) = begin(&viewer, &local, 60).await;
    local.call("computer.view_allow", yes.clone()).await.unwrap();
    let (foreign, other, _) = host().await;
    let peer = paired(&foreign, &other);
    assert!(other.call("computer.view_allow", yes).await.is_err());
    assert!(peer.call("computer.view_frame", r.clone()).await.is_err());
    foreign.shutdown().await;
    let home = testkit::power_cut(&k).home(&k).await;
    let restarted = testkit::open(home, k.clock().clone(), modules(&app, Autonomy::Prepare));
    restarted.start().await.unwrap();
    let remote = testkit::owner(&restarted).with_device(Some("dev_mira"), true);
    assert!(sessions(&remote).await["view"].is_null());
    assert!(remote.call("computer.view_frame", r).await.is_err());
    restarted.shutdown().await;
}

#[tokio::test]
async fn host_problem_is_passive_and_no_autonomy_can_claim_the_picture() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let app = mail();
        scene(&app, 35);
        let k = testkit::kernel(modules(&app, level)).await;
        let local = testkit::owner(&k);
        let viewer = paired(&k, &local);
        let agent = testkit::agent(&k, "agent_mira");
        assert!(agent.call("computer.view_request", json!({"task":task(30)})).await.is_err());
        let status = agent.call("computer.status", json!({})).await.unwrap();
        assert!(status["window_problem"].as_str().unwrap().contains("No apps"));
        assert!(app.did().is_empty());
        grant(&local, true).await;
        let (r, yes) = begin(&viewer, &local, 60).await;
        assert!(agent.call("computer.view_allow", yes.clone()).await.is_err());
        local.call("computer.view_allow", yes).await.unwrap();
        assert!(agent.call("computer.view_frame", r.clone()).await.is_err());
        app.0.lock().unwrap().permissions = Some(chausar_computer::platform::Permissions {
            platform: "macos".into(),
            control: true,
            screen: false,
            verified: false,
            guidance: vec![],
        });
        let problem = sessions(&viewer).await["window_problem"].clone();
        assert!(problem.as_str().unwrap().contains("Mac running Chausar"));
        assert_eq!(agent.call("computer.status", json!({})).await.unwrap()["window_problem"], problem);
        assert!(viewer.call("computer.view_frame", r.clone()).await.is_err());
        app.0.lock().unwrap().permissions = None;
        assert!(viewer.call("computer.view_frame", r).await.is_err());
        assert_eq!(app.did(), ["picture"]);
        k.shutdown().await;
    }
}

#[tokio::test]
async fn changing_the_agent_or_losing_privacy_checks_requires_a_fresh_review() {
    let (k, local, app) = host().await;
    let viewer = paired(&k, &local);
    let (r, yes) = begin(&viewer, &local, 60).await;
    let revision = k.ext::<Revision>().unwrap();
    revision.0.fetch_add(1, Ordering::Relaxed);
    assert!(local.call("computer.view_allow", yes).await.is_err());
    local.call("computer.view_end", json!({"id": r["id"]})).await.unwrap();
    let (r, yes) = begin(&viewer, &local, 60).await;
    local.call("computer.view_allow", yes).await.unwrap();
    revision.0.fetch_add(1, Ordering::Relaxed);
    assert!(viewer.call("computer.view_frame", r.clone()).await.is_err());
    local.call("computer.view_end", json!({"id": r["id"]})).await.unwrap();

    app.0.lock().unwrap().nodes.clear();
    let request = viewer.call("computer.view_request", json!({"task":task(30)})).await.unwrap();
    assert!(local.call("computer.view_preview", preview(&request)).await.is_err());
    assert_eq!(app.did(), ["picture", "picture"]);
    k.shutdown().await;
}
