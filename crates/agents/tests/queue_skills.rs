//! A skill picked for one message is not permission to use a different procedure.
mod common;
use chausar_kernel::{Actor, Code};
use chausar_providers::testkit::Scripted;
use common::*;
use serde_json::{Value, json};

async fn save(d: &Desk, name: &str, body: &str) -> Value {
    d.ok("skills.save", json!({"name":name,"description":"Summarise","body":body})).await
}
#[tokio::test(flavor = "multi_thread")]
async fn explicit_requests_must_match_the_ordered_skills_and_each_recipient() {
    let d = Desk::new(Scripted::echo()).await;
    let a = save(&d, "recap", "Read notes.").await;
    let b = save(&d, "summary", "Draft a summary.").await;
    let allowed = d.agent("Reva").await;
    let denied = d.agent("Nav").await;
    d.ok("agents.update", json!({"id":denied,"skills":["@none"]})).await;
    let chat = id(&d.ok("conversations.create", json!({"agent_ids":[allowed,denied]})).await);
    let base = json!({"conversation_id":chat,"to":[allowed],"text":"Monday","skills":[a["id"],b["id"]],"expect_skills":[a["current"]["id"],b["current"]["id"]]});
    for bad in [
        json!({"expect_skills":[]}),
        json!({"expect_skills":[a["current"]["id"]]}),
        json!({"expect_skills":[b["current"]["id"],a["current"]["id"]]}),
        json!({"skills":[a["id"],a["id"]],"expect_skills":[a["current"]["id"],a["current"]["id"]]}),
        json!({"skills":["recap",b["id"]]}),
        json!({"to":[allowed,denied]}),
        json!({"to":[denied]}),
    ] {
        let mut i = base.clone();
        i.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
        assert_eq!(d.call("messages.send", i).await.unwrap_err().code, Code::Conflict);
    }
    assert_eq!(d.ok("messages.list", json!({"conversation_id":chat})).await, json!([]));
    let sent = d.ok("messages.send", base).await;
    d.turns(1).await;
    assert!(d.heard().contains("use the skill recap"));
    assert!(d.heard().contains("use the skill summary"));
    let caller = d.k.ctx(
        Actor::Agent { agent_id: allowed.clone(), run_id: text(&sent, "run_id") },
        d.owner().workspace().ok(),
    );
    save(&d, "recap", "New unrelated instructions.").await;
    assert_eq!(caller.call("skills.read", json!({"name":"recap"})).await.unwrap_err().code, Code::Conflict);
    assert_eq!(caller.call("skills.get", json!({"id":a["id"]})).await.unwrap_err().code, Code::Conflict);
    assert!(
        !caller
            .call("skills.list", json!({}))
            .await
            .unwrap()
            .to_string()
            .contains("New unrelated instructions.")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn changed_skills_and_lost_permission_do_not_block_the_following_request() {
    let d = Desk::new(Scripted::echo()).await;
    let a = save(&d, "recap", "Read notes.").await;
    let b = save(&d, "summary", "Draft a summary.").await;
    let agent = id(&d.lead().await);
    let chat = d.chat().await;
    let info = json!({"conversation_id":chat});
    d.ok("conversations.pause", json!({"id":chat})).await;
    let first=d.ok("messages.send",json!({"conversation_id":chat,"text":"Monday","skills":[a["id"]],"expect_skills":[a["current"]["id"]]})).await;
    // Older callers omit expectations. Capture the active revision at send time.
    let next =
        d.ok("messages.send", json!({"conversation_id":chat,"text":"Tuesday","skills":[b["id"]]})).await;
    d.say(&chat, "Plain request").await;
    d.ok("agents.update", json!({"id":agent,"skills":[a["id"]]})).await;
    save(&d, "recap", "Updated.").await;
    d.ok("conversations.resume", json!({"id":chat})).await;
    d.turns(1).await;
    assert!(d.heard().contains("Plain request"));
    assert!(!d.heard().contains("wants you to use"));
    let waiting = d.ok("messages.queue", info).await;
    assert_eq!(waiting.as_array().unwrap().len(), 2);
    for (i, key) in [first, next].iter().enumerate() {
        assert_eq!(waiting[i]["state"], "after_stop");
        assert_eq!(waiting[i]["reason"], "skill_unavailable");
        assert_eq!(waiting[i]["id"], key["message_id"]);
        assert_eq!(
            d.call("messages.queue_continue", json!({"id":key["message_id"]})).await.unwrap_err().code,
            Code::Conflict
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn legacy_queued_skill_arrays_still_deliver_to_an_authorised_agent() {
    let d = Desk::new(Scripted::echo()).await;
    let skill = save(&d, "recap", "Review the notes.").await;
    let chat = d.chat().await;
    d.ok("conversations.pause", json!({"id":chat})).await;
    let m = d.say(&chat, "Summarise").await;
    // Before revision checks, this column was always an array of skill ids.
    d.k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE queued_messages SET skills=? WHERE id=?",
                [json!([skill["id"]]).to_string(), text(&m, "message_id")],
            )?;
            Ok(())
        })
        .unwrap();
    d.ok("conversations.resume", json!({"id":chat})).await;
    d.turns(1).await;
    assert!(d.heard().contains("use the skill recap"));
    assert_eq!(d.ok("messages.queue", json!({"conversation_id":chat})).await, json!([]));
}

const START: &str = "messages.start_with_skills";

#[tokio::test(flavor = "multi_thread")]
async fn starting_with_skills_commits_the_reviewed_message_and_model_or_nothing() {
    let d = Desk::new(Scripted::echo()).await;
    let agent = d.agent("Vani").await;
    let a = save(&d, "recap", "Read notes.").await;
    let b = save(&d, "outline", "Suggest an outline.").await;
    let extra = save(&d, "budget-check", "Check the quote.").await;
    let existing = d.ok("conversations.create", json!({"agent_ids":[agent],"title":"Keep my notes"})).await;
    let base = json!({
        "agent_id":agent, "text":"Review Monday's notes", "skills":[a["id"],b["id"]],
        "expect_skills":[a["current"]["id"],b["current"]["id"]],
        "choice":{"provider_id":"scripted","model":"review-model"}
    });
    for bad in [
        json!({"skills":[],"expect_skills":[]}),
        json!({"expect_skills":[a["current"]["id"],a["current"]["id"]]}),
        json!({"choice":{"provider_id":"missing"}}),
        json!({"conversation_id":existing["id"]}),
        json!({"text":" "}),
    ] {
        let mut request = base.clone();
        request.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
        d.call(START, request).await.unwrap_err();
    }
    d.ok("agents.update", json!({"id":agent,"skills":[a["id"]]})).await;
    assert_eq!(d.call(START, base.clone()).await.unwrap_err().code, Code::Conflict);
    assert_eq!(
        d.ok("conversations.list", json!({"include_archived":true,"include_work":true})).await,
        json!([existing])
    );
    assert_eq!(d.ok("runs.list", json!({})).await, json!([]));
    assert!(d.brain.seen().is_empty());

    d.ok("agents.update", json!({"id":agent,"skills":[a["id"],b["id"],extra["id"]]})).await;
    let chat = d.ok(START, base).await;
    assert_ne!(chat["id"], existing["id"]);
    let run = text(&chat["active"][0], "id");
    d.until(&run, "done").await;
    assert_eq!(d.brain.seen().len(), 1);
    let seen = d.brain.last().unwrap();
    assert_eq!(seen.model.as_deref(), Some("review-model"));
    assert!(seen.tools.iter().any(|tool| tool == "skills.read"));
    assert!(!seen.tools.iter().any(|tool| tool == "tasks.create"));
    assert!(!seen.own_tools);
    assert!(!seen.system.contains("budget-check"));
    assert!(d.heard().contains("use the skill recap"));
    assert!(d.heard().contains("use the skill outline"));
    let caller = d.k.ctx(Actor::Agent { agent_id: agent, run_id: run }, d.owner().workspace().ok());
    assert_eq!(
        caller.call("skills.read", json!({"name":"budget-check"})).await.unwrap_err().code,
        Code::Denied
    );
    assert_eq!(caller.call("skills.get", json!({"id":extra["id"]})).await.unwrap_err().code, Code::Denied);
    assert_eq!(d.ok("conversations.get", json!({"id":existing["id"]})).await, existing);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_cannot_launch_a_skill_set_as_a_person() {
    use chausar_kernel::{Reach, Role, testkit};
    let d = Desk::new(Scripted::echo()).await;
    let agent = d.agent("Vani").await;
    let caller = d.agent("Kiran").await;
    let skill = save(&d, "recap", "Read notes.").await;
    let request = json!({
        "agent_id":agent, "text":"Review Monday's notes", "skills":[skill["id"]],
        "expect_skills":[skill["current"]["id"]]
    });
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        d.ok("agents.update", json!({"id":caller,"autonomy":level})).await;
        let by_agent = testkit::agent(&d.k, &caller);
        let workflow = d.owner().with_actor(Actor::Workflow {
            workflow_id: "wf_notes".into(),
            run_id: "run_notes".into(),
            step: None,
            reach: Some(Reach {
                autonomy: by_agent.autonomy().unwrap(),
                agents: vec![caller.clone()],
                tools: None,
                author: None,
            }),
        });
        for actor in [by_agent, workflow] {
            assert_eq!(actor.call(START, request.clone()).await.unwrap_err().code, Code::Denied);
        }
    }
    let viewer = d.owner().with_actor(Actor::Person { device_id: "reader".into(), role: Role::Viewer });
    assert_eq!(viewer.call(START, request).await.unwrap_err().code, Code::Denied);
    assert_eq!(d.ok("conversations.list", json!({})).await, json!([]));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn moving_a_message_cannot_substitute_a_newer_skill_revision() {
    let d = Desk::new(Scripted::new([chausar_providers::testkit::Step::Hang])).await;
    let skill = save(&d, "summary", "Read notes.").await;
    let chat = d.chat().await;
    let run = d.say(&chat, "Keep working.").await;
    d.turns(1).await;
    let m = d
        .ok(
            "messages.send",
            json!({"conversation_id":chat,"text":"Summarise",
        "mode":"queue","skills":[skill["id"]]}),
        )
        .await;
    save(&d, "summary", "Different instructions.").await;
    let move_to =
        json!({"id":m["message_id"],"expected_text":"Summarise","expected_agent_id":d.lead().await["id"]});
    for op in ["messages.queue_side_chat", "messages.queue_new_chat"] {
        assert_eq!(d.call(op, move_to.clone()).await.unwrap_err().code, Code::Conflict);
    }
    let queue = d.ok("messages.queue", json!({"conversation_id":chat})).await;
    assert_eq!(queue[0]["id"], m["message_id"]);
    assert_eq!(queue[0]["state"], "waiting");
    assert_eq!(d.brain.seen().len(), 1);
    d.ok("runs.stop", json!({"id":run["run_id"]})).await;
}
