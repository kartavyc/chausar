//! Settings changes against local fixtures, without a real model or tool action.

#[path = "common/acp_permission.rs"]
mod acp_permission;
mod common;

use chausar_kernel::{Code, Error, Result, testkit};
use chausar_providers::runtime::{Capabilities, Ended, ModelInfo, Runtime, TurnEvent, TurnRequest};
use chausar_providers::testkit::{PROVIDER, Scripted};
use chausar_providers::{PrivateDir, ProviderHub, claude};
use common::{Desk, id, text};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{Notify, mpsc};

type ObservedTurn = (bool, bool, Option<String>, String);

#[derive(Default)]
struct Native {
    actions: AtomicUsize,
    cancelled: Notify,
    exit: Notify,
    turns: Mutex<Vec<ObservedTurn>>,
    stall_reviewer: bool,
    reviewing: Notify,
}

#[async_trait::async_trait]
impl Runtime for Native {
    fn capabilities(&self) -> Capabilities {
        Capabilities { executes: true, ..Scripted::echo().capabilities() }
    }

    async fn models(&self) -> Result<Vec<ModelInfo>> {
        Scripted::echo().models().await
    }

    async fn turn(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        let input = format!("{:?}", req.input);
        self.turns.lock().unwrap().push((req.own_tools, req.network, req.session, input.clone()));
        let reviewer = self.stall_reviewer && req.system.starts_with("You check finished work");
        if reviewer {
            assert!(!req.own_tools && !req.network);
            self.reviewing.notify_one();
            self.exit.notified().await;
            return Ok(Ended {
                data: Some(json!({"findings":[{"number":1,"met":true,"evidence":"Sample checked"}]})),
                ..Default::default()
            });
        }
        if req.own_tools && input.contains("Original sample action") {
            // No provider tool events, as with a program that acts before it reports progress.
            self.actions.fetch_add(1, SeqCst);
            req.cancel.cancelled().await;
            self.cancelled.notify_one();
            self.exit.notified().await;
            let _ = events
                .send(TurnEvent::Started { session: Some("revoked-session".into()), model: None })
                .await;
            return Err(Error::new(Code::Cancelled, "Sample program stopped."));
        }
        Ok(Ended {
            text: "Sample answer".into(),
            session: Some("sample-session".into()),
            ..Default::default()
        })
    }
}

