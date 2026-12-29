//! The same promises through the real inbox and a real connector, against a local stand-in for the
//! service. Nothing leaves this machine.

use axum::extract::{Path, State};
use axum::routing::post;
use chausar_kernel::testkit::{self, START};
use chausar_kernel::{Ctx, DAY, Kernel, MINUTE, Module};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
struct Bot {
    sent: Mutex<Vec<Value>>,
    updates: Mutex<Vec<Value>>,
    /// Take the message and never answer properly.
    broken: Mutex<bool>,
}
async fn method(
    State(b): State<Arc<Bot>>,
    Path((_, m)): Path<(String, String)>,
    body: axum::Json<Value>,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let ok = |v: Value| axum::Json(json!({ "ok": true, "result": v })).into_response();
    match m.as_str() {
        "getMe" => ok(json!({ "id": 1, "is_bot": true, "first_name": "desk", "username": "desk_bot" })),
        "getUpdates" => {
            let from = body["offset"].as_i64().unwrap_or(0);
            ok(json!(
                b.updates
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|u| u["update_id"].as_i64().unwrap() >= from)
                    .collect::<Vec<_>>()
            ))
        }
        "sendMessage" => {
            b.sent.lock().unwrap().push(body.0);
            if *b.broken.lock().unwrap() {
                return (axum::http::StatusCode::BAD_GATEWAY, "upstream went away").into_response();
            }
            ok(json!({ "message_id": 900 + b.sent.lock().unwrap().len(), "chat": { "id": 777 }, "date": 1 }))
        }
        _ => ok(json!(true)),
    }
}

