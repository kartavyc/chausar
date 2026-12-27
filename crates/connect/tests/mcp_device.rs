//! A GitHub OAuth app and MCP resource on one loopback listener. No GitHub traffic.
mod common;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Form, Json, Router};
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Reach, Role, SECOND, testkit};
use common::*;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use tokio::sync::Notify;

#[derive(Default)]
struct Fixture {
    starts: usize,
    polls: usize,
    tools: usize,
    answers: VecDeque<Value>,
    pause: Option<(Arc<Notify>, Arc<Notify>)>,
    unsafe_link: bool,
}
type Shared = Arc<Mutex<Fixture>>;
type Fields = HashMap<String, String>;

async fn start(State(f): State<Shared>, Form(fields): Form<Fields>) -> Json<Value> {
    assert_eq!(fields.len(), 2);
    assert_eq!(fields["client_id"], "fixture-app");
    assert_eq!(fields["scope"], "repo read:org");
    let mut f = f.lock().unwrap();
    f.starts += 1;
    let link = if f.unsafe_link {
        "https://github.com/login/device?next=elsewhere"
    } else {
        "https://github.com/login/device"
    };
    Json(json!({"verification_uri":link,"user_code":"TEST-CODE","device_code":"synthetic-device-grant",
        "interval":1,"expires_in":100000}))
}

async fn poll(State(f): State<Shared>, Form(fields): Form<Fields>) -> Json<Value> {
    assert_eq!(fields.len(), 3);
    assert_eq!(fields["client_id"], "fixture-app");
    assert_eq!(fields["device_code"], "synthetic-device-grant");
    assert_eq!(fields["grant_type"], "urn:ietf:params:oauth:grant-type:device_code");
    let pause = f.lock().unwrap().pause.take();
    if let Some((entered, release)) = pause {
        entered.notify_one();
        release.notified().await;
    }
    let mut f = f.lock().unwrap();
    f.polls += 1;
    Json(
        f.answers
            .pop_front()
            .unwrap_or_else(|| json!({"access_token":"synthetic-access-grant","token_type":"bearer"})),
    )
}

async fn tools(State(f): State<Shared>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    assert_eq!(headers["authorization"], "Bearer synthetic-access-grant");
    f.lock().unwrap().tools += 1;
    let result = match body["method"].as_str() {
        Some("initialize") => json!({"protocolVersion":body["params"]["protocolVersion"],
            "capabilities":{"tools":{}},"serverInfo":{"name":"fixture","version":"1"}}),
        Some("tools/list") => {
            json!({"tools":[{"name":"list_issues","inputSchema":{"type":"object","properties":{}}}]})
        }
        _ => return StatusCode::ACCEPTED.into_response(),
    };
    Json(json!({"jsonrpc":"2.0","id":body["id"],"result":result})).into_response()
}

async fn fixture() -> (Ctx, Shared, String) {
    let f = Shared::default();
    let url = serve(
        Router::new()
            .route("/login/device/code", post(start))
            .route("/login/oauth/access_token", post(poll))
            .route("/mcp/", post(tools))
            .with_state(f.clone()),
    )
    .await;
    let k = kernel(None).await;
    hub(&k).set_base("github_mcp_fixture", &url);
    let ctx = testkit::owner(&k);
    let s = ctx
        .call("mcp.add", json!({"name":"GitHub","transport":{"kind":"http","url":format!("{url}/mcp/")}}))
        .await
        .unwrap();
    (ctx, f, s["id"].as_str().unwrap().into())
}

async fn begin(ctx: &Ctx, id: &str) -> Value {
    let v = ctx.call("mcp.device_start", json!({"id":id,"client_id":"fixture-app"})).await.unwrap();
    assert_eq!(v["verification_uri"], "https://github.com/login/device");
    assert_eq!(v["user_code"], "TEST-CODE");
    assert_eq!(v["expires_in"], 900);
    assert_eq!(v["interval"], 5);
    assert!(!v.to_string().contains("synthetic-device-grant"));
    json!({"id":id,"attempt":v["attempt"]})
}

async fn step(ctx: &Ctx, input: &Value, advance: i64) -> Value {
    ctx.k.clock().advance(advance * SECOND);
    ctx.call("mcp.device_poll", input.clone()).await.unwrap()
}

#[tokio::test]
async fn only_the_selected_account_gets_the_grant_after_consent_and_slow_down() {
    let (ctx, f, base) = fixture().await;
    let account = ctx.call("mcp.add_account", json!({"id":base,"label":"Projects"})).await.unwrap();
    let id = account["id"].as_str().unwrap();
    f.lock()
        .unwrap()
        .answers
        .extend([json!({"error":"authorization_pending"}), json!({"error":"slow_down","interval":12})]);
    assert_eq!(f.lock().unwrap().starts, 0);
    let input = begin(&ctx, id).await;
    assert_eq!(step(&ctx, &json!({"id":base,"attempt":input["attempt"]}), 0).await["status"], "expired");
    assert_eq!(step(&ctx, &input, 4).await["interval"], 1);
    assert_eq!(f.lock().unwrap().polls, 0);
    assert_eq!(step(&ctx, &input, 1).await["status"], "pending");
    assert_eq!(step(&ctx, &input, 5).await["interval"], 12);
    assert_eq!(step(&ctx, &input, 11).await["status"], "pending");
    assert_eq!(f.lock().unwrap().polls, 2);
    assert_eq!(step(&ctx, &input, 1).await, json!({"status":"authorized"}));
    assert_eq!(step(&ctx, &input, 5).await["status"], "expired");
    assert_eq!(f.lock().unwrap().polls, 3);
    assert!(f.lock().unwrap().tools >= 2);
    let list = ctx.call("mcp.list", json!({})).await.unwrap();
    let selected = list.as_array().unwrap().iter().find(|s| s["id"] == id).unwrap();
    assert_eq!(selected["state"], "ready");
    assert_ne!(selected["name"], account["name"]);
    assert_eq!(selected["tools"][0]["name"], "list_issues");
    let vault = ctx.k.vault();
    assert_eq!(vault.get(&format!("mcp:{id}:token")).unwrap().unwrap().expose(), "synthetic-access-grant");
    assert!(vault.get(&format!("mcp:{base}:token")).unwrap().is_none());
    for secret in ["synthetic-access-grant", "synthetic-device-grant", "TEST-CODE"] {
        assert!(!in_db(&ctx.k, secret));
        assert!(!list.to_string().contains(secret));
    }
    ctx.call("mcp.sign_out", json!({"id":id})).await.unwrap();
    assert!(vault.get(&format!("mcp:{id}:token")).unwrap().is_none());
}

