//! Feishu/Lark callback and API wire shapes, using only loopback fixture servers.
#[path = "lark/authority.rs"]
mod authority;
mod common;
#[path = "lark/imported.rs"]
mod imported;

use axum::{
    Json, Router,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Kernel, Module, Reach, Role, Setup, testkit};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};
use tokio::sync::Notify;

const REVIEW: &str = "inbox.lark_review";
const SEND: &str = "inbox.lark_reply";
const PEER: &str = "ou_personal_test";
const BOT: &str = "ou_bot_test";
const APP: &str = "cli_example_test";
const CHAT: &str = "oc_dm_test";
const APP_KEY: &str = "fictional-app-key";
const CALLBACK: &str = "fictional-verification-token";
const TENANT: &str = "fictional-tenant-token";

#[derive(Default)]
struct Provider {
    posts: Mutex<Vec<Value>>,
    token_requests: AtomicUsize,
    revoked: AtomicBool,
    mismatched_chat: AtomicBool,
    pause_identity: AtomicBool,
    pause_send: AtomicBool,
    checking: Notify,
    resume: Notify,
    sending: Notify,
    sent: Notify,
}

async fn token(State(p): State<Arc<Provider>>, Json(v): Json<Value>) -> Json<Value> {
    assert_eq!(v, json!({"app_id": APP, "app_secret": APP_KEY}));
    p.token_requests.fetch_add(1, Ordering::SeqCst);
    if p.revoked.load(Ordering::SeqCst) {
        return Json(json!({"code": 10003, "msg": APP_KEY}));
    }
    Json(json!({"code": 0, "tenant_access_token": TENANT, "expire": 7200}))
}

fn check_token(h: HeaderMap) {
    assert_eq!(h["authorization"].to_str().unwrap(), format!("Bearer {TENANT}"));
}

async fn identify(State(p): State<Arc<Provider>>, headers: HeaderMap) -> Json<Value> {
    check_token(headers);
    if p.pause_identity.load(Ordering::SeqCst) {
        p.checking.notify_one();
        p.resume.notified().await;
    }
    Json(json!({"code":0,"bot":{"open_id":BOT,"app_name":"Test bot"}}))
}

async fn send(
    State(p): State<Arc<Provider>>,
    Query(q): Query<HashMap<String, String>>,
    headers: HeaderMap,
    Json(input): Json<Value>,
) -> Json<Value> {
    check_token(headers);
    assert_eq!(q["receive_id_type"], "open_id");
    assert_eq!(input["receive_id"], PEER);
    assert_eq!(input["msg_type"], "text");
    assert_eq!(input["uuid"].as_str().unwrap().len(), 48);
    if p.pause_send.load(Ordering::SeqCst) {
        p.sending.notify_one();
        p.sent.notified().await;
    }
    let mut posts = p.posts.lock().unwrap();
    posts.push(input);
    let chat = if p.mismatched_chat.load(Ordering::SeqCst) { "oc_other" } else { CHAT };
    Json(json!({"code":0,"data":{"message_id":format!("om_sent_{}", posts.len()),"chat_id":chat}}))
}

struct Levels;
#[async_trait::async_trait]
impl Module for Levels {
    fn name(&self) -> &'static str {
        "levels"
    }
    fn register(&self, s: &mut Setup) {
        s.autonomy(|_, a, _| {
            Ok(match a.agent_id() {
                Some("suggest") => Autonomy::Suggest,
                Some("prepare") => Autonomy::Prepare,
                Some("limited") => Autonomy::WithinLimits,
                _ => Autonomy::Autonomous,
            })
        });
    }
}

async fn fixture() -> (Kernel, Arc<Provider>, String) {
    let p = Arc::new(Provider::default());
    let api = common::serve(
        Router::new()
            .route("/open-apis/auth/v3/tenant_access_token/internal", post(token))
            .route("/open-apis/bot/v3/info", get(identify))
            .route("/open-apis/im/v1/messages", post(send))
            .with_state(p.clone()),
    )
    .await;
    let k = testkit::kernel(vec![
        Box::new(chausar_server::ServerModule::default()),
        Box::new(chausar_connect::Connect::default()),
        Box::new(common::Outreach::default()),
        Box::new(Levels),
    ])
    .await;
    common::hub(&k).set_base("lark", &api);
    let callbacks = common::serve(chausar_server::Routes::routes(&chausar_connect::wire::Hooks, &k)).await;
    (k, p, callbacks)
}

fn values(region: &str) -> Value {
    json!({"region":region,"app_id":APP,"peer_open_id":PEER,"app_secret":APP_KEY,"verification_token":CALLBACK})
}

