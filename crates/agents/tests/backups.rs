//! The account that actually receives a question, including what happens after a tool ran.
#[path = "common/acp_permission.rs"]
mod acp_permission;
mod common;
use chausar_kernel::{Code, Error, MINUTE, testkit::START};
use chausar_providers::{
    ProviderHub,
    runtime::TurnEvent,
    testkit::{Scripted, Step, answer, call, fail},
};
use common::*;
use serde_json::json;
use std::sync::{Arc, atomic::Ordering};

async fn with_backup(steps: Vec<Step>, pinned: bool) -> (Desk, Arc<Scripted>, String) {
    let main = Scripted::new(steps);
    let backup = Scripted::new([answer("Backup answered")]);
    let hub = ProviderHub::empty();
    hub.add("first", "First", main.clone());
    hub.add("second", "Second", backup.clone());
    let d = Desk::on(hub, main).await;
    let lead = id(&d.lead().await);
    d.ok(
        "agents.update",
        json!({
            "id":lead,"provider_id":"first","fallbacks":[{"provider_id":"second"}],"wait_for_ai":pinned
        }),
    )
    .await;
    let c = d.chat().await;
    let run = text(&d.say(&c, "Read my order").await, "run_id");
    (d, backup, run)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_backup_only_gets_a_turn_when_permitted_and_safe() {
    let limit = || fail(Code::RateLimited, "Busy");
    let (d, b, r) = with_backup(vec![limit()], false).await;
    assert_eq!(d.until(&r, "done").await["result"], "Backup answered");
    assert_eq!(b.seen().len(), 1);
    let (d, b, r) = with_backup(vec![limit()], true).await;
    d.until(&r, "waiting").await;
    assert!(b.seen().is_empty());
    assert_eq!(d.brain.seen().len(), 1);
    let (d, b, r) = with_backup(vec![fail(Code::BudgetExceeded, "No more spending")], false).await;
    d.until(&r, "failed").await;
    assert!(b.seen().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_interruption_after_a_tool_never_reissues_the_action_on_a_backup() {
    let (d, b, r) = with_backup(
        vec![call("fixture.note", json!({"text":"one order"})), fail(Code::Unavailable, "Connection lost")],
        false,
    )
    .await;
    let result = d.until(&r, "failed").await;
    assert_eq!(d.noted(), 1);
    assert_eq!(d.brain.seen().len(), 1);
    assert!(b.seen().is_empty());
    assert!(result["error"]["recovery"].as_str().unwrap().contains("Check the steps"));
}

#[tokio::test(flavor = "multi_thread")]
async fn provider_tool_activity_without_a_payload_blocks_automatic_fallback() {
    for code in [Code::Unavailable, Code::RateLimited] {
        let (d, b, r) =
            with_backup(vec![Step::Emit(TurnEvent::ToolActivity), fail(code, "Provider interrupted")], false)
                .await;
        let result = d.until(&r, "failed").await;
        assert_eq!(result["error"]["code"], "uncertain");
        assert_eq!(result["waiting"], json!([]));
        assert_eq!(d.ok("runs.calls", json!({"id":r})).await, json!([]));
        assert_eq!(d.brain.seen().len(), 1);
        assert!(b.seen().is_empty());
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_acp_command_approval_blocks_fallback_without_tool_updates() {
    use chausar_kernel::testkit;
    use chausar_providers::PrivateDir;
    use std::time::Duration;

    for (approve, state, option) in [(true, "failed", "yes"), (false, "done", "no")] {
        let place = PrivateDir::new().unwrap();
        let backup = Scripted::new([answer("Backup answered")]);
        let hub = ProviderHub::empty();
        hub.add("first", "First", acp_permission::runtime("command", &place));
        hub.add("second", "Second", backup.clone());
        let d = Desk::on(hub, backup.clone()).await;
        let lead = id(&d.lead().await);
        d.ok(
            "agents.update",
            json!({"id":lead,"provider_id":"first","fallbacks":[{"provider_id":"second"}]}),
        )
        .await;
        let chat = d.chat().await;
        let run = text(&d.say(&chat, "Run the sample.").await, "run_id");
        let approval = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let approvals = d.ok("approvals.list", json!({"state":"pending"})).await;
                if let Some(approval) = approvals.as_array().and_then(|all| all.first()) {
                    break approval.clone();
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the program asked before acting");
        assert!(text(&approval, "summary").contains("echo sample"));
        d.ok(
            "approvals.answer",
            json!({"id":approval["id"],"seen":testkit::seen(&approval["id"]),"approve":approve}),
        )
        .await;
        let result = d.until(&run, state).await;
        assert_eq!(std::fs::read_to_string(place.path().join("outcome")).unwrap(), option);
        assert_eq!(d.ok("runs.calls", json!({"id":run})).await, json!([]));
        if approve {
            assert_eq!(result["error"]["code"], "uncertain");
            assert!(backup.seen().is_empty());
        } else {
            assert_eq!(result["result"], "Backup answered");
            assert_eq!(backup.seen().len(), 1);
        }
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_quota_needs_manual_review_after_a_dispatch() {
    let limit = || {
        Step::Fail(
            Error::new(Code::RateLimited, "Daily quota reached").data(json!({"retry_at":START + MINUTE})),
        )
    };
    let post = |words| call("fixture.post", json!({"to":"asha", "text":words}));
    for (receipt_state, unknown) in [("confirmed", false), ("uncertain", true)] {
        let main = Scripted::new([post("First note"), limit()]);
        // A fresh attempt could submit the same work in different words with a new receipt.
        main.then([post("The note again"), answer("Submitted again")]);
        let backup = Scripted::new([post("The note on backup"), answer("Submitted on backup")]);
        let hub = ProviderHub::empty();
        hub.add("first", "First", main.clone());
        hub.add("second", "Second", backup.clone());
        let d = Desk::on(hub, main.clone()).await;
        d.world.answers.store(true, Ordering::SeqCst);
        d.world.post_unknown.store(unknown, Ordering::SeqCst);
        let agent = id(&d
            .ok(
                "agents.create",
                json!({
                    "name":"Dispatcher", "autonomy":"autonomous", "provider_id":"first",
                    "fallbacks":[{"provider_id":"second"}]
                }),
            )
            .await);
        let task = d.ok("tasks.create", json!({"title":"Post a note", "agent_id":agent})).await;
        let run_id = text(&task, "run_id");
        let run = d.until(&run_id, "failed").await;
        assert_eq!(run["error"]["code"], "uncertain", "{run:#}");
        assert!(run["error"]["recovery"].as_str().unwrap().contains("Check the steps"));
        assert_eq!(run["waiting"], json!([]));
        let saved = d.ok("tasks.get", json!({"id":task["id"]})).await;
        assert_eq!(saved["state"], "failed");
        assert_eq!(saved["attempts"], 1);
        assert_eq!(saved["run_id"], run_id);
        let calls = d.ok("runs.calls", json!({"id":run_id})).await;
        assert_eq!(calls.as_array().unwrap().len(), 1);
        assert_eq!(calls[0]["name"], "fixture.post");
        let receipts = d.ok("receipts.list", json!({})).await;
        assert_eq!(receipts.as_array().unwrap().len(), 1);
        assert_eq!(receipts[0]["state"], receipt_state);
        assert_eq!(receipts[0]["attempts"], 1);
        assert_eq!(d.world.posted.load(Ordering::SeqCst), 1);
        assert_eq!(main.seen().len(), 1);
        assert!(backup.seen().is_empty());
        d.k.shutdown().await;
    }

    let main = Scripted::new([limit()]);
    main.then([answer("Finished after the quota reset")]);
    let d = Desk::new(main.clone()).await;
    let lead = id(&d.lead().await);
    let task = d.ok("tasks.create", json!({"title":"Review the draft", "agent_id":lead})).await;
    let run_id = text(&task, "run_id");
    let waiting = d.until(&run_id, "waiting").await;
    assert_eq!(waiting["waiting"][0]["kind"], "provider");
    assert_eq!(waiting["waiting"][0]["until"], START + MINUTE);
    assert_eq!(main.seen().len(), 1);
    d.clock.advance(2 * MINUTE);
    let done = d.until(&run_id, "done").await;
    assert_eq!(done["result"], "Finished after the quota reset");
    let saved = d.ok("tasks.get", json!({"id":task["id"]})).await;
    assert_eq!(saved["state"], "done");
    assert_eq!(saved["attempts"], 1);
    assert_eq!(main.seen().len(), 2);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn no_switch_survives_restart_copy_and_transfer_without_losing_skill_restrictions() {
    let d = Desk::new(Scripted::echo()).await;
    let a = id(&d.ok("agents.create", json!({"name":"Private","skills":["@none"],"wait_for_ai":true})).await);
    let d = d.restart().await;
    assert_eq!(d.ok("agents.get", json!({"id":a})).await["wait_for_ai"], true);
    assert_eq!(d.ok("agents.duplicate", json!({"id":a})).await["wait_for_ai"], true);
    let mut bundle = d.ok("agents.export", json!({"ids":[a]})).await;
    assert_eq!(bundle["format"], "chausar.agents/3");
    let restored = d.ok("agents.import", json!({"bundle":bundle})).await;
    assert_eq!(restored["agents"][0]["wait_for_ai"], true);
    assert_eq!(restored["agents"][0]["skills"], json!(["@none"]));
    bundle["format"] = json!("chausar.agents/2");
    assert!(d.call("agents.import", json!({"bundle":bundle})).await.is_err());
}
