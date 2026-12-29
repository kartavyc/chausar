//! WAHA over loopback. No WhatsApp account, browser or outgoing messages.
mod common;
#[path = "whatsapp_device/files.rs"]
mod files;
#[path = "whatsapp_device/history.rs"]
mod history;
#[path = "whatsapp_device/replies.rs"]
mod replies;
#[path = "whatsapp_device/send.rs"]
mod send;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chausar_connect::connection::{ConnectionMachine, secret_name};
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Reach, Role, SECOND, testkit};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::sync::Notify;

const ID: &str = "whatsapp_device";
const PAIR: &str = "connections.whatsapp_pair";
const CHATS: &str = "connections.whatsapp_chats";
const IMPORT: &str = "connections.whatsapp_import";
const PHONE: &str = "12025550101@c.us";
const CHAT: &str = "12025550102@c.us";
const KEY: &str = "fictional-bridge-only";
const PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII=";

#[derive(Default)]
struct Mock {
    names: Mutex<Vec<String>>,
    deleted: Mutex<Vec<String>>,
    status: Mutex<Value>,
    qr: Mutex<String>,
    messages: Mutex<Vec<Value>>,
    history: history::Pages,
    expect_sent: AtomicBool,
    pause: AtomicBool,
    pause_history: AtomicBool,
    pause_post: AtomicBool,
    entered: Notify,
    resume: Notify,
    fail_delete: AtomicBool,
    posts: Mutex<Vec<Value>>,
    response: Mutex<Option<Value>>,
    linked: Mutex<Option<i64>>,
}

impl Mock {
    fn status(&self, value: &str, phone: Option<&str>) {
        *self.status.lock().unwrap() = json!({
            "status":value, "engine":{"engine":"GOWS"}, "config":{"ignore":{"groups":true}},
            "me":phone.map(|id|json!({"id":id})),
        });
    }

    fn check(&self, headers: HeaderMap, name: &str) {
        assert_eq!(headers["x-api-key"], KEY);
        assert!(self.names.lock().unwrap().iter().any(|n| n == name));
    }
}

async fn create(State(m): State<Arc<Mock>>, headers: HeaderMap, Json(input): Json<Value>) -> Response {
    if headers["x-api-key"] != KEY {
        return (StatusCode::UNAUTHORIZED, "private-provider-answer").into_response();
    }
    let name = input["name"].as_str().unwrap().to_owned();
    assert!(name.starts_with("chausar_"));
    assert_eq!(input["config"]["ignore"]["groups"], true);
    assert_eq!(input["config"]["gows"]["storage"]["messages"], true);
    assert_eq!(input["config"]["gows"]["storage"]["contacts"], false);
    m.names.lock().unwrap().push(name.clone());
    Json(json!({"name":name,"status":"STARTING","private":"private-provider-answer"})).into_response()
}

async fn status(State(m): State<Arc<Mock>>, Path(name): Path<String>, headers: HeaderMap) -> Json<Value> {
    m.check(headers, &name);
    let mut value = m.status.lock().unwrap().clone();
    value["name"] = json!(name);
    if m.pause.load(Ordering::SeqCst) {
        m.entered.notify_one();
        m.resume.notified().await;
    }
    Json(value)
}

async fn qr(State(m): State<Arc<Mock>>, Path(name): Path<String>, headers: HeaderMap) -> Json<Value> {
    m.check(headers.clone(), &name);
    assert_eq!(headers["accept"], "application/json");
    Json(json!({"mimetype":"image/png","data":*m.qr.lock().unwrap()}))
}

