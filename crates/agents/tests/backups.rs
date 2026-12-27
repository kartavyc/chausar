//! The account that actually receives a question, including what happens after a tool ran.
mod common;
use chausar_kernel::Code;
use chausar_providers::{
    ProviderHub,
    testkit::{Scripted, Step, answer, call, fail},
};
use common::*;
use serde_json::json;
use std::sync::Arc;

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
