mod common;

use chausar_kernel::approval::{self, Approval, ApprovalState};
use chausar_kernel::{Actor, Code, Ctx, Error, Kernel, NewEvent, Result, testkit};
use chausar_providers::runtime::{Capabilities, Ended, ModelInfo, Runtime, TurnEvent, TurnRequest};
use chausar_providers::testkit::{PROVIDER, Scripted, Step};
use chausar_providers::{ProviderHub, claude};
use common::{Desk, id, text};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

const PROPOSE: &str = "agents.propose_profile";
const DEADLINE: Duration = Duration::from_secs(8);

struct Running {
    run: String,
    cancel: CancellationToken,
    exit: oneshot::Sender<()>,
}

struct Native(mpsc::UnboundedSender<Running>);

#[async_trait::async_trait]
impl Runtime for Native {
    fn capabilities(&self) -> Capabilities {
        Capabilities { executes: true, ..Scripted::echo().capabilities() }
    }

    async fn models(&self) -> Result<Vec<ModelInfo>> {
        Scripted::echo().models().await
    }

    async fn turn(&self, req: TurnRequest, _: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        assert!(req.own_tools);
        let (exit, release) = oneshot::channel();
        let _ = self.0.send(Running { run: req.run_id, cancel: req.cancel, exit });
        let _ = release.await;
        Err(Error::new(Code::Cancelled, "The sample program stopped."))
    }
}

fn approval(k: &Kernel, id: &str) -> Approval {
    k.db().read(|db| approval::get(db, id)).unwrap()
}

async fn proposer(d: &Desk) -> Ctx {
    let author = id(&d.ok("agents.create", json!({"name":"Sample proposer","provider_id":PROVIDER})).await);
    d.brain.then([Step::Hang]);
    let chat = id(&d.ok("conversations.create", json!({"agent_ids":[author]})).await);
    let run = text(&d.say(&chat, "Review this profile change.").await, "run_id");
    testkit::eventually("the proposer is running", || d.brain.seen().iter().any(|turn| turn.run_id == run))
        .await;
    d.k.ctx(Actor::Agent { agent_id: author, run_id: run }, Some(d.owner().workspace().unwrap()))
}

fn demotion(target: &str) -> Value {
    json!({"id":target,"changes":{"autonomy":"suggest"}})
}

async fn request(proposer: &Ctx, input: Value) -> String {
    let error = proposer.call(PROPOSE, input).await.unwrap_err();
    assert_eq!(error.code, Code::ApprovalRequired, "{error:?}");
    text(&error.data.unwrap(), "approval_id")
}

async fn proposal(proposer: &Ctx, target: &str) -> String {
    request(proposer, demotion(target)).await
}

async fn approve(d: &Desk, id: &str) {
    let decision = d.ok("approvals.answer", json!({"id":id,"seen":testkit::seen(id),"approve":true})).await;
    assert_eq!(decision["state"], "approved");
}

async fn draining() -> (Desk, Running, String, String) {
    let (started, mut running) = mpsc::unbounded_channel();
    let brain = Scripted::echo();
    let hub = ProviderHub::empty();
    hub.add(PROVIDER, "Sample writer", brain.clone());
    hub.add(claude::ID, "Sample native program", Arc::new(Native(started)));
    let d = Desk::on(hub, brain).await;
    let target = id(&d
        .ok(
            "agents.create",
            json!({
                "name":"Sample worker", "provider_id":claude::ID, "autonomy":"autonomous"
            }),
        )
        .await);
    let chat = id(&d.ok("conversations.create", json!({"agent_ids":[target]})).await);
    let run = text(&d.say(&chat, "Sample native work.").await, "run_id");
    let program = timeout(DEADLINE, running.recv()).await.unwrap().unwrap();
    assert_eq!(program.run, run);
    let card = proposal(&proposer(&d).await, &target).await;
    approve(&d, &card).await;
    timeout(DEADLINE, program.cancel.cancelled()).await.unwrap();
    assert_eq!(approval(&d.k, &card).state, ApprovalState::Approved);
    assert_eq!(d.run(&run).await["state"], "failed");
    (d, program, target, card)
}

async fn wait_for_replay(k: &Kernel, card: &str) {
    let key = format!("approval:{card}");
    let sql = "SELECT 1 FROM jobs WHERE kind='kernel.approved_call' AND state='waiting' AND wait_for=?";
    testkit::eventually("approval replay is waiting for the active drain", || {
        k.db().read(|db| Ok(db.prepare(sql)?.exists([&key])?)).unwrap()
    })
    .await;
}

