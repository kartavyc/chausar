mod common;

use chausar_kernel::{Actor, Code};
use chausar_providers::testkit::{MODEL, PROVIDER, Scripted, Step, answer, call, say};
use common::*;
use serde_json::{Value, json};
use std::time::Duration;

const REQUEST: &str = "messages.request_side_work";
const TASK: &str = "List three ways to sort the sample cards.";

async fn chat(d: &Desk) -> String {
    let chat = d.chat().await;
    d.ok("conversations.update", json!({"id":chat,"title":"Sample cards"})).await;
    d.ok("conversations.choose_ai", json!({"id":chat,"choice":{"provider_id":PROVIDER,"model":MODEL}})).await;
    chat
}

async fn messages(d: &Desk, chat: &str) -> Vec<Value> {
    d.ok("messages.list", json!({"conversation_id":chat})).await.as_array().unwrap().clone()
}

async fn propose(d: &Desk, chat: &str) -> (String, Value) {
    let run = text(&d.say(chat, "Main chat note: keep the blue stack here.").await, "run_id");
    d.until(&run, "done").await;
    let card = messages(d, chat)
        .await
        .into_iter()
        .flat_map(|m| m["parts"].as_array().unwrap().clone())
        .find(|p| p["type"] == "card" && p["kind"] == "approval")
        .expect("request in the real reply");
    let a = d.ok("approvals.get", json!({"id":id(&card)})).await;
    assert_eq!(a["tool"], REQUEST);
    assert_eq!(a["actor"]["run_id"], run);
    assert_eq!(a["state"], "pending");
    (run, a)
}

async fn side_tabs(d: &Desk) -> Vec<Value> {
    d.ok("conversations.list", json!({}))
        .await
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["kind"] == "side")
        .cloned()
        .collect()
}

async fn no_side_work(d: &Desk, turns: usize) {
    assert!(side_tabs(d).await.is_empty());
    assert_eq!(d.brain.seen().len(), turns);
    let receipts = d.ok("receipts.list", json!({})).await;
    assert!(receipts.as_array().unwrap().iter().all(|r| r["tool"] != REQUEST));
}

fn yes(a: &Value) -> Value {
    json!({"id":id(a), "approve":true, "seen":a["facts"]["bound"]})
}

