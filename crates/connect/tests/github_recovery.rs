//! Only loopback. GitHub records the write, then loses the response. The
//! connector can learn what happened only from the original account's GETs.
mod common;

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use chausar_connect::Connect;
use chausar_kernel::{Actor, Autonomy, Clock, Code, Ctx, Kernel, Module, Role, Setup, policy, testkit};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, OnceLock};

const CHECK: &str = "connections.check_github_action";
const SHA: &str = "1111111111111111111111111111111111111111";
const REPO: &str = "sample/shop";

#[derive(Default)]
struct GitHub {
    base: OnceLock<String>,
    writes: AtomicUsize,
    reads: AtomicUsize,
    hold: AtomicBool,
    hide: AtomicBool,
    remote: Mutex<Vec<Value>>,
}

async fn list(State(g): State<Arc<GitHub>>) -> Json<Vec<Value>> {
    g.reads.fetch_add(1, SeqCst);
    Json(if g.hide.load(SeqCst) { vec![] } else { g.remote.lock().unwrap().clone() })
}

async fn write(State(g): State<Arc<GitHub>>, uri: Uri, Json(body): Json<Value>) -> Response {
    let id = 555 + g.writes.fetch_add(1, SeqCst);
    let repo = format!("{}/repos/{REPO}", g.base.get().unwrap());
    let html = format!("https://github.com/{REPO}");
    let mut saved = json!({"user":{"id":4242},"id":id,"body":body["body"]});
    if uri.path().ends_with("reviews") {
        assert_eq!(body["commit_id"], SHA);
        assert_eq!(body["event"], "APPROVE");
        saved["url"] = json!(format!("{repo}/pulls/7/reviews/{id}"));
        saved["commit_id"] = json!(SHA);
        saved["state"] = json!("APPROVED");
        saved["pull_request_url"] = json!(format!("{repo}/pulls/7"));
        saved["html_url"] = json!(format!("{html}/pull/7#pullrequestreview-{id}"));
    } else if uri.path().ends_with("comments") {
        saved["url"] = json!(format!("{repo}/issues/comments/{id}"));
        saved["issue_url"] = json!(format!("{repo}/issues/7"));
        saved["html_url"] = json!(format!("{html}/issues/7#issuecomment-{id}"));
    } else {
        saved["url"] = json!(format!("{repo}/issues/9"));
        saved["title"] = body["title"].clone();
        saved["number"] = json!(9);
        saved["repository_url"] = json!(repo);
        saved["html_url"] = json!(format!("{html}/issues/9"));
        saved["labels"] = json!([{"name":"added later"}]);
    }
    g.remote.lock().unwrap().push(saved);
    if g.hold.load(SeqCst) {
        return std::future::pending().await;
    }
    // A broken stream, even though GitHub already accepted the POST.
    let stream = futures::stream::iter([
        Ok(Bytes::from_static(b"{")),
        Err(std::io::Error::from(std::io::ErrorKind::ConnectionReset)),
    ]);
    (StatusCode::CREATED, Body::from_stream(stream)).into_response()
}

struct Level(Autonomy);
#[async_trait::async_trait]
impl Module for Level {
    fn name(&self) -> &'static str {
        "github_policy"
    }
    fn register(&self, s: &mut Setup) {
        let level = self.0;
        s.autonomy(move |_, _, _| Ok(level));
    }
}
fn modules(level: Autonomy) -> Vec<Box<dyn Module>> {
    vec![Box::new(Connect::default()), Box::new(Level(level))]
}

fn workflow(k: &Kernel) -> Ctx {
    k.ctx(
        Actor::Workflow {
            workflow_id: "wf_sample".into(),
            run_id: "run_shop".into(),
            step: Some("act".into()),
            reach: None,
        },
        Some(&testkit::first_workspace(k)),
    )
}

