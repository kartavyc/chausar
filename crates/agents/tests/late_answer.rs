//! A question nobody waits for any more is closed for good. A late answer, also after a restart,
//! is turned away and starts nothing.
mod common;
use chausar_kernel::Code;
use chausar_providers::testkit::{Scripted, answer, call};
use common::*;
use serde_json::{Value, json};

async fn question(d: &Desk, chat: &str) -> Value {
    let page = d.ok("messages.list", json!({ "conversation_id": chat })).await;
    page.as_array()
        .expect("messages")
        .iter()
        .flat_map(|m| m["parts"].as_array().cloned().unwrap_or_default())
        .find(|p| p["type"] == "question")
        .expect("a question")
}

async fn late(d: &Desk, chat: &str) {
    let q = question(d, chat).await;
    assert!(q["answer"].is_null(), "{q}");
    assert!(q["gone"].as_str().is_some_and(|g| g.contains("closed")), "{q}");
    let turns = d.brain.seen().len();
    let runs = d.ok("runs.list", json!({ "conversation_id": chat })).await;
    let e = d.call("messages.answer", json!({ "id": q["id"], "answer": "Yes" })).await.unwrap_err();
    assert_eq!(e.code, Code::NotAllowedNow, "{e:?}");
    assert!(e.message.contains("closed"), "{}", e.message);
    assert_eq!(d.ok("runs.list", json!({ "conversation_id": chat })).await, runs, "no work starts");
    assert_eq!(d.brain.seen().len(), turns);
    assert!(question(d, chat).await["answer"].is_null());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_newer_message_closes_the_question_and_a_late_answer_does_nothing() {
    let d = Desk::new(Scripted::new([
        call("messages.ask", json!({ "question": "Which bed first?" })),
        answer("Waiting."),
    ]))
    .await;
    d.brain.then([answer("The herbs, then.")]);
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Plan the beds").await, "run_id");
    d.until(&run, "waiting").await;
    d.say(&chat, "Never mind, start with the herbs").await;
    d.until(&run, "done").await;
    late(&d, &chat).await;
    let d = d.restart().await;
    late(&d, &chat).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_the_work_closes_its_question_across_a_crash() {
    let d = Desk::new(Scripted::new([
        call("messages.ask", json!({ "question": "Which bed first?" })),
        answer("Waiting."),
    ]))
    .await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Plan the beds").await, "run_id");
    d.until(&run, "waiting").await;
    // Still open after a crash: nothing ended it.
    let d = d.crash().await;
    assert!(question(&d, &chat).await["gone"].is_null());
    d.ok("runs.stop", json!({ "id": run })).await;
    let d = d.crash().await;
    late(&d, &chat).await;
}
