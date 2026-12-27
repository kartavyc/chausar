//! The other side acted, and Chausar stopped before its answer came. The receipt of exactly that call
//! is asked about in its own chat, and nothing leaves again until the owner has said what happened.
mod common;
use chausar_kernel::testkit::eventually;
use chausar_kernel::{Actor, Code};
use chausar_providers::testkit::{Scripted, Step, answer, call};
use common::*;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;

fn post(text: &str) -> Step {
    call("fixture.post", json!({ "to": "asha", "text": text }))
}
/// The receipts a conversation asks about, the oldest first.
async fn cards(d: &Desk, conversation: &str) -> Vec<String> {
    let page = d.ok("messages.list", json!({ "conversation_id": conversation })).await;
    let list = page["messages"].as_array().or(page.as_array()).cloned().unwrap_or_default();
    let parts = list.iter().rev().flat_map(|m| m["parts"].as_array().cloned().unwrap_or_default());
    parts.filter(|p| p["type"] == "card" && p["kind"] == "receipt").map(|p| text(&p, "id")).collect()
}
async fn receipts(d: &Desk) -> Vec<Value> {
    d.ok("receipts.list", json!({})).await.as_array().cloned().unwrap_or_default()
}
fn posted(d: &Desk) -> usize {
    d.world.posted.load(Ordering::SeqCst)
}
/// A note reaches the other side, whose answer never comes, and the power goes out. From then on the
/// other side answers at once, so a repeat would get through and be counted.
async fn lost(after: impl IntoIterator<Item = Step>) -> (Desk, String, String) {
    let d = Desk::new(Scripted::new([post("hello")])).await;
    d.brain.then(after);
    let lead = d.lead().await;
    d.ok("agents.update", json!({ "id": lead["id"], "autonomy": "autonomous" })).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Post hello to Asha").await, "run_id");
    let world = d.world.clone();
    eventually("the first post", || world.posted.load(Ordering::SeqCst) == 1).await;
    let world = d.world.clone();
    let d = d.crash().await;
    world.answers.store(true, Ordering::SeqCst);
    (d, conv, run)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_post_is_settled_in_its_chat_and_leaves_once() {
    // The same call, then the same act in other words, which has a key of its own.
    let (d, conv, run) = lost([post("hello"), post("hello again"), answer("I have to wait.")]).await;
    let r = d.until(&run, "waiting").await;
    let all = receipts(&d).await;
    assert_eq!(all.len(), 1, "{all:#?}");
    let id = id(&all[0]);
    assert_eq!((&all[0]["state"], &all[0]["run_id"]), (&json!("uncertain"), &json!(run)));
    assert_eq!(cards(&d, &conv).await, std::slice::from_ref(&id));
    assert_eq!(r["waiting"][0]["kind"], "owner", "{r:#}");
    assert_eq!(r["waiting"].as_array().unwrap().len(), 1);
    for refused in &d.brain.last().unwrap().results {
        assert_eq!(refused.as_ref().expect_err("refused").code, Code::Uncertain);
    }
    assert!(d.heard().contains("The owner has been asked"), "{}", d.heard());
    assert_eq!(posted(&d), 1);

    // The question outlives another stop, and other words from the owner do not answer it.
    let d = d.crash().await;
    assert_eq!(d.until(&run, "waiting").await["waiting"].as_array().unwrap().len(), 1);
    d.brain.then([answer("Still waiting for you.")]);
    let turns = d.brain.seen().len();
    d.say(&conv, "Any news?").await;
    d.turns(turns + 1).await;
    d.until(&run, "waiting").await;
    assert_eq!(cards(&d, &conv).await, std::slice::from_ref(&id), "asked once");

    // Only an answer about this attempt, by the owner, settles it.
    let lead = text(&d.lead().await, "id");
    let agent = d.owner().with_actor(Actor::Agent { agent_id: lead, run_id: run.clone() });
    assert!(agent.call("receipts.settle", json!({ "id": id, "happened": true })).await.is_err());
    let stale = d.call("receipts.settle", json!({ "id": id, "happened": true, "attempt": 2 })).await;
    assert_eq!(stale.unwrap_err().code, Code::Conflict);
    assert_eq!(receipts(&d).await[0]["state"], "uncertain");

    d.brain.then([post("hello"), answer("It arrived.")]);
    d.ok("receipts.settle", json!({ "id": id, "happened": true, "attempt": 1 })).await;
    assert_eq!(d.until(&run, "done").await["result"], "It arrived.");
    assert!(d.heard().contains("this did happen"), "{}", d.heard());
    let again = d.brain.last().unwrap().results[0].clone().expect("answered from the record");
    assert_eq!(inside(&again)["status"], "already_happened");
    assert_eq!(posted(&d), 1);
    assert_eq!(receipts(&d).await[0]["attempts"], 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_post_that_did_not_arrive_may_be_made_again_once() {
    let (d, conv, run) = lost([answer("I have to wait.")]).await;
    d.until(&run, "waiting").await;
    let id = id(&receipts(&d).await[0]);
    d.brain.then([post("hello"), answer("It arrived now.")]);
    d.ok("receipts.settle", json!({ "id": id, "happened": false, "attempt": 1 })).await;
    d.until(&run, "done").await;
    assert!(d.heard().contains("this did not happen"), "{}", d.heard());
    assert_eq!(posted(&d), 2);
    let all = receipts(&d).await;
    assert_eq!((all.len(), &all[0]["state"], &all[0]["attempts"]), (1, &json!("confirmed"), &json!(2)));
    assert_eq!(cards(&d, &conv).await.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn another_chat_with_the_same_act_is_refused_and_shown_nothing() {
    let (d, conv, run) = lost([answer("I have to wait.")]).await;
    d.until(&run, "waiting").await;
    let id = id(&receipts(&d).await[0]);
    d.brain.then([post("hello"), answer("I could not post it.")]);
    let other = d.chat().await;
    let second = text(&d.say(&other, "Post hello to Asha").await, "run_id");
    d.until(&second, "done").await;
    let refused = d.brain.last().unwrap().results[0].clone().expect_err("refused");
    assert_eq!(refused.code, Code::Uncertain);
    assert!(cards(&d, &other).await.is_empty());
    assert_eq!(cards(&d, &conv).await, std::slice::from_ref(&id));

    d.brain.then([answer("Good.")]);
    let turns = d.brain.seen().len();
    d.ok("receipts.settle", json!({ "id": id, "happened": true })).await;
    d.until(&run, "done").await;
    assert_eq!(d.brain.seen().len(), turns + 1, "only the chat that made it hears of it");
    assert!(cards(&d, &other).await.is_empty());
    assert_eq!(posted(&d), 1);
}
