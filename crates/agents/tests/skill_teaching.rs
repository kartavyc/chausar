mod common;

use chausar_kernel::{Actor, Code, Role, testkit};
use chausar_providers::testkit::{Scripted, Step, answer, call};
use common::*;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;

async fn start(d: &Desk, agent: &str) -> String {
    id(&d.ok("skills.start_teaching", json!({"agent_id": agent, "title": "Teach packing"})).await)
}

fn draft(name: &str) -> Value {
    json!({"name": name, "description": "When packing a paper sample", "body": "1. Count the samples.\n2. Check the envelope."})
}

#[tokio::test(flavor = "multi_thread")]
async fn lesson_resumes_and_uses_review_and_explicit_assignment() {
    let d = Desk::new(Scripted::echo()).await;
    let agent = d.agent("Packing helper").await;
    let ordinary = id(&d.ok("skills.save", draft("ordinary")).await);
    let chat = start(&d, &agent).await;
    assert_eq!(start(&d, &agent).await, chat);
    let d = d.restart().await;
    assert_eq!(id(&d.ok("skills.teaching_session", json!({"id": agent})).await), chat);

    d.brain.then([
        call("fixture.note", json!({"text":"Do the work now"})),
        call("skills.save", draft("ordinary")),
        call("skills.save", draft("paper-samples")),
        call("skills.save", draft("second-draft")),
        answer("I have a draft for review."),
    ]);
    let sent = d.say(&chat, "Count the samples, check the envelope, and propose a skill.").await;
    let run = text(&sent, "run_id");
    d.until(&run, "done").await;
    let seen = d.brain.last().unwrap();
    assert_eq!(seen.tools, ["skills.save"]);
    assert!(seen.text().contains("This is a skill teaching session."));
    assert!(!seen.own_tools);
    assert_eq!(d.world.noted.load(Ordering::SeqCst), 0);
    assert!(seen.results[1].is_err() && seen.results[2].is_ok() && seen.results[3].is_err());
    assert_eq!(d.ok("skills.get", json!({"id": ordinary})).await["current"]["version"], 1);
    let session = d.ok("skills.teaching_session", json!({"id": agent})).await;
    let skill = text(&session, "proposal_id");
    let submitted = d.ok("skills.get", json!({"id": skill})).await;
    assert!(submitted["current"].is_null());
    assert_eq!(submitted["proposed"]["runs"], json!([run]));

    let worker = testkit::agent(&d.k, &agent);
    assert!(worker.call("skills.accept", json!({"id":skill,"version":1})).await.is_err());
    assert_eq!(
        d.call("skills.accept", json!({"id":skill,"version":2})).await.unwrap_err().code,
        Code::Conflict
    );
    let accepted = d.ok("skills.accept", json!({"id":skill,"version":1,"body":"Count twice."})).await;
    assert_eq!(accepted["current"]["body"], "Count twice.");
    assert!(d.ok("skills.teaching_session", json!({"id": agent})).await.is_null());
    assert!(worker.call("skills.read", json!({"name":"paper-samples"})).await.is_err());
    d.ok("agents.update", json!({"id":agent,"skills":[ordinary,skill],"expected_skills":[]})).await;
    assert_eq!(
        worker.call("skills.read", json!({"name":"paper-samples"})).await.unwrap()["text"],
        "Count twice."
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_owner_can_cancel_and_an_old_chat_cannot_publish_or_reopen() {
    let d = Desk::new(Scripted::echo()).await;
    let agent = d.agent("Packing helper").await;
    let chat = start(&d, &agent).await;
    let ws = testkit::first_workspace(&d.k);
    let member = d.k.ctx(Actor::Person { device_id: "fixture-member".into(), role: Role::Member }, Some(&ws));
    assert!(member.call("skills.teaching_session", json!({"id":agent})).await.is_err());
    assert!(member.call("skills.cancel_teaching", json!({"id":chat})).await.is_err());
    let ordinary = d.chat().await;
    assert!(d.call("skills.cancel_teaching", json!({"id":ordinary})).await.is_err());

    d.brain.then([call("skills.save", draft("count-envelopes")), answer("Here is a draft.")]);
    let sent = d.say(&chat, "Propose the envelope count skill.").await;
    let run = text(&sent, "run_id");
    d.until(&run, "done").await;
    let skill = text(&d.ok("skills.teaching_session", json!({"id":agent})).await, "proposal_id");
    d.ok("skills.cancel_teaching", json!({"id":chat})).await;
    assert_eq!(d.ok("conversations.get", json!({"id":chat})).await["state"], "archived");
    let draft = d.ok("skills.get", json!({"id":skill})).await;
    assert!(draft["current"].is_null() && draft["proposed"].is_null());
    assert!(d.call("skills.accept", json!({"id":skill,"version":1})).await.is_err());
    assert!(d.call("skills.rollback", json!({"id":skill,"version":1})).await.is_err());
    let old_run = d.k.ctx(Actor::Agent { agent_id: agent.clone(), run_id: run }, Some(&ws));
    assert!(
        old_run
            .call(
                "skills.save",
                json!({"name":"late-draft","description":"A late draft","body":"Count twice."})
            )
            .await
            .is_err()
    );
    assert!(d.call("messages.send", json!({"conversation_id":chat,"text":"Reopen"})).await.is_err());
    assert!(d.call("conversations.restore", json!({"id":chat})).await.is_err());
    let next = start(&d, &agent).await;
    assert_ne!(next, chat);
    d.ok("skills.cancel_teaching", json!({"id":chat})).await;
    assert_eq!(id(&d.ok("skills.teaching_session", json!({"id":agent})).await), next);

    d.brain.then([Step::Hang]);
    let sent = d.say(&next, "Let's start a second lesson.").await;
    let active = text(&sent, "run_id");
    d.until(&active, "working").await;
    d.ok("skills.cancel_teaching", json!({"id":next})).await;
    d.until(&active, "stopped").await;
    assert!(d.call("runs.resume", json!({"id":active})).await.is_err());
}
