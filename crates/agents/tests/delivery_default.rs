mod common;
use chausar_kernel::{Actor, Code, Role};
use chausar_providers::testkit::{Scripted, Step, answer};
use common::{Desk, id, text};
use serde_json::json;

const READ: &str = "messages.delivery_default";
const WRITE: &str = "messages.set_delivery_default";

#[tokio::test(flavor = "multi_thread")]
async fn server_choice_survives_restart_and_rejects_stale_or_unprivileged_edits() {
    let d = Desk::new(Scripted::echo()).await;
    let old = d.ok(READ, json!({})).await;
    assert_eq!(old["join"], true);
    let input = json!({"join":false,"revision":old["revision"]});
    let member = d.owner().with_actor(Actor::Person { device_id: "reader".into(), role: Role::Member });
    assert!(member.call(WRITE, input.clone()).await.is_err());
    assert!(d.call("settings.set", json!({"key":READ,"value":input})).await.is_err());
    assert!(d.call("settings.get", json!({"key":READ})).await.is_err());
    let saved = d.ok(WRITE, input.clone()).await;
    assert_eq!(saved["join"], false);
    let other = id(&d.ok("workspaces.create", json!({"name":"Other shop","kind":"business"})).await);
    let other = d.k.ctx(Actor::Owner, Some(&other));
    assert_eq!(other.call(READ, json!({})).await.unwrap(), saved);
    assert_eq!(other.call(WRITE, input).await.unwrap_err().code, Code::Conflict);
    drop(other);
    let d = d.restart().await;
    assert_eq!(d.ok(READ, json!({})).await, saved);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_can_queue_by_default_but_an_explicit_correction_joins_the_right_reply() {
    let d = Desk::new(Scripted::new([Step::AwaitSteer, answer("Changed.")])).await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Check the order.").await, "run_id");
    d.turns(1).await;
    let old = d.ok(READ, json!({})).await;
    d.ok(WRITE, json!({"join":false,"revision":old["revision"]})).await;
    let later = d.say(&chat, "Check the stock next.").await;
    assert_eq!(later["delivery"], "queued");
    d.ok("messages.queue_hold", json!({"id":later["message_id"]})).await;
    let correction =
        d.ok("messages.send", json!({"conversation_id":chat,"text":"Use the red box.","mode":"steer"})).await;
    assert_eq!(correction["delivery"], "steered");
    assert_eq!(correction["run_id"], run);
    d.until(&run, "done").await;
    let seen = d.brain.last().unwrap();
    assert_eq!(seen.steered.len(), 1);
    assert!(format!("{:?}", seen.steered).contains("Use the red box."));
    let queue = d.ok("messages.queue", json!({"conversation_id":chat})).await;
    assert_eq!(queue[0]["id"], later["message_id"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_set_to_wait_still_waits_when_the_server_defaults_to_join() {
    let d = Desk::new(Scripted::new([Step::AwaitSteer, answer("Done.")])).await;
    let chat = d.chat().await;
    let lead = id(&d.lead().await);
    d.ok("agents.update", json!({"id":lead,"steer":false})).await;
    d.say(&chat, "Check the order.").await;
    d.turns(1).await;
    assert_eq!(d.say(&chat, "Check the stock next.").await["delivery"], "queued");
    d.ok("runs.stop", json!({"conversation_id":chat})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn switching_join_back_on_applies_to_an_existing_conversation() {
    let d = Desk::new(Scripted::new([Step::AwaitSteer, answer("Updated.")])).await;
    let chat = d.chat().await;
    let old = d.ok(READ, json!({})).await;
    let off = d.ok(WRITE, json!({"join":false,"revision":old["revision"]})).await;
    let run = text(&d.say(&chat, "Make the list.").await, "run_id");
    d.turns(1).await;
    d.ok(WRITE, json!({"join":true,"revision":off["revision"]})).await;
    let next = d.say(&chat, "Also include packing.").await;
    assert_eq!(next["delivery"], "steered");
    assert_eq!(next["run_id"], run);
    d.until(&run, "done").await;
    assert_eq!(d.brain.last().unwrap().steered.len(), 1);
    assert_eq!(d.ok("messages.queue", json!({"conversation_id":chat})).await, json!([]));
}