#[tokio::test]
async fn bad_origin_rejection_expiry_and_restart_leave_no_authority() {
    let (ctx, f, id) = fixture().await;
    f.lock().unwrap().unsafe_link = true;
    assert!(ctx.call("mcp.device_start", json!({"id":id,"client_id":"fixture-app"})).await.is_err());
    f.lock().unwrap().unsafe_link = false;
    let stale = begin(&ctx, &id).await;
    let active = begin(&ctx, &id).await;
    ctx.call("mcp.device_cancel", stale.clone()).await.unwrap();
    assert_eq!(step(&ctx, &stale, 5).await["status"], "expired");
    f.lock().unwrap().answers.push_back(json!({"error":"access_denied","error_description":"outside text"}));
    assert_eq!(step(&ctx, &active, 0).await, json!({"status":"denied"}));
    assert_eq!(step(&ctx, &active, 5).await["status"], "expired");
    let expired = begin(&ctx, &id).await;
    assert_eq!(step(&ctx, &expired, 900).await["status"], "expired");
    let stopped = begin(&ctx, &id).await;
    for enabled in [false, true] {
        ctx.call("mcp.set_enabled", json!({"id":id,"enabled":enabled})).await.unwrap();
    }
    assert_eq!(step(&ctx, &stopped, 5).await["status"], "expired");
    assert_eq!(f.lock().unwrap().polls, 1);
    assert!(ctx.k.vault().get(&format!("mcp:{id}:token")).unwrap().is_none());
}

#[tokio::test]
async fn cancel_or_address_change_during_exchange_discards_the_late_token() {
    for cancel in [true, false] {
        let (ctx, f, id) = fixture().await;
        let input = begin(&ctx, &id).await;
        let entered = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        f.lock().unwrap().pause = Some((entered.clone(), release.clone()));
        ctx.k.clock().advance(5 * SECOND);
        let exchange = ctx.call("mcp.device_poll", input.clone());
        let interrupt = async {
            tokio::time::timeout(std::time::Duration::from_secs(5), entered.notified()).await.unwrap();
            if cancel {
                ctx.call("mcp.device_cancel", input.clone()).await.unwrap();
            } else {
                ctx.write(|tx| {
                    tx.execute(
                        "UPDATE mcp_servers SET transport=replace(transport,'/mcp/','/other/') WHERE id=?",
                        [&id],
                    )?;
                    Ok(())
                })
                .unwrap();
            }
            release.notify_one();
        };
        let (result, ()) = tokio::join!(exchange, interrupt);
        assert!(result.is_err() || result.unwrap()["status"] == "expired");
        assert_eq!(f.lock().unwrap().tools, 0);
        assert!(ctx.k.vault().get(&format!("mcp:{id}:token")).unwrap().is_none());
    }
}

#[tokio::test]
async fn owner_only_at_every_level_and_no_authority_from_a_familiar_title() {
    let (ctx, f, id) = fixture().await;
    let other = ctx
        .call(
            "mcp.add",
            json!({"name":"GitHub","transport":{"kind":"http","url":"http://127.0.0.1:1/other"}}),
        )
        .await
        .unwrap();
    assert!(ctx.call("mcp.device_start", json!({"id":other["id"],"client_id":"fixture-app"})).await.is_err());
    let attempt = begin(&ctx, &id).await;
    let ws = ctx.workspace().unwrap();
    let elsewhere = ctx.k.ctx(Actor::Owner, Some("workspace_elsewhere"));
    assert!(elsewhere.call("mcp.device_poll", attempt.clone()).await.is_err());
    assert!(elsewhere.call("mcp.device_cancel", attempt.clone()).await.is_err());
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let workflow = Actor::Workflow {
            workflow_id: "wfl_1".into(),
            run_id: "run_1".into(),
            step: None,
            reach: Some(Reach { autonomy, agents: vec!["worker".into()], tools: None, author: None }),
        };
        for caller in [
            ctx.k.ctx(workflow, Some(ws)),
            testkit::agent(&ctx.k, "worker"),
            ctx.k.ctx(Actor::Person { device_id: "dev_1".into(), role: Role::Member }, Some(ws)),
            ctx.k.ctx(Actor::System { name: "service".into() }, Some(ws)),
        ] {
            for (op, data) in [
                ("mcp.device_start", json!({"id":id,"client_id":"fixture-app"})),
                ("mcp.device_poll", attempt.clone()),
                ("mcp.device_cancel", attempt.clone()),
            ] {
                let error = caller.call(op, data).await.unwrap_err();
                assert!(matches!(error.code, Code::Denied | Code::NotFound), "{error:?}");
            }
        }
    }
    assert_eq!(f.lock().unwrap().starts, 1);
    assert_eq!(f.lock().unwrap().polls, 0);
    assert_eq!(step(&ctx, &attempt, 0).await["status"], "pending");
}