fn revocations(d: &Desk, run: &str) -> Vec<Value> {
    d.k.db()
        .events_after(0, 10_000)
        .unwrap()
        .into_iter()
        .filter(|e| e.topic == "runs" && e.kind == "native_tools_revoked" && e.entity_id == run)
        .map(|e| e.data.clone())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unreported_native_action_needs_review_and_queued_work_cannot_slip_past_the_change() {
    let native = Arc::new(Native::default());
    let hub = ProviderHub::empty();
    hub.add(claude::ID, "Sample Claude", native.clone());
    let d = Desk::on(hub, Scripted::echo()).await;
    let agent = id(&d.lead().await);
    d.ok("agents.update", json!({"id":agent,"provider_id":claude::ID,"autonomy":"prepare","network":true}))
        .await;
    let chat = d.chat().await;
    let initial = text(&d.say(&chat, "An earlier sample question").await, "run_id");
    d.until(&initial, "done").await;
    let current = text(&d.say(&chat, "Original sample action").await, "run_id");
    testkit::eventually("local action began", || native.actions.load(SeqCst) == 1).await;
    let held = d
        .ok("messages.send", json!({"conversation_id":chat,"mode":"queue","text":"Queued before the stop"}))
        .await;
    let live = d.k.ext::<chausar_agents::run::live::Live>().unwrap();
    let permits = live.permits.available_permits().try_into().unwrap();
    let block = live.permits.clone().acquire_many_owned(permits).await.unwrap();
    let another_chat = d.chat().await;
    let later = text(&d.say(&another_chat, "A separate sample question").await, "run_id");
    assert_eq!(d.until(&later, "working").await["autonomy"], "prepare");
    let lowering = tokio::spawn({
        let owner = d.owner();
        let agent = agent.clone();
        async move { owner.call("agents.update", json!({"id":agent,"autonomy":"suggest"})).await }
    });
    tokio::time::timeout(Duration::from_secs(8), native.cancelled.notified()).await.unwrap();
    assert!(!lowering.is_finished());
    drop(block);
    assert_eq!(native.turns.lock().unwrap().len(), 2);
    let current_run = d.until(&current, "failed").await;
    assert_eq!(current_run["error"]["code"], "uncertain");
    assert_eq!(current_run["error"]["data"]["review_run"], current);
    let history = d.ok("messages.list", json!({"conversation_id":chat})).await.to_string();
    assert!(history.contains("A tool may have acted before the agent’s autonomy was lowered."));
    assert_eq!(d.ok("messages.queue", json!({"conversation_id":chat})).await[0]["id"], held["message_id"]);
    assert_eq!(d.ok("messages.queue", json!({"conversation_id":chat})).await[0]["state"], "after_stop");
    assert_eq!(
        revocations(&d, &current),
        [json!({"turn":1,"agent_id":agent,"autonomy":"suggest","review_required":true})]
    );
    assert_eq!(
        d.call("runs.resume", json!({"id":current,"note":"  "})).await.unwrap_err().code,
        Code::Uncertain
    );
    native.exit.notify_one();
    assert_eq!(lowering.await.unwrap().unwrap()["autonomy"], "suggest");
    d.ok("agents.update", json!({"id":agent,"autonomy":"suggest"})).await;
    assert_eq!(revocations(&d, &current).len(), 1);
    d.until(&later, "done").await;
    d.ok("runs.resume", json!({"id":current,"note":"I checked the sample. Only describe what remains."}))
        .await;
    d.until(&current, "done").await;
    assert_eq!(native.actions.load(SeqCst), 1);
    {
        let turns = native.turns.lock().unwrap();
        assert_eq!(turns.len(), 4);
        assert_eq!(turns[1].2.as_deref(), Some("sample-session"));
        assert!(
            turns[2..].iter().all(|(tools, network, session, _)| !tools && !network && session.is_none())
        );
        assert!(turns[3].3.contains("I checked the sample"));
        assert!(!turns[3].3.contains("Original sample action"));
    }
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_read_only_review_never_acquires_native_tools_during_an_autonomy_change() {
    let native = Arc::new(Native { stall_reviewer: true, ..Default::default() });
    let hub = ProviderHub::empty();
    hub.add(claude::ID, "Sample Claude", native.clone());
    let d = Desk::on(hub, Scripted::echo()).await;
    let agent = id(&d.lead().await);
    let task = d
        .ok(
            "tasks.create",
            json!({"title":"Review the sample document","agent_id":agent,
        "criteria":["The sample document is clear"]}),
        )
        .await;
    tokio::time::timeout(Duration::from_secs(8), native.reviewing.notified()).await.unwrap();
    let task = d.ok("tasks.get", json!({"id":task["id"]})).await;
    let run = text(&task, "run_id");
    assert_eq!(d.run(&run).await["state"], "checking");
    d.ok("agents.update", json!({"id":agent,"autonomy":"suggest"})).await;
    assert_eq!(d.run(&run).await["state"], "checking");
    native.exit.notify_one();
    d.until(&run, "done").await;
    assert!(revocations(&d, &run).is_empty());
    assert_eq!(native.actions.load(SeqCst), 0);
    let turns = native.turns.lock().unwrap().clone();
    assert_eq!(turns.len(), 2);
    assert!(turns[0].0, "the worker could use native tools");
    assert!(!turns[1].0 && !turns[1].1 && turns[1].2.is_none());
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lower_non_suggest_level_withdraws_a_live_acp_permission() {
    acp_downgrade(PermissionStage::Pending).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lower_level_settles_a_native_permission_awaiting_validation() {
    acp_downgrade(PermissionStage::Queued).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dispatched_acp_permission_stays_uncertain_after_the_downgrade() {
    acp_downgrade(PermissionStage::Dispatched).await;
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PermissionStage {
    Pending,
    Queued,
    Dispatched,
}

async fn acp_downgrade(stage: PermissionStage) {
    let place = PrivateDir::new().unwrap();
    let hub = ProviderHub::empty();
    hub.add(PROVIDER, "Sample ACP", acp_permission::runtime("command-stall", &place));
    let d = Desk::on(hub, Scripted::echo()).await;
    if stage == PermissionStage::Queued {
        d.k.db()
            .write(|tx| {
                tx.execute_batch(
                    "CREATE TRIGGER pause_validation AFTER INSERT ON jobs WHEN NEW.kind='kernel.approved_call'
                     BEGIN UPDATE jobs SET run_at=NEW.run_at+60000 WHERE id=NEW.id; END",
                )?;
                Ok(())
            })
            .unwrap();
    }
    let agent = id(&d.lead().await);
    d.ok("agents.update", json!({"id":agent,"autonomy":"autonomous"})).await;
    let run = text(&d.say(&d.chat().await, "Run a sample").await, "run_id");
    let card = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let pending = d.ok("approvals.list", json!({"state":"pending"})).await;
            if let Some(card) = pending.as_array().unwrap().first() {
                break card.clone();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let seen = testkit::seen(&card["id"]);
    let answer = json!({"id":card["id"],"seen":seen,"approve":true});
    let dispatched = stage == PermissionStage::Dispatched;
    if stage != PermissionStage::Pending {
        assert_eq!(d.ok("approvals.answer", answer.clone()).await["state"], "approved");
    }
    if dispatched {
        testkit::eventually("fixture received allow_once", || {
            std::fs::read_to_string(place.path().join("outcome")).is_ok_and(|s| s == "yes")
        })
        .await;
    }
    d.ok("agents.update", json!({"id":agent,"autonomy":"prepare"})).await;
    let failed = d.until(&run, "failed").await;
    assert_eq!(failed["error"]["code"], "uncertain");
    assert_eq!(failed["turn"], 1);
    if !dispatched {
        let approval = d.ok("approvals.get", json!({"id":card["id"]})).await;
        if stage == PermissionStage::Queued {
            assert_eq!(approval["state"], "failed");
            assert_eq!(approval["result"]["code"], "denied");
            let key = format!("approved:{}", id(&card));
            d.clock.advance(60_000);
            testkit::eventually("revoked validation leaves the queue", || {
                d.k.db()
                    .read(|db| {
                        Ok(db
                            .prepare_cached("SELECT 1 FROM jobs WHERE dedupe=? AND state='done'")?
                            .exists([&key])?)
                    })
                    .unwrap()
            })
            .await;
            assert_eq!(d.ok("approvals.get", json!({"id":card["id"]})).await["result"], approval["result"]);
        } else {
            assert_eq!(approval["state"], "withdrawn");
        }
        assert!(d.call("approvals.answer", answer).await.is_err());
        assert_ne!(std::fs::read_to_string(place.path().join("outcome")).ok().as_deref(), Some("yes"));
        assert!(!place.path().join("acted").exists());
    }
    assert_eq!(
        revocations(&d, &run),
        [json!({"turn":1,"agent_id":agent,"autonomy":"prepare","review_required":true})]
    );
    assert_eq!(
        d.k.db()
            .events_after(0, 10_000)
            .unwrap()
            .iter()
            .any(|e| e.entity_id == run && e.kind == "native_action_dispatching"),
        dispatched
    );
    d.k.shutdown().await;
}