struct Desk {
    k: Kernel,
    owner: Ctx,
    bot: Arc<Bot>,
    connection: String,
}
async fn desk() -> Desk {
    let bot = Arc::new(Bot::default());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let app = axum::Router::new().route("/{bot}/{method}", post(method)).with_state(bot.clone());
    tokio::spawn(async move { axum::serve(l, app).await.ok() });
    let all: Vec<Box<dyn Module>> = vec![
        Box::new(chausar_business::Business),
        Box::new(chausar_connect::Connect::default()),
        Box::new(chausar_outreach::Outreach),
    ];
    let k = testkit::kernel(all).await;
    let owner = testkit::owner(&k);
    let config = json!({ "base_url": url, "long_poll_seconds": 0, "poll_seconds": 5 });
    let step =
        owner.call("connections.start", json!({ "connector": "telegram", "config": config })).await.unwrap();
    let connection = step["connection_id"].as_str().unwrap().to_string();
    let done = owner
        .call(
            "connections.finish",
            json!({ "connection_id": connection, "values": { "token": "111:invented" } }),
        )
        .await
        .unwrap();
    assert_eq!(done["connection"]["state"], "ready", "{done}");
    Desk { k, owner, bot, connection }
}
impl Desk {
    async fn ok(&self, op: &str, i: Value) -> Value {
        self.owner.call(op, i).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
    }
    async fn until(&self, id: &str, what: &str, f: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..80 {
            let v = self.ok("outreach.get", json!({ "id": id })).await;
            if f(&v) {
                return v;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        panic!("timed out waiting for {what}: {:#}", self.ok("outreach.get", json!({ "id": id })).await);
    }
    async fn start(&self) -> String {
        let customer = self
            .ok("objects.create", json!({ "type": "customer", "fields": { "name": "Asha Rao" } }))
            .await["id"]
            .clone();
        let customer = json!({ "type": "customer", "id": customer });
        let s = self
            .ok(
                "outreach.start",
                json!({
                    "recipient": { "name": "Asha", "address": "777", "channel": "telegram" }, "from": { "connection_id": self.connection },
                    "purpose": "service", "about": customer, "basis": customer,
                    "steps": [{ "text": "Your chair is ready to collect." }, { "after_days": 2, "text": "Your chair is still here." }]
                }),
            )
            .await;
        s["id"].as_str().unwrap().to_string()
    }
    async fn approve(&self, id: &str, n: usize) {
        let s = self.ok("outreach.get", json!({ "id": id })).await;
        self.ok(
            "outreach.approve",
            json!({ "id": id, "step": n.to_string(), "fingerprint": s["steps"][n - 1]["fingerprint"] }),
        )
        .await;
    }
    fn writes(&self, n: i64, text: &str) {
        self.bot.updates.lock().unwrap().push(json!({ "update_id": n, "message": { "message_id": n, "date": self.k.now() / 1000, "text": text, "chat": { "id": 777, "type": "private" }, "from": { "id": 777, "first_name": "Asha" } } }));
    }
    fn sent(&self) -> usize {
        self.bot.sent.lock().unwrap().len()
    }
}

/// They agreed to messages on this channel, in words we keep.
async fn agreed(d: &Desk) {
    d.ok("consent.record", json!({ "address": "777", "channel": "telegram", "purpose": "service", "granted": true, "evidence": { "source": "shop form", "text": "Tell me on Telegram when it is ready.", "given_by": "person" } })).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn approved_sent_once_and_ended_by_a_stop() {
    let d = desk().await;
    agreed(&d).await;
    let id = d.start().await;
    d.approve(&id, 1).await;
    d.k.clock().advance(11 * MINUTE);
    let s = d.until(&id, "the first message", |v| v["steps"][0]["state"] == "sent").await;
    assert_eq!(d.bot.sent.lock().unwrap()[0]["text"], "Your chair is ready to collect.");
    assert!(s["thread_id"].is_string() && s["steps"][0]["receipt_id"].is_string(), "{s:#}");
    d.approve(&id, 2).await;
    d.writes(1, "stop");
    d.k.clock().advance(10_000);
    let s = d.until(&id, "the stop", |v| v["state"] == "stopped").await;
    assert_eq!(s["ended_by"], "stop");
    d.k.clock().advance(9 * DAY);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(d.sent(), 1);
    // The inbox and outreach both noticed. It is on record once, and nothing gets past it.
    let h = d.ok("consent.history", json!({ "address": "777", "channel": "telegram" })).await;
    assert_eq!(h.as_array().unwrap().iter().filter(|r| r["granted"] == false).count(), 1, "{h:#}");
    let e = d
        .owner
        .call(
            "inbox.send",
            json!({ "to": "777", "channel": "telegram", "text": "One more thing", "key": "x1" }),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, chausar_kernel::Code::Denied, "{e:?}");
    assert_eq!(d.sent(), 1);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_ends_it_and_a_lost_one_is_never_repeated() {
    let d = desk().await;
    agreed(&d).await;
    let id = d.start().await;
    d.approve(&id, 1).await;
    *d.bot.broken.lock().unwrap() = true;
    d.k.clock().advance(11 * MINUTE);
    let s = d.until(&id, "a question", |v| v["state"] == "attention").await;
    assert_eq!(s["steps"][0]["state"], "uncertain", "{s:#}");
    *d.bot.broken.lock().unwrap() = false;
    d.k.clock().advance(5 * DAY);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(d.sent(), 1);
    d.ok("outreach.settle", json!({ "id": id, "step": "1", "sent": true })).await;
    d.writes(2, "Thanks, I will come on Friday.");
    d.k.clock().advance(10_000);
    let s = d.until(&id, "the answer", |v| v["state"] == "replied").await;
    assert_eq!(s["steps"][1]["state"], "cancelled");
    assert!(d.k.now() > START);
    d.k.shutdown().await;
}

/// With the real connect: the owner says the account is Meera Textiles', `from` names whose, and the
/// message goes from it only for them. Another client's record is refused before anything is written.
#[tokio::test(flavor = "multi_thread")]
async fn whose_account_is_resolved_with_the_real_connect() {
    let d = desk().await;
    agreed(&d).await;
    let mk = |kind: &str, fields: Value| {
        let (d, kind) = (&d, kind.to_string());
        async move {
            d.ok("objects.create", json!({ "type": kind, "fields": fields })).await["id"]
                .as_str()
                .unwrap()
                .to_string()
        }
    };
    let meera = mk("organisation", json!({ "name": "Meera Textiles" })).await;
    let oak = mk("organisation", json!({ "name": "Oak Joinery" })).await;
    let asha = mk("person", json!({ "name": "Asha Rao", "organisation": meera })).await;
    d.ok("connections.belongs", json!({ "id": d.connection, "to": { "type": "organisation", "id": meera } }))
        .await;
    let plan = |client: &str| {
        json!({
            "recipient": { "name": "Asha", "address": "777", "channel": "telegram" },
            "from": { "whose": { "type": "organisation", "id": client } },
            "purpose": "service", "about": { "type": "person", "id": asha }, "basis": { "type": "person", "id": asha },
            "steps": [{ "text": "Your chair is ready to collect." }]
        })
    };
    let e = d.owner.call("outreach.start", plan(&oak)).await.unwrap_err();
    assert!(e.message.contains("no mailbox connected yet") || e.message.contains("Oak Joinery"), "{e:?}");
    let s = d.ok("outreach.start", plan(&meera)).await;
    assert_eq!(s["from"]["connection_id"], d.connection.as_str(), "{s:#}");
    assert!(s["sender"].as_str().unwrap().ends_with("Meera Textiles's mailbox"), "{s:#}");
    let id = s["id"].as_str().unwrap().to_string();
    d.approve(&id, 1).await;
    d.k.clock().advance(30 * MINUTE);
    d.until(&id, "it to go", |v| v["steps"][0]["state"] == "sent").await;
    assert_eq!(d.sent(), 1);
}

fn blocks(v: &Value) -> Vec<String> {
    v["blocks"].as_array().unwrap().iter().map(|b| b["code"].as_str().unwrap().to_string()).collect()
}

/// A conversation that is already in a client's mailbox is answered from it, with no record named. A new
/// conversation, and anybody who is not in the old one, still has to be about the client.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_in_a_clients_conversation_goes_from_it_and_nothing_new_does() {
    let d = desk().await;
    agreed(&d).await;
    let meera = d
        .ok("objects.create", json!({ "type": "organisation", "fields": { "name": "Meera Textiles" } }))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    d.ok("connections.belongs", json!({ "id": d.connection, "to": { "type": "organisation", "id": meera } }))
        .await;
    // Asha writes to Meera Textiles' bot, so the conversation is in their mailbox.
    d.writes(1, "Hello, is my chair ready?");
    d.k.clock().advance(10_000);
    let mut thread = Value::Null;
    for _ in 0..60 {
        let t = d.ok("inbox.threads", json!({})).await;
        if let Some(x) = t.as_array().and_then(|a| a.first()) {
            thread = x["id"].clone();
            break;
        }
        // A poll started before Asha wrote can finish after the first clock advance.
        // Let the next scheduled five-second poll run on the fixture clock.
        d.k.clock().advance(5_000);
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let thread = thread.as_str().expect("the conversation arrived").to_string();
    // The answer: no about, and it goes.
    d.ok(
        "inbox.send",
        json!({ "thread_id": thread, "text": "Yes, it is ready to collect.", "key": "answer-1" }),
    )
    .await;
    assert_eq!(d.sent(), 1);
    let pre = |to: &str, thread: &str| json!({ "channel": "telegram", "to": to, "text": "Hello", "purpose": "service", "reply_to_thread": thread, "from": { "connection_id": d.connection } });
    // Asked directly, the same answer: the checks do not name the client's mailbox as a problem.
    let v = d.ok("outreach.preflight", pre("777", &thread)).await;
    assert!(!blocks(&v).contains(&"sender_client".to_string()), "{v:#}");
    // Somebody new, said to be a reply in that conversation, as an agent would try it.
    let agent = testkit::agent(&d.k, "agt_1");
    let v = agent.call("outreach.preflight", pre("999", &thread)).await.unwrap();
    assert!(blocks(&v).contains(&"sender_client".to_string()), "{v:#}");
    // A conversation that is not there, and one that has not started: both need to be about the client.
    let v = d.ok("outreach.preflight", pre("777", "thr_nobody")).await;
    assert!(blocks(&v).contains(&"sender_client".to_string()), "{v:#}");
    let mut no_thread = pre("777", &thread);
    no_thread.as_object_mut().unwrap().remove("reply_to_thread");
    let v = d.ok("outreach.preflight", no_thread).await;
    assert!(blocks(&v).contains(&"sender_client".to_string()), "{v:#}");
    // A new message through the inbox is still refused without a record.
    let e = d.owner.call("inbox.send", json!({ "to": "999", "channel": "telegram", "from": { "connection_id": d.connection }, "text": "Hello", "key": "new-1" })).await.unwrap_err();
    assert!(e.message.contains("Meera") || e.message.contains("about"), "{e:?}");
    assert_eq!(d.sent(), 1);
    d.k.shutdown().await;
}
