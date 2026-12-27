mod common;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::{Json, Router, routing::put};
use chausar_agents::{
    conversation, message,
    types::{Part, Sender},
};
use chausar_kernel::{Actor, Role, testkit};
use chausar_providers::testkit::Scripted;
use common::{Desk, id};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
struct ServiceState {
    requests: Vec<(String, Option<Value>)>,
    copies: BTreeMap<String, Value>,
    purged: BTreeSet<String>,
    next_store: Option<StatusCode>,
}

struct Service {
    origin: String,
    state: Arc<Mutex<ServiceState>>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Service {
    fn drop(&mut self) {
        self.task.abort();
    }
}
impl Service {
    async fn start() -> Self {
        let state = Arc::new(Mutex::new(ServiceState::default()));
        let router = Router::new()
            .route("/v1/conversation-memory/{id}", put(store).delete(purge))
            .with_state(state.clone());
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        Self { origin, state, task }
    }
    fn next_store(&self, status: StatusCode) {
        self.state.lock().unwrap().next_store = Some(status);
    }
    fn requests(&self) -> Vec<(String, Option<Value>)> {
        self.state.lock().unwrap().requests.clone()
    }
}

async fn store(
    State(state): State<Arc<Mutex<ServiceState>>>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> StatusCode {
    let mut state = state.lock().unwrap();
    state.requests.push((id.clone(), Some(body.clone())));
    let response = state.next_store.take().unwrap_or(StatusCode::NO_CONTENT);
    if !state.purged.contains(&id) && response != StatusCode::TOO_MANY_REQUESTS {
        state.copies.insert(id, body);
    }
    response
}

async fn purge(State(state): State<Arc<Mutex<ServiceState>>>, Path(id): Path<String>) -> StatusCode {
    let mut state = state.lock().unwrap();
    state.requests.push((id.clone(), None));
    state.copies.remove(&id);
    state.purged.insert(id);
    StatusCode::NO_CONTENT
}

fn post(d: &Desk, chat: &str, sender: Sender, parts: Vec<Part>) -> String {
    let owner = d.owner();
    let ws = owner.workspace().unwrap();
    owner.write(|tx| message::insert(tx, message::NewMessage::new(ws, chat, &sender, parts))).unwrap()
}

fn selection(chat: &str, service: &Service, messages: &[&str]) -> Value {
    json!({ "id": chat, "origin": service.origin, "message_ids": messages })
}

async fn approve(d: &Desk, mut request: Value) -> Value {
    let review = d.ok("memory.service_review", request.clone()).await;
    request["reviewed"] = review["reviewed"].clone();
    request
}

async fn wait_for(d: &Desk, copy: &str, key: &str, value: &str) -> Value {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let list = d.ok("memory.service_copies", json!({})).await;
            let row = list.as_array().unwrap().iter().find(|row| row["id"] == copy).unwrap();
            if row[key] == value {
                return row.clone();
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("copy {copy} did not reach {key}={value}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn owner_review_sends_only_the_selected_visible_text_once_and_clear_keeps_local_memory() {
    let d = Desk::new(Scripted::echo()).await;
    let service = Service::start().await;
    let chat = d.chat().await;
    let message = post(
        &d,
        &chat,
        Sender::Owner,
        vec![Part::text("The orchard opens on Tuesday."), Part::note("Leave out this annotation.")],
    );
    let other = post(&d, &chat, Sender::Owner, vec![Part::text("Leave out this turn.")]);
    let sensitive = post(&d, &chat, Sender::Owner, vec![Part::text("Password is [synthetic example].")]);
    let secret = post(
        &d,
        &chat,
        Sender::Owner,
        vec![Part::text("Remember this vault marker: fictional-flamingo-marker.")],
    );
    d.owner()
        .write(|tx| {
            d.k.vault().put(tx, "fixture:marker", &chausar_kernel::Secret::new("fictional-flamingo-marker"))
        })
        .unwrap();
    let local = d.ok("memory.save", json!({"text":"The orchard opens on Tuesday."})).await;
    let turns = d.ok("memory.service_turns", json!({"id":chat})).await;
    assert_eq!(turns["turns"].as_array().unwrap().len(), 2);
    assert!(d.call("memory.service_review", selection(&chat, &service, &[&sensitive])).await.is_err());
    assert!(d.call("memory.service_review", selection(&chat, &service, &[&secret])).await.is_err());

    let request = approve(&d, selection(&chat, &service, &[&message])).await;
    let changed = json!({ "id": chat, "origin": service.origin, "message_ids": [other], "reviewed": request["reviewed"] });
    assert!(d.call("memory.service_share", changed).await.is_err());
    let changed = json!({ "id": chat, "origin": "https://fixture.invalid", "message_ids": [message], "reviewed": request["reviewed"] });
    assert!(d.call("memory.service_share", changed).await.is_err());
    assert!(service.requests().is_empty());

    let copy = id(&d.ok("memory.service_share", request.clone()).await);
    assert_eq!(d.ok("memory.service_share", request.clone()).await["id"], copy);
    wait_for(&d, &copy, "state", "sent").await;
    assert_eq!(
        service.requests(),
        [(
            copy.clone(),
            Some(json!({
                "turns": [{"role":"owner","text":"The orchard opens on Tuesday."}]
            }))
        )]
    );
    let receipts = d.ok("receipts.list", json!({})).await;
    let r = receipts.as_array().unwrap().iter().find(|r| r["tool"] == "memory.service_share").unwrap();
    assert_eq!(r["state"], "confirmed");
    assert_eq!(r["attempts"], 1);
    assert!(!r.to_string().contains("orchard"));

    d.ok("memory.service_clear", json!({"id":chat})).await;
    wait_for(&d, &copy, "state", "purged").await;
    assert_eq!(service.requests().last(), Some(&(copy.clone(), None)));
    assert!(service.state.lock().unwrap().copies.is_empty());
    assert!(d.call("memory.service_share", request).await.is_err());
    assert_eq!(
        d.ok("memory.why", json!({"id":local["id"]})).await["memory"]["text"],
        "The orchard opens on Tuesday."
    );
    assert_eq!(d.ok("messages.get", json!({"id":message})).await["id"], message);

    let again =
        id(&d.ok("memory.service_share", approve(&d, selection(&chat, &service, &[&message])).await).await);
    wait_for(&d, &again, "state", "sent").await;
    d.ok("conversations.clear", json!({"id":chat})).await;
    wait_for(&d, &again, "state", "purged").await;
    assert!(d.call("messages.get", json!({"id":message})).await.is_err());
    assert_eq!(d.ok("conversations.get", json!({"id":chat})).await["id"], chat);
    assert_eq!(
        d.ok("memory.why", json!({"id":local["id"]})).await["memory"]["text"],
        "The orchard opens on Tuesday."
    );

    let machine = d.k.machines().into_iter().find(|m| m.name == "conversation_memory_share").unwrap();
    assert!(machine.audit().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn other_readers_model_clients_and_agents_cannot_share_even_a_reviewed_selection() {
    let d = Desk::new(Scripted::echo()).await;
    let service = Service::start().await;
    let chat = d.chat().await;
    let message = post(&d, &chat, Sender::Owner, vec![Part::text("A synthetic plan.")]);
    let reviewed = approve(&d, selection(&chat, &service, &[&message])).await;
    let agent = d.agent("Esha").await;
    let owner = d.owner();
    let ws = owner.workspace().unwrap();
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        d.ok("agents.update", json!({"id":agent,"autonomy":level})).await;
        let agent = testkit::agent(&d.k, &agent);
        assert!(agent.call("memory.service_share", reviewed.clone()).await.is_err(), "{level}");
        assert!(agent.call("memory.service_turns", json!({"id":chat})).await.is_err(), "{level}");
    }
    for role in [Role::Viewer, Role::Member, Role::Owner] {
        let peer = d.k.ctx(Actor::Person { device_id: "other_reader".into(), role }, Some(ws));
        assert!(peer.call("memory.service_share", reviewed.clone()).await.is_err());
    }
    let other = d.chat().await;
    post(
        &d,
        &other,
        Sender::Person { device_id: "other_reader".into() },
        vec![Part::text("Their private plan.")],
    );
    let own = post(&d, &other, Sender::Owner, vec![Part::text("A reply in someone else's chat.")]);
    assert!(d.call("memory.service_review", selection(&other, &service, &[&own])).await.is_err());
    let client = owner
        .write(|tx| {
            conversation::insert(
                tx,
                ws,
                conversation::New {
                    title: "Model client".into(),
                    kind: conversation::ConversationKind::Direct,
                    agent_ids: std::slice::from_ref(&agent),
                    about: None,
                    parent: None,
                    origin: "model-client:fictional".into(),
                },
            )
        })
        .unwrap();
    let prompt = post(&d, &client, Sender::Owner, vec![Part::text("A prompt supplied by a model client.")]);
    assert!(d.call("memory.service_review", selection(&client, &service, &[&prompt])).await.is_err());
    assert!(service.requests().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn known_refusals_retry_after_restart_while_revocation_cancels_pending_delivery() {
    let d = Desk::new(Scripted::echo()).await;
    let service = Service::start().await;
    let chat = d.chat().await;
    let message = post(&d, &chat, Sender::Owner, vec![Part::text("A synthetic plan.")]);
    service.next_store(StatusCode::TOO_MANY_REQUESTS);
    let copy =
        id(&d.ok("memory.service_share", approve(&d, selection(&chat, &service, &[&message])).await).await);
    tokio::time::timeout(Duration::from_secs(10), async {
        while service.requests().is_empty() {
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .unwrap();
    wait_for(&d, &copy, "job_state", "queued").await;
    assert_eq!(service.requests().len(), 1);

    let d = d.restart().await;
    d.clock.advance(60_000);
    wait_for(&d, &copy, "state", "sent").await;
    assert_eq!(service.requests().len(), 2);
    assert_eq!(service.requests()[0], service.requests()[1]);

    let another = post(&d, &chat, Sender::Owner, vec![Part::text("A second synthetic plan.")]);
    // A held workspace keeps the reviewed copy queued until its job can run.
    let ws = d.owner().workspace().unwrap().to_string();
    d.k.db().write(|tx| chausar_kernel::hold::put(tx, &ws, chausar_kernel::hold::Why::Leaving)).unwrap();
    let pending =
        id(&d.ok("memory.service_share", approve(&d, selection(&chat, &service, &[&another])).await).await);
    let state = d.ok("memory.service_revoke", json!({"id":pending})).await;
    assert_eq!(state["state"], "stopped");
    d.k.db().write(|tx| chausar_kernel::hold::lift(tx, &ws)).unwrap();
    wait_for(&d, &pending, "job_state", "cancelled").await;
    assert_eq!(service.requests().len(), 2);
    d.ok("conversations.remove", json!({"id":chat})).await;
    wait_for(&d, &copy, "state", "purged").await;
    assert_eq!(service.requests().last(), Some(&(copy, None)));
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_deletion_purges_even_an_unconfirmed_copy_without_resending_it() {
    let d = Desk::new(Scripted::echo()).await;
    let service = Service::start().await;
    let agent = d.agent("Aman").await;
    let chat = id(&d.ok("conversations.create", json!({"agent_ids":[agent]})).await);
    let message = post(&d, &chat, Sender::Owner, vec![Part::text("A synthetic plan.")]);
    service.next_store(StatusCode::BAD_GATEWAY);
    let copy =
        id(&d.ok("memory.service_share", approve(&d, selection(&chat, &service, &[&message])).await).await);
    wait_for(&d, &copy, "state", "uncertain").await;
    d.ok("memory.service_retry", json!({"id":copy})).await;
    d.ok("agents.remove", json!({"id":agent})).await;
    wait_for(&d, &copy, "state", "purged").await;
    assert_eq!(service.requests().len(), 2);
    assert_eq!(service.requests().last(), Some(&(copy, None)));
    assert!(service.state.lock().unwrap().copies.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_completed_native_reply_can_be_selected_without_exporting_its_prompt() {
    let d = Desk::new(Scripted::echo()).await;
    let service = Service::start().await;
    let chat = d.chat().await;
    let sent = d.say(&chat, "The orchard opens on Tuesday.").await;
    d.until(sent["run_id"].as_str().unwrap(), "done").await;
    let page = d.ok("memory.service_turns", json!({"id":chat})).await;
    let reply = page["turns"].as_array().unwrap().iter().find(|t| t["role"] == "agent").unwrap();
    let approval = approve(&d, selection(&chat, &service, &[reply["id"].as_str().unwrap()])).await;
    let copy = id(&d.ok("memory.service_share", approval).await);
    wait_for(&d, &copy, "state", "sent").await;
    assert_eq!(
        service.requests(),
        [(
            copy,
            Some(json!({
                "turns": [{"role":"agent","text":reply["text"]}]
            }))
        )]
    );
}