async fn chats(
    State(m): State<Arc<Mock>>,
    Path((name, chat)): Path<(String, String)>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    m.check(headers, &name);
    assert!(chat == "all" || chat == CHAT);
    assert_eq!(q["downloadMedia"], "false");
    assert_eq!(q["limit"], "100");
    if chat == CHAT && m.expect_sent.load(Ordering::SeqCst) {
        assert!(!q.contains_key("filter.fromMe"));
    } else {
        assert_eq!(q["filter.fromMe"], "false");
    }
    assert_eq!(
        q["filter.timestamp.gte"],
        (m.linked.lock().unwrap().unwrap_or(testkit::START) / SECOND + 1).to_string()
    );
    if m.pause_history.swap(false, Ordering::SeqCst) {
        m.entered.notify_one();
        m.resume.notified().await;
    }
    if m.history.enabled.load(Ordering::SeqCst) && q.contains_key("offset") {
        return history::page(&m, &q).await;
    }
    // Deliberately ignore the filters. The client must also check the response.
    Json(json!(*m.messages.lock().unwrap())).into_response()
}

async fn remove(State(m): State<Arc<Mock>>, Path(name): Path<String>, headers: HeaderMap) -> StatusCode {
    m.check(headers, &name);
    m.deleted.lock().unwrap().push(name);
    if m.fail_delete.load(Ordering::SeqCst) { StatusCode::BAD_GATEWAY } else { StatusCode::NO_CONTENT }
}

async fn server() -> (Arc<Mock>, String) {
    let m = Arc::new(Mock::default());
    m.status("STARTING", None);
    *m.qr.lock().unwrap() = PNG.into();
    let url = common::serve(
        Router::new()
            .route("/api/sessions", post(create))
            .route("/api/sendText", post(send::send_text))
            .route("/api/sendFile", post(files::send_file))
            .layer(axum::extract::DefaultBodyLimit::max(24 * 1024 * 1024))
            .route("/api/sessions/{name}", get(status).delete(remove))
            .route("/api/{name}/auth/qr", get(qr))
            .route("/api/{name}/chats/{chat}/messages", get(chats))
            .with_state(m.clone()),
    )
    .await;
    (m, url.rsplit_once(':').unwrap().1.into())
}

async fn start(c: &Ctx, port: &str) -> String {
    let form = c.call("connections.start", json!({"connector":ID})).await.unwrap();
    assert_eq!(form["step"], "form");
    let id = form["connection_id"].as_str().unwrap();
    let step = c
        .call("connections.finish", json!({"connection_id":id,"values":{"api_key":KEY,"port":port}}))
        .await
        .unwrap();
    assert_eq!(step["step"], "qr");
    assert_eq!(step["expires_at"], c.k.now() + 120 * SECOND);
    assert!(!step.to_string().contains(KEY));
    id.to_owned()
}

async fn link(c: &Ctx, m: &Mock, id: &str) {
    *m.linked.lock().unwrap() = Some(c.k.now());
    m.status("SCAN_QR_CODE", None);
    assert_eq!(c.call(PAIR, json!({"id":id})).await.unwrap()["png"], PNG);
    m.status("WORKING", Some(PHONE));
    assert_eq!(
        c.call(PAIR, json!({"id":id})).await.unwrap(),
        json!({"state":"linked","number":"+12025550101"})
    );
}

