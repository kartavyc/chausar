//! Fictional work accounts and delegated Graph calls, over loopback only.
mod common;
#[path = "teams/pagination.rs"]
mod pagination;
#[path = "teams/review_changes.rs"]
mod review_changes;

use axum::{
    Json, Router,
    extract::{Form, OriginalUri, Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chausar_connect::{
    Conn, Connector, Identity, adapters::teams::Teams, connection::secret_name, connector::Batch,
    manifest::Manifest,
};
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Kernel, Reach, SECOND, testkit};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};
use tokio::sync::Notify;

const ACCOUNT: &str = "10000000-2222-4333-8444-555555555555";
const PEER: &str = "20000000-2222-4333-8444-555555555555";
const OTHER: &str = "30000000-2222-4333-8444-555555555555";
const TENANT: &str = "40000000-2222-4333-8444-555555555555";
const CHAT: &str = "19:one@unq.gbl.spaces";
const GROUP: &str = "19:group@thread.v2";
const TOKEN: &str = "local-fictional-graph-grant";
const SYNC: &str = "connections.teams_sync_set";
const STATUS: &str = "connections.teams_sync_status";
const REVIEW: &str = "inbox.teams_review";
const REPLY: &str = "inbox.teams_reply";

#[derive(Default)]
struct Graph {
    different_account: AtomicBool,
    no_send_scope: AtomicBool,
    reads: AtomicUsize,
    paged_scan: AtomicBool,
    listing_pages: Mutex<Vec<usize>>,
    message_pages: Mutex<Vec<usize>>,
    messages: Mutex<Vec<Value>>,
    sends: Mutex<Vec<Value>>,
    post_uncertain: AtomicBool,
    pause_account: AtomicBool,
    account_entered: Notify,
    release_account: Notify,
    pause_chat: AtomicBool,
    entered: Notify,
    release: Notify,
}
type S = State<Arc<Graph>>;

async fn grant(State(g): S, Form(f): Form<HashMap<String, String>>) -> Json<Value> {
    match f["grant_type"].as_str() {
        "authorization_code" => {
            assert_eq!(f["code"], "fixture-code");
            assert!(!f["code_verifier"].is_empty());
            assert!(f["redirect_uri"].starts_with("http://localhost:"));
        }
        "refresh_token" => assert_eq!(f["refresh_token"], "fictional-refresh"),
        other => panic!("unexpected grant type: {other}"),
    }
    let scope = if g.no_send_scope.load(Ordering::SeqCst) {
        "Chat.Read User.Read"
    } else {
        "https://graph.microsoft.com/Chat.Read ChatMessage.Send User.Read"
    };
    Json(json!({
        "access_token": TOKEN, "refresh_token":"fictional-refresh", "scope":scope, "expires_in":3600,
    }))
}

fn bearer(h: &HeaderMap) {
    assert_eq!(h["authorization"].to_str().unwrap(), format!("Bearer {TOKEN}"));
}

async fn me(State(g): S, headers: HeaderMap) -> Json<Value> {
    bearer(&headers);
    if g.pause_account.swap(false, Ordering::SeqCst) {
        g.account_entered.notify_one();
        g.release_account.notified().await;
    }
    let id = if g.different_account.load(Ordering::SeqCst) { OTHER } else { ACCOUNT };
    Json(json!({"id":id,"userPrincipalName":"owner@example.invalid","displayName":"Example Owner"}))
}

fn members() -> Value {
    json!([ACCOUNT, PEER].iter().map(|id| json!({
        "@odata.type":"#microsoft.graph.aadUserConversationMember",
        "userId":id, "tenantId":TENANT, "displayName":if *id == PEER {"Example Peer"} else {"Example Owner"},
    })).collect::<Vec<_>>())
}

