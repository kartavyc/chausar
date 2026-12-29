//! One loopback service, two independent accounts. A check only lists tools.
mod common;
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
};
use chausar_kernel::{Code, testkit};
use common::*;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy)]
enum Mode {
    DenyStart,
    DenyList,
    Revoke,
    Broken,
    Ready,
}

async fn reply(State(mode): State<Arc<Mutex<Mode>>>, headers: HeaderMap, Json(req): Json<Value>) -> Response {
    let first = match headers.get("authorization").and_then(|v| v.to_str().ok()) {
        Some("Bearer synthetic-blue") => true,
        Some("Bearer synthetic-green") => false,
        _ => return StatusCode::UNAUTHORIZED.into_response(),
    };
    let method = req["method"].as_str().unwrap();
    if first {
        match (*mode.lock().unwrap(), method) {
            (Mode::DenyStart, "initialize") => {
                return (StatusCode::FORBIDDEN, "private-http-detail").into_response();
            }
            (Mode::DenyList, "tools/list") => {
                return (
                    StatusCode::FORBIDDEN,
                    [("www-authenticate", "Bearer scope=private-scope")],
                    "private-http-detail",
                )
                    .into_response();
            }
            (Mode::Revoke, "tools/list") => {
                return (StatusCode::UNAUTHORIZED, "private-http-detail").into_response();
            }
            (Mode::Broken, "tools/list") => {
                return Json(json!({"jsonrpc":"2.0","id":req["id"],"error":{
                    "code":-32603,"message":"HTTP 403 Forbidden: private-rpc-detail","data":"private-scope"
                }}))
                .into_response();
            }
            _ => {}
        }
    }
    let result = match method {
        "initialize" => json!({"protocolVersion":req["params"]["protocolVersion"],
            "capabilities":{"tools":{}},"serverInfo":{"name":"fixture","version":"1"}}),
        "notifications/initialized" => return StatusCode::ACCEPTED.into_response(),
        "tools/list" => json!({"tools":[{"name":"lookup","inputSchema":{"type":"object"}}]}),
        _ => return StatusCode::BAD_REQUEST.into_response(),
    };
    Json(json!({"jsonrpc":"2.0","id":req["id"],"result":result})).into_response()
}

#[tokio::test(flavor = "multi_thread")]
async fn permission_login_and_discovery_failures_have_separate_safe_recovery() {
    let mode = Arc::new(Mutex::new(Mode::DenyStart));
    let url = serve(Router::new().route("/", post(reply)).with_state(mode.clone())).await;
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let parent =
        ctx.call("mcp.add", json!({"name":"Notes","transport":{"kind":"http","url":url}})).await.unwrap();
    let add = |name: &str| {
        ctx.call(
            "mcp.add_account",
            json!({"id":parent["id"],"label":name,"token":format!("synthetic-{name}")}),
        )
    };
    let blue = add("blue").await.unwrap();
    let green = add("green").await.unwrap();
    let input = json!({"id":blue["id"]});
    let other = ctx.call("mcp.test", json!({"id":green["id"]})).await.unwrap();
    for (stage, code, message) in [
        (Mode::DenyStart, Code::Denied, "The tool server refused access to this account."),
        (Mode::DenyList, Code::Denied, "The tool server refused access to this account."),
        (Mode::Broken, Code::Unavailable, "The tool server connected but could not list its tools."),
        (Mode::Revoke, Code::AuthRequired, "Notes · blue needs you to sign in."),
    ] {
        *mode.lock().unwrap() = stage;
        let error = ctx.call("mcp.test", input.clone()).await.unwrap_err();
        assert_eq!(error.code, code, "{error:?}");
        assert_eq!(error.message, message);
        assert!(error.detail.is_none());
        let list = ctx.call("mcp.list", json!({})).await.unwrap();
        let row = |id: &Value| list.as_array().unwrap().iter().find(|s| &s["id"] == id).unwrap();
        let failed = row(&blue["id"]);
        assert_eq!(failed["last_error"], message);
        assert_eq!(failed["state"], "failed");
        assert_eq!(failed["reconnect_epoch"].is_string(), code == Code::AuthRequired);
        assert_eq!(row(&green["id"])["state"], "ready");
        assert_eq!(row(&green["id"])["tools"], other["tools"]);
        *mode.lock().unwrap() = Mode::Ready;
        let fixed = ctx.call("mcp.test", input.clone()).await.unwrap();
        assert_eq!(fixed["state"], "ready");
        assert!(fixed["last_error"].is_null() && fixed["reconnect_epoch"].is_null());
        assert_ne!(fixed["tools"][0]["access_id"], other["tools"][0]["access_id"]);
        assert_eq!(fixed["tools"][0]["classified"], false);
    }
    for needle in
        ["private-http-detail", "private-rpc-detail", "private-scope", "synthetic-blue", "synthetic-green"]
    {
        assert!(!in_db(&k, needle), "persisted {needle}");
    }
    k.shutdown().await;
}
