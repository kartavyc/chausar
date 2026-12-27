//! A request for a brief plan affects the prompt, never the permission decision.
mod common;
use chausar_kernel::Code;
use chausar_providers::testkit::{Scripted, answer, call};
use common::*;
use serde_json::json;

const REQUEST: &str = "Start longer jobs with a short plan.";

#[tokio::test(flavor = "multi_thread")]
async fn an_opening_plan_is_visible_without_a_question_and_can_be_updated_in_place() {
    let outline =
        |state: &str| call("runs.plan", json!({"steps":[{"text":"Write the summary","state":state}]}));
    let d = Desk::new(Scripted::new([
        outline("active"),
        call("fixture.note", json!({"text":"Look over the summary"})),
        outline("done"),
        answer("The summary is ready."),
    ]))
    .await;
    let lead = d.lead().await;
    assert_eq!(lead["brief_plan"], false);
    d.ok("agents.update", json!({"id":lead["id"],"brief_plan":true,"autonomy":"autonomous"})).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Write a summary and check it").await, "run_id");
    let finished = d.until(&run, "done").await;
    assert!(d.brain.seen()[0].system.contains(REQUEST));
    assert_eq!(d.noted(), 1);
    assert!(finished["plan_gate"].is_null());
    assert_eq!(finished["plan"][0]["state"], "done");
    assert!(d.plans(&conv).await.is_empty());
    let messages = d.ok("messages.list", json!({"conversation_id":conv})).await;
    let cards: Vec<_> = messages
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|m| m["parts"].as_array().unwrap())
        .filter(|p| p["type"] == "plan")
        .collect();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0]["steps"][0]["state"], "done");
}

#[tokio::test(flavor = "multi_thread")]
async fn enabling_the_preference_never_opens_a_required_plan() {
    let d = Desk::new(Scripted::new([
        call("fixture.note", json!({"text":"Not yet"})),
        call("runs.plan", json!({"steps":[{"text":"Make a note","state":"active"}]})),
        answer("Waiting."),
    ]))
    .await;
    let lead = id(&d.lead().await);
    d.plan_first(&lead, true).await;
    let a = d.ok("agents.update", json!({"id":lead,"brief_plan":true})).await;
    assert_eq!(a["plan_first"], true);
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Make a note").await, "run_id");
    let waiting = d.until(&run, "waiting").await;
    assert_eq!(waiting["plan_gate"], "asked");
    let seen = &d.brain.seen()[0];
    assert!(!seen.system.contains(REQUEST));
    assert!(seen.system.contains("The owner wants to see your plan"));
    assert_eq!(seen.results[0].as_ref().unwrap_err().code, Code::Denied);
    assert_eq!(d.noted(), 0);
    assert_eq!(d.plans(&conv).await.len(), 1);
    d.ok("agents.update", json!({"id":lead,"brief_plan":false})).await;
    assert_eq!(d.run(&run).await["plan_gate"], "asked");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_choice_is_per_agent_and_survives_a_copy_or_team_export() {
    let d = Desk::new(Scripted::new([answer("Hello.")])).await;
    let id = id(&d.ok("agents.create", json!({"name":"Editor","brief_plan":true})).await);
    let d = d.restart().await;
    assert_eq!(d.ok("agents.duplicate", json!({"id":id})).await["brief_plan"], true);
    let bundle = d.ok("agents.export", json!({"ids":[id]})).await;
    let restored = d.ok("agents.import", json!({"bundle":bundle})).await;
    assert_eq!(restored["agents"][0]["brief_plan"], true);
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Hello").await, "run_id");
    d.until(&run, "done").await;
    assert!(!d.brain.seen()[0].system.contains(REQUEST));
}
