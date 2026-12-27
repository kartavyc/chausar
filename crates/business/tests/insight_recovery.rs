//! Power cuts around the same real insights.act call. Only the last adapter is
//! fictional. Its counter lives outside the database and survives both engines.
use chausar_business::{
    Business,
    insights::{InsightEvent, InsightMachine},
};
use chausar_kernel::{
    Actor, Clock, Code, Ctx, Dispatch, Effect, Kernel, Module, Op, Setup, machine::describe, testkit,
};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering::SeqCst},
};
use tokio::sync::Notify;

#[derive(Default)]
struct Adapter {
    calls: AtomicUsize,
    effects: AtomicUsize,
    ready: Notify,
}

struct Fake(Arc<Adapter>);
#[async_trait::async_trait]
impl Module for Fake {
    fn name(&self) -> &'static str {
        "fake"
    }

    fn register(&self, s: &mut Setup) {
        let adapter = self.0.clone();
        s.ops.add(
            Op::new(Effect::Send, "test.note", "Save a fictional note").input_says("the note"),
            move |c: Ctx, input: Value| {
                let a = adapter.clone();
                async move {
                    a.calls.fetch_add(1, SeqCst);
                    if input["stop"] == "before" {
                        a.ready.notify_one();
                        std::future::pending::<()>().await;
                    }
                    let receipt = c
                        .external("test.note", "note:sample", "Fictional note", json!({}), || async {
                            a.effects.fetch_add(1, SeqCst);
                            if input["stop"] == "during" {
                                a.ready.notify_one();
                                std::future::pending::<()>().await;
                            }
                            if input["stop"] == "unknown" {
                                return Dispatch::Unknown("Lost the answer".into());
                            }
                            Dispatch::Confirmed(json!({"id":"example"}))
                        })
                        .await?;
                    if input["stop"] == "after" {
                        a.ready.notify_one();
                        std::future::pending::<()>().await;
                    }
                    Ok(json!({"receipt":receipt.id}))
                }
            },
        );
    }
}

fn modules(a: &Arc<Adapter>) -> Vec<Box<dyn Module>> {
    vec![Box::new(Business), Box::new(Fake(a.clone()))]
}

async fn restart(k: &Kernel, a: &Arc<Adapter>) -> Kernel {
    let home = testkit::power_cut(k).home(k).await;
    let next = testkit::open(home, Clock::manual(k.now()), modules(a));
    next.start().await.unwrap();
    next
}

async fn raise(c: &Ctx, stop: &str) -> Value {
    let raised = c
        .call(
            "insights.raise",
            json!({
                "key":"sample", "kind":"sample", "fingerprint":"first", "severity":"low",
                "title":"Check a note", "body":"A fictional customer asked.", "evidence":[],
                "suggestion":{"op":"test.note","input":{"stop":stop},"title":"Save the note"}
            }),
        )
        .await
        .unwrap();
    json!({"id":raised["id"]})
}

