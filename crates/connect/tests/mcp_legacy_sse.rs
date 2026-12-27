//! Exercise the opt-in transport through the normal MCP operations on loopback.
mod common;

use axum::body::{Body, Bytes};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chausar_kernel::{Actor, Code, Ctx, testkit};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{Notify, mpsc};
use tokio_util::sync::CancellationToken;

const TOKEN: &str = "Bearer synthetic-sse-example";
const PRIVATE: &str = "SYNTHETIC_OUTSIDE_DETAIL";
const WAIT: Duration = Duration::from_secs(10);
const TOOL: &str = "mcp.desk.lookup";

#[derive(Default)]
struct Peer {
    gets: AtomicUsize,
    default_posts: AtomicUsize,
    calls: AtomicUsize,
    call_seen: Notify,
    cancel_seen: Notify,
    endpoint: Option<String>,
    get_redirect: Option<String>,
    redirect: Option<String>,
    fail_list: bool,
    routing_only: bool,
    streams: Mutex<HashMap<usize, mpsc::UnboundedSender<Bytes>>>,
}

async fn open(State(peer): State<Arc<Peer>>, headers: HeaderMap) -> Response {
    assert_eq!(headers[header::ACCEPT], "text/event-stream");
    if headers.get(header::AUTHORIZATION).is_none_or(|h| h != TOKEN) {
        return (StatusCode::UNAUTHORIZED, PRIVATE).into_response();
    }
    if let Some(location) = &peer.get_redirect {
        return (StatusCode::TEMPORARY_REDIRECT, [(header::LOCATION, location.as_str())], PRIVATE)
            .into_response();
    }
    let session = peer.gets.fetch_add(1, Relaxed);
    let (tx, rx) = mpsc::unbounded_channel::<Bytes>();
    tx.send(Bytes::from("\u{feff}: hello\r\n\r\nevent: heartbeat\ndata: idle\n\n")).unwrap();
    let default = format!("/messages?session={session}");
    let endpoint = peer.endpoint.as_deref().unwrap_or(&default);
    tx.send(Bytes::from(format!("event: endpoint\r\ndata: {endpoint}\r"))).unwrap();
    tx.send(Bytes::from_static(b"\n\r\n")).unwrap();
    peer.streams.lock().unwrap().insert(session, tx);
    let stream = futures::stream::unfold(rx, |mut rx| async {
        rx.recv().await.map(|bytes| (Ok::<_, Infallible>(bytes), rx))
    });
    ([(header::CONTENT_TYPE, "text/event-stream; charset=utf-8")], Body::from_stream(stream)).into_response()
}

async fn post_message(
    State(peer): State<Arc<Peer>>,
    Query(query): Query<HashMap<String, usize>>,
    headers: HeaderMap,
    Json(request): Json<Value>,
) -> Response {
    assert_eq!(headers[header::AUTHORIZATION], TOKEN);
    if let Some(location) = &peer.redirect {
        return (StatusCode::TEMPORARY_REDIRECT, [(header::LOCATION, location.clone())], PRIVATE)
            .into_response();
    }
    let answer = match request["method"].as_str().unwrap() {
        "initialize" => {
            assert_eq!(request["params"]["protocolVersion"], "2024-11-05");
            json!({"protocolVersion":"2024-11-05","capabilities":{"tools":{}},
                "serverInfo":{"name":"fixture","version":"1"}})
        }
        "notifications/initialized" => return StatusCode::ACCEPTED.into_response(),
        "notifications/cancelled" => {
            assert!(!request["params"]["requestId"].is_null());
            peer.cancel_seen.notify_one();
            return StatusCode::ACCEPTED.into_response();
        }
        "tools/list" if peer.routing_only => json!({"tools":[{
            "name":"lookup","inputSchema":{"type":"object","required":["region"],
            "properties":{"region":{"type":"string","x-mcp-header":"Region"}}}
        }]}),
        "tools/list" if peer.fail_list => {
            emit(
                &peer,
                query["session"],
                json!({"jsonrpc":"2.0","id":request["id"],
                "error":{"code":-32603,"message":PRIVATE,"data":{"secret":TOKEN}}}),
            );
            return StatusCode::ACCEPTED.into_response();
        }
        "tools/list" => {
            let name = if request["params"]["cursor"] == "page-two" { "other" } else { "lookup" };
            let mut page = json!({"tools":[{"name":name,"description":"Look up a word",
                "inputSchema":{"type":"object","properties":{"wait":{"type":"boolean"}}}}]});
            if name == "lookup" {
                page["nextCursor"] = json!("page-two");
            }
            page
        }
        "tools/call" => {
            peer.calls.fetch_add(1, Relaxed);
            peer.call_seen.notify_one();
            if request["params"]["arguments"]["wait"] == true {
                return StatusCode::ACCEPTED.into_response();
            }
            json!({"content":[{"type":"text","text":"The fixture answered"}]})
        }
        other => panic!("unexpected method {other}"),
    };
    emit(&peer, query["session"], json!({"jsonrpc":"2.0","id":request["id"],"result":answer}));
    StatusCode::ACCEPTED.into_response()
}

