//! Result delivery and personal review can commit in either order.
mod common;

use chausar_kernel::{Actor, Code, Role};
use chausar_providers::testkit::{Scripted, Step, answer, call};
use common::*;
use serde_json::{Value, json};

const REPORT: &str = "Falcon report F-100 is ready.";
const LIST: &str = "tasks.chat_follow_ups";
const TRACK: &str = "tasks.track_chat_follow_up";

fn delegate(brief: &str, proof: &str, depends_on: &[String]) -> Step {
    call(
        "tasks.delegate",
        json!({
            "agent": "Ravi", "title": "Falcon report", "brief": brief, "depends_on": depends_on,
            "criteria": [{ "text": "Return the requested report", "check": { "kind": "says", "text": proof } }]
        }),
    )
}

async fn follow(d: &Desk, request: &Value) -> Value {
    let request = &request["message_id"];
    d.ok(LIST, json!({})).await["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| &row["request_id"] == request)
        .unwrap_or_else(|| panic!("no follow-up for {request}"))
        .clone()
}

async fn posted(d: &Desk, chat: &str, request: &Value) -> Vec<Value> {
    d.ok("messages.list", json!({ "conversation_id": chat }))
        .await
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["reply_to"] == request["message_id"] && m["parts"][0]["text"] == REPORT)
        .cloned()
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn early_post_survives_a_restart_and_only_closes_its_reviewed_request() {
    let d = Desk::new(Scripted::replying(|s| {
        if s.system.lines().next().unwrap_or_default().contains("Ravi") {
            if s.text().contains("F-200 only") {
                // Even the assigned teammate can give text about the wrong work.
                return vec![
                    call("runs.report", json!({ "blocked": "I do not have F-200." })),
                    answer(REPORT),
                ];
            }
            return vec![answer(REPORT)];
        }
        if s.text().contains("Prepare F-100") {
            return vec![delegate("F-100 only", "F-100 is ready", &[]), answer("Ravi is on it.")];
        }
        if s.text().contains("Prepare F-200") {
            return vec![delegate("F-200 only", "F-200 is ready", &[]), answer("Ravi is on it.")];
        }
        vec![answer("I saw the update.")]
    }))
    .await;
    let agent = d.agent("Ravi").await;
    let chat = d.chat().await;
    let first = d.say(&chat, "Prepare F-100").await;
    d.until(&text(&first, "run_id"), "done").await;
    let candidate = follow(&d, &first).await;
    assert_eq!(candidate["state"], "review");
    assert!(candidate["post_id"].is_null(), "{candidate}");
    let posts = posted(&d, &chat, &first).await;
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0]["sender"]["agent_id"], agent);

    let second = d.say(&chat, "Prepare F-200").await;
    d.until(&text(&second, "run_id"), "waiting").await;
    let other = follow(&d, &second).await;
    let task = d.ok("tasks.get", json!({ "id": other["id"] })).await;
    d.until(&text(&task, "run_id"), "blocked").await;
    let d = d.restart().await;
    let first_id = id(&candidate);
    let child = d.ok("tasks.get", json!({ "id": first_id })).await;
    d.k.db()
        .write(|tx| {
            let run = chausar_agents::run::get(tx, &text(&child, "run_id"))?;
            chausar_agents::task::run_ended(tx, &run)
        })
        .unwrap();
    d.ok(TRACK, json!({ "id": first_id })).await;
    d.ok(TRACK, json!({ "id": first_id })).await;
    let complete = follow(&d, &first).await;
    assert_eq!(complete["state"], "completed");
    assert_eq!(complete["post_id"], posts[0]["id"]);
    assert_eq!(posted(&d, &chat, &first).await.len(), 1, "replay must not post again");

    let other = follow(&d, &second).await;
    assert_ne!(other["id"], candidate["id"]);
    assert_eq!(other["title"], candidate["title"]);
    assert_eq!(other["agent_id"], candidate["agent_id"]);
    assert_eq!(other["state"], "review");
    let other_id = id(&other);
    d.ok(TRACK, json!({ "id": other_id })).await;
    // A manual board change carrying identical prose also cannot close this reminder.
    d.ok("tasks.update", json!({ "id": other_id, "event": "finish", "result": REPORT })).await;
    let unmatched = follow(&d, &second).await;
    assert_eq!(unmatched["state"], "open");
    assert!(unmatched["post_id"].is_null(), "{unmatched}");
    assert!(posted(&d, &chat, &second).await.is_empty());

    let ws = d.owner().workspace().unwrap().to_owned();
    let member = d.k.ctx(Actor::Person { device_id: "dev_other".into(), role: Role::Member }, Some(&ws));
    assert_eq!(member.call(LIST, json!({})).await.unwrap()["items"], json!([]));
    assert_eq!(member.call(TRACK, json!({ "id": other_id })).await.unwrap_err().code, Code::NotFound);
    assert_eq!(d.ok("activity.list", json!({ "topics": ["chat_follow_ups"] })).await, json!([]));
    let history = d.ok("activity.states", json!({ "id": first_id })).await;
    assert!(history.as_array().unwrap().iter().all(|step| step["machine"] != "chat_follow_up"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reviewed_request_closes_on_its_later_post_and_edited_requests_do_not_match() {
    let d = Desk::new(Scripted::replying(|s| {
        if s.system.lines().next().unwrap_or_default().contains("Ravi") {
            return vec![answer(REPORT)];
        }
        let input = s.text();
        if let Some(gate) =
            input.split_once("Only after ").and_then(|(_, after)| after.split_ascii_whitespace().next())
        {
            return vec![
                delegate("Make the report.", "F-100 is ready", &[gate.to_string()]),
                answer("Queued."),
            ];
        }
        vec![answer("I saw the update.")]
    }))
    .await;
    d.agent("Ravi").await;
    let chat = d.chat().await;
    let other_chat = d.chat().await;
    let gate = id(&d.ok("tasks.create", json!({ "title": "Open the box" })).await);
    let revised_gate = id(&d.ok("tasks.create", json!({ "title": "Open the other box" })).await);
    let sent = d.say(&chat, &format!("Only after {gate}")).await;
    let revised = d.say(&other_chat, &format!("Only after {revised_gate}")).await;
    let parent = text(&sent, "run_id");
    let revised_parent = text(&revised, "run_id");
    d.until(&parent, "waiting").await;
    d.until(&revised_parent, "waiting").await;
    let item = follow(&d, &sent).await;
    let stale = follow(&d, &revised).await;
    d.ok(TRACK, json!({ "id": item["id"] })).await;
    assert_eq!(follow(&d, &sent).await["state"], "open");

    d.ok(
        "messages.edit",
        json!({ "id": revised["message_id"], "text": "A different request", "rerun": false }),
    )
    .await;
    assert_eq!(d.call(TRACK, json!({ "id": stale["id"] })).await.unwrap_err().code, Code::NotFound);
    d.ok("tasks.update", json!({ "id": gate, "event": "finish" })).await;
    d.ok("tasks.update", json!({ "id": revised_gate, "event": "finish" })).await;
    d.until(&parent, "done").await;
    d.until(&revised_parent, "done").await;
    let posts = posted(&d, &chat, &sent).await;
    assert_eq!(posts.len(), 1);
    assert_eq!(follow(&d, &sent).await["post_id"], posts[0]["id"]);
    assert!(posted(&d, &other_chat, &revised).await.is_empty());
    d.ok("messages.remove", json!({ "id": posts[0]["id"] })).await;
    assert_eq!(d.ok(LIST, json!({})).await["items"], json!([]));
}
