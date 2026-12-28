//! Synthetic Linq V3 events and a loopback provider. No Linq SDK or account.
mod common;
use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use chausar_kernel::{Code, Ms, testkit};
use common::*;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use std::sync::{Arc, Mutex};

const LINE: &str = "+15550001111";
const PEER: &str = "+15550002222";
const SIGNING: &[u8] = b"synthetic-webhook-only";

fn values() -> Value {
    json!({"line":LINE,"agent_id":"helper","base_url":"https://api.linqapp.com/v3",
        "api_key":"fixture-only","signing_secret":format!("whsec_{}",STANDARD.encode(SIGNING))})
}

fn incoming(id: &str, now: Ms) -> Value {
    json!({"event_type":"message.received","data":{
        "id":id,"direction":"inbound","service":"iMessage",
        "sent_at":chrono::DateTime::from_timestamp_millis(now-1000).unwrap().to_rfc3339(),
        "chat":{"id":"chat-1","is_group":false,"owner_handle":{"handle":LINE,"is_me":true}},
        "sender_handle":{"handle":"+1 (555) 000-2222","is_me":false},
        "parts":[{"type":"text","value":"Hello"},{"type":"attachment","url":"https://invalid.example/ignore"}]
    }})
}

async fn webhook(url: &str, v: &Value, now: Ms, tamper: bool) -> StatusCode {
    let seconds = now / 1000;
    let mut body = v.to_string();
    let mut mac = Hmac::<Sha256>::new_from_slice(SIGNING).unwrap();
    mac.update(format!("hook_1.{seconds}.{body}").as_bytes());
    let sig = STANDARD.encode(mac.finalize().into_bytes());
    if tamper {
        body.push(' ');
    }
    reqwest::Client::new()
        .post(url)
        .header("webhook-id", "hook_1")
        .header("webhook-timestamp", seconds.to_string())
        .header("webhook-signature", format!("v1,{sig}"))
        .body(body)
        .send()
        .await
        .unwrap()
        .status()
}