async fn connect(c: &Ctx, region: &str) -> String {
    common::connect(c, "lark", values(region), json!({})).await
}

fn event(n: u8, text: &str) -> Value {
    json!({
        "schema":"2.0",
        "header":{"app_id":APP,"event_type":"im.message.receive_v1","token":CALLBACK,"event_id":format!("event_{n}")},
        "event":{
            "sender":{"sender_id":{"open_id":PEER},"sender_type":"user"},
            "message":{"message_id":format!("om_input_{n}"),"chat_id":CHAT,"chat_type":"p2p","message_type":"text",
                "create_time":testkit::START.to_string(),"content":json!({"text":text}).to_string()}
        }
    })
}

async fn callback(url: &str, body: Value) -> reqwest::Response {
    reqwest::Client::new().post(url).json(&body).send().await.unwrap()
}

async fn threads(c: &Ctx, id: &str) -> Value {
    c.call("inbox.threads", json!({"channel":"lark","connection_id":id})).await.unwrap()
}

async fn view(c: &Ctx, id: &str) -> Value {
    let rows = threads(c, id).await;
    c.call("inbox.thread", json!({"id":rows[0]["id"]})).await.unwrap()
}

fn draft(view: &Value, text: &str) -> Value {
    json!({"thread_id":view["thread"]["id"],"reply_revision":view["reply_revision"],"text":text})
}

#[tokio::test]
async fn callbacks_scope_the_inbox_and_only_the_exact_review_leaves_once() {
    let (k, p, callbacks) = fixture().await;
    let c = testkit::owner(&k);
    let id = connect(&c, "lark").await;
    let url = format!("{callbacks}/hooks/connect/lark/{id}");
    let wrong = json!({"type":"url_verification","token":"wrong","challenge":"verify-me"});
    assert_eq!(callback(&url, wrong).await.status(), StatusCode::FORBIDDEN);
    let challenge = json!({"type":"url_verification","token":CALLBACK,"challenge":"verify-me"});
    let r = callback(&url, challenge).await;
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(r.json::<Value>().await.unwrap(), json!({"challenge":"verify-me"}));

    let first = event(1, "Can you confirm?");
    for (path, value, status) in [
        ("/header/token", "wrong", StatusCode::FORBIDDEN),
        ("/header/app_id", "cli_other", StatusCode::FORBIDDEN),
        ("/header/event_type", "im.chat.member.bot.added_v1", StatusCode::OK),
        ("/event/message/chat_type", "group", StatusCode::OK),
        ("/event/sender/sender_type", "app", StatusCode::OK),
        ("/event/sender/sender_id/open_id", BOT, StatusCode::OK),
        ("/event/sender/sender_id/open_id", "ou_other", StatusCode::OK),
        ("/event/message/message_type", "system", StatusCode::OK),
        ("/event/message/message_type", "image", StatusCode::OK),
    ] {
        let mut rejected = first.clone();
        *rejected.pointer_mut(path).unwrap() = json!(value);
        assert_eq!(callback(&url, rejected).await.status(), status, "{path}");
    }
    assert_eq!(threads(&c, &id).await, json!([]));
    for n in ["different_event_id", "another_event_id"] {
        let mut retry = first.clone();
        retry["header"]["event_id"] = json!(n);
        assert_eq!(callback(&url, retry).await.status(), StatusCode::OK);
    }
    let v = view(&c, &id).await;
    assert_eq!(v["messages"].as_array().unwrap().len(), 1);
    assert_eq!(v["messages"][0]["text"], "Can you confirm?");
    assert_eq!(v["reply_to"], PEER);
    assert!(v["route"].is_null());
    let input = draft(&v, "Yes.\nThanks!");
    let review = c.call(REVIEW, input.clone()).await.unwrap();
    assert_eq!(review["to"], PEER);
    assert!(review["from"].as_str().unwrap().contains(BOT));
    assert!(p.posts.lock().unwrap().is_empty());
    assert!(c.call(SEND, input.clone()).await.is_err());
    let blocked = c.call(REVIEW, draft(&v, "A blocked reply")).await.unwrap();
    assert_eq!(c.call(SEND, blocked).await.unwrap_err().code, Code::Denied);
    for (field, value) in [
        ("from", "Different bot"),
        ("to", "ou_other"),
        ("text", "Different text"),
        ("thread_id", "other_thread"),
        ("reply_revision", "older"),
        ("seal", "forged"),
        ("connection_id", "other_connection"),
    ] {
        let mut tampered = review.clone();
        tampered[field] = json!(value);
        assert!(c.call(SEND, tampered).await.is_err(), "{field}");
    }
    for (op, input) in [
        ("lark.send", json!({"to":PEER,"text":"Unreviewed"})),
        ("inbox.send", json!({"thread_id":v["thread"]["id"],"text":"Unreviewed","key":"test"})),
        ("inbox.send", json!({"channel":"lark","to":PEER,"text":"Unreviewed","key":"test-new"})),
    ] {
        assert!(c.call(op, input).await.is_err(), "{op}");
    }

    let (one, two) = tokio::join!(c.call(SEND, review.clone()), c.call(SEND, review.clone()));
    let sent = one.as_ref().or(two.as_ref()).unwrap();
    for result in [&one, &two] {
        match result {
            Ok(message) => assert_eq!(message["receipt_id"], sent["receipt_id"]),
            Err(e) => assert_eq!(e.code, Code::Uncertain),
        }
    }
    assert_eq!(sent["delivery"], "sent");
    assert_eq!(c.call(SEND, review).await.unwrap()["id"], sent["id"]);
    {
        let requests = p.posts.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(
            serde_json::from_str::<Value>(requests[0]["content"].as_str().unwrap()).unwrap(),
            json!({"text":input["text"]})
        );
    }
    for private in [APP_KEY, CALLBACK, TENANT] {
        assert!(!common::in_db(&k, private), "{private} was persisted in plaintext");
    }
    c.call("connections.remove", json!({"id":id})).await.unwrap();
    for name in ["app_secret", "verification_token"] {
        assert!(k.vault().get(&format!("connection:{id}:{name}")).unwrap().is_none());
    }
    assert_eq!(callback(&url, event(2, "Later")).await.status(), StatusCode::NOT_FOUND);
    let again = connect(&c, "lark").await;
    let new_url = format!("{callbacks}/hooks/connect/lark/{again}");
    assert_eq!(callback(&new_url, first).await.status(), StatusCode::OK);
    assert_eq!(threads(&c, &again).await, json!([]));
    assert_eq!(callback(&new_url, event(2, "Later")).await.status(), StatusCode::OK);
    assert_eq!(threads(&c, &again).await.as_array().unwrap().len(), 1);
    k.shutdown().await;
}

