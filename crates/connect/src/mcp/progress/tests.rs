use super::*;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response, Sse, sse::Event};
use axum::{Json, Router, routing::post};
use chausar_kernel::{Code, testkit};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::time::{advance, pause, resume, timeout};

const MINUTE: Duration = Duration::from_secs(60);

#[tokio::test(start_paused = true)]
async fn only_live_progress_on_the_same_connection_extends_idle() {
    let calls = Calls::default();
    let token = ProgressToken(RequestId::Number(4));
    let clock = Clock::new();
    calls.lock().insert(token.clone(), clock.clone());
    advance(5 * MINUTE).await;
    calls.report(&token);
    advance(5 * MINUTE).await;
    let mut expiry = std::pin::pin!(clock.expired());
    assert!(futures::poll!(&mut expiry).is_pending());
    calls.report(&ProgressToken(RequestId::Number(5)));
    Calls::default().report(&token);
    advance(MINUTE).await;
    // A delayed handler cannot revive the request before its timer next polls.
    calls.report(&token);
    assert!(clock.pause().is_none());
    assert!(matches!(expiry.await, ServiceError::Timeout { timeout } if timeout == 6 * MINUTE));
}

#[tokio::test(start_paused = true)]
async fn answering_resets_idle_and_preserves_only_the_remaining_active_time() {
    let clock = Clock::new();
    let start = Instant::now();
    advance(5 * MINUTE).await;
    let question = clock.pause().unwrap();
    advance(2 * MINUTE).await;
    clock.progress();
    drop(question);
    for _ in 0..2 {
        advance(4 * MINUTE).await;
        clock.progress();
    }
    assert!(matches!(clock.expired().await, ServiceError::Timeout { timeout } if timeout == 15 * MINUTE));
    assert_eq!(start.elapsed(), 17 * MINUTE);
}

#[tokio::test(start_paused = true)]
async fn even_an_unanswered_question_cannot_extend_the_wall_clock_ceiling() {
    let clock = Clock::new();
    let start = Instant::now();
    let _question = clock.pause().unwrap();
    assert!(matches!(clock.expired().await, ServiceError::Timeout { timeout } if timeout == 30 * MINUTE));
    assert_eq!(start.elapsed(), 30 * MINUTE);
}

#[derive(Clone)]
struct Fixture {
    calls: mpsc::UnboundedSender<Request>,
    cancelled: mpsc::UnboundedSender<Value>,
}

struct Request {
    id: Value,
    token: Value,
    events: mpsc::UnboundedSender<Value>,
}

async fn rpc(State(fixture): State<Fixture>, Json(msg): Json<Value>) -> Response {
    let id = msg["id"].clone();
    let result = match msg["method"].as_str() {
        Some("initialize") => json!({
            "protocolVersion":"2025-11-25", "capabilities":{"tools":{}},
            "serverInfo":{"name":"fixture","version":"1"}
        }),
        Some("tools/list") => json!({"tools":[{"name":"lookup","inputSchema":{"type":"object"}}]}),
        Some("tools/call") => {
            let (events, rx) = mpsc::unbounded_channel();
            let token = msg["params"]["_meta"]["progressToken"].clone();
            fixture.calls.send(Request { id, token, events }).unwrap();
            return Sse::new(futures::stream::unfold(rx, |mut rx| async move {
                let value = rx.recv().await?;
                let event = Event::default().data(value.to_string());
                Some((Ok::<_, std::convert::Infallible>(event), rx))
            }))
            .into_response();
        }
        Some("notifications/cancelled") => {
            fixture.cancelled.send(msg["params"]["requestId"].clone()).unwrap();
            return StatusCode::ACCEPTED.into_response();
        }
        _ => return StatusCode::ACCEPTED.into_response(),
    };
    Json(json!({"jsonrpc":"2.0","id":id,"result":result})).into_response()
}