#[tokio::test]
async fn pairing_needs_a_scan_and_identity_and_unlink_revokes_the_one_session() {
    assert!(chausar_kernel::machine::describe::<ConnectionMachine>().audit().is_empty());
    let (m, port) = server().await;
    let k = common::kernel(None).await;
    let c = testkit::owner(&k);
    let id = start(&c, &port).await;
    let input = json!({"id":id});
    let pending = c.call(PAIR, input.clone()).await.unwrap();
    assert_eq!(pending["state"], "pending");
    assert!(pending["png"].is_null());
    assert!(c.call(CHATS, input.clone()).await.is_err());
    let resume = c.call("connections.repair", input.clone()).await.unwrap();
    assert_eq!(resume["step"], "qr");
    let cancel = json!({"id":id,"review":resume["removal_review"]});
    assert_eq!(m.names.lock().unwrap().len(), 1);
    m.status("SCAN_QR_CODE", None);
    assert_eq!(c.call(PAIR, input.clone()).await.unwrap()["png"], PNG);
    *m.qr.lock().unwrap() = "https://example.invalid/qr".into();
    assert!(c.call(PAIR, input.clone()).await.is_err());
    m.status("WORKING", None);
    assert_eq!(c.call(PAIR, input.clone()).await.unwrap()["state"], "pending");
    assert_eq!(c.call("connections.get", input.clone()).await.unwrap()["state"], "signing_in");
    *m.qr.lock().unwrap() = PNG.into();
    link(&c, &m, &id).await;
    assert_eq!(c.call("connections.remove", cancel).await.unwrap_err().code, Code::Conflict);
    assert!(m.deleted.lock().unwrap().is_empty());
    let row = c.call("connections.test", input.clone()).await.unwrap();
    assert_eq!(row["state"], "ready");
    assert!(row["expires_at"].is_null());
    let list = c.call("connectors.list", json!({})).await.unwrap();
    for name in [ID, "whatsapp"] {
        let entry = list["connectors"].as_array().unwrap().iter().find(|v| v["id"] == name).unwrap();
        assert_eq!(entry["connected"], name == ID);
    }
    assert!(c.call("connections.settings", json!({"id":id,"config":{"port":"1234"}})).await.is_err());
    assert!(c.call("connections.repair", input.clone()).await.is_err());
    c.call("connections.remove", input.clone()).await.unwrap();
    assert_eq!(*m.deleted.lock().unwrap(), *m.names.lock().unwrap());
    assert!(c.call(PAIR, input.clone()).await.is_err());
    assert!(k.vault().get(&secret_name(&id, "api_key")).unwrap().is_none());
    let receipts = c.call("receipts.list", json!({})).await.unwrap();
    for response in [list, row, receipts, c.call("activity.list", json!({})).await.unwrap()] {
        for secret in [KEY, PNG, "private-provider-answer"] {
            assert!(!response.to_string().contains(secret));
        }
    }
    k.shutdown().await;
}

#[tokio::test]
async fn closing_the_panel_cannot_extend_the_deadline_or_adopt_an_existing_session() {
    let (m, port) = server().await;
    let k = common::kernel(None).await;
    let c = testkit::owner(&k);
    let id = start(&c, &port).await;
    m.status("WORKING", Some(PHONE));
    assert_eq!(c.call(PAIR, json!({"id":id})).await.unwrap()["state"], "expired");
    let next = start(&c, &port).await;
    m.status("SCAN_QR_CODE", None);
    c.call(PAIR, json!({"id":next})).await.unwrap();
    k.clock().advance(121 * SECOND);
    testkit::eventually("unused session deleted by the expiry job", || m.deleted.lock().unwrap().len() == 2)
        .await;
    m.status("WORKING", Some(PHONE));
    assert_eq!(c.call(PAIR, json!({"id":next})).await.unwrap()["state"], "expired");
    assert!(k.vault().get(&secret_name(&next, "api_key")).unwrap().is_none());
    assert_eq!(c.call("connections.get", json!({"id":next})).await.unwrap()["state"], "expired");
    k.shutdown().await;
}

#[tokio::test]
async fn cancellation_wins_over_a_late_success_and_a_failed_unlink_is_disclosed() {
    let (m, port) = server().await;
    let k = common::kernel(None).await;
    let c = testkit::owner(&k);
    let id = start(&c, &port).await;
    m.status("SCAN_QR_CODE", None);
    c.call(PAIR, json!({"id":id})).await.unwrap();
    m.status("WORKING", Some(PHONE));
    m.pause.store(true, Ordering::SeqCst);
    let step = c.call("connections.repair", json!({"id":id})).await.unwrap();
    let wait = c.call(PAIR, json!({"id":id}));
    let cancel = async {
        m.entered.notified().await;
        c.call("connections.remove", json!({"id":id,"review":step["removal_review"]})).await.unwrap();
        m.resume.notify_one();
    };
    let (late, ()) = tokio::join!(wait, cancel);
    assert!(late.is_err());
    assert_eq!(c.call("connections.get", json!({"id":id})).await.unwrap()["state"], "removed");
    m.pause.store(false, Ordering::SeqCst);
    m.fail_delete.store(true, Ordering::SeqCst);
    let second = start(&c, &port).await;
    link(&c, &m, &second).await;
    let error = c.call("connections.remove", json!({"id":second})).await.unwrap_err();
    assert!(error.message.contains("Linked devices"));
    assert!(c.call("connections.remove", json!({"id":second})).await.is_err());
    assert_eq!(m.deleted.lock().unwrap().len(), 2);
    assert!(k.vault().get(&secret_name(&second, "api_key")).unwrap().is_none());
    k.shutdown().await;
}

