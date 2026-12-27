//! A question nobody waits for any more is closed for good. A late answer, also after a restart,
//! is turned away and starts nothing.
mod common;
use chausar_kernel::Code;
use chausar_providers::runtime::TurnEvent;
use chausar_providers::testkit::{Scripted, Step, answer, call, fail};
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

#[tokio::test(flavor = "multi_thread")]
async fn only_the_ordinary_question_can_wake_the_original_chat_after_restart() {
    let d = Desk::new(Scripted::new([
        call("tools.call", json!({"name":"messages_ask", "input":{
            "question":"Fictional private label", "options":["Fictional private option"], "sensitive":true,
            "person_only":true, "file_name":"Fictional private filename"
        }})),
        call("messages.ask", json!({"question":"पहले कौन-सी क्यारी?", "person_only":true})),
        answer("Waiting for the bed choice."),
    ])).await;
    d.brain.then([answer("I will start there.")]);
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Plan the beds").await, "run_id");
    let view = d.until(&run, "waiting").await;
    assert_eq!(view["waiting"].as_array().unwrap().len(), 1);
    let q = question(&d, &chat).await;
    assert_eq!(q["text"], "पहले कौन-सी क्यारी?");
    assert_eq!(view["waiting"][0]["key"], format!("question:{}", q["id"].as_str().unwrap()));
    let d = d.crash().await;

    let calls = d.ok("runs.calls", json!({"id":run})).await;
    assert!(!calls.to_string().contains("Fictional private"));
    assert!(calls.as_array().unwrap().iter().any(|call| {
        call["name"] == "messages.ask" && call["input"] == json!({"question":"","sensitive":true})
    }));
    let messages = d.ok("messages.list", json!({"conversation_id":chat})).await;
    assert!(!messages.to_string().contains("Fictional private"));
    assert!(messages.to_string().contains("Keep private information out of chat."));
    let journaled: bool = d
        .owner()
        .read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM events WHERE data LIKE '%Fictional private%')
                 OR EXISTS(SELECT 1 FROM run_inputs WHERE run_id=? AND text LIKE '%Fictional private%')",
                [&run],
                |row| row.get(0),
            )?)
        })
        .unwrap();
    assert!(!journaled);
    let turns = d.brain.seen().len();
    let refused = d
        .call("messages.answer", json!({"id":"qst_private_fixture","answer":"Fictional response"}))
        .await
        .unwrap_err();
    assert_eq!(refused.code, Code::NotFound);
    assert_eq!(d.brain.seen().len(), turns);

    d.answer(&q, "जड़ी-बूटियों वाली क्यारी").await.unwrap();
    assert_eq!(d.until(&run, "done").await["conversation_id"], chat);
    assert!(d.heard().contains("जड़ी-बूटियों वाली क्यारी"));
    assert!(!d.heard().contains("Fictional"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_interrupted_provider_leaves_no_private_question_to_recover() {
    let d = Desk::new(Scripted::new([
        Step::Emit(TurnEvent::PrivateInput),
        call("messages.ask", json!({"question":"कृपया अपना लॉगिन कोड बताइए।"})),
        fail(Code::Unavailable, "The fictional provider stopped."),
    ]))
    .await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Check the greenhouse").await, "run_id");
    assert!(d.until(&run, "failed").await["waiting"].as_array().unwrap().is_empty());
    let d = d.crash().await;
    let view = d.run(&run).await;
    assert_eq!(view["state"], "failed");
    assert!(view["waiting"].as_array().unwrap().is_empty());
    let messages = d.ok("messages.list", json!({"conversation_id":chat})).await;
    let stored = messages.to_string();
    assert_eq!(stored.matches("Keep private information out of chat.").count(), 1);
    assert!(!stored.contains("लॉगिन कोड"));
    assert!(!stored.contains(r#""type":"question""#));
}
