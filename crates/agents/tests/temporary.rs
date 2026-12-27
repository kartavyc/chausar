//! One reviewed request to a real model API on this computer: which account, model and words it
//! covers, and that it is paid for once. Synthetic loopback accounts only.
use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::post,
};
use chausar_agents::Agents;
use chausar_kernel::{Clock, Code, Ctx, Kernel, Result, testkit};
use chausar_providers::manage::Providers;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const WORDS: &str = "When do the paper planets arrive?";
const REJECT_FIELD: &str = "Test unsupported stream options.";
const ASK_TOOL: &str = "Test an unrequested tool.";

/// The key and model of each draft. Connection tests are answered and left out.
type Paid = Arc<Mutex<Vec<String>>>;

async fn server() -> (String, Paid) {
    let paid = Paid::default();
    let seen = paid.clone();
    let reply = move |headers: HeaderMap, Json(body): Json<Value>| {
        let seen = seen.clone();
        async move {
            let model = body["model"].as_str().unwrap().to_string();
            if !body["messages"].to_string().contains("This is a connection test.") {
                let key = headers["authorization"].to_str().unwrap();
                seen.lock().unwrap().push(format!("{key} {model}"));
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            let messages = body["messages"].to_string();
            if messages.contains(REJECT_FIELD) && !body["stream_options"].is_null() {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({"error":{
                        "message":format!("Unknown field: stream_options in request about {WORDS}"),
                    }})),
                )
                    .into_response();
            }
            let choice = if messages.contains(ASK_TOOL) && !messages.contains("tool_call_id") {
                json!({"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_1",
                    "function":{"name":"unexpected","arguments":"{}"}}]},"finish_reason":"tool_calls"})
            } else {
                json!({"index":0,"delta":{"role":"assistant","content":"ready"},"finish_reason":"stop"})
            };
            let chunk = json!({"id":"one","model":model,"choices":[choice]});
            let text = format!("data: {chunk}\n\ndata: [DONE]\n\n");
            ([("content-type", "text/event-stream")], text).into_response()
        }
    };
    let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", tcp.local_addr().unwrap());
    let app = Router::new().route("/chat/completions", post(reply));
    tokio::spawn(async move { axum::serve(tcp, app).await.unwrap() });
    (url, paid)
}

async fn desk(url: &str) -> (Kernel, Ctx, String) {
    let k = testkit::open(
        testkit::temp_home(),
        Clock::manual(testkit::START),
        vec![Box::new(Providers::known(&[])), Box::new(Agents)],
    );
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    let account = json!({"name":"Paper desk","base_url":url,"key":"test-first","manual_model":"small"});
    let added = c.call("providers.add", account).await.unwrap();
    let id = added["id"].as_str().unwrap().to_string();
    c.call("providers.set_default", json!({"id":id})).await.unwrap();
    (k, c, id)
}

fn request() -> Value {
    json!({"about":"visit one","instructions":"Answer in one line.",
        "outside":[{"source":"question to answer","text":WORDS}]})
}

async fn review(c: &Ctx) -> Value {
    c.call("agents.temporary_ai", request()).await.unwrap()["review"].clone()
}

async fn draft(c: &Ctx, review: &Value, request: Value) -> Result<Value> {
    c.call("agents.temporary_draft", json!({"review":review,"request":request})).await
}

#[tokio::test]
async fn a_replaced_account_or_model_needs_a_new_review() {
    let (url, paid) = server().await;
    let (k, c, id) = desk(&url).await;
    for (key, model) in [("test-second", "small"), ("test-second", "smaller")] {
        let old = review(&c).await;
        let next = json!({"id":id,"base_url":url,"manual_model":model,"key":key});
        assert_eq!(c.call("providers.connect", next).await.unwrap()["state"], "ready");
        assert_eq!(draft(&c, &old, request()).await.unwrap_err().code, Code::Conflict);
        assert_eq!(draft(&c, &old, request()).await.unwrap_err().code, Code::Conflict);
        assert!(paid.lock().unwrap().is_empty(), "an old yes paid for something else");
    }
    let shown = c.call("agents.temporary_ai", request()).await.unwrap();
    assert_eq!((&shown["provider"], &shown["model"]), (&json!("Paper desk"), &json!("smaller")));
    let fresh = shown["review"].clone();
    assert_eq!(draft(&c, &fresh, request()).await.unwrap()["text"], "ready");
    assert_eq!(*paid.lock().unwrap(), ["Bearer test-second smaller"]);
    k.shutdown().await;
}

#[tokio::test]
async fn a_refusal_or_tool_request_never_sends_the_words_again() {
    let (url, paid) = server().await;
    let (k, c, _) = desk(&url).await;
    for (at, instructions) in [REJECT_FIELD, ASK_TOOL].into_iter().enumerate() {
        let mut request = request();
        request["instructions"] = json!(instructions);
        let shown = c.call("agents.temporary_ai", request.clone()).await.unwrap();
        let review = &shown["review"];
        let error = draft(&c, review, request.clone()).await.unwrap_err();
        assert_eq!(error.code, Code::Unavailable);
        assert!(!format!("{error:?}").contains(WORDS));
        assert_eq!(draft(&c, review, request).await.unwrap_err().code, Code::Conflict);
        assert_eq!(paid.lock().unwrap().len(), at + 1, "one outbound request per review");
    }
    k.shutdown().await;
}

#[tokio::test]
async fn a_review_covers_one_exact_request_once() {
    let (url, paid) = server().await;
    let (k, c, _) = desk(&url).await;
    for (field, other) in [
        ("about", json!("visit two")),
        ("instructions", json!("Answer in two lines.")),
        ("outside", json!([{"source":"question to answer","text":"What do they cost?"}])),
        ("outside", json!([{"source":"meeting captions","text":WORDS}])),
    ] {
        let reviewed = review(&c).await;
        let mut changed = request();
        changed[field] = other;
        assert_eq!(draft(&c, &reviewed, changed).await.unwrap_err().code, Code::Conflict);
        // What was refused cannot be put back and tried again.
        assert_eq!(draft(&c, &reviewed, request()).await.unwrap_err().code, Code::Conflict);
    }
    assert!(paid.lock().unwrap().is_empty());

    let reviewed = review(&c).await;
    let (a, b) = tokio::join!(draft(&c, &reviewed, request()), draft(&c, &reviewed, request()));
    assert!(a.is_ok() != b.is_ok(), "two clicks are one draft");
    assert_eq!(a.and(b).unwrap_err().code, Code::Conflict);
    assert_eq!(draft(&c, &reviewed, request()).await.unwrap_err().code, Code::Conflict);
    assert_eq!(paid.lock().unwrap().len(), 1);
    k.shutdown().await;
}