#[tokio::test]
async fn revoked_credentials_and_disconnection_during_identity_check_block_sends() {
    let (k, p, callbacks) = fixture().await;
    let c = testkit::owner(&k);
    let id = connect(&c, "feishu").await;
    let url = format!("{callbacks}/hooks/connect/lark/{id}");
    assert_eq!(callback(&url, event(1, "Hello")).await.status(), StatusCode::OK);
    let older = c.call(REVIEW, draft(&view(&c, &id).await, "Hello")).await.unwrap();
    assert_eq!(callback(&url, event(2, "One more question")).await.status(), StatusCode::OK);
    assert!(c.call(SEND, older).await.is_err());
    let reviewed = c.call(REVIEW, draft(&view(&c, &id).await, "Hello")).await.unwrap();
    p.revoked.store(true, Ordering::SeqCst);
    assert_eq!(c.call(SEND, reviewed).await.unwrap_err().code, Code::AuthRequired);
    assert_eq!(c.call("connections.get", json!({"id":id})).await.unwrap()["state"], "expired");
    assert_eq!(callback(&url, event(3, "Old credentials")).await.status(), StatusCode::NOT_FOUND);
    let repair = c.call("connections.repair", json!({"id":id})).await.unwrap();
    assert_eq!(repair["step"], "form");
    let mut other = values("lark");
    other["peer_open_id"] = json!("ou_other");
    assert!(c.call("connections.finish", json!({"connection_id":id,"values":other})).await.is_err());
    p.revoked.store(false, Ordering::SeqCst);
    c.call("connections.finish", json!({"connection_id":id,"values":values("feishu")})).await.unwrap();
    let next = c.call(REVIEW, draft(&view(&c, &id).await, "Hello again")).await.unwrap();
    p.pause_identity.store(true, Ordering::SeqCst);
    let revoke = async {
        p.checking.notified().await;
        let result = c.call("connections.remove", json!({"id":id})).await;
        p.resume.notify_one();
        result.unwrap();
    };
    let (result, ()) = tokio::join!(c.call(SEND, next), revoke);
    assert!(result.is_err());
    assert!(p.posts.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn an_unconfirmed_reply_cannot_be_repeated_on_reconnection() {
    let (k, p, callbacks) = fixture().await;
    let c = testkit::owner(&k);
    let id = connect(&c, "lark").await;
    let url = format!("{callbacks}/hooks/connect/lark/{id}");
    assert_eq!(callback(&url, event(1, "Hello")).await.status(), StatusCode::OK);
    let review = c.call(REVIEW, draft(&view(&c, &id).await, "Yes")).await.unwrap();
    p.mismatched_chat.store(true, Ordering::SeqCst);
    let failed = c.call(SEND, review.clone()).await.unwrap_err();
    assert_eq!(failed.code, Code::Uncertain);
    assert_eq!(c.call(SEND, review).await.unwrap_err().data, failed.data);
    c.call("connections.remove", json!({"id":id})).await.unwrap();
    let linked = connect(&c, "lark").await;
    let url = format!("{callbacks}/hooks/connect/lark/{linked}");
    assert_eq!(callback(&url, event(2, "Please reply")).await.status(), StatusCode::OK);
    let review = c.call(REVIEW, draft(&view(&c, &linked).await, "A new reply")).await.unwrap();
    assert_eq!(c.call(SEND, review).await.unwrap_err().data, failed.data);
    assert_eq!(p.posts.lock().unwrap().len(), 1);
    k.shutdown().await;
}

#[tokio::test]
async fn a_message_arriving_during_send_stays_unread_even_with_the_same_provider_time() {
    let (k, p, callbacks) = fixture().await;
    let c = testkit::owner(&k);
    let id = connect(&c, "lark").await;
    let url = format!("{callbacks}/hooks/connect/lark/{id}");
    assert_eq!(callback(&url, event(1, "Hello")).await.status(), StatusCode::OK);
    let review = c.call(REVIEW, draft(&view(&c, &id).await, "Yes")).await.unwrap();
    p.pause_send.store(true, Ordering::SeqCst);
    let incoming = async {
        p.sending.notified().await;
        let status = callback(&url, event(2, "One more question")).await.status();
        p.sent.notify_one();
        assert_eq!(status, StatusCode::OK);
    };
    let (result, ()) = tokio::join!(c.call(SEND, review), incoming);
    assert_eq!(result.unwrap()["delivery"], "sent");
    let current = view(&c, &id).await;
    assert_eq!(current["thread"]["state"], "open");
    assert_eq!(current["thread"]["unread"], 2);
    k.shutdown().await;
}

#[tokio::test]
async fn only_the_owner_in_this_workspace_can_manage_review_and_send() {
    let (k, p, callbacks) = fixture().await;
    let c = testkit::owner(&k);
    assert!(
        c.call("connections.start", json!({"connector":"lark","config":{"base_url":callbacks}}))
            .await
            .is_err()
    );
    let id = connect(&c, "lark").await;
    let url = format!("{callbacks}/hooks/connect/lark/{id}");
    assert_eq!(callback(&url, event(1, "Hello")).await.status(), StatusCode::OK);
    let input = draft(&view(&c, &id).await, "Reviewed reply");
    let reviewed = c.call(REVIEW, input.clone()).await.unwrap();
    let other = c.call("workspaces.create", json!({"name":"Other studio","kind":"business"})).await.unwrap();
    let elsewhere = k.ctx(Actor::Owner, other["id"].as_str());
    assert!(elsewhere.call(REVIEW, input.clone()).await.is_err());
    assert!(elsewhere.call(SEND, reviewed.clone()).await.is_err());
    let mut callers = vec![k.ctx(Actor::system("fixture"), c.workspace().ok())];
    for (name, autonomy) in [
        ("suggest", Autonomy::Suggest),
        ("prepare", Autonomy::Prepare),
        ("limited", Autonomy::WithinLimits),
        ("autonomous", Autonomy::Autonomous),
    ] {
        let agent = testkit::agent(&k, name);
        assert_eq!(agent.autonomy().unwrap(), autonomy);
        callers.push(agent);
        callers.push(k.ctx(
            Actor::Workflow {
                workflow_id: "fixture".into(),
                run_id: "fixture".into(),
                step: None,
                reach: Some(Reach { autonomy, agents: vec![], tools: None, author: None }),
            },
            c.workspace().ok(),
        ));
    }
    for role in [Role::Viewer, Role::Member] {
        callers.push(k.ctx(Actor::Person { device_id: "fixture".into(), role }, c.workspace().ok()));
    }
    for actor in callers {
        for (op, value) in [
            (REVIEW, input.clone()),
            (SEND, reviewed.clone()),
            ("connections.start", json!({"connector":"lark","values":values("lark")})),
            ("connections.finish", json!({"connection_id":id,"values":values("lark")})),
            ("connections.repair", json!({"id":id})),
            ("connections.test", json!({"id":id})),
            ("connections.remove", json!({"id":id})),
        ] {
            assert!(actor.call(op, value).await.is_err(), "{op}");
        }
    }
    assert_eq!(c.call("approvals.list", json!({})).await.unwrap(), json!([]));
    assert!(p.posts.lock().unwrap().is_empty());
    k.shutdown().await;
}
