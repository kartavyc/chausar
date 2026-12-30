//! One owner, two accounts on the same channel, one customer writing to both: every message
//! leaves from the account its conversation belongs to, and never from another.

mod common;

use axum::extract::{Path, State};
use axum::routing::post;
use chausar_kernel::{Code, testkit};
use common::*;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Bots {
    sent: Mutex<Vec<(String, Value)>>,
    updates: Mutex<Vec<(String, Value)>>,
}

const A: &str = "111:client-a";
const B: &str = "222:client-b";
const RENAMED: &str = "111:rotated";

async fn method(
    State(b): State<Arc<Bots>>,
    Path((bot, m)): Path<(String, String)>,
    body: axum::Json<Value>,
) -> axum::Json<Value> {
    let token = bot.trim_start_matches("bot").to_string();
    let ok = |v: Value| axum::Json(json!({ "ok": true, "result": v }));
    match m.as_str() {
        "getMe" => {
            let (id, name) = match token.as_str() {
                A => (1, "client_a_bot"),
                RENAMED => (1, "renamed_bot"),
                _ => (2, "client_b_bot"),
            };
            ok(json!({ "id": id, "is_bot": true, "first_name": name, "username": name }))
        }
        "getUpdates" => {
            let all = b.updates.lock().unwrap().clone();
            let off = body["offset"].as_i64().unwrap_or(0);
            ok(Value::Array(
                all.into_iter()
                    .filter(|(t, u)| *t == token && u["update_id"].as_i64().unwrap() >= off)
                    .map(|(_, u)| u)
                    .collect(),
            ))
        }
        "sendMessage" => {
            b.sent.lock().unwrap().push((token, body.0.clone()));
            let chat = body["chat_id"].as_str().unwrap().parse::<i64>().unwrap();
            ok(json!({ "message_id": 900 + b.sent.lock().unwrap().len(), "chat": { "id": chat }, "date": 1 }))
        }
        _ => axum::Json(json!({ "ok": false, "error_code": 404, "description": "Not Found" })),
    }
}

fn update(id: i64, text: &str) -> Value {
    json!({ "update_id": id, "message": { "message_id": id, "date": 1_767_587_000, "text": text, "chat": { "id": 777, "type": "private" }, "from": { "id": 777, "first_name": "Asha" } } })
}