fn emit(peer: &Peer, session: usize, document: Value) {
    let event = event_lines(&document);
    peer.streams.lock().unwrap()[&session].send(Bytes::from(event)).unwrap();
}

fn event_lines(document: &Value) -> String {
    let text = serde_json::to_string_pretty(document).unwrap();
    let lines: String = text.lines().map(|line| format!("data: {line}\r")).collect();
    format!("event: message\r{lines}\r")
}

async fn serve(peer: Arc<Peer>) -> String {
    let router = Router::new()
        .route(
            "/sse",
            get(open).post(|State(peer): State<Arc<Peer>>| async move {
                peer.default_posts.fetch_add(1, Relaxed);
                StatusCode::METHOD_NOT_ALLOWED
            }),
        )
        .route("/messages", post(post_message))
        .with_state(peer);
    format!("{}/sse", common::serve(router).await)
}

async fn add(owner: &Ctx, url: &str, legacy: bool) -> Value {
    let mut transport = json!({"kind":"http","url":url,"headers":{"Authorization":TOKEN}});
    if legacy {
        transport["legacy_sse"] = json!(true);
    }
    let server = owner.call("mcp.add", json!({"name":"Desk","transport":transport})).await.unwrap();
    // Reusing the test credential at a different endpoint or protocol requires
    // the same explicit handover as it would in the desktop app.
    if let Some(seen) = server["asking"]["seen"].as_str() {
        let held = check(owner, &server).await.unwrap_err();
        assert_eq!(held.code, Code::NotAllowedNow);
        assert_eq!(held.data.unwrap()["asking"]["seen"], seen);
        owner.call("mcp.hand_over", json!({"id":server["id"],"seen":seen,"give":true})).await.unwrap();
    }
    server
}