async fn setup(level: Autonomy) -> (Kernel, Arc<GitHub>, String) {
    let g = Arc::new(GitHub::default());
    let app = Router::new()
        .route("/user", get(|| async { Json(json!({"id":4242,"login":"asha"})) }))
        .route("/repos/sample/shop/pulls/7", get(|| async { Json(json!({"head":{"sha":SHA}})) }))
        .route("/repos/sample/shop/issues/7/comments", get(list).post(write))
        .route("/repos/sample/shop/pulls/7/reviews", get(list).post(write))
        .route("/repos/sample/shop/issues", get(list).post(write))
        .with_state(g.clone());
    let url = common::serve(app).await;
    g.base.set(url.clone()).unwrap();
    let k = testkit::kernel(modules(level)).await;
    let owner = testkit::owner(&k);
    let start = owner
        .call("connections.start", json!({"connector":"github","method":"api_key","config":{"base_url":url}}))
        .await
        .unwrap();
    let id = start["connection_id"].as_str().unwrap().to_string();
    let done = owner
        .call("connections.finish", json!({"connection_id":id,"values":{"token":"loopback-fixture"}}))
        .await
        .unwrap();
    assert_eq!(done["connection"]["state"], "ready");
    owner.write(|tx| {
        let p = serde_json::from_value(json!({"title":"fixture","rule":"allow","scope":{"tools":["github.comment","github.create_issue","github.review"]}}))?;
        policy::save(tx, owner.workspace()?, None, p, "owner")?;
        Ok(())
    }).unwrap();
    (k, g, id)
}

