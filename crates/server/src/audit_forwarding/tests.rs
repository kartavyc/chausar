use super::*;
use crate::ServerModule;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::IntoResponse;
use axum::{Router, routing::post};
use chausar_kernel::{Actor, Autonomy, Clock, Home, Kernel, Module, Reach, Role, testkit};
use serde_json::Value;
use std::sync::Mutex as SyncMutex;

fn open(home: Home, clock: &Clock) -> Kernel {
    testkit::open(home, clock.clone(), vec![Box::new(ServerModule::default())])
}

fn event(k: &Kernel, workspace: Option<&str>, topic: &str, kind: &str) -> i64 {
    k.db()
        .write_as("fixture-private-actor", |tx| {
            tx.emit(NewEvent {
                workspace_id: workspace.map(str::to_owned),
                topic: topic.into(),
                kind: kind.into(),
                entity_id: "fixture-private-record".into(),
                data: json!({"private": "fixture-private-content"}),
            })
        })
        .unwrap()
}

#[test]
fn host_and_paired_session_changes_share_a_redacted_audit_action() {
    let k = open(testkit::temp_home(), &Clock::manual(testkit::START));
    for topic in ["account", "account_sessions"] {
        let seq = event(&k, None, topic, "updated");
        let item = k.db().read(|db| next_event(db, seq - 1, seq)).unwrap();
        assert_eq!(item, Some((seq, "account.settings_changed".into(), testkit::START)));
    }
}

fn current(k: &Kernel) -> Stream {
    k.db().read(stream).unwrap().unwrap()
}

async fn tick(k: &Kernel, id: &str) -> Outcome {
    forward(&k.ctx(Actor::system(JOB), None), id).await.unwrap()
}

#[derive(Default)]
struct Receiver {
    attempts: Vec<(String, Value)>,
    redirects: usize,
}