async fn jump(by: Duration) {
    // Leave time running during loopback I/O so automatic advancement cannot
    // exhaust the tool's wait before the fixture delivers a frame.
    pause();
    advance(by).await;
    resume();
}

async fn within<T>(work: impl Future<Output = T>) -> T {
    timeout(Duration::from_secs(10), work).await.expect("loopback fixture stalled")
}

#[tokio::test]
async fn streamable_http_renews_one_call_and_cancels_only_the_expired_or_stopped_request() {
    let (calls, mut incoming) = mpsc::unbounded_channel();
    let (cancelled, mut cancellations) = mpsc::unbounded_channel();
    let app = Router::new().route("/mcp", post(rpc)).with_state(Fixture { calls, cancelled });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let k = testkit::open(
        testkit::temp_home(),
        chausar_kernel::Clock::manual(testkit::START),
        vec![Box::new(crate::Connect::with(vec![]))],
    );
    let owner = testkit::owner(&k);
    let s =
        owner.call("mcp.add", json!({"name":"desk","transport":{"kind":"http","url":url}})).await.unwrap();
    let id = s["id"].as_str().unwrap();
    owner.call("mcp.test", json!({"id":id})).await.unwrap();
    owner.call("mcp.classify", json!({"id":id,"tool":"lookup","effect":"fetch"})).await.unwrap();
    let hub = crate::mcp::hub(&owner).unwrap();
    let desk = owner.read(|db| crate::mcp::get(db, owner.workspace()?, id)).unwrap();
    let client = hub.mcp.client(&owner, &desk).await.unwrap();
    let active = &client.service().progress;
    let start = |ctx: Ctx| tokio::spawn(async move { ctx.call("mcp.desk.lookup", json!({})).await });
    let long = start(owner.clone());
    let first = within(incoming.recv()).await.unwrap();
    let quiet = start(owner.clone());
    let second = within(incoming.recv()).await.unwrap();
    assert_ne!(first.token, second.token);
    let token: ProgressToken = serde_json::from_value(first.token.clone()).unwrap();
    let mut updates = active.lock()[&token].0.subscribe();
    jump(5 * MINUTE).await;
    first
        .events
        .send(json!({
            "jsonrpc":"2.0","method":"notifications/progress",
            "params":{"progressToken":first.token,"progress":1}
        }))
        .unwrap();
    within(updates.changed()).await.unwrap();
    jump(2 * MINUTE).await;
    assert_eq!(within(quiet).await.unwrap().unwrap_err().code, Code::Timeout);
    assert_eq!(within(cancellations.recv()).await.unwrap(), second.id);
    assert_eq!(active.lock().len(), 1);

    let caller = testkit::owner(&k);
    let stopped = start(caller.clone());
    let third = within(incoming.recv()).await.unwrap();
    caller.cancel.cancel();
    assert_eq!(within(stopped).await.unwrap().unwrap_err().code, Code::Cancelled);
    assert_eq!(within(cancellations.recv()).await.unwrap(), third.id);
    let stale = serde_json::from_value(third.token).unwrap();
    active.report(&stale);
    assert!(!updates.has_changed().unwrap());
    first
        .events
        .send(json!({
            "jsonrpc":"2.0","id":first.id,"result":{"content":[{"type":"text","text":"done"}]}
        }))
        .unwrap();
    assert_eq!(within(long).await.unwrap().unwrap()["text"], "done");
    assert!(active.lock().is_empty());

    // A timeout after dispatch cannot make an external action safe to repeat.
    owner.call("mcp.classify", json!({"id":id,"tool":"lookup","effect":"send"})).await.unwrap();
    let sending = start(owner.clone());
    let sent = within(incoming.recv()).await.unwrap();
    jump(7 * MINUTE).await;
    assert_eq!(within(sending).await.unwrap().unwrap_err().code, Code::Uncertain);
    assert_eq!(within(cancellations.recv()).await.unwrap(), sent.id);
    assert!(incoming.try_recv().is_err());
    assert!(active.lock().is_empty());
    server.abort();
}