async fn crash(stop: &str, expected: usize) {
    assert!(describe::<InsightMachine>().audit().is_empty());
    let a = Arc::new(Adapter::default());
    let k = testkit::kernel(modules(&a)).await;
    let c = testkit::owner(&k);
    let id = raise(&c, stop).await;
    let cut = {
        let action = c.call("insights.act", id.clone());
        tokio::pin!(action);
        tokio::select! {
            r = &mut action => panic!("operation should still be running: {r:?}"),
            _ = a.ready.notified() => {}
        }
        // The pinned action is still alive. Its cancellation cleanup has not run.
        let running = c.call("insights.list", json!({"states":["acting"]})).await.unwrap();
        assert_eq!(running[0]["id"], id["id"]);
        assert!(running[0]["result"]["attempt"]["id"].is_string());
        assert!(c.call("insights.act", id.clone()).await.is_err());
        testkit::power_cut(&k)
    };
    // Dropping the future also settles the still-live engine, independently of recovery.
    let cancelled = c.call("insights.list", json!({"states":["review"]})).await.unwrap();
    assert_eq!(cancelled[0]["id"], id["id"]);
    let home = cut.home(&k).await;
    let next = testkit::open(home, Clock::manual(k.now()), modules(&a));
    next.start().await.unwrap();
    let owner = testkit::owner(&next);
    let list = owner.call("insights.list", json!({})).await.unwrap();
    let item = &list[0];
    assert_eq!(item["id"], id["id"]);
    assert_eq!(item["state"], "review");
    assert_eq!(item["result"], cancelled[0]["result"]);
    let receipts = owner.call("receipts.list", json!({})).await.unwrap();
    match stop {
        "before" => assert!(receipts.as_array().unwrap().is_empty()),
        "during" => assert_eq!(receipts[0]["state"], "uncertain"),
        "after" => assert_eq!(receipts[0]["state"], "confirmed"),
        _ => unreachable!(),
    }
    assert_eq!(item["result"]["code"], "uncertain");
    assert!(item["result"]["recovery"].as_str().unwrap().contains("Activity"));
    let attempt = &item["result"]["attempt"];
    assert_eq!(attempt["op"], "test.note");
    assert!(attempt["id"].is_string());
    assert_eq!(attempt["input_sha256"].as_str().unwrap().len(), 64);
    let ws = owner.call("workspaces.create", json!({"name":"Second shop", "kind":"business"})).await.unwrap();
    let other = next.ctx(Actor::Owner, ws["id"].as_str());
    assert!(other.call("insights.list", json!({})).await.unwrap().as_array().unwrap().is_empty());
    assert_eq!(other.call("insights.act", id.clone()).await.unwrap_err().code, Code::NotFound);
    assert_eq!(owner.call("insights.act", id.clone()).await.unwrap_err().code, Code::Uncertain);
    owner.call("insights.scan", json!({})).await.unwrap();
    let again = restart(&next, &a).await;
    let owner = again.ctx(Actor::Owner, Some(c.workspace().unwrap()));
    let reviews = owner.call("insights.list", json!({"states":["review"]})).await.unwrap();
    assert_eq!(reviews[0]["result"], item["result"]);
    assert_eq!(owner.call("insights.act", id.clone()).await.unwrap_err().code, Code::Uncertain);
    let non_owner = again.ctx(
        Actor::Person { device_id: "paired".into(), role: chausar_kernel::Role::Member },
        Some(c.workspace().unwrap()),
    );
    for op in ["insights.resolve", "insights.dismiss"] {
        assert_eq!(non_owner.call(op, id.clone()).await.unwrap_err().code, Code::Denied);
    }
    let (op, state) =
        if expected == 0 { ("insights.dismiss", "dismissed") } else { ("insights.resolve", "done") };
    assert_eq!(owner.call(op, id.clone()).await.unwrap()["state"], state);
    assert!(owner.call("insights.act", id).await.is_err());
    assert_eq!(a.calls.load(SeqCst), 1);
    assert_eq!(a.effects.load(SeqCst), expected);
}

#[tokio::test]
async fn crash_before_dispatch_never_guesses_from_a_missing_receipt() {
    crash("before", 0).await;
}

#[tokio::test]
async fn crash_with_the_effect_in_flight_never_replays_it() {
    crash("during", 1).await;
}

#[tokio::test]
async fn crash_after_dispatch_does_not_mistake_a_substep_for_the_whole_operation() {
    crash("after", 1).await;
}

#[tokio::test]
async fn uncertain_response_is_not_a_retry_button() {
    let a = Arc::new(Adapter::default());
    let k = testkit::kernel(modules(&a)).await;
    let c = testkit::owner(&k);
    let id = raise(&c, "unknown").await;
    let err = c.call("insights.act", id.clone()).await.unwrap_err();
    assert_eq!(err.code, Code::Uncertain);
    let list = c.call("insights.list", json!({})).await.unwrap();
    assert_eq!(list[0]["state"], "review");
    assert_eq!(list[0]["result"]["receipt_id"], err.data.unwrap()["receipt_id"]);
    assert!(c.call("insights.act", id).await.is_err());
    assert_eq!(a.calls.load(SeqCst), 1);
    assert_eq!(a.effects.load(SeqCst), 1);
}

#[tokio::test]
async fn completed_attempt_stays_done_and_legacy_acting_rows_need_review() {
    let a = Arc::new(Adapter::default());
    for legacy in [false, true] {
        let k = testkit::kernel(modules(&a)).await;
        let c = testkit::owner(&k);
        let id = raise(&c, "normal").await;
        if legacy {
            c.write(|tx| tx.advance::<InsightMachine>(id["id"].as_str().unwrap(), InsightEvent::Act, None))
                .unwrap();
        } else {
            let done = c.call("insights.act", id.clone()).await.unwrap();
            assert!(done["result"]["output"]["receipt"].is_string());
        }
        let next = restart(&k, &a).await;
        let c = testkit::owner(&next);
        let state = if legacy { "review" } else { "done" };
        let list = c.call("insights.list", json!({"states":[state]})).await.unwrap();
        assert_eq!(list[0]["id"], id["id"]);
        assert!(c.call("insights.act", id).await.is_err());
        assert_eq!(a.calls.load(SeqCst), 1);
        assert_eq!(a.effects.load(SeqCst), 1);
    }
}
