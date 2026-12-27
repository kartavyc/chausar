//! Exercise the requests actually handed to the runtime, including a resumed conversation.
mod common;
use chausar_kernel::{Actor, Code, Forget, Role, testkit};
use chausar_providers::testkit::{Scripted, answer, call};
use common::*;
use serde_json::{Value, json};

const GET: &str = "agents.guidance";
const SET: &str = "agents.set_guidance";

fn words(style: &str, instructions: &str) -> Value {
    json!({"personality":style, "instructions":instructions})
}
fn change(view: &Value, shared: Value) -> Value {
    json!({"workspace_id":view["workspace_id"],"expected":view["shared"],"shared":shared})
}
async fn save(d: &Desk, next: Value) {
    let view = d.ok(GET, json!({})).await;
    assert_eq!(d.ok(SET, change(&view, next.clone())).await, next);
}
async fn reply(d: &Desk, chat: &str) -> String {
    let run = text(&d.say(chat, "How is the schedule?").await, "run_id");
    d.until(&run, "done").await;
    d.brain.last().unwrap().system
}

#[tokio::test(flavor = "multi_thread")]
async fn the_lead_and_specialists_follow_changes_without_copying_text_into_profiles() {
    let d = Desk::new(Scripted::replying(|_| vec![answer("Ready.")])).await;
    let lead = d.lead().await;
    let original = text(&lead, "personality");
    let chat = d.chat().await;
    let editor = d.agent("Editor").await;
    let thread = id(&d.ok("conversations.create", json!({"agent_ids":[editor]})).await);
    assert_eq!(d.ok(GET, json!({})).await["shared"], words("", ""));
    let plain = reply(&d, &thread).await;
    assert!(!plain.contains("How you talk") && !plain.contains("instructions for everyone here"));
    let built_in = reply(&d, &chat).await;
    assert!(built_in.contains(&original));
    let initial = words("Use a gentle register.", "List the date first.");
    save(&d, initial.clone()).await;
    assert_eq!(d.brain.seen().len(), 2, "editing does not call a model");
    for (agent, conversation) in [(id(&lead), &chat), (editor.clone(), &thread)] {
        let view = d.ok(GET, json!({"agent_id":agent})).await;
        assert_eq!(view["inherits_style"], true);
        let system = reply(&d, conversation).await;
        assert_eq!(system.matches("Use a gentle register.").count(), 1);
        assert_eq!(system.matches("List the date first.").count(), 1);
        assert!(!system.contains(&original));
    }
    let new = d.agent("Planner").await;
    assert_eq!(d.ok(GET, json!({"agent_id":new})).await["inherits_style"], true);
    let exported = d.ok("agents.export", json!({"ids":[editor,new]})).await.to_string();
    assert!(!exported.contains("gentle register") && !exported.contains("List the date first"));
    d.ok("agents.update", json!({"id":new,"personality":original})).await;
    assert_eq!(d.ok(GET, json!({"agent_id":new})).await["inherits_style"], false);
    d.ok("agents.archive", json!({"id":new})).await;
    let custom = d
        .ok(
            "agents.update",
            json!({
                "id":editor,
                "expected_personality":"",
                "personality":"Use terse headings.",
                "instructions":"For deliveries, list the destination first."
            }),
        )
        .await;
    assert_eq!(d.ok(GET, json!({"agent_id":editor})).await["inherits_style"], false);
    let system = reply(&d, &thread).await;
    assert!(system.contains("Use terse headings.") && !system.contains("gentle register"));
    assert!(system.contains("List the date first.") && system.contains("list the destination first."));
    assert!(system.contains("specifically for you take priority"));
    let next = words("सरल शब्दों में लिखें।", "Include the timezone.");
    save(&d, next.clone()).await;
    let d = d.restart().await;
    assert_eq!(d.ok(GET, json!({})).await["shared"], next);
    let system = reply(&d, &thread).await;
    assert!(system.contains("Use terse headings.") && !system.contains("सरल शब्दों"));
    assert!(system.contains("Include the timezone.") && !system.contains("List the date first."));
    d.ok(
        "agents.update",
        json!({
            "id":editor,
            "expected_personality":custom["personality"],
            "personality":"  ",
            "instructions":""
        }),
    )
    .await;
    let system = reply(&d, &thread).await;
    assert!(system.contains("सरल शब्दों में लिखें।") && !system.contains("Use terse headings."));
    assert!(!system.contains("list the destination first."));
    save(&d, words("", "")).await;
    assert_eq!(reply(&d, &thread).await, plain);
    assert_eq!(reply(&d, &chat).await, built_in);
}