async fn chats(
    State(g): S,
    headers: HeaderMap,
    OriginalUri(uri): OriginalUri,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    bearer(&headers);
    if !q.contains_key("$expand") {
        assert_eq!(q["$top"], "1");
        return Json(json!({"value":[{"id":CHAT}]}));
    }
    assert_eq!(q["$expand"], "members");
    if g.paged_scan.load(Ordering::SeqCst) {
        let page = pagination::index(&q);
        g.listing_pages.lock().unwrap().push(page);
        let rows = if page == 159 {
            json!([{"id":CHAT,"chatType":"oneOnOne","members":members()}])
        } else {
            json!([{"id":GROUP,"chatType":"group","members":members()}])
        };
        return pagination::response(&headers, &uri, &q, rows, 160);
    }
    Json(json!({"value":[
        {"id":GROUP,"chatType":"group","members":members()},
        {"id":"19:meeting@thread.v2","chatType":"meeting","members":members()},
        {"id":CHAT,"chatType":"oneOnOne","members":members()},
    ]}))
}

async fn get_chat(State(g): S, Path(chat): Path<String>, headers: HeaderMap) -> Json<Value> {
    bearer(&headers);
    assert_eq!(chat, CHAT);
    if g.pause_chat.swap(false, Ordering::SeqCst) {
        g.entered.notify_one();
        g.release.notified().await;
    }
    Json(json!({"id":chat,"chatType":"oneOnOne"}))
}

async fn get_members(Path(chat): Path<String>, headers: HeaderMap) -> Json<Value> {
    bearer(&headers);
    assert_eq!(chat, CHAT);
    Json(json!({"value":members()}))
}

async fn messages(
    State(g): S,
    Path(chat): Path<String>,
    headers: HeaderMap,
    OriginalUri(uri): OriginalUri,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    bearer(&headers);
    assert_eq!(chat, CHAT, "Only direct chats should reach message reads.");
    let mut rows = g.messages.lock().unwrap().clone();
    if q["$top"] == "1" {
        assert_eq!(q["$orderby"], "createdDateTime desc");
        rows.sort_by_key(|m| std::cmp::Reverse(graph_time(m, "createdDateTime")));
        rows.truncate(1);
    } else {
        assert_eq!(q["$orderby"], "lastModifiedDateTime desc");
        let since = q["$filter"].strip_prefix("lastModifiedDateTime gt ").unwrap();
        let since = chrono::DateTime::parse_from_rfc3339(since).unwrap();
        rows.retain(|m| graph_time(m, "lastModifiedDateTime") > since);
        rows.sort_by_key(|m| std::cmp::Reverse(graph_time(m, "lastModifiedDateTime")));
        g.reads.fetch_add(1, Ordering::SeqCst);
        if g.paged_scan.load(Ordering::SeqCst) {
            let page = pagination::index(&q);
            g.message_pages.lock().unwrap().push(page);
            let rows = match page {
                0 => rows.into_iter().take(1).collect(),
                160 => rows.into_iter().skip(1).collect(),
                _ => Vec::new(),
            };
            return pagination::response(&headers, &uri, &q, json!(rows), 161);
        }
    }
    Json(json!({"value": rows}))
}

fn graph_time(message: &Value, field: &str) -> chrono::DateTime<chrono::FixedOffset> {
    chrono::DateTime::parse_from_rfc3339(message[field].as_str().unwrap()).unwrap()
}