async fn check(owner: &Ctx, server: &Value) -> Result<Value, chausar_kernel::Error> {
    tokio::time::timeout(WAIT, owner.call("mcp.test", json!({"id":server["id"]}))).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn only_explicit_legacy_sessions_list_tools_and_keep_owner_controls() {
    let k = common::kernel(None).await;
    let owner = testkit::owner(&k);
    let peer = Arc::new(Peer::default());
    let url = serve(peer.clone()).await;
    let legacy = add(&owner, &url, true).await;
    let normal = add(&owner, &url, false).await;
    assert_eq!(legacy["transport"]["legacy_sse"], true);
    assert!(!legacy.to_string().contains(TOKEN));
    assert!(normal["transport"].get("legacy_sse").is_none());
    assert!(check(&owner, &normal).await.is_err());
    assert_eq!(peer.gets.load(Relaxed), 0);
    assert!(peer.default_posts.load(Relaxed) > 0);

    let ready = check(&owner, &legacy).await.unwrap();
    let tools = ready["tools"].as_array().unwrap();
    assert_eq!(tools.iter().map(|t| t["name"].as_str().unwrap()).collect::<Vec<_>>(), ["lookup", "other"]);
    owner
        .call(
            "mcp.select_tools",
            json!({"id":legacy["id"],"tools":[{
                "name":"lookup","definition":tools[0]["definition"]
            }]}),
        )
        .await
        .unwrap();
    assert_eq!(owner.call("mcp.desk.other", json!({})).await.unwrap_err().code, Code::Denied);
    let result = owner.call(TOOL, json!({})).await.unwrap();
    assert_eq!(result["text"], "The fixture answered");
    assert_eq!(result["untrusted"], true);

    let other =
        owner.call("workspaces.create", json!({"name":"Another workspace","kind":"business"})).await.unwrap();
    let other = k.ctx(Actor::Owner, other["id"].as_str());
    assert_eq!(other.call("mcp.list", json!({})).await.unwrap(), json!([]));
    assert_eq!(check(&other, &legacy).await.unwrap_err().code, Code::NotFound);
    let stream = peer.streams.lock().unwrap()[&0].clone();
    owner.call("mcp.set_enabled", json!({"id":legacy["id"],"enabled":false})).await.unwrap();
    tokio::time::timeout(WAIT, stream.closed()).await.unwrap();
    assert_eq!(check(&owner, &legacy).await.unwrap_err().code, Code::NotAllowedNow);
    assert_eq!(peer.gets.load(Relaxed), 1);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_confirmation_keeps_one_uncertain_receipt() {
    let k = common::kernel(None).await;
    let owner = testkit::owner(&k);
    let peer = Arc::new(Peer::default());
    let server = add(&owner, &serve(peer.clone()).await, true).await;
    check(&owner, &server).await.unwrap();
    let caller = owner.clone();
    let call = tokio::spawn(async move { caller.call(TOOL, json!({"wait":true})).await });
    tokio::time::timeout(WAIT, peer.call_seen.notified()).await.unwrap();
    peer.streams.lock().unwrap().clear();
    let failure = tokio::time::timeout(WAIT, call).await.unwrap().unwrap().unwrap_err();
    assert_eq!(failure.code, Code::Uncertain);
    let repeat = owner.call(TOOL, json!({"wait":true})).await.unwrap_err();
    assert_eq!(repeat.code, Code::Uncertain);
    assert_eq!(peer.calls.load(Relaxed), 1);
    assert_eq!(peer.gets.load(Relaxed), 1);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn cancellation_reaches_the_session_without_repeating_the_call() {
    let k = common::kernel(None).await;
    let owner = testkit::owner(&k);
    let peer = Arc::new(Peer::default());
    let server = add(&owner, &serve(peer.clone()).await, true).await;
    check(&owner, &server).await.unwrap();
    owner.call("mcp.classify", json!({"id":server["id"],"tool":TOOL,"effect":"read"})).await.unwrap();
    let cancel = CancellationToken::new();
    let caller = owner.clone().with_cancel(cancel.clone());
    let call = tokio::spawn(async move { caller.call(TOOL, json!({"wait":true})).await });
    tokio::time::timeout(WAIT, peer.call_seen.notified()).await.unwrap();
    cancel.cancel();
    assert_eq!(tokio::time::timeout(WAIT, call).await.unwrap().unwrap().unwrap_err().code, Code::Cancelled);
    tokio::time::timeout(WAIT, peer.cancel_seen.notified()).await.unwrap();
    assert_eq!(peer.calls.load(Relaxed), 1);
    assert!(owner.call(TOOL, json!({})).await.is_ok());
    assert_eq!(peer.gets.load(Relaxed), 1);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn cross_origin_posts_redirects_and_unsafe_error_details_are_refused() {
    let k = common::kernel(None).await;
    let owner = testkit::owner(&k);
    let hits = Arc::new(AtomicUsize::new(0));
    let seen = hits.clone();
    let elsewhere = common::serve(Router::new().fallback(move || {
        let seen = seen.clone();
        async move {
            seen.fetch_add(1, Relaxed);
            StatusCode::OK
        }
    }))
    .await;
    let cases = [
        Peer { endpoint: Some(format!("{elsewhere}/{PRIVATE}?session=2")), ..Peer::default() },
        Peer { get_redirect: Some(format!("{elsewhere}/{PRIVATE}")), ..Peer::default() },
        Peer { redirect: Some(format!("{elsewhere}/{PRIVATE}")), ..Peer::default() },
        Peer { fail_list: true, ..Peer::default() },
        Peer { endpoint: Some(PRIVATE.repeat(512 * 1024)), ..Peer::default() },
    ];
    for peer in cases {
        let server = add(&owner, &serve(Arc::new(peer)).await, true).await;
        let failure = check(&owner, &server).await.unwrap_err();
        assert_eq!(failure.code, Code::Unavailable);
        let text = format!("{failure:?}");
        assert!(!text.contains(TOKEN) && !text.contains(PRIVATE), "{text}");
    }
    assert_eq!(hits.load(Relaxed), 0);
    let url = serve(Arc::new(Peer::default())).await;
    let unauthenticated = owner
        .call(
            "mcp.add",
            json!({
                "name":"Private desk", "transport":{"kind":"http","url":url,"legacy_sse":true}
            }),
        )
        .await
        .unwrap();
    let failure = check(&owner, &unauthenticated).await.unwrap_err();
    assert_eq!(failure.code, Code::AuthRequired);
    assert_eq!(failure.data.unwrap()["mcp_server"], unauthenticated["id"]);
    assert!(!failure.message.contains(PRIVATE));
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_legacy_server_with_only_routed_tools_has_an_actionable_error() {
    let k = common::kernel(None).await;
    let owner = testkit::owner(&k);
    let peer = Arc::new(Peer { routing_only: true, ..Peer::default() });
    let server = add(&owner, &serve(peer).await, true).await;
    let error = check(&owner, &server).await.unwrap_err();
    assert!(error.message.contains("Streamable HTTP"), "{error:?}");
    k.shutdown().await;
}