async fn fixture() -> (String, Arc<SyncMutex<Receiver>>, tokio::task::JoinHandle<()>) {
    async fn receive(
        State(receiver): State<Arc<SyncMutex<Receiver>>>,
        headers: HeaderMap,
        body: String,
    ) -> impl IntoResponse {
        assert_eq!(headers[header::CONTENT_TYPE], "application/x-ndjson");
        assert!(!headers.contains_key(header::AUTHORIZATION));
        assert_eq!(body.lines().count(), 1);
        assert!(body.ends_with('\n'));
        assert!(!body.contains("fixture-private"));
        let payload: Value = serde_json::from_str(&body).unwrap();
        let id = headers["idempotency-key"].to_str().unwrap().to_owned();
        assert_eq!(payload["id"], id);
        assert_eq!(payload.as_object().unwrap().len(), 3);
        let mut state = receiver.lock().unwrap();
        state.attempts.push((id, payload));
        if state.attempts.len() == 1 {
            // A redirect is a refusal. Its destination must never be attempted.
            (StatusCode::TEMPORARY_REDIRECT, [(header::LOCATION, "/redirected")])
        } else {
            (StatusCode::NO_CONTENT, [(header::LOCATION, "/unused")])
        }
    }
    async fn redirected(State(receiver): State<Arc<SyncMutex<Receiver>>>) {
        receiver.lock().unwrap().redirects += 1;
    }
    let state = Arc::new(SyncMutex::new(Receiver::default()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = Router::new()
        .route("/audit", post(receive))
        .route("/redirected", post(redirected))
        .with_state(state.clone());
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (format!("http://{addr}/audit"), state, server)
}

#[tokio::test]
async fn delivery_ages_commits_retries_and_resumes_without_forwarding_private_records() {
    let (url, receiver, server) = fixture().await;
    let clock = Clock::manual(testkit::START);
    let home = testkit::temp_home();
    let k = open(home.clone(), &clock);
    let owner = testkit::owner(&k);
    let base = json!({"destination": url});
    let off = owner.call(STATUS, json!({})).await.unwrap();
    assert_eq!(off["enabled"], false);
    let previous = event(&k, None, "devices", "paired");
    owner.call(ENABLE, base.clone()).await.unwrap();
    let id = current(&k).id;
    assert_eq!(current(&k).cursor, previous);
    assert_eq!(
        k.db()
            .read(|c| Ok(
                c.query_row("SELECT count(*) FROM jobs WHERE kind=?", [JOB], |r| r.get::<_, i64>(0))?
            ))
            .unwrap(),
        1
    );
    owner.call(ENABLE, base.clone()).await.unwrap();
    assert_eq!(current(&k).id, id);
    let other = format!("{url}/other");
    assert_eq!(owner.call(ENABLE, json!({"destination":other})).await.unwrap_err().code, Code::Conflict);

    let personal = testkit::first_workspace(&k);
    let held =
        owner.call("workspaces.create", json!({"name":"Held fixture","kind":"business"})).await.unwrap();
    let held_id = held["id"].as_str().unwrap();
    k.db().write(|tx| chausar_kernel::hold::put(tx, held_id, chausar_kernel::hold::Why::Leaving)).unwrap();
    event(&k, Some(&personal), "approvals", "created");
    event(&k, Some(held_id), "policies", "updated");
    event(&k, None, "messages", "created");
    let first = event(&k, None, "devices", "updated");
    tick(&k, &id).await;
    assert_eq!(current(&k).settled_through, first);

    // This row committed after the first snapshot, although its event time is earlier.
    let late = event(&k, None, "devices", "revoked");
    k.db()
        .write(|tx| {
            tx.execute("UPDATE events SET at=? WHERE seq=?", params![testkit::START - MINUTE, late])?;
            Ok(())
        })
        .unwrap();

    clock.advance(SETTLE - 1);
    tick(&k, &id).await;
    assert!(receiver.lock().unwrap().attempts.is_empty());
    clock.advance(1);
    tick(&k, &id).await;
    let failed = current(&k);
    assert_eq!(failed.failures, 1);
    assert_eq!(failed.cursor, previous);
    assert_eq!(receiver.lock().unwrap().redirects, 0);
    let retry = failed.retry_at.unwrap();
    drop(owner);
    drop(k);

    let k = open(home, &clock);
    tick(&k, &id).await;
    assert_eq!(receiver.lock().unwrap().attempts.len(), 1);
    clock.advance(retry - k.now());
    tick(&k, &id).await;
    assert_eq!(current(&k).cursor, first);
    {
        let state = receiver.lock().unwrap();
        assert_eq!(state.attempts.len(), 2);
        assert_eq!(state.attempts[0], state.attempts[1]);
        assert_eq!(state.attempts[0].1["action"], "device.access_changed");
    }
    tick(&k, &id).await;
    tick(&k, &id).await;
    assert_eq!(receiver.lock().unwrap().attempts.len(), 2);
    clock.advance(SETTLE);
    tick(&k, &id).await;
    assert_eq!(current(&k).cursor, late);
    {
        let state = receiver.lock().unwrap();
        assert_eq!(state.attempts.len(), 3);
        assert_eq!(state.attempts[2].1["action"], "device.revoked");
        assert_ne!(state.attempts[0].0, state.attempts[2].0);
    }

    let owner = testkit::owner(&k);
    event(&k, None, "devices", "paired");
    tick(&k, &id).await;
    owner.call(DISABLE, json!({})).await.unwrap();
    clock.advance(SETTLE);
    assert!(matches!(tick(&k, &id).await, Outcome::Done(_)));
    assert_eq!(receiver.lock().unwrap().attempts.len(), 3);
    assert!(k.vault().get(DESTINATION).unwrap().is_none());
    owner.call(ENABLE, base).await.unwrap();
    assert_ne!(current(&k).id, id);
    assert_eq!(receiver.lock().unwrap().attempts.len(), 3);
    server.abort();
}

#[tokio::test]
async fn worker_skips_a_newly_held_workspace_on_restart_and_delivers_the_next_event() {
    let (url, receiver, server) = fixture().await;
    let clock = Clock::manual(testkit::START);
    let home = testkit::temp_home();
    let k = open(home.clone(), &clock);
    let owner = testkit::owner(&k);
    let business =
        owner.call("workspaces.create", json!({"name":"Sample shop","kind":"business"})).await.unwrap();
    let ws = business["id"].as_str().unwrap();
    owner.call(ENABLE, json!({"destination":url})).await.unwrap();
    let initial = current(&k).cursor;
    event(&k, Some(ws), "policies", "updated");
    let last = event(&k, None, "devices", "revoked");

    // Let the registered job do the work, including scheduling its own retry.
    k.start().await.unwrap();
    testkit::eventually("worker observed both commits", || current(&k).settled_through >= last).await;
    assert!(receiver.lock().unwrap().attempts.is_empty());
    clock.advance(SETTLE);
    testkit::eventually("receiver refused the workspace event", || current(&k).failures == 1).await;
    let failed = current(&k);
    assert_eq!(failed.cursor, initial);
    let retry = failed.retry_at.unwrap();
    assert!(retry > k.now());
    k.db().write(|tx| chausar_kernel::hold::put(tx, ws, chausar_kernel::hold::Why::Leaving)).unwrap();
    k.shutdown().await;
    drop(owner);
    drop(k);

    clock.advance(retry - clock.now());
    let k = open(home, &clock);
    k.start().await.unwrap();
    testkit::eventually("worker passed the held event", || current(&k).cursor >= last).await;
    let status = testkit::owner(&k).call(STATUS, json!({})).await.unwrap();
    assert_eq!(status["failures"], 0);
    assert!(status["retry_at"].is_null());
    let attempts = receiver.lock().unwrap().attempts.clone();
    assert_eq!(attempts.len(), 2);
    let expected =
        [("permission.updated", ReceiptState::Failed), ("device.revoked", ReceiptState::Confirmed)];
    for ((id, payload), (action, state)) in attempts.iter().zip(expected) {
        assert_eq!(payload, &json!({"id":id,"action":action,"at":testkit::START}));
        let receipt = k
            .db()
            .read(|db| {
                let row: String = db.query_row(
                    "SELECT id FROM receipts WHERE tool=? AND key=?",
                    params![TOOL, format!("audit:{id}")],
                    |r| r.get(0),
                )?;
                external::get(db, &row)
            })
            .unwrap();
        assert_eq!(receipt.request, json!({"id":id}));
        assert_eq!(receipt.attempts, 1);
        assert_eq!(receipt.state, state);
    }
    k.shutdown().await;
    server.abort();
}

#[tokio::test]
async fn uncertain_receipt_stops_delivery_until_it_is_settled() {
    let (url, receiver, server) = fixture().await;
    let clock = Clock::manual(testkit::START);
    let k = open(testkit::temp_home(), &clock);
    let owner = testkit::owner(&k);
    owner.call(ENABLE, json!({"destination":url})).await.unwrap();
    let state = current(&k);
    let seq = event(&k, None, "devices", "paired");
    tick(&k, &state.id).await;
    clock.advance(SETTLE);
    let c = k.ctx(Actor::system(JOB), None);
    let event_id = hex::encode(Sha256::digest(format!("{}:{seq}", state.id)));
    let err = c
        .external(TOOL, &format!("audit:{event_id}"), "fixture audit event", json!({}), || async {
            Dispatch::Unknown("fixture disconnect".into())
        })
        .await
        .unwrap_err();
    assert_eq!(err.code, Code::Uncertain);
    tick(&k, &state.id).await;
    let blocked = current(&k);
    assert_eq!(blocked.cursor, state.cursor);
    let receipt = blocked.uncertain_receipt.unwrap();
    clock.advance(POLL);
    tick(&k, &state.id).await;
    assert_eq!(k.db().read(|db| external::get(db, &receipt)).unwrap().attempts, 1);

    owner.call("receipts.settle", json!({"id":receipt,"happened":true,"attempt":1})).await.unwrap();
    tick(&k, &state.id).await;
    assert_eq!(current(&k).cursor, seq);
    assert!(current(&k).uncertain_receipt.is_none());
    assert!(receiver.lock().unwrap().attempts.is_empty());
    server.abort();
}

#[tokio::test]
async fn only_the_local_owner_can_see_or_change_forwarding() {
    struct Authority(Autonomy);
    #[async_trait::async_trait]
    impl Module for Authority {
        fn name(&self) -> &'static str {
            "audit_fixture"
        }
        fn register(&self, s: &mut Setup) {
            let level = self.0;
            s.autonomy(move |_, _, _| Ok(level));
        }
    }

    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let k = testkit::open(
            testkit::temp_home(),
            Clock::manual(testkit::START),
            vec![Box::new(ServerModule::default()), Box::new(Authority(level))],
        );
        let ws = testkit::first_workspace(&k);
        let owner = testkit::owner(&k);
        let workflow = Actor::Workflow {
            workflow_id: "fixture_workflow".into(),
            run_id: "fixture_run".into(),
            step: None,
            reach: Some(Reach { autonomy: level, agents: vec![], tools: None, author: None }),
        };
        for actor in [
            testkit::agent(&k, "fixture_agent"),
            k.ctx(workflow, Some(&ws)),
            k.ctx(Actor::Person { device_id: "member".into(), role: Role::Member }, Some(&ws)),
            k.ctx(Actor::Person { device_id: "viewer".into(), role: Role::Viewer }, Some(&ws)),
            owner.clone().with_device(Some("fixture_owner_phone"), true),
            owner.clone().with_remote_origin(true),
            k.ctx(Actor::system(JOB), None),
        ] {
            for (op, input) in [
                (ENABLE, json!({"destination":"http://127.0.0.1:9/audit"})),
                (STATUS, json!({})),
                (DISABLE, json!({})),
            ] {
                assert_eq!(actor.call(op, input).await.unwrap_err().code, Code::Denied, "{op}");
            }
        }
        assert_eq!(owner.call(STATUS, json!({})).await.unwrap()["enabled"], false);
    }
}

#[test]
fn destination_requires_https_or_loopback_and_disallows_url_credentials() {
    for url in [
        "",
        "http://example.invalid/audit",
        "file:///local",
        "https://fixture-user@example.invalid",
        "https://example.invalid/audit?parameter=fixture",
        "https://example.invalid/audit#fixture",
    ] {
        assert!(destination(url).is_err(), "{url}");
    }
    assert!(destination("https://example.invalid/audit").is_ok());
    assert!(destination("http://[::1]:9/audit").is_ok());
}