async fn send(
    State(g): S,
    Path(chat): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    bearer(&headers);
    assert_eq!(chat, CHAT);
    assert_eq!(body["body"]["contentType"], "text");
    g.sends.lock().unwrap().push(body);
    if g.post_uncertain.load(Ordering::SeqCst) {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    (StatusCode::CREATED, Json(json!({"id":"out-1","chatId":CHAT,"from":{"user":{"id":ACCOUNT}}})))
        .into_response()
}

fn incoming(id: &str, author: &str, at: i64, text: &str) -> Value {
    let at = chrono::DateTime::from_timestamp_millis(at).unwrap().to_rfc3339();
    json!({
        "chatId":CHAT, "id":id, "messageType":"message", "createdDateTime":at, "lastModifiedDateTime":at,
        "from":{"user":{"id":author,"userIdentityType":"aadUser","displayName":"An untrusted display name"}},
        "body":{"contentType":"text","content":text},
    })
}

struct LoopbackTeams {
    adapter: Teams,
    manifest: Manifest,
}

#[async_trait::async_trait]
impl Connector for LoopbackTeams {
    fn manifest(&self) -> &Manifest {
        &self.manifest
    }
    async fn identify(&self, c: &Conn) -> chausar_kernel::Result<Identity> {
        self.adapter.identify(c).await
    }
    async fn call(&self, c: &Conn, verb: &str, input: Value) -> chausar_kernel::Result<Value> {
        self.adapter.call(c, verb, input).await
    }
    async fn poll(&self, c: &Conn, cursor: Option<Value>) -> chausar_kernel::Result<Option<Batch>> {
        self.adapter.poll(c, cursor).await
    }
}

async fn fixture() -> (Kernel, Ctx, Arc<Graph>, String) {
    fixture_with(common::Outreach::default()).await
}

async fn fixture_with(outreach: common::Outreach) -> (Kernel, Ctx, Arc<Graph>, String) {
    let g = Arc::new(Graph::default());
    let url = common::serve(
        Router::new()
            .route("/token", post(grant))
            .route("/me", get(me))
            .route("/me/chats", get(chats))
            .route("/chats/{chat}", get(get_chat))
            .route("/chats/{chat}/members", get(get_members))
            .route("/chats/{chat}/messages", get(messages).post(send))
            .with_state(g.clone()),
    )
    .await;
    let adapter = Teams::new();
    let mut manifest = adapter.manifest().clone();
    manifest.base_url = url.clone();
    let oauth = manifest.sign_in[0].oauth.as_mut().unwrap();
    oauth.authorize_url = format!("{url}/authorize");
    oauth.token_url = format!("{url}/token");
    let k = testkit::kernel(vec![
        Box::new(chausar_connect::Connect::with(vec![Arc::new(LoopbackTeams { adapter, manifest })])),
        Box::new(chausar_server::ServerModule::default()),
        Box::new(outreach),
    ])
    .await;
    let c = testkit::owner(&k);
    (k, c, g, url)
}

async fn start(c: &Ctx) -> (String, Value) {
    let form = c.call("connections.start", json!({"connector":"teams"})).await.unwrap();
    assert_eq!(form["step"], "form");
    let id = form["connection_id"].as_str().unwrap();
    let step = c
        .call("connections.finish", json!({"connection_id":id,"values":{"client_id":TENANT}}))
        .await
        .unwrap();
    (id.into(), step)
}

async fn callback(step: Value) {
    assert_eq!(step["step"], "open_url");
    let url = url::Url::parse(step["url"].as_str().unwrap()).unwrap();
    let q: HashMap<_, _> = url.query_pairs().collect();
    assert_eq!(q["scope"], "User.Read Chat.Read ChatMessage.Send offline_access");
    assert_eq!(q["code_challenge_method"], "S256");
    let mut callback = url::Url::parse(&q["redirect_uri"]).unwrap();
    assert_eq!(callback.host_str(), Some("localhost"));
    // Reach the local callback only, independently of which localhost IP resolves first.
    callback.set_host(Some("127.0.0.1")).unwrap();
    callback.query_pairs_mut().append_pair("state", &q["state"]).append_pair("code", "fixture-code");
    reqwest::Client::builder().no_proxy().build().unwrap().get(callback).send().await.unwrap();
}

async fn sync(c: &Ctx, id: &str, enabled: bool) -> Value {
    c.call(SYNC, json!({"id":id,"account_id":ACCOUNT,"enabled":enabled})).await.unwrap()
}

async fn view(c: &Ctx) -> Value {
    let list = c.call("inbox.threads", json!({"channel":"teams"})).await.unwrap();
    let [row] = list.as_array().unwrap().as_slice() else { panic!("expected one Teams thread: {list}") };
    c.call("inbox.thread", json!({"id":row["id"]})).await.unwrap()
}

async fn review(c: &Ctx) -> Value {
    let v = view(c).await;
    c.call(REVIEW, json!({
        "thread_id":v["thread"]["id"], "reply_revision":v["reply_revision"], "text":"Thanks for the note.",
    })).await.unwrap()
}

fn inbound_count(c: &Ctx) -> i64 {
    c.read(|db| {
        Ok(db.query_row("SELECT count(*) FROM inbox_messages WHERE direction='in'", [], |r| r.get(0))?)
    })
    .unwrap()
}

async fn receive(k: &Kernel, c: &Ctx) {
    common::advance_until(k, "one authenticated Teams message", || inbound_count(c) == 1).await;
}

#[tokio::test]
async fn requires_an_entra_grant_and_explicit_sync_without_replaying_history() {
    let (k, c, g, url) = fixture().await;
    assert!(
        c.call("connections.start", json!({"connector":"teams","config":{"base_url":url}})).await.is_err()
    );
    g.no_send_scope.store(true, Ordering::SeqCst);
    let (ungranted, step) = start(&c).await;
    callback(step).await;
    assert_ne!(c.call("connections.get", json!({"id":ungranted})).await.unwrap()["state"], "ready");
    assert!(c.call(SYNC, json!({"id":ungranted,"account_id":ACCOUNT,"enabled":true})).await.is_err());
    assert_eq!(g.reads.load(Ordering::SeqCst), 0);

    g.no_send_scope.store(false, Ordering::SeqCst);
    let (id, step) = start(&c).await;
    callback(step).await;
    let linked = c.call("connections.get", json!({"id":id})).await.unwrap();
    assert_eq!(linked["state"], "ready");
    assert!(!linked.to_string().contains(TOKEN));
    assert_eq!(c.call(STATUS, json!({"id":id})).await.unwrap()["enabled"], false);
    let now = k.now();
    *g.messages.lock().unwrap() = vec![
        incoming("old", PEER, now - SECOND, "Historical chat"),
        incoming("new", PEER, now + SECOND, "New team chat"),
        incoming("new", PEER, now + SECOND, "New team chat"),
        incoming("self", ACCOUNT, now + SECOND, "My own message"),
        incoming("stranger", OTHER, now + SECOND, "Sender outside the chat"),
    ];
    assert_eq!(sync(&c, &id, true).await["enabled"], true);
    receive(&k, &c).await;
    let v = view(&c).await;
    assert_eq!(v["person"]["name"], "Example Peer");
    assert_eq!(v["reply_to"], PEER);
    assert_eq!(v["untrusted"], true);
    assert_eq!(v["messages"][0]["text"], "New team chat");
    let reads = g.reads.load(Ordering::SeqCst);
    common::advance_until(&k, "a repeated Teams poll", || g.reads.load(Ordering::SeqCst) > reads).await;
    assert_eq!(inbound_count(&c), 1);

    assert_eq!(sync(&c, &id, false).await["enabled"], false);
    assert!(c.call(REVIEW, json!({
        "thread_id":v["thread"]["id"],"reply_revision":v["reply_revision"],"text":"A reply after pause",
    })).await.is_err());
    sync(&c, &id, true).await;
    assert_eq!(inbound_count(&c), 1);
    assert!(review_blocked(&c).await);
    g.different_account.store(true, Ordering::SeqCst);
    callback(c.call("connections.repair", json!({"id":id})).await.unwrap()).await;
    assert_eq!(c.call("connections.get", json!({"id":id})).await.unwrap()["state"], "expired");
    assert_eq!(c.call(STATUS, json!({"id":id})).await.unwrap()["enabled"], false);
    c.call("connections.remove", json!({"id":id})).await.unwrap();
    assert!(k.vault().get(&secret_name(&id, "access_token")).unwrap().is_none());
    assert!(k.vault().get(&secret_name(&id, "refresh_token")).unwrap().is_none());
    k.shutdown().await;
}

async fn review_blocked(c: &Ctx) -> bool {
    let v = view(c).await;
    c.call(
        REVIEW,
        json!({
            "thread_id":v["thread"]["id"],"reply_revision":v["reply_revision"],"text":"A reply",
        }),
    )
    .await
    .is_err()
}

#[tokio::test]
async fn sends_only_the_reviewed_reply_from_the_current_account_and_never_repeats_it() {
    let (k, c, g, _) = fixture().await;
    let (id, step) = start(&c).await;
    callback(step).await;
    sync(&c, &id, true).await;
    let msg = incoming("new", PEER, k.now() + SECOND, "May I ask a question?");
    *g.messages.lock().unwrap() = vec![msg.clone()];
    receive(&k, &c).await;
    let checked = review(&c).await;
    assert_eq!(checked["from"], "owner@example.invalid");
    assert_eq!(checked["recipient"], "Example Peer");
    assert_eq!(checked["to"], PEER);
    let t = &checked["thread_id"];
    assert!(c.call("inbox.send", json!({"thread_id":t,"text":"bypass","key":"fixture"})).await.is_err());
    let member = k.ctx(
        Actor::Person { device_id: "test-member".into(), role: chausar_kernel::Role::Member },
        Some(c.workspace().unwrap()),
    );
    assert!(member.call(REPLY, checked.clone()).await.is_err());
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let workflow = k.ctx(
            Actor::Workflow {
                workflow_id: "example".into(),
                run_id: "example".into(),
                step: None,
                reach: Some(Reach { autonomy, agents: vec![], tools: None, author: None }),
            },
            c.workspace().ok(),
        );
        assert!(workflow.call(REVIEW, json!({
            "thread_id":t,"reply_revision":checked["reply_revision"],"text":"A workflow must ask the owner",
        })).await.is_err());
        assert!(workflow.call(REPLY, checked.clone()).await.is_err());
    }

    let mut altered = checked.clone();
    altered["text"] = json!("changed after review");
    assert!(c.call(REPLY, altered).await.is_err());
    g.different_account.store(true, Ordering::SeqCst);
    assert_eq!(c.call(REPLY, checked.clone()).await.unwrap_err().code, Code::AuthRequired);
    g.different_account.store(false, Ordering::SeqCst);
    let mut edited = msg.clone();
    edited["body"]["content"] = json!("An edit that needs another review");
    *g.messages.lock().unwrap() = vec![edited];
    assert!(c.call(REPLY, checked.clone()).await.is_err());
    assert!(g.sends.lock().unwrap().is_empty());
    *g.messages.lock().unwrap() = vec![msg];
    let checked = review(&c).await;
    let sent = c.call(REPLY, checked.clone()).await.unwrap();
    assert_eq!(sent["delivery"], "sent");
    assert!(c.call(REPLY, checked).await.is_err());
    assert_eq!(
        *g.sends.lock().unwrap(),
        vec![json!({"body":{"contentType":"text","content":"Thanks for the note."}})]
    );
    k.shutdown().await;
}

