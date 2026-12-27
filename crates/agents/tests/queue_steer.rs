//! A waiting message may change destination once, at its author's request.
mod common;
use chausar_kernel::{Actor, Code, Role};
use chausar_providers::runtime::Capabilities;
use chausar_providers::testkit::{Scripted, Step, answer};
use common::*;
use serde_json::{Value, json};

const STEER: &str = "messages.queue_steer";
const NOW: &str = "messages.queue_now";
const MOVE: &str = "messages.queue_new_chat";

async fn wait(d: &Desk, conv: &str, words: &str) -> (Value, Value) {
    let sent = d.ok("messages.send", json!({"conversation_id":conv,"text":words,"mode":"queue"})).await;
    assert_eq!(sent["delivery"], "queued");
    let chat = d.ok("conversations.get", json!({"id":conv})).await;
    let reply = &chat["active"][0];
    assert_eq!(reply["state"], "working");
    assert!(reply["turn"].is_number());
    let steer = json!({"id":sent["message_id"],"expected_text":words,"expected_run_id":reply["id"],"expected_turn":reply["turn"]});
    let fresh = json!({"id":sent["message_id"],"expected_text":words,"expected_agent_id":reply["agent_id"]});
    (steer, fresh)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_turn_takes_exactly_one_copy_even_after_a_double_click() {
    let d = Desk::new(Scripted::new([Step::AwaitSteer, answer("Blue it is")])).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Paint it red").await, "run_id");
    d.turns(1).await;
    let (first, _) = wait(&d, &conv, "Use blue").await;
    d.ok("messages.queue_hold", json!({"id":first["id"]})).await;
    let (second, fresh) = wait(&d, &conv, "Use blue").await;
    let (left, right) = tokio::join!(d.call(STEER, second.clone()), d.call(STEER, second.clone()));
    assert_ne!(left.is_ok(), right.is_ok());
    let sent = left.or(right).unwrap();
    assert_eq!(sent["message_id"], second["id"]);
    assert_eq!(sent["run_id"], run);
    assert_eq!(sent["delivery"], "steered");
    assert!(d.call(MOVE, fresh).await.is_err());
    d.until(&run, "done").await;
    assert_eq!(d.brain.seen().len(), 1);
    let push = d.brain.last().unwrap().steered;
    assert_eq!(push.len(), 1);
    assert!(format!("{push:?}").contains("Use blue"));
    let rows = d.ok("messages.queue", json!({"conversation_id":conv})).await;
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["id"], first["id"]);
    assert_eq!(rows[0]["state"], "held");
    let messages = d.ok("messages.list", json!({"conversation_id":conv})).await;
    assert_eq!(messages.as_array().unwrap().iter().filter(|m| m["id"] == second["id"]).count(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stale_click_pause_hold_or_stop_cannot_move_or_release_the_message() {
    let d = Desk::new(Scripted::new([Step::AwaitSteer, answer("Done")])).await;
    let conv = d.chat().await;
    d.say(&conv, "Begin").await;
    d.turns(1).await;
    let (steer, fresh) = wait(&d, &conv, "Later").await;
    for (op, original, field, value) in [
        (STEER, &steer, "expected_run_id", json!("wrong")),
        (STEER, &steer, "expected_turn", json!(1000)),
        (NOW, &steer, "expected_run_id", json!("wrong")),
        (NOW, &steer, "expected_turn", json!(1000)),
        (NOW, &steer, "expected_text", json!("older words")),
        (MOVE, &fresh, "expected_agent_id", json!("wrong")),
    ] {
        let mut old = original.clone();
        old[field] = value;
        assert_eq!(d.call(op, old).await.unwrap_err().code, Code::Conflict);
    }
    let reject = || async {
        assert_eq!(d.call(NOW, steer.clone()).await.unwrap_err().code, Code::Conflict);
        assert_eq!(d.call(STEER, steer.clone()).await.unwrap_err().code, Code::Conflict);
        assert_eq!(d.call(MOVE, fresh.clone()).await.unwrap_err().code, Code::Conflict);
    };
    let item = json!({"id":steer["id"]});
    d.ok("conversations.pause", json!({"id":conv})).await;
    reject().await;
    d.ok("conversations.resume", json!({"id":conv})).await;
    d.ok("messages.queue_hold", item.clone()).await;
    reject().await;
    d.ok("messages.queue_edit", json!({"id":steer["id"],"text":"Revised"})).await;
    reject().await;
    d.ok("messages.queue_edit", json!({"id":steer["id"],"text":"Later"})).await;
    d.ok("runs.stop", json!({"conversation_id":conv})).await;
    reject().await;
    assert_eq!(d.ok("messages.queue", json!({"conversation_id":conv})).await[0]["state"], "after_stop");
    assert!(d.brain.last().unwrap().steered.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn unsupported_ai_leaves_the_queue_intact_and_a_new_chat_uses_only_the_selected_message() {
    let brain = Scripted::new([Step::Hang]);
    brain.can(Capabilities { steer: false, ..Default::default() }).then([answer("New reply")]);
    let d = Desk::new(brain).await;
    let conv = d.chat().await;
    let choice = json!({"provider_id":"scripted","model":"other-model","effort":"low"});
    d.ok("conversations.choose_ai", json!({"id":conv,"choice":choice})).await;
    let original = d.say(&conv, "Earlier private detail").await;
    d.turns(1).await;
    let (steer, fresh) = wait(&d, &conv, "Another topic").await;
    let (keep, _) = wait(&d, &conv, "Wait for me").await;
    assert_eq!(d.call(STEER, steer.clone()).await.unwrap_err().code, Code::Conflict);
    let items = json!({"conversation_id":conv});
    assert_eq!(d.ok("messages.queue", items.clone()).await[0]["id"], steer["id"]);
    let child = d.ok(MOVE, fresh.clone()).await;
    assert_ne!(child["id"], conv);
    assert_eq!(child["agent_ids"][0], fresh["expected_agent_id"]);
    assert!(child["parent_id"].is_null());
    assert_eq!(child["choice"], choice);
    assert!(d.call(MOVE, fresh).await.is_err());
    d.until(&text(&child["active"][0], "id"), "done").await;
    let seen = d.brain.last().unwrap();
    assert_eq!(seen.model.as_deref(), Some("other-model"));
    assert!(seen.text().contains("Another topic"));
    assert!(!seen.text().contains("Earlier private detail"));
    let history = d.ok("messages.list", json!({"conversation_id":child["id"]})).await;
    assert_eq!(history[1]["id"], steer["id"]);
    assert_eq!(d.ok("messages.queue", items).await[0]["id"], keep["id"]);
    assert_eq!(d.run(&text(&original, "run_id")).await["state"], "working");
}

#[tokio::test(flavor = "multi_thread")]
async fn no_other_user_or_agent_can_take_over_an_authors_message() {
    let d = Desk::new(Scripted::new([Step::AwaitSteer, answer("Done")])).await;
    let conv = d.chat().await;
    let first = d.say(&conv, "Begin").await;
    d.turns(1).await;
    let (steer, fresh) = wait(&d, &conv, "Still mine").await;
    for role in [Role::Member, Role::Viewer] {
        let other = d.owner().with_actor(Actor::Person { device_id: "another".into(), role });
        for (op, input) in [(STEER, &steer), (NOW, &steer), (MOVE, &fresh)] {
            assert_eq!(other.call(op, input.clone()).await.unwrap_err().code, Code::Denied);
        }
    }
    let agent = text(&fresh, "expected_agent_id");
    let actor = Actor::Agent { agent_id: agent.clone(), run_id: text(&first, "run_id") };
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        d.ok("agents.update", json!({"id":agent,"autonomy":level})).await;
        for (op, input) in [(STEER, &steer), (NOW, &steer), (MOVE, &fresh)] {
            assert!(
                d.owner().with_actor(actor.clone()).call(op, input.clone()).await.is_err(),
                "{level} {op}"
            );
        }
    }
    // There is no device registry in this engine. A person whose workspace
    // access can no longer be verified cannot direct even their own message.
    let old = d.owner().with_actor(Actor::Person { device_id: "former".into(), role: Role::Member });
    let sent = old
        .call("messages.send", json!({"conversation_id":conv,"text":"Still mine","mode":"queue"}))
        .await
        .unwrap();
    for (op, mut input) in [(NOW, steer.clone()), (STEER, steer), (MOVE, fresh)] {
        input["id"] = sent["message_id"].clone();
        assert_eq!(old.call(op, input).await.unwrap_err().code, Code::Denied);
    }
    let queue = d.ok("messages.queue", json!({"conversation_id":conv})).await;
    assert_eq!(queue.as_array().unwrap().len(), 2);
    assert!(d.brain.last().unwrap().steered.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn send_now_interrupts_one_reply_once_and_preserves_the_held_neighbour() {
    let brain = Scripted::new([Step::Hang]);
    brain.then([answer("Urgent answer")]);
    let d = Desk::new(brain).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Begin").await, "run_id");
    d.turns(1).await;
    let (first, _) = wait(&d, &conv, "Earlier unrelated").await;
    d.ok("messages.queue_hold", json!({"id":first["id"]})).await;
    let (urgent, _) = wait(&d, &conv, "Urgent request").await;
    let (left, right) = tokio::join!(d.call(NOW, urgent.clone()), d.call(NOW, urgent.clone()));
    assert_ne!(left.is_ok(), right.is_ok(), "{left:?} {right:?}");
    d.until(&run, "stopped").await;
    d.turns(2).await;
    let seen = d.brain.last().unwrap();
    assert!(seen.text().contains("Urgent request"));
    assert!(!seen.text().contains("Earlier unrelated"));
    let queue = d.ok("messages.queue", json!({"conversation_id":conv})).await;
    assert_eq!(queue.as_array().unwrap().len(), 1);
    assert_eq!(queue[0]["id"], first["id"]);
    assert_eq!(queue[0]["state"], "held");
    let messages = d.ok("messages.list", json!({"conversation_id":conv})).await;
    assert_eq!(messages.as_array().unwrap().iter().filter(|m| m["id"] == urgent["id"]).count(), 1);
}
