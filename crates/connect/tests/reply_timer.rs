//! A manual clock and a loopback Telegram double let us pause at the hand-off to the provider.
mod common;
use axum::extract::{Path, State};
use axum::routing::post;
use chausar_kernel::{Autonomy, Code, Kernel, Module, Setup, approval, testkit};
use common::{Outreach, connect, eventually, serve};
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::Notify;

#[derive(Default)]
struct Gate {
    allow: AtomicBool,
    hold: AtomicBool,
    release: Notify,
    sent: Mutex<Vec<String>>,
}

struct Permission(Arc<Gate>);
#[async_trait::async_trait]
impl Module for Permission {
    fn name(&self) -> &'static str {
        "test_permission"
    }
    fn register(&self, s: &mut Setup) {
        let gate = self.0.clone();
        s.autonomy(move |_, _, _| {
            Ok(if gate.allow.load(Ordering::SeqCst) { Autonomy::Autonomous } else { Autonomy::Prepare })
        });
    }
}

async fn endpoint(
    State(gate): State<Arc<Gate>>,
    Path((_, method)): Path<(String, String)>,
    body: axum::Json<Value>,
) -> axum::Json<Value> {
    let value = match method.as_str() {
        "getMe" => json!({"id":42,"is_bot":true,"first_name":"Fixture","username":"fixture_bot"}),
        "getUpdates" => json!([]),
        "sendMessage" => {
            assert_eq!(body["chat_id"], "777");
            let n = {
                let mut sent = gate.sent.lock().unwrap();
                sent.push(body["text"].as_str().unwrap().to_owned());
                sent.len()
            };
            if n > 1 && gate.hold.load(Ordering::SeqCst) {
                gate.release.notified().await;
            }
            json!({"message_id":100+n,"chat":{"id":777},"date":1})
        }
        _ => json!(true),
    };
    axum::Json(json!({"ok":true,"result":value}))
}

struct Case {
    k: Kernel,
    gate: Arc<Gate>,
    id: String,
    thread: String,
}

