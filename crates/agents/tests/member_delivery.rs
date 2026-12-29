//! A shared conversation does not make every message a correction to somebody else's work.
mod common;
use chausar_kernel::{Actor, Clock, Code, Ctx, Module, Role, Setup, testkit};
use chausar_providers::testkit::{Scripted, Step, answer};
use common::*;
use serde_json::json;
use std::sync::Arc;

struct Participants;
impl Module for Participants {
    fn name(&self) -> &'static str {
        "participants"
    }
    fn register(&self, s: &mut Setup) {
        s.member_write(|_, device, _| Ok(matches!(device, "a" | "b")));
    }
}

async fn team() -> (Desk, Ctx, Ctx, String) {
    let home = testkit::temp_home();
    let clock = Clock::manual(testkit::START);
    let world = Arc::new(World::default());
    let brain = Scripted::new([Step::AwaitSteer, answer("Done")]);
    let mut all = modules(&brain, &world);
    all.push(Box::new(Participants));
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.unwrap();
    let d = Desk { k, home, clock, brain, world };
    let conv = d.chat().await;
    let member =
        |device: &str| d.owner().with_actor(Actor::Person { device_id: device.into(), role: Role::Member });
    let (a, b) = (member("a"), member("b"));
    (d, a, b, conv)
}

#[tokio::test(flavor = "multi_thread")]
async fn joining_another_members_reply_requires_a_deliberate_current_choice() {
    let (d, a, b, conv) = team().await;
    a.call("messages.send", json!({"conversation_id":conv,"text":"Begin"})).await.unwrap();
    d.turns(1).await;
    let chat = b.call("conversations.get", json!({"id":conv})).await.unwrap();
    let reply = &chat["active"][0];
    assert_eq!(reply["requested_by"]["device_id"], "a");
    let queued = b.call("messages.send", json!({"conversation_id":conv,"text":"New thought"})).await.unwrap();
    assert_eq!(queued["delivery"], "queued");
    assert_eq!(
        queued["reason"],
        "Someone else started this reply. Leave your message in line for a separate reply."
    );
    let queue = json!({"conversation_id":conv});
    assert_eq!(a.call("messages.queue", queue.clone()).await.unwrap()[0]["reason"], "");
    assert_eq!(b.call("messages.queue", queue).await.unwrap()[0]["reason"], queued["reason"]);
    let q = b
        .call("messages.send", json!({"conversation_id":conv,"text":"Correction","mode":"steer"}))
        .await
        .unwrap();
    assert_eq!(q["delivery"], "queued");
    let input = json!({"id":q["message_id"],"expected_text":"Correction","expected_run_id":reply["id"],"expected_turn":reply["turn"]});
    let op = "messages.queue_steer";
    assert_eq!(a.call(op, input.clone()).await.unwrap_err().code, Code::Denied);
    let mut old = input.clone();
    old["expected_turn"] = json!(123456);
    assert_eq!(b.call(op, old).await.unwrap_err().code, Code::Conflict);
    assert!(d.brain.last().unwrap().steered.is_empty());
    b.call("messages.queue_hold", json!({"id":queued["message_id"]})).await.unwrap();
    let sent = b.call(op, input).await.unwrap();
    assert_eq!(sent["run_id"], reply["id"]);
    assert_eq!(sent["delivery"], "steered");
    d.until(&text(reply, "id"), "done").await;
    assert_eq!(d.brain.last().unwrap().steered.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_cannot_join_an_owners_reply_even_after_review() {
    let (d, _, b, conv) = team().await;
    d.say(&conv, "Begin").await;
    d.turns(1).await;
    let chat = b.call("conversations.get", json!({"id":conv})).await.unwrap();
    let reply = &chat["active"][0];
    assert_eq!(reply["requested_by"]["kind"], "owner");
    let q = b
        .call("messages.send", json!({"conversation_id":conv,"text":"Correction","mode":"steer"}))
        .await
        .unwrap();
    assert_eq!(q["delivery"], "queued");
    let input = json!({"id":q["message_id"],"expected_text":"Correction","expected_run_id":reply["id"],"expected_turn":reply["turn"]});
    let error = b.call("messages.queue_steer", input).await.unwrap_err();
    assert_eq!(error.code, Code::Conflict);
    assert_eq!(error.message, "You do not have permission to add this message. It is still in line.");
    assert!(d.brain.last().unwrap().steered.is_empty());
    let own = d.ok("messages.send", json!({"conversation_id":conv,"text":"My change","mode":"steer"})).await;
    assert_eq!(own["delivery"], "steered");
    d.until(&text(reply, "id"), "done").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_can_start_a_skill_chat_only_with_current_access_and_without_a_model_override() {
    let (d, member, _, _) = team().await;
    let agent = d.lead().await;
    let skill = d.ok("skills.save", json!({"name":"recap","description":"Recap","body":"Read notes."})).await;
    let op = "messages.start_with_skills";
    let request = json!({
        "agent_id":agent["id"], "text":"Read the minutes", "skills":[skill["id"]],
        "expect_skills":[skill["current"]["id"]]
    });
    let mut with_model = request.clone();
    with_model["choice"] = json!({"provider_id":"scripted","model":"another-model"});
    assert_eq!(member.call(op, with_model).await.unwrap_err().code, Code::Denied);
    let lost = d.owner().with_actor(Actor::Person { device_id: "removed".into(), role: Role::Member });
    // The kernel conceals workspace existence after a device loses its grant.
    assert_eq!(lost.call(op, request.clone()).await.unwrap_err().code, Code::NotFound);
    assert_eq!(d.ok("conversations.list", json!({})).await.as_array().unwrap().len(), 1);
    let chat = member.call(op, request).await.unwrap();
    assert_eq!(chat["active"][0]["requested_by"]["device_id"], "a");
    assert_eq!(d.ok("conversations.list", json!({})).await.as_array().unwrap().len(), 2);
    d.ok("runs.stop", json!({"conversation_id":chat["id"]})).await;
}