#[tokio::test]
async fn only_selected_post_link_text_enters_inbox_once_and_account_changes_block_import() {
    let (m, port) = server().await;
    let k = common::kernel(None).await;
    let c = testkit::owner(&k);
    let id = start(&c, &port).await;
    link(&c, &m, &id).await;
    k.clock().advance(10 * SECOND);
    let msg = |i: i64, from, body, me, media| json!({"id":format!("ref{i}"),"from":from,"body":body,"fromMe":me,"hasMedia":media,"timestamp":testkit::START/SECOND+i});
    *m.messages.lock().unwrap() = vec![
        msg(4, CHAT, "A fictional question", false, false),
        msg(1, CHAT, "Hello", false, false),
        msg(0, CHAT, "Old history", false, false),
        msg(2, CHAT, "Echo", true, false),
        msg(3, "1234567@g.us", "Group chat", false, false),
        msg(5, CHAT, "File caption", false, true),
        msg(6, "1234567@lid", "Another direct chat", false, false),
    ];
    let chats = c.call(CHATS, json!({"id":id})).await.unwrap();
    assert_eq!(chats["complete"], true);
    assert_eq!(chats["chats"].as_array().unwrap().len(), 2);
    assert!(!chats.to_string().contains("fictional question"));
    assert_eq!(c.call("inbox.threads", json!({})).await.unwrap(), json!([]));
    for bad in ["all", "../status", "1234567@g.us", "1234%40lid"] {
        assert!(c.call(IMPORT, json!({"id":id,"chat":bad})).await.is_err());
    }
    let input = json!({"id":id,"chat":CHAT});
    assert_eq!(c.call(IMPORT, input.clone()).await.unwrap()["added"], 2);
    assert_eq!(
        c.call(IMPORT, input.clone()).await.unwrap(),
        json!({"added":0,"duplicates":2,"complete":true})
    );
    let rows = c.call("inbox.threads", json!({"channel":ID})).await.unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["connection_id"], id);
    let tid = &rows[0]["id"];
    let thread = c.call("inbox.thread", json!({"id":tid})).await.unwrap();
    assert_eq!(thread["messages"][0]["text"], "Hello");
    assert_eq!(thread["messages"][1]["text"], "A fictional question");
    assert!(thread["route"].is_null());
    assert!(c.call("inbox.draft", json!({"thread_id":tid,"key":"draft","text":"A draft"})).await.is_err());
    m.status("WORKING", Some("12025550109@c.us"));
    assert_eq!(c.call(IMPORT, input).await.unwrap_err().code, Code::AuthRequired);
    assert_eq!(c.call("connections.get", json!({"id":id})).await.unwrap()["state"], "expired");
    k.shutdown().await;
}