async fn approval_done(d: &Desk, a: &Value) -> Value {
    let start = std::time::Instant::now();
    loop {
        let row = d.ok("approvals.get", json!({"id":id(a)})).await;
        match row["state"].as_str().unwrap() {
            "done" => return row["result"].clone(),
            "approved" if start.elapsed() < Duration::from_secs(10) => {
                tokio::time::sleep(Duration::from_millis(15)).await
            }
            _ => panic!("side work was not started: {row:#}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn real_agent_request_starts_one_bounded_turn_and_links_only_the_result() {
    let d =
        Desk::new(Scripted::new([call(REQUEST, json!({"text":TASK})), answer("I have a suggestion.")])).await;
    d.brain.then([
        say("A draft comment."),
        call(REQUEST, json!({"text":"Start another side tab."})),
        answer("By color, size or date."),
    ]);
    let main = chat(&d).await;
    let other = d.chat().await;
    d.ok(
        "permissions.save",
        json!({"policy":{"title":"Allow side requests","rule":"allow",
        "scope":{"tools":[REQUEST]},"limits":{"max_each":{"minor":100,"currency":"USD"}}}}),
    )
    .await;
    let (parent, a) = propose(&d, &main).await;
    assert_eq!(a["effect"], "spend");
    assert_eq!(a["facts"]["amount"], json!({"minor":1,"currency":"USD"}));
    let shown = a["facts"]["shown"].as_array().unwrap();
    assert!(shown.iter().any(|line| line["label"] == "Return result to" && line["text"] == "Sample cards"));
    assert!(shown.iter().any(|line| line["label"] == "Side task" && line["text"] == TASK));
    assert!(shown.iter().any(|line| line["label"] == "AI" && line["text"].as_str().unwrap().contains(MODEL)));
    no_side_work(&d, 1).await;
    assert!(d.call("approvals.answer", json!({"id":id(&a),"approve":true})).await.is_err());
    let mut edit = yes(&a);
    edit["input"] = json!({"text":"A different task."});
    assert_eq!(d.call("approvals.answer", edit).await.unwrap_err().code, Code::InvalidInput);
    let mut remember = yes(&a);
    remember["remember"] = json!("tool");
    assert_eq!(d.call("approvals.answer", remember).await.unwrap_err().code, Code::InvalidInput);
    no_side_work(&d, 1).await;
    d.ok("approvals.answer", yes(&a)).await;
    let started = approval_done(&d, &a).await;
    let side = text(&started, "conversation_id");
    let run = text(&started, "run_id");
    let done = d.until(&run, "done").await;
    assert_eq!(done["parent_run_id"], parent);
    assert_eq!(done["actor"], a["actor"]);
    let tabs = side_tabs(&d).await;
    assert_eq!(tabs.len(), 1);
    assert_eq!(id(&tabs[0]), side);
    assert_eq!(tabs[0]["parent_id"], main);
    let seen = d.brain.seen();
    assert_eq!(seen.len(), 2);
    assert!(seen[1].text().contains(TASK));
    assert!(!seen[1].text().contains("blue stack"));
    assert!(seen[1].history.is_empty() && seen[1].session.is_none() && seen[1].tools.is_empty());
    assert!(!seen[1].network && !seen[1].had_mcp && !seen[1].own_tools);
    assert!(seen[1].results[0].is_err());
    let main_rows = messages(&d, &main).await;
    assert!(!main_rows.iter().any(|m| {
        let s = m["parts"].to_string();
        s.contains("By color") || s.contains("draft comment") || s.contains(TASK)
    }));
    let card = main_rows
        .iter()
        .flat_map(|m| m["parts"].as_array().unwrap())
        .find(|p| p["kind"] == "side_result")
        .unwrap();
    let result = d.ok("messages.side_result", json!({"id":id(card)})).await;
    assert_eq!(result["conversation_id"], side);
    assert_eq!(result["text"], "By color, size or date.");
    assert!(messages(&d, &other).await.is_empty());
    d.call("approvals.answer", yes(&a)).await.unwrap_err();
    assert_eq!(side_tabs(&d).await.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn refusal_and_stale_consent_do_not_start_or_wake_work() {
    let d =
        Desk::new(Scripted::new([call(REQUEST, json!({"text":TASK})), answer("First suggestion.")])).await;
    let main = chat(&d).await;
    let (_, declined) = propose(&d, &main).await;
    let status = d.ok("approvals.answer", json!({"id":id(&declined),"approve":false})).await;
    assert_eq!(status["state"], "declined");
    no_side_work(&d, 1).await;

    let second = chat(&d).await;
    d.brain.then([call(REQUEST, json!({"text":TASK})), answer("Another suggestion.")]);
    let (_, stale) = propose(&d, &second).await;
    d.ok("conversations.update", json!({"id":second,"title":"Different cards"})).await;
    for _ in 0..2 {
        assert_eq!(d.call("approvals.answer", yes(&stale)).await.unwrap_err().code, Code::Conflict);
    }
    // Even a new bound from preview cannot move this approval onto a different revision.
    let new_facts = d.ok("approvals.preview", json!({"id":id(&stale),"input":stale["input"]})).await;
    assert_ne!(new_facts["bound"], stale["facts"]["bound"]);
    assert_eq!(
        d.call("approvals.answer", json!({"id":id(&stale),"approve":true,"seen":new_facts["bound"]}))
            .await
            .unwrap_err()
            .code,
        Code::Conflict
    );
    no_side_work(&d, 2).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_approved_revision_is_checked_again_at_model_dispatch() {
    let d =
        Desk::new(Scripted::new([call(REQUEST, json!({"text":TASK})), answer("I have a suggestion.")])).await;
    let main = chat(&d).await;
    let live = d.k.ext::<chausar_agents::run::live::Live>().unwrap();
    let slots = live.permits.available_permits().try_into().unwrap();
    let (_, a) = propose(&d, &main).await;
    let hold = live.permits.clone().acquire_many_owned(slots).await.unwrap();
    d.ok("approvals.answer", yes(&a)).await;
    let started = approval_done(&d, &a).await;
    let run = text(&started, "run_id");
    let side = text(&started, "conversation_id");
    assert_eq!(
        d.call(
            "conversations.choose_ai",
            json!({"id":side, "choice":{"provider_id":PROVIDER,"model":"another-model"}})
        )
        .await
        .unwrap_err()
        .code,
        Code::Conflict
    );
    assert_eq!(d.run(&run).await["choice"]["model"], MODEL);
    d.ok("conversations.update", json!({"id":main,"title":"Changed while waiting"})).await;
    drop(hold);
    let failed = d.until(&run, "failed").await;
    assert_eq!(failed["error"]["code"], "conflict");
    assert_eq!(d.brain.seen().len(), 1);
    assert!(!messages(&d, &main).await.iter().any(|m| m["parts"].to_string().contains("side_result")));
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_the_approved_side_run_keeps_the_main_run_and_queue_intact() {
    let brain = Scripted::new([call(REQUEST, json!({"text":TASK})), Step::Hang]);
    brain.then([Step::Hang]);
    let d = Desk::new(brain).await;
    let main = chat(&d).await;
    let parent = text(&d.say(&main, "Keep the main reply going.").await, "run_id");
    let start = std::time::Instant::now();
    let a = loop {
        let pending = d.ok("approvals.list", json!({"state":"pending"})).await;
        if let Some(a) = pending.as_array().unwrap().iter().find(|a| a["tool"] == REQUEST) {
            break a.clone();
        }
        assert!(start.elapsed() < Duration::from_secs(10), "no side request");
        tokio::time::sleep(Duration::from_millis(15)).await;
    };
    d.ok("messages.send", json!({"conversation_id":main,"text":"Keep in the main queue.","mode":"queue"}))
        .await;
    let queue = d.ok("messages.queue", json!({"conversation_id":main})).await;
    assert_eq!(queue.as_array().unwrap().len(), 1);
    d.ok("approvals.answer", yes(&a)).await;
    let started = approval_done(&d, &a).await;
    let run = text(&started, "run_id");
    d.turns(2).await;
    d.ok("runs.stop", json!({"id":run})).await;
    d.until(&run, "stopped").await;
    assert_eq!(d.run(&parent).await["state"], "working");
    assert_eq!(d.ok("messages.queue", json!({"conversation_id":main})).await, queue);
    assert!(!messages(&d, &main).await.iter().any(|m| m["parts"].to_string().contains("side_result")));
    let actor = d.owner().with_actor(Actor::Agent { agent_id: text(&a["actor"], "agent_id"), run_id: run });
    assert!(actor.call(REQUEST, json!({"text":"Try again in another tab."})).await.is_err());
    assert_eq!(d.brain.seen().len(), 2);
}
