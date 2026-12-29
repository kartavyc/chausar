//! A reply from a linked WhatsApp number through the real inbox, connector and outreach checks,
//! against a local stand-in for the bridge, including stops that arrive after the owner reviews.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chausar_kernel::{Actor, Code, Ctx, Kernel, Module, SECOND, testkit};
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::Notify;

const PHONE: &str = "12025550101@c.us";
const CHAT: &str = "12025550102@c.us";
const THEM: &str = "+12025550102";
const PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII=";

#[derive(Default)]
struct Bridge {
    status: Mutex<&'static str>,
    messages: Mutex<Vec<Value>>,
    /// Identity checks since a send began. Nothing is counted before that.
    checks: Mutex<Option<u32>>,
    entered: Notify,
    resume: Notify,
    pause_history: AtomicBool,
    fail_history: AtomicBool,
    posts: Mutex<Vec<Value>>,
}

async fn create(Json(input): Json<Value>) -> Json<Value> {
    Json(json!({ "name": input["name"], "status": "STARTING" }))
}

async fn status(State(b): State<Arc<Bridge>>, Path(name): Path<String>) -> Json<Value> {
    // The first check comes before anything is written down; the second is just before the request.
    let second = b.checks.lock().unwrap().as_mut().is_some_and(|n| {
        *n += 1;
        *n == 2
    });
    if second {
        b.entered.notify_one();
        b.resume.notified().await;
    }
    let state = *b.status.lock().unwrap();
    let me = (state == "WORKING").then(|| json!({ "id": PHONE }));
    Json(json!({
        "name": name, "status": state, "engine": { "engine": "GOWS" },
        "config": { "ignore": { "groups": true } }, "me": me,
    }))
}

async fn qr() -> Json<Value> {
    Json(json!({ "mimetype": "image/png", "data": PNG }))
}

async fn messages(State(b): State<Arc<Bridge>>, Path((_name, chat)): Path<(String, String)>) -> Response {
    assert_eq!(chat, CHAT);
    if b.pause_history.swap(false, Ordering::SeqCst) {
        b.entered.notify_one();
        b.resume.notified().await;
    }
    if b.fail_history.load(Ordering::SeqCst) {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    Json(json!(*b.messages.lock().unwrap())).into_response()
}

async fn send_text(State(b): State<Arc<Bridge>>, Json(input): Json<Value>) -> Json<Value> {
    b.posts.lock().unwrap().push(input.clone());
    Json(json!({
        "id": format!("true_{CHAT}_sent"), "fromMe": true, "from": PHONE, "to": CHAT,
        "body": input["text"], "hasMedia": false,
    }))
}

struct Desk {
    k: Kernel,
    owner: Ctx,
    bridge: Arc<Bridge>,
    connection: String,
    thread: Value,
    review: Value,
}

fn modules() -> Vec<Box<dyn Module>> {
    vec![
        Box::new(chausar_business::Business),
        Box::new(chausar_connect::Connect::default()),
        Box::new(chausar_outreach::Outreach),
    ]
}

/// A linked number, one message from them, and a reply the owner has reviewed.
async fn desk() -> Desk {
    let bridge = Arc::new(Bridge::default());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port().to_string();
    let app = Router::new()
        .route("/api/sessions", post(create))
        .route("/api/sessions/{name}", get(status).delete(|| async { StatusCode::NO_CONTENT }))
        .route("/api/sendText", post(send_text))
        .route("/api/{name}/auth/qr", get(qr))
        .route("/api/{name}/chats/{chat}/messages", get(messages))
        .with_state(bridge.clone());
    tokio::spawn(async move { axum::serve(l, app).await.ok() });
    let k = testkit::kernel(modules()).await;
    let owner = testkit::owner(&k);
    let form = owner.call("connections.start", json!({ "connector": "whatsapp_device" })).await.unwrap();
    let id = form["connection_id"].as_str().unwrap().to_string();
    let values = json!({ "api_key": "fictional-bridge-only", "port": port });
    owner.call("connections.finish", json!({ "connection_id": id, "values": values })).await.unwrap();
    *bridge.status.lock().unwrap() = "SCAN_QR_CODE";
    owner.call("connections.whatsapp_pair", json!({ "id": id })).await.unwrap();
    *bridge.status.lock().unwrap() = "WORKING";
    let linked = owner.call("connections.whatsapp_pair", json!({ "id": id })).await.unwrap();
    assert_eq!(linked["state"], "linked", "{linked}");
    // Let the first health check finish, so it is not counted as one of the send's.
    testkit::eventually("the next health check scheduled", || {
        k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM jobs WHERE dedupe=? AND state='queued' AND run_at>?)",
                    chausar_kernel::rusqlite::params![format!("poll:{id}"), testkit::START],
                    |r| r.get::<_, bool>(0),
                )?)
            })
            .unwrap()
    })
    .await;
    k.clock().advance(10 * SECOND);
    *bridge.messages.lock().unwrap() = vec![json!({
        "id": "first", "fromMe": false, "from": CHAT, "to": PHONE, "hasMedia": false,
        "timestamp": k.now() / SECOND - 1, "body": "When can I collect my order?",
    })];
    let added = owner.call("connections.whatsapp_import", json!({ "id": id, "chat": CHAT })).await.unwrap();
    assert_eq!(added["added"], 1, "{added}");
    testkit::eventually("outreach heard them", || {
        k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM outreach_replies WHERE match_key=? AND kind='reply')",
                    [THEM],
                    |r| r.get::<_, bool>(0),
                )?)
            })
            .unwrap()
    })
    .await;
    let threads = owner.call("inbox.threads", json!({ "connection_id": id })).await.unwrap();
    let thread = json!({ "id": threads[0]["id"] });
    let view = owner.call("inbox.thread", thread.clone()).await.unwrap();
    let input = json!({
        "thread_id": thread["id"], "reply_revision": view["reply_revision"], "text": "This afternoon.",
    });
    let review = owner.call("inbox.whatsapp_review", input).await.unwrap();
    Desk { k, owner, bridge, connection: id, thread, review }
}

