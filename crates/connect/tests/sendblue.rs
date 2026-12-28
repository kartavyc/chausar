//! Local provider boundary. An approved send goes through Inbox and a receipt,
//! never directly to a tool. A webhook cannot grant approval to anything.
mod common;

use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use chausar_kernel::{Code, DAY, Ms, testkit};
use common::*;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const LINE: &str = "+15550009999";
const PEER: &str = "+15550001111";
const SECRET: &str = "fixture-receive-only";

fn event(line: &str, peer: &str, handle: &str, at: Ms) -> Value {
    json!({
        "is_outbound":false, "status":"RECEIVED", "service":"iMessage", "message_handle":handle,
        "from_number":peer,"number":peer,"to_number":line,"sendblue_number":line,"content":"Hello",
        "participants":[peer,line],"group_id":"","date_sent":chrono::DateTime::from_timestamp_millis(at).unwrap().to_rfc3339()
    })
}

async fn receive(url: &str, v: &Value, secret: &str) -> StatusCode {
    reqwest::Client::new()
        .post(url)
        .header("sb-signing-secret", secret)
        .json(v)
        .send()
        .await
        .unwrap()
        .status()
}

async fn setup(ctx: &chausar_kernel::Ctx, line: &str) -> String {
    connect(
        ctx,
        "sendblue",
        json!({
            "line":line,"api_key_id":"fixture-id","api_secret":"fixture-secret","signing_secret":SECRET
        }),
        json!({}),
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_verified_reply_releases_the_last_place() {
    let calls = Arc::new(Mutex::new(Vec::<Value>::new()));
    let log = calls.clone();
    let provider = serve(Router::new().route(
        "/api/send-message",
        post(move |headers: HeaderMap, Json(body): Json<Value>| {
            let log = log.clone();
            async move {
                assert_eq!(headers["sb-api-key-id"], "fixture-id");
                assert_eq!(headers["sb-api-secret-key"], "fixture-secret");
                let mut calls = log.lock().unwrap();
                calls.push(body.clone());
                match body["content"].as_str() {
                    Some("Try twice") if calls.len() == 1 => (StatusCode::BAD_REQUEST, Json(json!({}))),
                    Some("No proof") => (StatusCode::OK, Json(json!({"status":"QUEUED"}))),
                    _ => (
                        StatusCode::OK,
                        Json(json!({"status":"QUEUED","message_handle":format!("out-{}",calls.len())})),
                    ),
                }
            }
        }),
    ))
    .await;
    let k = kernel(Some(Outreach::default())).await;
    hub(&k).set_base("sendblue", &provider);
    let c = testkit::owner(&k);
    assert_eq!(chausar_kernel::address::consent_channel("sendblue"), "sms");
    let id = setup(&c, LINE).await;
    let hooks = serve(chausar_server::Routes::routes(&chausar_connect::wire::Hooks, &k)).await;
    let url = format!("{hooks}/hooks/connect/sendblue/{id}");
    let first = event(LINE, PEER, "first", k.now() - 1000);
    assert_eq!(receive(&url, &first, "wrong").await, 403);
    assert_eq!(c.call("inbox.threads", json!({"channel":"sendblue"})).await.unwrap(), json!([]));
    assert_eq!(receive(&url, &first, SECRET).await, 200);
    let threads = || c.call("inbox.threads", json!({"channel":"sendblue"}));
    let t = threads().await.unwrap()[0]["id"].clone();
    let send = |key: &str, text: &str| c.call("inbox.send", json!({"thread_id":t,"key":key,"text":text}));
    assert!(c.call("sendblue.send", json!({"to":PEER,"text":"raw"})).await.is_err());
    assert!(
        testkit::agent(&k, "helper")
            .call("inbox.send", json!({"thread_id":t,"key":"agent","text":"hello"}))
            .await
            .is_err()
    );
    assert!(
        c.call("inbox.send", json!({"thread_id":t,"key":"different","text":"bad route","to":"+15550001112"}))
            .await
            .is_err()
    );
    assert!(send("blocked", "blocked by outreach").await.is_err());
    assert!(calls.lock().unwrap().is_empty());
    assert!(send("retry", "Try twice").await.is_err());
    let sent = send("retry", "Try twice").await.unwrap();
    assert_eq!(sent["state"], "sent");
    assert_eq!(sent, send("retry", "Try twice").await.unwrap());
    assert!(send("retry", "changed").await.is_err());
    assert_eq!(calls.lock().unwrap().len(), 2);
    assert_eq!(calls.lock().unwrap()[1], json!({"number":PEER,"from_number":LINE,"content":"Try twice"}));

    // Build history via the normal operation. A failed attempt, duplicate
    // call and draft must leave exactly one place for two racing dispatches.
    for n in 1..139 {
        let key = format!("message-{n}");
        assert_eq!(send(&key, &key).await.unwrap()["state"], "sent");
    }
    let (a, b) = tokio::join!(send("a", "A"), send("b", "B"));
    let (key, text, held) = match (a, b) {
        (Ok(_), Err(e)) => ("b", "B", e),
        (Err(e), Ok(_)) => ("a", "A", e),
        other => panic!("one place should remain: {other:?}"),
    };
    assert_eq!(held.code, Code::NotAllowedNow);
    assert!(held.message.contains("140"));
    assert!(held.recovery.is_some());
    assert_eq!(calls.lock().unwrap().len(), 141);
    let draft = held.data.unwrap()["message_id"].clone();
    let view = c.call("inbox.thread", json!({"id":t})).await.unwrap();
    assert!(
        view["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["id"] == draft && m["delivery"] == "draft" && m["error"].is_string())
    );
    k.clock().advance(2 * DAY);
    let mut duplicate = first.clone();
    duplicate["date_sent"] = event(LINE, PEER, "duplicate", k.now())["date_sent"].clone();
    let mut echo = event(LINE, PEER, "echo", k.now());
    echo["is_outbound"] = json!(true);
    let mut status = event(LINE, PEER, "status", k.now());
    status["status"] = json!("READ");
    let mut group = event(LINE, PEER, "group", k.now());
    group["group_id"] = json!("a group");
    for v in [
        duplicate,
        echo,
        status,
        group,
        event(LINE, PEER, "late", testkit::START - 2000),
        event(LINE, "+15550001112", "other", k.now()),
    ] {
        assert_eq!(receive(&url, &v, SECRET).await, 200);
    }
    let second = "+15550009998";
    let other = setup(&c, second).await;
    let other_url = format!("{hooks}/hooks/connect/sendblue/{other}");
    assert_eq!(receive(&other_url, &event(second, PEER, "first", k.now()), SECRET).await, 200);
    assert_eq!(send(key, text).await.unwrap_err().code, Code::NotAllowedNow);
    assert_eq!(calls.lock().unwrap().len(), 141);
    let mut reply = event(LINE, PEER, "react", k.now());
    reply["content"] = json!("");
    assert_eq!(receive(&url, &reply, SECRET).await, 200);
    let released = send(key, text).await.unwrap();
    assert_eq!(released["message"]["id"], draft);
    assert_eq!(released["state"], "sent");
    assert_eq!(send(key, text).await.unwrap(), released);
    assert_eq!(calls.lock().unwrap().len(), 142);

    let unknown = send("uncertain", "No proof").await.unwrap_err();
    assert_eq!(unknown.code, Code::Uncertain);
    let receipt = unknown.data.unwrap()["receipt_id"].clone();
    assert_eq!(send("uncertain", "No proof").await.unwrap_err().data.unwrap()["receipt_id"], receipt);
    assert_eq!(send("new-key", "No proof").await.unwrap_err().code, Code::NotAllowedNow);
    assert_eq!(calls.lock().unwrap().len(), 143);
    c.call("receipts.settle", json!({"id":receipt,"happened":true})).await.unwrap();
    testkit::eventually("only the owner can settle the uncertain send", || {
        c.read(|db| {
            Ok(db.query_row(
                "SELECT state FROM inbox_outbox WHERE receipt_id=?",
                [receipt.as_str().unwrap()],
                |r| r.get::<_, String>(0),
            )? == "sent")
        })
        .unwrap()
    })
    .await;
    assert_eq!(send("uncertain", "No proof").await.unwrap()["state"], "sent");
    let mut stop = event(LINE, PEER, "stop", k.now());
    stop["content"] = json!("STOP");
    assert_eq!(receive(&url, &stop, SECRET).await, 200);
    assert_eq!(send("after-stop", "Hello").await.unwrap_err().code, Code::Denied);
    c.call("connections.remove", json!({"id":id})).await.unwrap();
    assert_eq!(receive(&url, &first, SECRET).await, 404);
    assert_eq!(calls.lock().unwrap().len(), 143);
    assert!(!in_db(&k, SECRET));
    k.shutdown().await;
}