#[tokio::test(flavor = "multi_thread")]
async fn each_conversation_leaves_from_its_own_account() {
    let bots = Arc::new(Bots::default());
    let url =
        serve(axum::Router::new().route("/{bot}/{method}", post(method)).with_state(bots.clone())).await;
    let out = Outreach::default();
    let k = kernel(Some(out.clone())).await;
    let ctx = testkit::owner(&k);
    let cfg = json!({ "base_url": url, "long_poll_seconds": 0, "poll_seconds": 5 });
    let a = connect(&ctx, "telegram", json!({ "token": A }), cfg.clone()).await;
    let b = connect(&ctx, "telegram", json!({ "token": B }), cfg).await;

    let redirected = ctx
        .call(
            "telegram.send",
            json!({
                "connection_id":a, "to":"777", "thread":"555", "text":"No rerouting"
            }),
        )
        .await
        .unwrap_err();
    assert_eq!(redirected.code, Code::InvalidInput);
    assert!(bots.sent.lock().unwrap().is_empty());

    // The same person writes to both businesses' bots.
    bots.updates
        .lock()
        .unwrap()
        .extend([(A.to_string(), update(1, "Hello A")), (B.to_string(), update(1, "Hello B"))]);
    let mut threads = vec![];
    for _ in 0..40 {
        k.clock().advance(6_000);
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        threads = ctx.call("inbox.threads", json!({})).await.unwrap().as_array().cloned().unwrap();
        if threads.len() == 2 {
            break;
        }
    }
    assert_eq!(threads.len(), 2, "same chat on two accounts is two threads: {threads:?}");
    let on = |conn: &str| {
        threads.iter().find(|t| t["connection_id"] == conn).unwrap()["id"].as_str().unwrap().to_string()
    };
    let (ta, tb) = (on(&a), on(&b));

    // A reply leaves from the thread's account.
    ctx.call("inbox.send", json!({ "thread_id": tb, "text": "Hi from B", "key": "rb" })).await.unwrap();
    assert_eq!(bots.sent.lock().unwrap().last().unwrap().0, B);
    assert_eq!(out.named("outreach.preflight").last().unwrap()["from"]["connection_id"], b);
    // Naming the other account on a reply is refused before anything leaves.
    let e = ctx
        .call(
            "inbox.send",
            json!({ "thread_id": tb, "from": { "connection_id": a }, "text": "x", "key": "rx" }),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::InvalidInput, "{e:?}");

    // A new message with two possible accounts must say which.
    let e = ctx
        .call("inbox.send", json!({ "to": "777", "channel": "telegram", "text": "Offer", "key": "n1" }))
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::InvalidInput, "{e:?}");
    assert_eq!(e.data.unwrap()["choices"].as_array().unwrap().len(), 2);
    let r = ctx.call("inbox.send", json!({ "to": "777", "channel": "telegram", "from": { "connection_id": a }, "text": "Offer", "key": "n2" })).await.unwrap();
    assert_eq!(r["message"]["thread_id"], ta, "joins A's own conversation with that chat");
    assert_eq!(bots.sent.lock().unwrap().last().unwrap().0, A);
    let sent = bots.sent.lock().unwrap().len();

    // B is disconnected: its conversation fails for B and nothing goes out from A.
    ctx.call("connections.remove", json!({ "id": b })).await.unwrap();
    let e = ctx
        .call("inbox.send", json!({ "thread_id": tb, "text": "Still there?", "key": "rb2" }))
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::AuthRequired, "{e:?}");
    assert_eq!(e.data.unwrap()["connection_id"], b);
    assert_eq!(bots.sent.lock().unwrap().len(), sent);
    // With one account left, a new message may go without naming it.
    ctx.call("inbox.send", json!({ "to": "555", "channel": "telegram", "text": "Hello", "key": "n3" }))
        .await
        .unwrap();
    assert_eq!(bots.sent.lock().unwrap().last().unwrap().0, A);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_repair_cannot_change_the_identity_behind_an_existing_account() {
    let bots = Arc::new(Bots::default());
    let url =
        serve(axum::Router::new().route("/{bot}/{method}", post(method)).with_state(bots.clone())).await;
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let cfg = json!({"base_url":url,"long_poll_seconds":0,"poll_seconds":5});
    let id = connect(&ctx, "telegram", json!({"token":A}), cfg.clone()).await;
    ctx.call("connections.repair", json!({"id":id})).await.unwrap();
    let wrong =
        ctx.call("connections.finish", json!({"connection_id":id,"values":{"token":B}})).await.unwrap_err();
    assert_eq!(wrong.code, Code::AuthRequired);
    assert!(!wrong.message.contains(B));
    let original = ctx.call("connections.get", json!({"id":id})).await.unwrap();
    assert_eq!(original["state"], "expired");
    assert_eq!(original["account"]["id"], "1");
    assert!(k.vault().get(&format!("connection:{id}:token")).unwrap().is_none());
    let separate = connect(&ctx, "telegram", json!({"token":B}), cfg).await;
    assert_ne!(id, separate);
    ctx.call("connections.repair", json!({"id":id})).await.unwrap();
    let again =
        ctx.call("connections.finish", json!({"connection_id":id,"values":{"token":RENAMED}})).await.unwrap();
    assert_eq!(again["connection"]["state"], "ready");
    assert_eq!(again["connection"]["account"]["id"], "1");
    assert_eq!(again["connection"]["account"]["handle"], "@renamed_bot");
    assert!(bots.sent.lock().unwrap().is_empty());
    k.shutdown().await;
}