impl Desk {
    /// Send the reviewed reply, and do `meanwhile` while the bridge is answering the last check.
    async fn send_while(&self, meanwhile: impl Future<Output = ()>) -> chausar_kernel::Result<Value> {
        *self.bridge.checks.lock().unwrap() = Some(0);
        self.send_while_waiting(meanwhile).await
    }

    async fn send_while_waiting(&self, meanwhile: impl Future<Output = ()>) -> chausar_kernel::Result<Value> {
        let send = self.owner.call("inbox.whatsapp_reply", self.review.clone());
        tokio::pin!(send);
        tokio::select! {
            r = &mut send => panic!("finished before the last identity check: {r:?}"),
            () = self.bridge.entered.notified() => {}
        }
        meanwhile.await;
        self.bridge.resume.notify_one();
        send.await
    }

    async fn restart(&self) -> Kernel {
        let home = testkit::power_cut(&self.k).home(&self.k).await;
        let k = testkit::open(home, chausar_kernel::Clock::manual(self.k.now()), modules());
        k.start().await.unwrap();
        k
    }

    /// Nothing reached the bridge, both records say so, and neither repeats the owner's note.
    async fn assert_held(&self, result: chausar_kernel::Result<Value>) {
        let e = result.unwrap_err();
        assert_eq!(e.code, Code::Denied, "{e:?}");
        assert!(self.bridge.posts.lock().unwrap().is_empty());
        let view = self.owner.call("inbox.thread", self.thread.clone()).await.unwrap();
        assert!(
            view["messages"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| { m["delivery"] == "failed" && m["text"] == self.review["text"] }),
            "{view}"
        );
        let receipts = self.owner.call("receipts.list", json!({})).await.unwrap();
        let receipt = receipts.as_array().unwrap().iter().find(|r| r["tool"] == "inbox.whatsapp_reply");
        assert_eq!(receipt.unwrap()["state"], "failed", "{receipts}");
        for seen in [format!("{e:?}"), receipts.to_string(), view.to_string()] {
            assert!(!seen.contains("private note"), "{seen}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_number_listed_while_the_bridge_answers_is_not_sent_to() {
    let d = desk().await;
    let result = d
        .send_while(async {
            let stop = json!({ "value": THEM, "reason": "A private note about them" });
            d.owner.call("suppression.add", stop).await.unwrap();
        })
        .await;
    d.assert_held(result).await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn agreement_taken_back_while_the_bridge_answers_is_not_sent_to() {
    let d = desk().await;
    // Both reviews are valid before the first bridge check. The second request
    // waits for the same chat while the first loses consent at its last check.
    let input = json!({
        "thread_id": d.thread["id"], "reply_revision": d.review["reply_revision"], "text": "After lunch.",
    });
    let another = d.owner.call("inbox.whatsapp_review", input).await.unwrap();
    let first = d.send_while(async {
        let no = json!({
            "address": THEM, "channel": "whatsapp_device", "purpose": "messages", "granted": false,
            "evidence": { "source": "a phone call", "text": "A private note about them", "given_by": "person" },
        });
        d.owner.call("consent.record", no).await.unwrap();
    });
    let (result, waiting) = tokio::join!(biased; first, d.owner.call("inbox.whatsapp_reply", another));
    d.assert_held(result).await;
    assert_eq!(waiting.unwrap_err().code, Code::Denied);
    let receipts = d.owner.call("receipts.list", json!({})).await.unwrap();
    let mut replies = receipts.as_array().unwrap().iter().filter(|r| r["tool"] == "inbox.whatsapp_reply");
    assert_eq!(replies.next().unwrap()["attempts"], 1);
    assert!(replies.next().is_none());
    d.k.shutdown().await;
}

/// The list belongs to its workspace, and an ordinary reply still leaves.
#[tokio::test(flavor = "multi_thread")]
async fn another_workspaces_list_does_not_hold_this_reply() {
    let d = desk().await;
    let result = d
        .send_while(async {
            let other = d
                .owner
                .call("workspaces.create", json!({ "name": "Test studio", "kind": "business" }))
                .await
                .unwrap();
            let elsewhere = d.k.ctx(Actor::Owner, Some(other["id"].as_str().unwrap()));
            let stop = json!({ "value": THEM, "reason": "A private note about them" });
            elsewhere.call("suppression.add", stop).await.unwrap();
        })
        .await;
    let sent = result.unwrap();
    assert_eq!(sent["delivery"], "sent");
    assert_eq!(d.bridge.posts.lock().unwrap().len(), 1);
    let restarted = d.restart().await;
    let owner = testkit::owner(&restarted);
    let replay = owner.call("inbox.whatsapp_reply", d.review).await.unwrap();
    assert_eq!(replay["receipt_id"], sent["receipt_id"]);
    {
        let posts = d.bridge.posts.lock().unwrap();
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0]["chatId"], CHAT);
        assert_eq!(posts[0]["text"], "This afternoon.");
    }
    restarted.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_arriving_during_the_final_identity_check_is_not_sent_to() {
    let d = desk().await;
    let result = d
        .send_while(async {
            let mut messages = d.bridge.messages.lock().unwrap();
            let timestamp = messages[0]["timestamp"].clone();
            messages.push(json!({
                "id":"stop", "fromMe":false, "from":CHAT, "to":PHONE,
                "timestamp":timestamp, "hasMedia":false, "body":"STOP",
            }));
        })
        .await;
    d.assert_held(result).await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_edited_to_stop_during_the_final_identity_check_withdraws_consent_once() {
    let d = desk().await;
    let view = d.owner.call("inbox.thread", d.thread.clone()).await.unwrap();
    let message = &view["messages"][0];
    assert_eq!(message["text"], "When can I collect my order?");
    let id = message["id"].as_str().unwrap();
    let source = format!("inbox:{id}");

    let result = d
        .send_while(async {
            // Keep the imported message's ID and timestamp so filing sees a duplicate.
            d.bridge.messages.lock().unwrap()[0]["body"] = json!("STOP");
        })
        .await;
    d.assert_held(result).await;
    let view = d.owner.call("inbox.thread", d.thread.clone()).await.unwrap();
    assert!(view["person"]["opted_out_at"].is_number());
    let incoming: Vec<_> =
        view["messages"].as_array().unwrap().iter().filter(|m| m["direction"] == "in").collect();
    assert_eq!(incoming.len(), 1);
    assert_eq!(incoming[0]["id"], id);
    let retry = d.owner.call("inbox.whatsapp_reply", d.review.clone()).await.unwrap_err();
    assert_eq!(retry.code, Code::Denied);
    assert!(d.bridge.posts.lock().unwrap().is_empty());

    testkit::eventually("the edited stop reached the do-not-contact list", || {
        d.k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM outreach_suppressions WHERE value=? AND source=? AND removed_at IS NULL)",
                    [THEM, source.as_str()],
                    |r| r.get::<_, bool>(0),
                )?)
            })
            .unwrap()
    })
    .await;
    let history = d.owner.call("consent.history", json!({ "address": THEM })).await.unwrap();
    assert_eq!(history.as_array().unwrap().len(), 1, "{history}");
    assert_eq!(history[0]["granted"], false);
    assert_eq!(history[0]["channel"], "whatsapp_device");
    assert_eq!(history[0]["purpose"], "messages");
    assert_eq!(history[0]["evidence"]["given_by"], "person");
    assert_eq!(history[0]["evidence"]["source"], source);
    assert_eq!(history[0]["evidence"]["text"], "STOP");
    let list = d.owner.call("suppression.list", json!({ "search": THEM, "removed": true })).await.unwrap();
    assert_eq!(list["total"], 1, "{list}");
    assert_eq!(list["entries"][0]["source"], source);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unimported_stop_in_a_partial_page_holds_the_review_across_restart() {
    let d = desk().await;
    let original = d.bridge.messages.lock().unwrap()[0].clone();
    d.bridge.pause_history.store(true, Ordering::SeqCst);
    let result = d
        .send_while_waiting(async {
            // Missing fields in another row cannot erase a valid opt-out in the same second.
            d.bridge.messages.lock().unwrap().extend([
                json!({"id":"partial"}),
                json!({
                    "id":"stop", "fromMe":false, "from":CHAT, "to":PHONE, "hasMedia":false,
                    "timestamp":original["timestamp"], "body":"बंद करें।",
                }),
            ]);
        })
        .await;
    d.assert_held(result).await;
    let view = d.owner.call("inbox.thread", d.thread.clone()).await.unwrap();
    assert!(view["person"]["opted_out_at"].is_number());
    *d.bridge.messages.lock().unwrap() = vec![original];
    d.bridge.fail_history.store(true, Ordering::SeqCst);
    let restarted = d.restart().await;
    let owner = testkit::owner(&restarted);
    assert_eq!(owner.call("inbox.whatsapp_reply", d.review).await.unwrap_err().code, Code::Denied);
    assert!(d.bridge.posts.lock().unwrap().is_empty());
    restarted.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_capped_or_incomplete_reads_and_a_manual_reply_hold_the_review() {
    let d = desk().await;
    let original = d.bridge.messages.lock().unwrap()[0].clone();
    for page in [vec![], vec![original.clone(); 100], vec![original.clone(), Value::Null]] {
        *d.bridge.messages.lock().unwrap() = page;
        let err = d.owner.call("inbox.whatsapp_reply", d.review.clone()).await.unwrap_err();
        assert_eq!(err.code, Code::Unavailable, "{err:?}");
    }
    *d.bridge.messages.lock().unwrap() = vec![original.clone()];
    d.bridge.fail_history.store(true, Ordering::SeqCst);
    let err = d.owner.call("inbox.whatsapp_reply", d.review.clone()).await.unwrap_err();
    assert_eq!(err.code, Code::Unavailable, "{err:?}");
    d.bridge.fail_history.store(false, Ordering::SeqCst);
    d.bridge.messages.lock().unwrap().push(json!({
        "id":"manual", "fromMe":true, "from":PHONE, "to":CHAT, "hasMedia":false,
        "timestamp":original["timestamp"], "body":"A phone reply kept on the bridge",
    }));
    let err = d.owner.call("inbox.whatsapp_reply", d.review.clone()).await.unwrap_err();
    assert_eq!(err.code, Code::Conflict, "{err:?}");
    assert!(err.message.contains("reply from your linked WhatsApp account"));
    let view = d.owner.call("inbox.thread", d.thread.clone()).await.unwrap();
    assert!(!view.to_string().contains("A phone reply kept on the bridge"));
    assert!(d.bridge.posts.lock().unwrap().is_empty());
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn unlinking_while_the_bridge_reads_the_chat_prevents_dispatch() {
    let d = desk().await;
    d.bridge.pause_history.store(true, Ordering::SeqCst);
    let result = d
        .send_while_waiting(async {
            d.owner.call("connections.remove", json!({"id":d.connection})).await.unwrap();
        })
        .await;
    assert!(result.is_err());
    assert!(d.bridge.posts.lock().unwrap().is_empty());
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_revocation_during_the_chat_read_prevents_dispatch() {
    let d = desk().await;
    d.bridge.pause_history.store(true, Ordering::SeqCst);
    let result = d
        .send_while_waiting(async {
            *d.bridge.status.lock().unwrap() = "STOPPED";
        })
        .await;
    assert_eq!(result.unwrap_err().code, Code::AuthRequired);
    assert!(d.bridge.posts.lock().unwrap().is_empty());
    d.k.shutdown().await;
}