impl Case {
    async fn schedule(agent: bool) -> Self {
        let gate = Arc::new(Gate::default());
        gate.allow.store(true, Ordering::SeqCst);
        let url =
            serve(axum::Router::new().route("/{bot}/{method}", post(endpoint)).with_state(gate.clone()))
                .await;
        let k = testkit::kernel(vec![
            Box::new(chausar_connect::Connect::default()),
            Box::new(Outreach::default()),
            Box::new(Permission(gate.clone())),
        ])
        .await;
        let owner = testkit::owner(&k);
        connect(
            &owner,
            "telegram",
            json!({"token":"123:fixture"}),
            json!({"base_url":url,"long_poll_seconds":0,"poll_seconds":30,"timeout_seconds":10}),
        )
        .await;
        let first = owner
            .call("inbox.send", json!({"channel":"telegram","to":"777","text":"First","key":"first"}))
            .await
            .unwrap();
        let thread = first["message"]["thread_id"].as_str().unwrap().to_owned();
        let who = if agent { testkit::agent(&k, "agt_test") } else { owner };
        let follow=who.call("inbox.follow_up",json!({"thread_id":thread,"waiting_on":first["message"]["id"],"text":"Second","at":k.now()+60000})).await.unwrap();
        let id = follow["id"].as_str().unwrap().to_owned();
        Self { k, gate, id, thread }
    }
    fn state(&self) -> String {
        self.k
            .db()
            .read(|db| {
                Ok(db.query_row("SELECT state FROM inbox_followups WHERE id=?", [&self.id], |r| r.get(0))?)
            })
            .unwrap()
    }
    fn count(&self) -> usize {
        self.gate.sent.lock().unwrap().len()
    }
    async fn cancel(&self) -> chausar_kernel::Result<Value> {
        testkit::owner(&self.k).call("inbox.follow_up_cancel", json!({"id":self.id})).await
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_during_the_provider_call_never_claims_that_delivery_was_prevented() {
    let case = Case::schedule(false).await;
    case.gate.hold.store(true, Ordering::SeqCst);
    case.k.clock().advance(61_000);
    eventually("provider has received the message", || case.count() == 2).await;
    assert_eq!(case.cancel().await.unwrap_err().code, Code::NotAllowedNow);
    case.gate.release.notify_one();
    eventually("timer and receipt settled together", || case.state() == "sent").await;
    assert_eq!(case.count(), 2);
    case.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn queued_follow_up_has_a_single_owner_and_cancellation_discards_it() {
    for cancel in [true, false] {
        let case = Case::schedule(false).await;
        let owner = testkit::owner(&case.k);
        owner.call("inbox.settings_save", json!({"quiet_from":0,"quiet_to":23})).await.unwrap();
        // Model a change of quiet hours between the timer's check and inbox.send.
        // The actual send still goes through normal policy, routing and the outbox.
        let result=owner.call("inbox.send",json!({"thread_id":case.thread,"text":"Second","purpose":"follow_up","key":format!("followup:{}",case.id)})).await.unwrap();
        assert_eq!(result["state"], "queued", "{result}");
        assert_eq!(case.state(), "waiting");
        let dispatches: i64 = case
            .k
            .db()
            .read(|db| {
                Ok(db.query_row("SELECT COUNT(*) FROM jobs WHERE kind='inbox.dispatch'", [], |r| r.get(0))?)
            })
            .unwrap();
        assert_eq!(dispatches, 0);
        if cancel {
            case.cancel().await.unwrap();
        }
        let open = result["scheduled_for"].as_i64().unwrap();
        case.k.clock().advance(open - case.k.now() + 1000);
        eventually("timer finished", || case.state() != "waiting").await;
        let status: String = case
            .k
            .db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT state FROM inbox_outbox WHERE key=?",
                    [format!("followup:{}", case.id)],
                    |r| r.get(0),
                )?)
            })
            .unwrap();
        assert_eq!(status, if cancel { "discarded" } else { "sent" });
        assert_eq!(case.count(), if cancel { 1 } else { 2 });
        case.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn permission_tightens_after_scheduling_and_only_the_exact_approved_send_can_finish() {
    for (cancel, quiet) in [(true, false), (false, false), (false, true)] {
        let case = Case::schedule(true).await;
        case.gate.allow.store(false, Ordering::SeqCst);
        case.k.clock().advance(61_000);
        let question = || {
            case.k
                .db()
                .read(|db| {
                    Ok(db.query_row(
                        "SELECT send_approval_id FROM inbox_followups WHERE id=?",
                        [&case.id],
                        |r| r.get::<_, Option<String>>(0),
                    )?)
                })
                .unwrap()
        };
        eventually("due-time approval", || question().is_some() || case.state() != "waiting").await;
        let id = question().expect("asked for a fresh decision");
        assert_eq!(case.count(), 1);
        if cancel {
            case.cancel().await.unwrap();
        }
        if quiet {
            testkit::owner(&case.k)
                .call("inbox.settings_save", json!({"quiet_from":0,"quiet_to":23}))
                .await
                .unwrap();
        }
        let result = approval::answer(
            &testkit::owner(&case.k),
            approval::Answer {
                id: id.clone(),
                approve: true,
                note: None,
                remember: None,
                limits: None,
                input: None,
                seen: Some(testkit::seen(&id)),
            },
        )
        .await;
        if cancel {
            assert!(result.is_err());
            assert_eq!(case.state(), "stopped");
            assert_eq!(case.count(), 1);
        } else {
            result.unwrap();
            if quiet {
                let decision = || case.k.db().read(|db| approval::get(db, &id)).unwrap();
                eventually("approval delivered to timer", || {
                    decision().state == approval::ApprovalState::Done || case.state() != "waiting"
                })
                .await;
                assert_eq!(case.count(), 1);
                let result = decision().result.unwrap();
                assert_eq!(result["state"], "queued");
                let open = result["scheduled_for"].as_i64().unwrap();
                case.k.clock().advance(open - case.k.now() + 1000);
            }
            eventually("authorized message", || {
                case.state() != "waiting" || question().as_deref() != Some(&id)
            })
            .await;
            assert_eq!(case.state(), "sent", "approval was reused once");
            assert_eq!(case.count(), 2);
        }
        case.k.shutdown().await;
    }
}