#[tokio::test]
async fn the_key_qr_and_import_are_not_shared_with_other_callers_or_workspaces() {
    struct Levels;
    #[async_trait::async_trait]
    impl chausar_kernel::Module for Levels {
        fn name(&self) -> &'static str {
            "levels"
        }
        fn register(&self, s: &mut chausar_kernel::Setup) {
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
    let (m, port) = server().await;
    let k = testkit::kernel(vec![
        Box::new(chausar_connect::Connect::default()),
        Box::new(chausar_files::FilesModule::default()),
        Box::new(Levels),
    ])
    .await;
    let c = testkit::owner(&k);
    let id = start(&c, &port).await;
    let input = json!({"id":id});
    let other = c.call("workspaces.create", json!({"name":"Test studio","kind":"business"})).await.unwrap();
    let elsewhere = k.ctx(Actor::Owner, Some(other["id"].as_str().unwrap()));
    for (op, value) in [
        (PAIR, input.clone()),
        (CHATS, input.clone()),
        (IMPORT, json!({"id":id,"chat":CHAT})),
        (IMPORT, json!({"id":id,"chat":CHAT,"include_sent":true})),
        ("connections.remove", input.clone()),
        ("connections.repair", input.clone()),
        ("connections.finish", json!({"connection_id":id})),
    ] {
        assert_eq!(elsewhere.call(op, value).await.unwrap_err().code, Code::NotFound);
    }
    let other_id = start(&elsewhere, &port).await;
    assert_ne!(id, other_id);
    let names = m.names.lock().unwrap().clone();
    assert_ne!(names[0], names[1]);
    m.status("SCAN_QR_CODE", None);
    let mut denied = vec![k.ctx(Actor::system("test"), c.workspace().ok())];
    for (name, autonomy) in [
        ("suggest", Autonomy::Suggest),
        ("prepare", Autonomy::Prepare),
        ("limited", Autonomy::WithinLimits),
        ("autonomous", Autonomy::Autonomous),
    ] {
        let agent = testkit::agent(&k, name);
        assert_eq!(agent.autonomy().unwrap(), autonomy);
        denied.push(agent);
        denied.push(k.ctx(
            Actor::Workflow {
                workflow_id: "demo".into(),
                run_id: "demo".into(),
                step: None,
                reach: Some(Reach { autonomy, agents: vec![], tools: None, author: None }),
            },
            c.workspace().ok(),
        ));
    }
    for role in [Role::Viewer, Role::Member] {
        denied.push(k.ctx(Actor::Person { device_id: "test".into(), role }, c.workspace().ok()));
    }
    for actor in &denied {
        for (op, value) in [
            ("connections.start", json!({"connector":ID,"values":{"api_key":KEY,"port":port}})),
            ("connections.finish", json!({"connection_id":id})),
            ("connections.repair", input.clone()),
            ("connections.remove", input.clone()),
            (PAIR, input.clone()),
        ] {
            let error = actor.call(op, value).await.unwrap_err();
            assert!(matches!(error.code, Code::Denied | Code::NotFound), "{op} {error:?}");
        }
    }
    link(&c, &m, &id).await;
    let view = send::import(&c, &m, &id, "first").await;
    let request = send::request(&view, "Fictional");
    let checked = c.call(send::REVIEW, request.clone()).await.unwrap();
    let file_request = files::request(&c, &view).await;
    let checked_file = c.call(send::REVIEW, file_request.clone()).await.unwrap();
    assert!(elsewhere.call(send::REVIEW, request.clone()).await.is_err());
    assert!(elsewhere.call(send::SEND, checked.clone()).await.is_err());
    for actor in &denied {
        assert!(actor.call(send::REVIEW, request.clone()).await.is_err());
        assert!(actor.call(send::SEND, checked.clone()).await.is_err());
        assert!(actor.call(send::REVIEW, file_request.clone()).await.is_err());
        assert!(actor.call(send::SEND, checked_file.clone()).await.is_err());
        assert!(actor.call(CHATS, input.clone()).await.is_err());
        assert!(actor.call(IMPORT, json!({"id":id,"chat":CHAT})).await.is_err());
        assert!(actor.call(IMPORT, json!({"id":id,"chat":CHAT,"include_sent":true})).await.is_err());
        assert!(actor.call("connections.test", input.clone()).await.is_err());
        assert!(
            actor
                .call(
                    "inbox.send",
                    json!({
                        "channel":ID, "to":"+12025550102", "text":"Fictional", "key":"blocked"
                    })
                )
                .await
                .is_err()
        );
    }
    assert!(m.posts.lock().unwrap().is_empty());
    assert_eq!(c.call("approvals.list", json!({})).await.unwrap(), json!([]));
    elsewhere.call("connections.remove", json!({"id":other_id})).await.unwrap();
    assert_eq!(*m.deleted.lock().unwrap(), vec![names[1].clone()]);
    assert_eq!(c.call("connections.get", input).await.unwrap()["state"], "ready");
    k.shutdown().await;
}

#[tokio::test]
async fn no_custom_origin_or_session_and_wrong_key_can_be_corrected() {
    let (m, port) = server().await;
    let k = common::kernel(None).await;
    let c = testkit::owner(&k);
    for config in [json!({"base_url":"https://example.invalid"}), json!({"session":"existing"})] {
        assert!(c.call("connections.start", json!({"connector":ID,"config":config})).await.is_err());
    }
    let form = c.call("connections.start", json!({"connector":ID})).await.unwrap();
    let id = form["connection_id"].as_str().unwrap();
    for values in [
        json!({"api_key":KEY,"port":"8000/../../"}),
        json!({"api_key":KEY,"port":port,"session":"other"}),
        json!({"api_key":"invalid","port":port}),
    ] {
        let e = c.call("connections.finish", json!({"connection_id":id,"values":values})).await.unwrap_err();
        assert!(!format!("{e:?}").contains("private-provider-answer"));
        assert!(k.vault().get(&secret_name(id, "api_key")).unwrap().is_none());
    }
    c.call("connections.finish", json!({"connection_id":id,"values":{"api_key":KEY,"port":port}}))
        .await
        .unwrap();
    assert_eq!(m.names.lock().unwrap().len(), 1);
    link(&c, &m, id).await;
    m.status("SCAN_QR_CODE", None);
    assert_eq!(c.call("connections.test", json!({"id":id})).await.unwrap()["state"], "expired");
    k.shutdown().await;
}

#[tokio::test]
async fn a_phone_revocation_expires_the_link_without_reading_any_messages() {
    let (m, port) = server().await;
    let k = common::kernel(None).await;
    let c = testkit::owner(&k);
    let id = start(&c, &port).await;
    link(&c, &m, &id).await;
    testkit::eventually("initial health check scheduled its next run", || {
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
    m.status("FAILED", None);
    k.clock().advance(61 * SECOND);
    testkit::eventually("phone revocation detected", || {
        k.db().read(|db| Ok(chausar_connect::connection::get_any(db, &id)?.state)).unwrap()
            == chausar_connect::connection::ConnectionState::Expired
    })
    .await;
    assert!(c.call(CHATS, json!({"id":id})).await.is_err());
    assert!(c.call(PAIR, json!({"id":id})).await.unwrap()["state"] == "expired");
    c.call("connections.remove", json!({"id":id})).await.unwrap();
    assert_eq!(*m.deleted.lock().unwrap(), *m.names.lock().unwrap());
    k.shutdown().await;
}

#[tokio::test]
async fn unlink_while_reading_stops_import_and_leaves_inbox_empty() {
    let (m, port) = server().await;
    let k = common::kernel(None).await;
    let c = testkit::owner(&k);
    let id = start(&c, &port).await;
    link(&c, &m, &id).await;
    k.clock().advance(10 * SECOND);
    *m.messages.lock().unwrap() = vec![json!({"id":"late","from":CHAT,"body":"A late message",
        "fromMe":false,"hasMedia":false,"timestamp":testkit::START/SECOND+1})];
    m.pause.store(true, Ordering::SeqCst);
    let reading = c.call(IMPORT, json!({"id":id,"chat":CHAT}));
    let revoke = async {
        m.entered.notified().await;
        c.call("connections.remove", json!({"id":id})).await.unwrap();
        m.pause.store(false, Ordering::SeqCst);
        m.resume.notify_one();
    };
    let (late, ()) = tokio::join!(reading, revoke);
    assert!(late.is_err());
    assert_eq!(c.call("inbox.threads", json!({})).await.unwrap(), json!([]));
    k.shutdown().await;
}
