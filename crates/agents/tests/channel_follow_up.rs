//! Deterministic continuations stay with the addressed channel assignment.
mod common;

use chausar_kernel::{Actor, Code, Role};
use chausar_providers::testkit::{Scripted, answer, call, data};
use common::*;
use serde_json::{Value, json};

const REVIEW: &str = "messages.review_channel_route";
const CONFIRM: &str = "messages.send_channel_route";
const SEND: &str = "messages.send";

async fn team(d: &Desk) -> (String, [String; 3]) {
    let agents = [d.agent("Leela").await, d.agent("Ravi").await, d.agent("Asha").await];
    let chat = id(&d.ok("conversations.create", json!({"title":"Workshop","agent_ids":agents})).await);
    (chat, agents)
}

fn draft(chat: &str, agents: &[String], text: &str) -> Value {
    json!({"conversation_id":chat, "expected_agents":agents, "text":text})
}

async fn assign(d: &Desk, draft: Value, picks: Value) -> Value {
    d.brain.then([data(json!({"picks":picks}))]);
    let reviewed = d.ok(REVIEW, draft.clone()).await;
    d.ok(CONFIRM, json!({"id":reviewed["id"], "draft":draft,"picks":picks})).await
}

async fn transcript(d: &Desk, chat: &str) -> Vec<Value> {
    d.ok("messages.list", json!({"conversation_id":chat})).await.as_array().unwrap().clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_confirmed_specialist_keeps_the_same_task_for_a_quoted_assignment_and_a_clear_continuation() {
    let d = Desk::new(Scripted::replying(|seen| {
        if seen.text().contains("Go on with the revised plan") {
            vec![answer("Plan ready.")]
        } else {
            vec![
                call("messages.ask", json!({"question":"Which location?","person_only":true})),
                answer("Waiting for the location."),
            ]
        }
    }))
    .await;
    let (chat, agents) = team(&d).await;
    let picks = json!([{"agent_id":agents[1],"reason":"Knows the workshop locations"}]);
    let sent = assign(&d, draft(&chat, &agents, "Research locations for the workshop."), picks).await;
    let original = text(&sent, "message_id");
    let root = text(&sent, "run_id");
    let waiting = d.until(&root, "waiting").await;
    let task = text(&waiting, "task_id");
    assert_eq!(waiting["root_run_id"], root);
    assert!(waiting["parent_run_id"].is_null());
    let card = d.ok("tasks.get", json!({"id":task})).await;
    assert_eq!(card["agent_id"], agents[1]);
    assert_eq!(card["run_id"], root);
    assert!(card["parent_id"].is_null());
    let initial = transcript(&d, &chat).await;
    let notice = initial.iter().find(|m| m["sender"]["kind"] == "chausar").unwrap();
    assert!(notice["parts"].as_array().unwrap().iter().any(|p| p["kind"] == "task" && p["id"] == task));

    let quoted = json!({"conversation_id":chat,"text":"Check the west site.","reply_to":original});
    let unpaired = d.owner().with_actor(Actor::Person { device_id: "unpaired".into(), role: Role::Member });
    assert!(unpaired.call(SEND, quoted.clone()).await.is_err());
    let reply = d.ok(SEND, quoted).await;
    assert_eq!(reply["run_id"], root);
    d.turns(3).await;
    d.until(&root, "waiting").await;
    let messages = transcript(&d, &chat).await;
    let latest_answer = messages.iter().find(|m| m["run_id"] == root).unwrap();

    let reply = d
        .ok(
            SEND,
            json!({"conversation_id":chat,"text":"Use the side entrance.","reply_to":latest_answer["id"]}),
        )
        .await;
    assert_eq!(reply["run_id"], root);
    d.turns(4).await;
    d.until(&root, "waiting").await;

    let mut settings = d.ok("conversations.channel", json!({"id":chat})).await;
    settings["automatic_routing"] = json!(true);
    settings["handoff_limit"] = json!(2);
    d.ok("conversations.set_channel", settings).await;
    let words = "Go on with the revised plan";
    assert_eq!(d.ok(REVIEW, draft(&chat, &agents, words)).await["kind"], "addressed");
    let request = json!({"conversation_id":chat,"text":words,"request_id":uuid::Uuid::new_v4().to_string()});
    let continued = d.ok(SEND, request.clone()).await;
    assert_eq!(continued["run_id"], root);
    d.until(&root, "done").await;
    // The open task that made the original send deterministic no longer exists.
    // A lost-response retry must not turn the same words into a new selection.
    let before = transcript(&d, &chat).await;
    assert_eq!(d.ok(SEND, request.clone()).await, continued);
    assert_eq!(transcript(&d, &chat).await, before);
    let mut edited = request;
    edited["text"] = json!("Give this to someone else.");
    assert_eq!(d.call(SEND, edited).await.unwrap_err().code, Code::Conflict);
    let card = d.ok("tasks.get", json!({"id":task})).await;
    assert_eq!(card["state"], "done");
    assert_eq!(card["result"], "Plan ready.");
    assert_eq!(d.brain.seen().len(), 5);
    assert!(d.brain.seen()[1..].iter().all(|turn| turn.run_id == root));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn an_ambiguous_or_unavailable_assignment_does_not_override_a_mention() {
    let d = Desk::new(Scripted::replying(|_| vec![answer("Checked.")])).await;
    let (chat, agents) = team(&d).await;
    let sent = assign(
        &d,
        draft(&chat, &agents, "Get separate design and research feedback."),
        json!([
            {"agent_id":agents[1],"reason":"Can research the site"},
            {"agent_id":agents[2],"reason":"Can review the layout"}
        ]),
    )
    .await;
    let original = text(&sent, "message_id");
    let runs = d.ok("runs.list", json!({"conversation_id":chat})).await;
    for run in runs.as_array().unwrap() {
        d.until(&id(run), "done").await;
    }
    let quoted = json!({"conversation_id":chat,"text":"More detail, please.","reply_to":original});
    assert_eq!(d.call(SEND, quoted).await.unwrap_err().code, Code::Conflict);
    let answer =
        transcript(&d, &chat).await.into_iter().find(|m| m["sender"]["agent_id"] == agents[1]).unwrap();
    let named = d
        .ok(SEND, json!({"conversation_id":chat,"text":"@Leela what do you think?","reply_to":answer["id"]}))
        .await;
    assert_eq!(d.until(&text(&named, "run_id"), "done").await["agent_id"], agents[0]);
    d.ok("conversations.update", json!({"id":chat,"agent_ids":[agents[0],agents[2]]})).await;
    let stale = json!({"conversation_id":chat,"text":"Could you add one detail?","reply_to":answer["id"]});
    assert_eq!(d.call(SEND, stale).await.unwrap_err().code, Code::Conflict);
    assert_eq!(d.brain.seen().len(), 4);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn an_exact_quote_takes_precedence_over_an_older_open_assignment_for_the_same_agent() {
    let d = Desk::new(Scripted::replying(|seen| {
        if seen.text().contains("Use room two.") {
            vec![answer("Room booked in the plan.")]
        } else {
            vec![
                call("messages.ask", json!({"question":"Which room?","person_only":true})),
                answer("Waiting for a room number."),
            ]
        }
    }))
    .await;
    let (chat, agents) = team(&d).await;
    let pick = json!([{"agent_id":agents[1],"reason":"Can compare rooms"}]);
    let older = assign(&d, draft(&chat, &agents, "Plan the morning workshop."), pick.clone()).await;
    let older_run = text(&older, "run_id");
    d.until(&older_run, "waiting").await;
    let newer = assign(&d, draft(&chat, &agents, "Plan the afternoon workshop."), pick.clone()).await;
    let newer_run = text(&newer, "run_id");
    d.until(&newer_run, "waiting").await;

    d.brain.then([data(json!({"picks":pick}))]);
    assert_eq!(d.ok(REVIEW, draft(&chat, &agents, "Keep going with the plan.")).await["kind"], "ready");
    let answer = d
        .ok(SEND, json!({"conversation_id":chat,"text":"Use room two.","reply_to":newer["message_id"]}))
        .await;
    assert_eq!(answer["run_id"], newer_run);
    d.until(&newer_run, "done").await;
    assert_eq!(d.run(&older_run).await["state"], "waiting");
}