#[tokio::test(flavor = "multi_thread")]
async fn signed_direct_text_one_agent_owner_reply_and_delivery() {
    let calls = Arc::new(Mutex::new(Vec::<Value>::new()));
    let log = calls.clone();
    let roster = Arc::new(Mutex::new(json!({"id":"chat-1","is_group":false,"handles":[
        {"is_me":true,"handle":LINE},{"is_me":false,"handle":PEER}
    ]})));
    let chat = roster.clone();
    let provider = serve(
        Router::new()
            .route(
                "/v3/chats/chat-1",
                get(move |headers: HeaderMap| {
                    let chat = chat.clone();
                    async move {
                        assert_eq!(headers["authorization"], "Bearer fixture-only");
                        Json(chat.lock().unwrap().clone())
                    }
                }),
            )
            .route(
                "/v3/chats/chat-1/messages",
                post(move |headers: HeaderMap, Json(body): Json<Value>| {
                    let log = log.clone();
                    async move {
                        assert_eq!(headers["authorization"], "Bearer fixture-only");
                        log.lock().unwrap().push(body.clone());
                        if body["message"]["parts"][0]["value"] == "Unknown" {
                            return Json(json!({}));
                        }
                        Json(json!({"chat_id":"chat-1","message":{"id":"out-1","service":"RCS"}}))
                    }
                }),
            ),
    )
    .await;
    let k = kernel(Some(Outreach::default())).await;
    hub(&k).set_base("linq", &provider);
    let c = testkit::owner(&k);
    let ws = c.workspace().unwrap();
    c.write(|tx|{
        tx.execute("CREATE TABLE agents(id TEXT PRIMARY KEY, workspace_id TEXT, state TEXT, hidden INTEGER)",[])?;
        tx.execute("INSERT INTO agents VALUES('helper',?1,'active',0),('other','elsewhere','active',0),('hidden',?1,'active',1)",[ws])?;
        Ok(())
    }).unwrap();
    let agent = testkit::agent(&k, "helper");
    assert_eq!(chausar_kernel::address::consent_channel("linq"), "sms");
    assert!(agent.call("connections.start", json!({"connector":"linq"})).await.is_err());
    let start = c.call("connections.start", json!({"connector":"linq"})).await.unwrap();
    let id = start["connection_id"].as_str().unwrap();
    let finish = |v: Value| c.call("connections.finish", json!({"connection_id":id,"values":v}));
    for (field, value) in [
        ("line", "15550001111"),
        ("agent_id", "other"),
        ("agent_id", "hidden"),
        ("signing_secret", "not-base64"),
        ("base_url", "https://api.linqapp.com.invalid/v3"),
        ("base_url", "http://api.linqapp.com/v3"),
    ] {
        let mut bad = values();
        bad[field] = json!(value);
        assert!(finish(bad).await.is_err());
    }
    let done = finish(values()).await.unwrap();
    assert_eq!(done["connection"]["account"]["id"], LINE);
    assert!(!done.to_string().contains("fixture-only"));
    assert!(!done.to_string().contains("whsec_"));
    assert!(c.call("connections.settings", json!({"id":id,"config":{"line":PEER}})).await.is_err());
    let hooks = serve(chausar_server::Routes::routes(&chausar_connect::wire::Hooks, &k)).await;
    let url = format!("{hooks}/hooks/connect/linq/{id}");
    let now = k.now();
    let first = incoming("msg-1", now);
    assert_eq!(webhook(&url, &first, now, true).await, 403);
    assert_eq!(webhook(&url, &first, now - 301000, false).await, 403);
    for (path, v) in [
        ("/data/chat/owner_handle/handle", json!(PEER)),
        ("/data/direction", json!("outbound")),
        ("/data/sender_handle/is_me", json!(true)),
        ("/data/chat/is_group", json!(true)),
        ("/data/chat/id", json!("../wrong")),
    ] {
        let mut bad = first.clone();
        *bad.pointer_mut(path).unwrap() = v;
        assert_eq!(webhook(&url, &bad, now, false).await, 200);
    }
    let threads = || c.call("inbox.threads", json!({"channel":"linq"}));
    assert_eq!(threads().await.unwrap(), json!([]));
    for _ in 0..2 {
        assert_eq!(webhook(&url, &first, now, false).await, 200);
    }
    let thread = threads().await.unwrap()[0]["id"].clone();
    let view = || c.call("inbox.thread", json!({"id":thread}));
    let first_view = view().await.unwrap();
    assert_eq!(first_view["messages"].as_array().unwrap().len(), 1);
    assert_eq!(first_view["thread"]["assigned_agent"], "helper");
    assert_eq!(first_view["reply_to"], PEER);
    assert!(agent.call("inbox.thread", json!({"id":thread})).await.is_err());
    assert!(c.call("inbox.assign", json!({"thread_id":thread,"agent_id":null})).await.is_err());
    let reply = |view: &Value, key: &str, text: &str| {
        json!({"thread_id":thread,"route":view["route"],
        "reply_revision":view["reply_revision"],"text":text,"key":key})
    };
    let draft = reply(&first_view, "first", "Hi");
    assert!(agent.call("inbox.send", draft.clone()).await.is_err());
    let remote = c.clone().with_remote_origin(true);
    assert!(remote.call("connections.repair", json!({"id":id})).await.is_err());
    assert!(remote.call("inbox.send", draft.clone()).await.is_err());
    assert!(c.call("inbox.send", json!({"thread_id":thread,"key":"unreviewed","text":"Hi"})).await.is_err());
    let mut wrong = draft.clone();
    wrong["to"] = json!("+15550003333");
    assert!(c.call("inbox.send", wrong).await.is_err());
    assert!(c.call("linq.send", draft.clone()).await.is_err());
    assert!(c.call("inbox.send", reply(&first_view, "blocked", "blocked")).await.is_err());
    assert_eq!(webhook(&url, &incoming("msg-2", now), now, false).await, 200);
    assert!(c.call("inbox.send", draft).await.is_err());
    let reply_now = reply(&view().await.unwrap(), "second", "Hi");
    roster.lock().unwrap()["is_group"] = json!(true);
    assert!(c.call("inbox.send", reply_now.clone()).await.is_err());
    assert!(calls.lock().unwrap().is_empty());
    roster.lock().unwrap()["is_group"] = json!(false);
    let sent = c.call("inbox.send", reply_now.clone()).await.unwrap();
    assert_eq!(sent["state"], "sent");
    assert_eq!(sent, c.call("inbox.send", reply_now).await.unwrap());
    assert_eq!(
        *calls.lock().unwrap(),
        vec![
            json!({"message":{"idempotency_key":sent["message"]["id"],"parts":[{"type":"text","value":"Hi"}]}})
        ]
    );
    let status =
        |line: &str| json!({"event_type":"message.read","data":{"id":"out-1","recipient_phone":line}});
    let state = |v: Value| {
        v["messages"].as_array().unwrap().iter().find(|m| m["external_id"] == "out-1").unwrap()["delivery"]
            .clone()
    };
    assert_eq!(webhook(&url, &status(PEER), now, false).await, 200);
    assert_eq!(state(view().await.unwrap()), "sent");
    assert_eq!(webhook(&url, &status(LINE), now, false).await, 200);
    assert_eq!(state(view().await.unwrap()), "read");
    assert_eq!(webhook(&url, &incoming("msg-3", now), now, false).await, 200);
    let next = view().await.unwrap();
    let unknown = reply(&next, "third", "Unknown");
    assert_eq!(c.call("inbox.send", unknown.clone()).await.unwrap_err().code, Code::Uncertain);
    assert!(c.call("inbox.send", unknown).await.is_err());
    assert!(c.call("inbox.send", reply(&view().await.unwrap(), "fourth", "Unknown")).await.is_err());
    assert_eq!(calls.lock().unwrap().len(), 2);
    c.call("connections.repair", json!({"id":id})).await.unwrap();
    let mut other = values();
    other["line"] = json!("+15550003333");
    assert!(finish(other).await.is_err());
    assert_eq!(webhook(&url, &first, now, false).await, 404);
    finish(values()).await.unwrap();
    assert_ne!(view().await.unwrap()["route"], next["route"]);
    c.write(|tx| {
        tx.execute("UPDATE agents SET state='archived' WHERE id='helper'", [])?;
        Ok(())
    })
    .unwrap();
    assert_eq!(webhook(&url, &first, now, false).await, 404);
    c.call("connections.remove", json!({"id":id})).await.unwrap();
    assert_eq!(webhook(&url, &first, now, false).await, 404);
    assert!(k.vault().get(&format!("connection:{id}:api_key")).unwrap().is_none());
}
