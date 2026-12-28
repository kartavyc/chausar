//! Remembering a fact must not let a teammate defeat the audience of the note.
mod common;
use chausar_kernel::{Actor, Clock, Module, Role, Setup, testkit};
use chausar_providers::testkit::{Scripted, answer};
use common::*;
use serde_json::json;
use std::sync::Arc;

// A claimed role alone is insufficient to run a turn for a teammate.
struct Members;
impl Module for Members {
    fn name(&self) -> &'static str {
        "members"
    }
    fn register(&self, s: &mut Setup) {
        s.member_write(|_, device, _| Ok(device == "peer"));
    }
}

async fn shared_desk(brain: Arc<Scripted>) -> Desk {
    let home = testkit::temp_home();
    let clock = Clock::manual(testkit::START);
    let world = Arc::new(World::default());
    let mut all = modules(&brain, &world);
    all.push(Box::new(Members));
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.unwrap();
    Desk { k, home, clock, brain, world }
}

#[tokio::test(flavor = "multi_thread")]
async fn private_notes_stay_with_the_agent_and_owner_even_when_the_subject_matches() {
    let d = Desk::new(Scripted::echo()).await;
    let a = d.agent("Anu").await;
    let b = d.agent("Bina").await;
    let anu = testkit::agent(&d.k, &a);
    let bina = testkit::agent(&d.k, &b);
    let member =
        d.k.ctx(Actor::Person { device_id: "peer".into(), role: Role::Member }, d.owner().workspace().ok());
    let shared = anu
        .call("memory.save", json!({"text":"The orchard is in Mumbai","subject":"orchard"}))
        .await
        .unwrap();
    let private = anu
        .call("memory.save", json!({"text":"The orchard is in Delhi","subject":"orchard","private":true}))
        .await
        .unwrap();
    assert_eq!(private["agent_id"], a);
    assert_eq!(private["state"], "active");
    let query = json!({"query":"orchard"});
    let want = json!({"id":private["id"]});
    for who in [&anu, &d.owner()] {
        let visible = who.call("memory.search", query.clone()).await.unwrap();
        assert_eq!(visible.as_array().unwrap().len(), 2, "{visible}");
        assert_eq!(who.call("memory.why", want.clone()).await.unwrap()["others"], json!([]));
    }
    for who in [&bina, &member] {
        let notes = who.call("memory.search", query.clone()).await.unwrap();
        assert_eq!(notes, json!([shared.clone()]));
        assert_eq!(who.call("memory.why", json!({"id":shared["id"]})).await.unwrap()["others"], json!([]));
        assert!(who.call("memory.why", want.clone()).await.is_err());
    }
    assert_eq!(member.call("memory.list", json!({"agent_id":a})).await.unwrap(), json!([]));
    assert_eq!(member.call("memory.list", json!({})).await.unwrap(), json!([shared]));
    assert!(member.call("memory.save", json!({"private":true,"text":"Do not share this"})).await.is_err());
    assert!(d.call("memory.save", json!({"private":true,"text":"Do not share this"})).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn settling_a_conflict_does_not_replace_another_records_fact_or_private_fact() {
    let d = Desk::new(Scripted::echo()).await;
    let a = d.agent("Anu").await;
    let anu = testkit::agent(&d.k, &a);
    let note = |id: &str, city: &str, private: bool| json!({"text":format!("The branch is in {city}"),"subject":"branch","about":{"type":"contact","id":id},"private":private});
    d.ok("memory.save", note("one", "Pune", false)).await;
    let other = d.ok("memory.save", note("two", "Shimla", false)).await;
    let private = anu.call("memory.save", note("one", "Agra", true)).await.unwrap();
    let guess = anu.call("memory.save", note("one", "Kochi", false)).await.unwrap();
    assert_eq!(guess["state"], "disputed");
    let why = d.ok("memory.why", json!({"id":guess["id"]})).await;
    assert_eq!(why["others"].as_array().unwrap().len(), 1);
    d.ok("memory.update", json!({"id":guess["id"],"confirm":true})).await;
    for note in [other, private] {
        let why = d.ok("memory.why", json!({"id":note["id"]})).await;
        assert_eq!(why["memory"]["state"], "active");
        assert_eq!(why["others"], json!([]));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_limited_request_neither_loads_memory_nor_reuses_an_unrestricted_session() {
    let d = shared_desk(Scripted::replying(|_| vec![answer("OK")])).await;
    let a = id(&d.lead().await);
    let agent = testkit::agent(&d.k, &a);
    agent
        .call("memory.save", json!({"text":"Bakery sales were highest in May","private":true}))
        .await
        .unwrap();
    d.ok("memory.save", json!({"text":"The bakery sells oat bread"})).await;
    d.ok("memory.save", json!({"kind":"preference","text":"Use navy ink"})).await;
    let chat = d.chat().await;
    let first = d.say(&chat, "Tell me about the bakery").await;
    d.until(&text(&first, "run_id"), "done").await;
    for word in ["oat bread", "highest in May", "navy ink"] {
        assert!(d.heard().contains(word), "{}", d.heard());
    }
    let ask =
        |tools: serde_json::Value| json!({"prompt":"Which bakery?","tools":tools,"conversation_id":chat});
    for tools in [json!([]), json!(["files.read"])] {
        d.ok("agents.ask", ask(tools)).await;
        let request = d.brain.last().unwrap();
        for word in ["oat bread", "highest in May", "navy ink"] {
            assert!(!request.text().contains(word), "{}", request.text());
        }
        assert!(request.session.is_none());
    }
    d.ok("agents.ask", ask(json!(["memory.search"]))).await;
    assert!(d.heard().contains("highest in May"));
    let member =
        d.k.ctx(Actor::Person { device_id: "peer".into(), role: Role::Member }, d.owner().workspace().ok());
    let start =
        member.call("messages.send", json!({"conversation_id":chat,"text":"Which bakery?"})).await.unwrap();
    d.until(&text(&start, "run_id"), "done").await;
    let request = d.brain.last().unwrap();
    assert!(request.session.is_none());
    assert!(!request.text().contains("highest in May"), "{}", request.text());
    assert!(request.text().contains("oat bread"), "{}", request.text());
    let on_behalf =
        d.k.ctx(Actor::Agent { agent_id: a, run_id: text(&start, "run_id") }, d.owner().workspace().ok());
    let hits = on_behalf.call("memory.search", json!({"query":"bakery"})).await.unwrap();
    assert_eq!(hits.as_array().unwrap().len(), 1);
    assert!(hits[0]["agent_id"].is_null());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_cannot_join_a_live_turn_that_already_heard_private_notes() {
    use chausar_providers::testkit::Step;
    let d = shared_desk(Scripted::new([Step::AwaitSteer, answer("OK"), answer("Next")])).await;
    let a = id(&d.lead().await);
    let agent = testkit::agent(&d.k, &a);
    agent
        .call("memory.save", json!({"text":"Bakery sales were highest in May","private":true}))
        .await
        .unwrap();
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Visit the bakery").await, "run_id");
    d.turns(1).await;
    assert!(d.heard().contains("highest in May"));
    let member = d.owner().with_actor(Actor::Person { device_id: "peer".into(), role: Role::Member });
    let msg = |text: &str| json!({"conversation_id":chat,"text":text,"mode":"steer"});
    let queued = member.call("messages.send", msg("Tell me about the bakery")).await.unwrap();
    assert_eq!(queued["delivery"], "queued");
    assert!(d.brain.last().unwrap().steered.is_empty());
    d.ok("messages.send", msg("Keep going")).await;
    d.until(&run, "done").await;
}
