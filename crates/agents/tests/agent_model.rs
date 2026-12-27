//! A header edit changes actual model requests while each chat keeps its own override.
mod common;
use chausar_kernel::{Actor, Code, Role};
use chausar_providers::runtime::Effort;
use chausar_providers::testkit::{Scripted, Step, answer};
use common::*;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn an_owner_edits_the_agent_while_the_current_request_keeps_going() {
    let brain = Scripted::replying(|_| vec![answer("Ready")]);
    brain.then([Step::AwaitSteer, answer("Finished on the original model")]);
    let d = Desk::new(brain).await;
    let main = d.chat().await;
    let other = d.chat().await;
    let agent = id(&d.lead().await);
    let initial = json!({"provider_id":"scripted","model":"original","effort":"low"});
    let next = json!({"provider_id":"scripted","model":"next","effort":"high"});
    let local = json!({"provider_id":"scripted","model":"local","effort":"medium"});
    d.ok("agents.update", json!({"id":agent, "ai":initial})).await;
    d.ok("conversations.pause", json!({"id":other})).await;
    d.say(&other, "Waiting for the local choice").await;
    d.ok("conversations.schedule_ai", json!({"id":other, "next":{"choice":local}})).await;

    let started = text(&d.say(&main, "Current request").await, "run_id");
    d.turns(1).await;
    let edit = json!({"id":agent, "ai":next, "expected_ai":initial});
    let member = d.owner().with_actor(Actor::Person { device_id: "fixture".into(), role: Role::Member });
    assert_eq!(member.call("agents.update", edit.clone()).await.unwrap_err().code, Code::Denied);
    let saved = d.ok("agents.update", edit.clone()).await;
    assert_eq!(saved["next_ai"], next);
    assert_eq!(saved["model"], initial["model"]);
    assert_eq!(d.call("agents.update", edit).await.unwrap_err().code, Code::Conflict);
    assert_eq!(d.run(&started).await["choice"], initial);
    assert_eq!(d.run(&started).await["state"], "working");
    assert_eq!(d.brain.seen().len(), 1);
    assert_eq!(d.brain.last().unwrap().effort, Some(Effort::Low));
    let queued =
        d.ok("messages.send", json!({"conversation_id":main,"text":"Next request","mode":"queue"})).await;
    assert_eq!(queued["delivery"], "queued");
    d.ok("runs.steer", json!({"id":started,"text":"Finish now"})).await;
    d.until(&started, "done").await;
    d.turns(2).await;
    assert_eq!(d.brain.last().unwrap().model.as_deref(), Some("next"));
    assert_eq!(d.brain.last().unwrap().effort, Some(Effort::High));
    assert!(d.brain.last().unwrap().session.is_none());
    assert!(d.lead().await["next_ai"].is_null());
    assert!(d.ok("conversations.get", json!({"id":main})).await["choice"].is_null());

    assert_eq!(d.ok("conversations.get", json!({"id":other})).await["next_ai"]["choice"], local);
    d.ok("conversations.resume", json!({"id":other})).await;
    d.turns(3).await;
    assert_eq!(d.brain.last().unwrap().model.as_deref(), Some("next"));
    if let Some(run) = d.ok("conversations.get", json!({"id":other})).await["active"][0]["id"].as_str() {
        d.until(run, "done").await;
    }
    let local_run = text(&d.say(&other, "Use the local choice").await, "run_id");
    d.until(&local_run, "done").await;
    assert_eq!(d.brain.last().unwrap().model.as_deref(), Some("local"));
    assert_eq!(d.brain.last().unwrap().effort, Some(Effort::Medium));
}