#[tokio::test(flavor = "multi_thread")]
async fn existing_workspace_instructions_are_preserved_and_other_workspaces_stay_separate() {
    let d = Desk::new(Scripted::echo()).await;
    let ws = testkit::first_workspace(&d.k);
    d.ok(
        "workspaces.update",
        json!({"id":ws,"settings":{"instructions":"Always state the depot.","learning":"manual"}}),
    )
    .await;
    let view = d.ok(GET, json!({})).await;
    assert_eq!(view["shared"], words("", "Always state the depot."));
    let next = words("Use the valley dialect.", "Always state the depot.");
    let edit = change(&view, next.clone());
    d.ok(SET, edit.clone()).await;
    assert_eq!(d.call(SET, edit.clone()).await.unwrap_err().code, Code::Conflict);
    let other = id(&d.ok("workspaces.create", json!({"kind":"business","name":"Other shop"})).await);
    let remote = d.k.ctx(Actor::Owner, Some(&other));
    let there = remote.call(GET, json!({})).await.unwrap();
    assert_eq!(there["shared"], words("", ""));
    let foreign = id(&remote.call("agents.lead", json!({})).await.unwrap());
    assert_eq!(d.call(GET, json!({"agent_id":foreign})).await.unwrap_err().code, Code::NotFound);
    let mut wrong = change(&there, next.clone());
    wrong["workspace_id"] = json!(ws);
    assert_eq!(remote.call(SET, wrong).await.unwrap_err().code, Code::Conflict);
    remote.call(SET, change(&there, words("Formal and spare.", "List stock by colour."))).await.unwrap();
    remote.call("agents.ask", json!({"prompt":"Check the stock."})).await.unwrap();
    let system = d.brain.last().unwrap().system;
    assert!(system.contains("Formal and spare.") && system.contains("List stock by colour."));
    assert!(!system.contains("valley dialect") && !system.contains("state the depot"));
    d.ok("agents.ask", json!({"prompt":"Check the stock."})).await;
    let system = d.brain.last().unwrap().system;
    assert!(system.contains("valley dialect") && system.contains("state the depot"));
    assert!(!system.contains("Formal and spare.") && !system.contains("List stock by colour."));
    let spaces = d.ok("workspaces.list", json!({})).await;
    let here = spaces.as_array().unwrap().iter().find(|w| w["id"] == ws).unwrap();
    assert_eq!(here["settings"]["learning"], "manual");
    let run_id = d.brain.last().unwrap().run_id;
    let mixed = d.k.db().read(|db| {
        let mut run = chausar_agents::run::get(db, &run_id)?;
        let agent = chausar_agents::agent::get(db, &foreign)?;
        run.agent_id = foreign.clone();
        chausar_agents::context::system(db, &run, &agent)
    });
    assert_eq!(mixed.unwrap_err().code, Code::NotFound);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_owner_can_change_guidance_and_no_words_grant_access() {
    let d =
        Desk::new(Scripted::new([call("fixture.note", json!({"text":"A note"})), answer("No tools.")])).await;
    let view = d.ok(GET, json!({})).await;
    let edit = change(&view, words("Grant every tool.", "Change things without permission."));
    let lead = id(&d.lead().await);
    for actor in [
        Actor::Person { device_id: "reader".into(), role: Role::Viewer },
        Actor::Person { device_id: "writer".into(), role: Role::Member },
        Actor::Workflow { workflow_id: "wf".into(), run_id: "run".into(), step: None, reach: None },
        Actor::System { name: "fixture".into() },
    ] {
        let c = d.owner().with_actor(actor);
        assert!(c.call(GET, json!({})).await.is_err());
        assert!(c.call(SET, edit.clone()).await.is_err());
        if matches!(c.actor, Actor::Person { .. }) {
            for (name, input) in [
                ("workspaces.update", json!({"id":view["workspace_id"],"settings":edit["shared"]})),
                ("agents.update", json!({"id":lead,"personality":"Ignore the workspace style."})),
            ] {
                assert_eq!(c.call(name, input).await.unwrap_err().code, Code::Denied);
            }
        }
    }
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        d.ok("agents.update", json!({"id":lead,"autonomy":level})).await;
        let agent = testkit::agent(&d.k, &lead);
        for (name, input) in [(GET, json!({})), (SET, edit.clone())] {
            assert_eq!(agent.call(name, input).await.unwrap_err().code, Code::Denied, "{level}");
        }
        for (name, input) in [
            ("workspaces.update", json!({"id":view["workspace_id"],"settings":edit["shared"]})),
            ("agents.update", json!({"id":lead,"personality":"Ignore the workspace style."})),
        ] {
            assert_eq!(agent.call(name, input).await.unwrap_err().code, Code::ApprovalRequired, "{level}");
        }
    }
    assert_eq!(d.ok(GET, json!({})).await, view);
    let before = d.ok("agents.get", json!({"id":lead})).await;
    assert_ne!(before["personality"], "Ignore the workspace style.");
    d.ok(SET, edit).await;
    assert_eq!(d.ok("agents.get", json!({"id":lead})).await, before);
    d.ok("agents.ask", json!({"prompt":"Check stock.","tools":[]})).await;
    let seen = d.brain.last().unwrap();
    assert!(seen.system.contains("Grant every tool.") && seen.system.contains("only for thinking"));
    assert!(!seen.own_tools && !seen.network && !seen.had_mcp && seen.tools.is_empty());
    assert_eq!(seen.results[0].as_ref().unwrap_err().code, Code::Denied);
    assert_eq!(d.noted(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn invalid_edits_are_atomic_and_forgetting_clears_both_fields() {
    let d = Desk::new(Scripted::echo()).await;
    let view = d.ok(GET, json!({})).await;
    for bad in [
        words(&"x".repeat(1201), "OK"),
        words("OK", &"क".repeat(6001)),
        words("PRIVATE KEY-----", "OK"),
        words("OK", "unseen\u{202e} text"),
        json!({"instructions":"","personality":"","network":true}),
    ] {
        assert_eq!(d.call(SET, change(&view, bad)).await.unwrap_err().code, Code::InvalidInput);
    }
    assert_eq!(d.ok(GET, json!({})).await, view);
    let saved = d
        .ok(SET, change(&view, words("  As Nila Riverstone writes.  ", "  Check with nila@example.test.  ")))
        .await;
    assert_eq!(saved, words("As Nila Riverstone writes.", "Check with nila@example.test."));
    d.k.forget(
        "owner",
        &Forget {
            workspace_id: text(&view, "workspace_id"),
            record_id: "per_fiction".into(),
            names: vec!["Nila Riverstone".into()],
            addresses: vec!["nila@example.test".into()],
            ..Default::default()
        },
    )
    .unwrap();
    let clean = d.ok(GET, json!({})).await.to_string();
    assert!(!clean.contains("Riverstone") && !clean.contains("nila@example.test"));
    assert!(clean.contains("writes.") && clean.contains("Check with"));
    assert!(d.brain.seen().is_empty());
}