#[tokio::test]
async fn an_ambiguous_send_is_not_repeated_and_pause_wins_during_a_live_check() {
    let (k, c, g, _) = fixture().await;
    let (id, step) = start(&c).await;
    callback(step).await;
    sync(&c, &id, true).await;
    *g.messages.lock().unwrap() = vec![incoming("new", PEER, k.now() + SECOND, "Can you help?")];
    receive(&k, &c).await;
    let checked = review(&c).await;
    g.pause_chat.store(true, Ordering::SeqCst);
    let attempt = {
        let c = c.clone();
        let checked = checked.clone();
        tokio::spawn(async move { c.call(REPLY, checked).await })
    };
    g.entered.notified().await;
    sync(&c, &id, false).await;
    g.release.notify_one();
    assert!(attempt.await.unwrap().is_err());
    assert!(g.sends.lock().unwrap().is_empty());
    assert!(c.call(REPLY, checked).await.is_err());
    sync(&c, &id, true).await;
    *g.messages.lock().unwrap() = vec![incoming("new2", PEER, k.now() + SECOND, "A new question")];
    common::advance_until(&k, "a new message after re-enrolling", || inbound_count(&c) == 2).await;
    let checked = review(&c).await;
    g.post_uncertain.store(true, Ordering::SeqCst);
    let e = c.call(REPLY, checked.clone()).await.unwrap_err();
    assert_eq!(e.code, Code::Uncertain);
    assert!(e.data.unwrap()["receipt_id"].is_string());
    assert!(c.call(REPLY, checked).await.is_err());
    assert_eq!(g.sends.lock().unwrap().len(), 1);
    k.shutdown().await;
}