fn input(tool: &str) -> Value {
    match tool {
        "github.review" => json!({"repo":REPO,"number":7,"decision":"approve","commit":SHA,"key":"review"}),
        "github.create_issue" => json!({"repo":REPO,"title":"Stock","body":"Check stock","key":"open"}),
        _ => json!({"repo":REPO,"number":7,"body":"Check stock","key":"comment"}),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_broken_response_is_recovered_once_with_the_provider_id() {
    let (k, g, _) = setup(Autonomy::WithinLimits).await;
    let ctx = workflow(&k);
    for (n, tool) in ["github.comment", "github.create_issue", "github.review"].into_iter().enumerate() {
        let first = ctx.call(tool, input(tool)).await.unwrap();
        assert_eq!(first["id"], (555 + n).to_string());
        assert_eq!(first["account_id"], "4242");
        if tool == "github.create_issue" {
            assert_eq!(first["number"], 9);
            assert_eq!(first["added"], json!([]));
        }
        if tool == "github.review" {
            assert_eq!(first["commit_id"], SHA);
            assert_eq!(first["state"], "APPROVED");
        }
        let receipt =
            testkit::owner(&k).call("receipts.get", json!({"id":first["receipt_id"]})).await.unwrap();
        assert_eq!(receipt["state"], "confirmed");
        assert!(!receipt.to_string().contains("<!-- chausar:"));
        assert!(g.remote.lock().unwrap()[n]["body"].as_str().unwrap().contains("<!-- chausar:"));
        assert_eq!(ctx.call(tool, input(tool)).await.unwrap(), first);
        assert_eq!(g.writes.load(SeqCst), n + 1);
        assert_eq!(g.reads.load(SeqCst), n + 1);
    }
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_power_cut_the_original_receipt_is_checked_without_another_post() {
    let (k, g, _) = setup(Autonomy::WithinLimits).await;
    g.hold.store(true, SeqCst);
    let ctx = workflow(&k);
    let call = tokio::spawn(async move { ctx.call("github.comment", input("github.comment")).await });
    testkit::eventually("GitHub to save the comment", || !g.remote.lock().unwrap().is_empty()).await;
    let cut = testkit::power_cut(&k);
    call.abort();
    let _ = call.await;
    let home = cut.home(&k).await;
    let k = testkit::open(home, Clock::manual(testkit::START), modules(Autonomy::WithinLimits));
    k.start().await.unwrap();
    let owner = testkit::owner(&k);
    let receipts = owner.call("receipts.list", json!({"state":"uncertain"})).await.unwrap();
    let id = &receipts[0]["id"];
    assert!(id.is_string(), "{receipts}");
    let check = json!({"id":id,"attempt":1});
    assert_eq!(
        workflow(&k).call("github.comment", input("github.comment")).await.unwrap_err().code,
        Code::Uncertain
    );
    let mut different = input("github.comment");
    different["number"] = json!(8);
    assert_eq!(workflow(&k).call("github.comment", different).await.unwrap_err().code, Code::Conflict);
    let original = g.remote.lock().unwrap()[0].clone();
    for (field, value) in [
        ("user", json!({"id":99})),
        ("body", json!("Check stock")),
        ("id", json!(0)),
        ("id", json!(556)),
        ("issue_url", json!("https://elsewhere.invalid/repos/sample/shop/issues/7")),
    ] {
        let mut other = original.clone();
        other[field] = value;
        *g.remote.lock().unwrap() = vec![other];
        assert_eq!(owner.call(CHECK, check.clone()).await.unwrap_err().code, Code::Uncertain, "{field}");
    }
    *g.remote.lock().unwrap() = vec![original.clone(), original.clone()];
    owner.call(CHECK, check.clone()).await.unwrap_err();
    *g.remote.lock().unwrap() = vec![original];
    let receipt = owner.call(CHECK, check.clone()).await.unwrap();
    assert_eq!(receipt["response"]["id"], "555");
    assert_eq!(receipt["state"], "confirmed");
    owner.call(CHECK, check).await.unwrap_err();
    let done = workflow(&k).call("github.comment", input("github.comment")).await.unwrap();
    assert_eq!(done["receipt_id"], *id);
    assert_eq!(g.writes.load(SeqCst), 1);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_commit_decision_attempt_or_account_cannot_settle_a_review() {
    let (k, g, account) = setup(Autonomy::WithinLimits).await;
    let owner = testkit::owner(&k);
    g.hide.store(true, SeqCst);
    let lost = workflow(&k).call("github.review", input("github.review")).await.unwrap_err();
    assert_eq!(lost.code, Code::Uncertain);
    g.hide.store(false, SeqCst);
    let id = &lost.data.unwrap()["receipt_id"];
    let check = json!({"id":id,"attempt":1});
    let original = g.remote.lock().unwrap()[0].clone();
    for (field, value) in [("commit_id", json!("2".repeat(40))), ("state", json!("COMMENTED"))] {
        let mut other = original.clone();
        other[field] = value;
        *g.remote.lock().unwrap() = vec![other];
        owner.call(CHECK, check.clone()).await.unwrap_err();
    }
    *g.remote.lock().unwrap() = vec![original];
    owner.call("receipts.settle", json!({"id":id,"attempt":1,"happened":false})).await.unwrap();
    let mut other = input("github.review");
    other["commit"] = json!("2".repeat(40));
    assert_eq!(workflow(&k).call("github.review", other).await.unwrap_err().code, Code::Conflict);
    g.hide.store(true, SeqCst);
    let err = workflow(&k).call("github.review", input("github.review")).await.unwrap_err();
    assert_eq!(err.code, Code::Uncertain);
    g.hide.store(false, SeqCst);
    let before = g.reads.load(SeqCst);
    owner.call(CHECK, check).await.unwrap_err();
    owner
        .write(|tx| {
            tx.execute(
                "UPDATE connections SET account=json_set(account,'$.id','999') WHERE id=?",
                [account],
            )?;
            Ok(())
        })
        .unwrap();
    owner.call(CHECK, json!({"id":id,"attempt":2})).await.unwrap_err();
    assert_eq!(g.reads.load(SeqCst), before);
    assert_eq!(g.writes.load(SeqCst), 2);
    {
        let saved = g.remote.lock().unwrap();
        assert_ne!(saved[0]["body"], saved[1]["body"]);
    }
    k.shutdown().await;
}

#[tokio::test]
async fn only_the_owner_can_check_an_interrupted_action() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let (k, g, _) = setup(level).await;
        g.hide.store(true, SeqCst);
        let error = workflow(&k).call("github.comment", input("github.comment")).await.unwrap_err();
        assert_eq!(error.code, Code::Uncertain);
        g.hide.store(false, SeqCst);
        let check = json!({"id":error.data.unwrap()["receipt_id"],"attempt":1});
        for ctx in [
            workflow(&k),
            testkit::agent(&k, "agent_dev"),
            testkit::owner(&k).with_actor(Actor::Person { device_id: "paired".into(), role: Role::Member }),
        ] {
            ctx.call(CHECK, check.clone()).await.unwrap_err();
        }
        assert_eq!(g.reads.load(SeqCst), 1);
        testkit::owner(&k).call(CHECK, check).await.unwrap();
        assert_eq!(g.writes.load(SeqCst), 1);
        k.shutdown().await;
    }
}