async fn assert_recovered(d: &Desk, run: &str, target: &str, card: &str) {
    testkit::eventually("the committed approval is recovered", || {
        approval(&d.k, card).state == ApprovalState::Done
    })
    .await;
    assert_eq!(approval(&d.k, card).result, Some(json!({"ok":true})));
    assert_eq!(d.run(run).await["state"], "failed");
    assert_eq!(d.ok("agents.get", json!({"id":target})).await["autonomy"], "suggest");
    let events = d.k.db().events_after(0, 10_000).unwrap();
    assert_eq!(
        events.iter().filter(|e| e.entity_id == target && e.topic == "agents" && e.kind == "updated").count(),
        1
    );
    assert_eq!(events.iter().filter(|e| e.entity_id == run && e.kind == "native_tools_revoked").count(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crash_during_native_drain_recovers_the_profile_approval_once() {
    let (d, program, target, card) = draining().await;
    let d = d.crash().await;
    assert_recovered(&d, &program.run, &target, &card).await;
    let _ = program.exit.send(());
    d.k.shutdown().await;
}

#[test]
fn a_graceful_shutdown_during_native_drain_recovers_the_profile_approval_once() {
    let old = tokio::runtime::Runtime::new().unwrap();
    let (d, program, target, card) = old.block_on(async {
        let (d, program, target, card) = draining().await;
        d.k.shutdown().await;
        let pending = approval(&d.k, &card);
        assert_eq!(pending.state, ApprovalState::Approved);
        assert_eq!(pending.result, None);
        assert!(!program.exit.is_closed());
        (d, program, target, card)
    });
    // End the old runtime so only the durable records can settle the approval after restart.
    drop(old);
    let Desk { home, clock, brain, world, .. } = d;
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let k = testkit::open(home.clone(), clock.clone(), common::modules(&brain, &world));
        k.start().await.unwrap();
        let d = Desk { k, home, clock, brain, world };
        assert_recovered(&d, &program.run, &target, &card).await;
        d.k.shutdown().await;
    });
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_kernel_cannot_settle_a_profile_approval_while_the_program_drains() {
    let (d, program, _, card) = draining().await;
    let second = testkit::open(d.home.clone(), d.clock.clone(), common::modules(&d.brain, &d.world));
    second.start().await.unwrap();
    wait_for_replay(&second, &card).await;
    assert_eq!(approval(&second, &card).state, ApprovalState::Approved);
    program.exit.send(()).unwrap();
    testkit::eventually("the live drain settles the approval", || {
        approval(&second, &card).state == ApprovalState::Done
    })
    .await;
    assert_eq!(approval(&second, &card).result, Some(json!({"ok":true})));
    second.shutdown().await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_foreign_commit_marker_cannot_rescue_a_stale_profile_approval() {
    let d = Desk::new(Scripted::echo()).await;
    let target = id(&d.ok("agents.create", json!({"name":"Sample worker","autonomy":"autonomous"})).await);
    d.clock.advance(1);
    let foreign = id(&d.ok("workspaces.create", json!({"name":"Other sample team","kind":"business"})).await);
    let other = d.k.ctx(Actor::Owner, Some(&foreign));
    let foreign_agent = id(&other.call("agents.create", json!({"name":"Other worker"})).await.unwrap());
    let author = proposer(&d).await;
    assert_eq!(author.call(PROPOSE, demotion(&foreign_agent)).await.unwrap_err().code, Code::NotFound);
    let card = proposal(&author, &target).await;

    let path = d.home.dir("approval-locks").unwrap().join(hex::encode(Sha256::digest(&card)));
    let lock = File::create(path).unwrap();
    lock.try_lock().unwrap();
    approve(&d, &card).await;
    wait_for_replay(&d.k, &card).await;
    d.ok("agents.update", json!({"id":target,"name":"Edited after review"})).await;
    let approved = approval(&d.k, &card);
    let digest = approval::request_digest(
        &approved.workspace_id,
        &serde_json::to_string(&approved.actor).unwrap(),
        PROPOSE,
        &approved.input,
    );
    d.k.db()
        .write(|tx| {
            tx.emit(NewEvent::new(
                &foreign,
                "approvals",
                "profile_proposal_committed",
                &card,
                json!({
                    "agent_id": target,
                    "review": approved.facts.bound,
                    "request": digest,
                }),
            ))?;
            Ok(())
        })
        .unwrap();
    drop(lock);
    d.clock.advance(2_000);
    testkit::eventually("the stale approval fails", || approval(&d.k, &card).state == ApprovalState::Failed)
        .await;
    assert_eq!(approval(&d.k, &card).result.unwrap()["code"], "conflict");
    assert_eq!(d.ok("agents.get", json!({"id":target})).await["autonomy"], "autonomous");
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_exact_partial_review_changes_only_the_proposed_profile_fields() {
    let d = Desk::new(Scripted::echo()).await;
    let agent = d
        .ok(
            "agents.create",
            json!({
                "name":"Sample worker", "provider_id":PROVIDER, "model":"scripted-1", "effort":"high"
            }),
        )
        .await;
    let target = id(&agent);
    let rgba = "eac571ff".repeat(96 * 96);
    let portrait = d.ok("agents.set_portrait", json!({"id":target,"previous":"","rgba":rgba})).await;
    let author = proposer(&d).await;
    let input = json!({
        "id":target,
                "changes":{"role":"Dispatch coordinator", "ai":{"provider_id":PROVIDER,"model":"scripted-1"},
                    "avatar_color":"#3366ff", "tools":["fixture.find"], "notify":"nothing"},
        "deferred":["portrait","further_access","personal_notifications"]
    });
    let card = request(&author, input.clone()).await;
    let pending = approval(&d.k, &card);
    assert_eq!(pending.input, input);
    assert_eq!(pending.facts.shown.iter().filter(|line| line.label == "Still to do").count(), 3);
    assert!(pending.facts.shown.iter().any(|line| line.label == "Reasoning effort"
        && line.before.as_deref() == Some("high")
        && line.text.is_empty()));
    let read = || d.ok("agents.get", json!({"id":target}));
    assert_eq!(read().await["effort"], "high");
    assert_eq!(d.call(PROPOSE, input).await.unwrap_err().code, Code::Denied);

    approve(&d, &card).await;
    testkit::eventually("the owner’s exact proposal is saved", || {
        approval(&d.k, &card).state == ApprovalState::Done
    })
    .await;
    let saved = read().await;
    assert_eq!(saved["role"], "Dispatch coordinator");
    assert_eq!(saved["provider_id"], PROVIDER);
    assert_eq!(saved["model"], "scripted-1");
    assert!(saved["effort"].is_null());
    assert_eq!(saved["tools"], json!(["fixture.find"]));
    assert_eq!(saved["notify"], "nothing");
    assert_eq!(saved["portrait"], portrait);
    assert_eq!(saved["avatar"]["color"], "#3366ff");
    for field in ["name", "instructions", "autonomy", "network", "extra_dirs", "browser_profile"] {
        assert_eq!(saved[field], agent[field], "unexpected change to {field}");
    }
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn unsupported_or_ambiguous_changes_do_not_create_a_partial_save() {
    let d = Desk::new(Scripted::echo()).await;
    let target = id(&d.ok("agents.create", json!({"name":"Sample worker"})).await);
    let author = proposer(&d).await;
    for input in [
        json!({"id":target,"changes":{},"deferred":["portrait"]}),
        json!({"id":target,"changes":{"role":"Dispatch","ai":{},"model":"scripted-1"}}),
        json!({"id":target,"changes":{"role":"Dispatch","tools":["fixture.*"]}}),
        json!({"id":target,"changes":{"role":"Dispatch","member_notify":"nothing"}}),
        json!({"id":target,"changes":{"role":"Dispatch","ai":{"api_key":"invented"}}}),
    ] {
        assert_eq!(author.call(PROPOSE, input).await.unwrap_err().code, Code::InvalidInput);
    }
    assert_eq!(d.ok("approvals.list", json!({})).await, json!([]));
    let card = request(&author, json!({"id":target,"changes":{"role":"Dispatch"}})).await;
    let rejected = d.ok("approvals.answer", json!({"id":card,"approve":false})).await;
    assert_eq!(rejected["state"], "declined");
    assert_ne!(d.ok("agents.get", json!({"id":target})).await["role"], "Dispatch");
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_intervening_queued_ai_choice_invalidates_the_proposal() {
    let d = Desk::new(Scripted::echo()).await;
    let target = id(&d.ok("agents.create", json!({"name":"Sample worker","provider_id":PROVIDER})).await);
    d.brain.then([Step::Hang]);
    let chat = id(&d.ok("conversations.create", json!({"agent_ids":[target]})).await);
    let run = text(&d.say(&chat, "Keep this turn open.").await, "run_id");
    testkit::eventually("the target has an active turn", || {
        d.brain.seen().iter().any(|turn| turn.run_id == run)
    })
    .await;
    let author = proposer(&d).await;
    let card = request(&author, json!({"id":target,"changes":{"role":"Dispatch","effort":"high"}})).await;
    let choice = json!({"provider_id":PROVIDER,"model":"scripted-1","effort":"low"});
    let queued = d.ok("agents.update", json!({"id":target,"ai":choice})).await;
    assert_eq!(queued["next_ai"], choice);
    let rejected = d
        .call("approvals.answer", json!({"id":card,"seen":testkit::seen(&card),"approve":true}))
        .await
        .unwrap_err();
    assert_eq!(rejected.code, Code::Conflict);
    let saved = d.ok("agents.get", json!({"id":target})).await;
    assert_eq!(saved["next_ai"], choice);
    assert_ne!(saved["role"], "Dispatch");
    d.k.shutdown().await;
}
