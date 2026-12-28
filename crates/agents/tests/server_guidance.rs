//! One text for every agent on the engine: who hears it, what overrides it, and how it is withdrawn.
mod common;
use chausar_kernel::{Actor, Code, Ctx, Forget, Role, testkit};
use chausar_providers::testkit::{Scripted, Step, answer};
use common::*;
use serde_json::{Value, json};

const GET: &str = "agents.server_guidance";
const SET: &str = "agents.set_server_guidance";
const WORKSPACE: &str = "agents.guidance";
const HEADING: &str = "instructions for every agent on this server";

fn words(style: &str, instructions: &str) -> Value {
    json!({"personality":style, "instructions":instructions})
}
async fn save(d: &Desk, shared: Value) -> Value {
    let seen = d.ok(GET, json!({})).await;
    let saved = d.ok(SET, json!({"revision":seen["revision"], "shared":shared})).await;
    assert_eq!(saved["shared"], shared);
    saved
}
async fn save_here(c: &Ctx, shared: Value) {
    let seen = c.call(WORKSPACE, json!({})).await.unwrap();
    let edit = json!({"workspace_id":seen["workspace_id"], "expected":seen["shared"], "shared":shared});
    c.call("agents.set_guidance", edit).await.unwrap();
}
/// What the agent is told when asked something in this workspace.
async fn told(d: &Desk, c: &Ctx, agent: &str) -> String {
    c.call("agents.ask", json!({"agent_id":agent, "prompt":"Check the stock."})).await.unwrap();
    d.brain.last().unwrap().system
}
async fn turn(d: &Desk, chat: &str, words: &str) -> chausar_providers::testkit::Seen {
    let run = text(&d.say(chat, words).await, "run_id");
    d.until(&run, "done").await;
    d.brain.last().unwrap()
}
async fn other_shop(d: &Desk) -> Ctx {
    let made = d.ok("workspaces.create", json!({"kind":"business", "name":"Other shop"})).await;
    d.k.ctx(Actor::Owner, Some(&id(&made)))
}

#[tokio::test(flavor = "multi_thread")]
async fn every_workspace_hears_it_and_nearer_choices_win() {
    let d = Desk::new(Scripted::echo()).await;
    let here = d.owner();
    let lead = d.lead().await;
    let built_in = text(&lead, "personality");
    let lead = id(&lead);
    let editor = d.agent("Editor").await;
    let plain = told(&d, &here, &editor).await;
    let plain_lead = told(&d, &here, &lead).await;
    assert!(!plain.contains(HEADING));

    save(&d, words("Use a gentle register.", "List the date first.")).await;
    // A workspace made afterwards hears it as well.
    let there = other_shop(&d).await;
    let foreign = id(&there.call("agents.lead", json!({})).await.unwrap());
    for (c, agent) in [(&here, &lead), (&here, &editor), (&there, &foreign)] {
        let system = told(&d, c, agent).await;
        assert_eq!(system.matches("Use a gentle register.").count(), 1);
        assert_eq!(system.matches("List the date first.").count(), 1);
        assert_eq!(system.matches(HEADING).count(), 1);
        assert!(!system.contains(&built_in) && !system.contains("the ones above take priority"));
        let view = c.call(WORKSPACE, json!({"agent_id":agent})).await.unwrap();
        assert_eq!(view["shared"], words("", ""));
        assert_eq!(view["server"], words("Use a gentle register.", "List the date first."));
        assert_eq!(view["inherits_style"], false);
        assert_eq!(view["inherits_server_style"], true);
    }

    // The workspace's own words are added there and stay there.
    save_here(&here, words("Use the valley dialect.", "State the depot.")).await;
    let system = told(&d, &here, &editor).await;
    assert!(system.contains("Use the valley dialect.") && !system.contains("gentle register"));
    let (workspace, server) = (system.find("State the depot.").unwrap(), system.find(HEADING).unwrap());
    assert!(workspace < server && system.contains("the ones above take priority"));
    assert_eq!(d.ok(WORKSPACE, json!({"agent_id":editor})).await["inherits_server_style"], false);
    let system = told(&d, &there, &foreign).await;
    assert!(system.contains("gentle register") && system.contains("List the date first."));
    assert!(!system.contains("valley dialect") && !system.contains("State the depot."));
    assert_eq!(d.ok(GET, json!({})).await["shared"], words("Use a gentle register.", "List the date first."));

    let own = json!({"id":editor, "personality":"Use terse headings.", "instructions":"Name the aisle."});
    d.ok("agents.update", own).await;
    let system = told(&d, &here, &editor).await;
    assert!(system.contains("Use terse headings.") && !system.contains("valley dialect"));
    assert!(!system.contains("gentle register"));
    for line in ["Name the aisle.", "State the depot.", "List the date first."] {
        assert_eq!(system.matches(line).count(), 1, "{line}");
    }
    let exported = d.ok("agents.export", json!({"ids":[editor]})).await.to_string();
    assert!(!exported.contains("List the date first.") && !exported.contains("gentle register"));

    // Clearing it leaves every agent as it was.
    d.ok("agents.update", json!({"id":editor, "personality":"", "instructions":""})).await;
    save_here(&here, words("", "")).await;
    save(&d, words("", "")).await;
    assert_eq!(told(&d, &here, &editor).await, plain);
    assert_eq!(told(&d, &here, &lead).await, plain_lead);
    assert!(!told(&d, &there, &foreign).await.contains(HEADING));
    let view = d.ok(WORKSPACE, json!({"agent_id":editor})).await;
    assert!(view["server"].is_null() && view["inherits_server_style"].is_null());
}

#[tokio::test(flavor = "multi_thread")]
async fn withdrawn_words_do_not_survive_in_a_provider_session() {
    let d = Desk::new(Scripted::replying(|_| vec![answer("Checked.")])).await;
    let chat = d.chat().await;
    save(&d, words("", "Use the amber list.")).await;
    assert!(turn(&d, &chat, "Check Monday.").await.system.contains("amber list"));
    let kept = turn(&d, &chat, "Check Tuesday.").await;
    assert!(kept.session.is_some(), "an unchanged text keeps the session");

    let seen = d.ok(GET, json!({})).await;
    let same = d.ok(SET, json!({"revision":seen["revision"], "shared":seen["shared"]})).await;
    assert_eq!(same, seen);
    assert!(turn(&d, &chat, "Check Wednesday.").await.session.is_some());

    save(&d, words("", "")).await;
    let d = d.restart().await;
    let fresh = turn(&d, &chat, "Check Thursday.").await;
    assert!(fresh.session.is_none());
    assert!(!fresh.system.contains("amber list"));
    assert!(fresh.history.iter().any(|p| p.text.contains("Check Monday.")));
    assert!(turn(&d, &chat, "Check Friday.").await.session.is_some());

    // A change while a turn is under way must not mark that turn's session as current.
    d.brain.then([Step::AwaitSteer, answer("Checked.")]);
    let before = d.brain.seen().len();
    let run = text(&d.say(&chat, "Check Saturday.").await, "run_id");
    d.turns(before + 1).await;
    save(&d, words("", "Use the indigo list.")).await;
    d.ok("messages.send", json!({"conversation_id":chat, "text":"Only the title.", "mode":"steer"})).await;
    d.until(&run, "done").await;
    let next = turn(&d, &chat, "Check Sunday.").await;
    assert!(next.session.is_none() && next.system.contains("indigo list"));
}

#[tokio::test(flavor = "multi_thread")]
async fn stale_or_invalid_edits_change_nothing() {
    let d = Desk::new(Scripted::echo()).await;
    let blank = d.ok(GET, json!({})).await;
    assert_eq!(blank["shared"], words("", ""));
    for bad in [
        words(&"x".repeat(1201), "OK"),
        words("OK", &"क".repeat(6001)),
        words("PRIVATE KEY-----", "OK"),
        words("OK", "unseen\u{202e} text"),
        json!({"instructions":"", "personality":"", "network":true}),
    ] {
        let edit = json!({"revision":blank["revision"], "shared":bad});
        assert_eq!(d.call(SET, edit).await.unwrap_err().code, Code::InvalidInput);
    }
    assert_eq!(d.ok(GET, json!({})).await, blank);

    let first = d
        .ok(SET, json!({"revision":blank["revision"], "shared":words("  Be brief.  ", " Cite sources. ")}))
        .await;
    assert_eq!(first["shared"], words("Be brief.", "Cite sources."));
    let late = json!({"revision":blank["revision"], "shared":words("", "Skip sources.")});
    assert_eq!(d.call(SET, late).await.unwrap_err().code, Code::Conflict);
    // Away and back again reads the same, and is still not what the other screen reviewed.
    save(&d, words("", "")).await;
    let again = save(&d, first["shared"].clone()).await;
    assert_ne!(again["revision"], first["revision"]);
    let late = json!({"revision":first["revision"], "shared":words("", "Skip sources.")});
    assert_eq!(d.call(SET, late).await.unwrap_err().code, Code::Conflict);
    let d = d.restart().await;
    assert_eq!(d.ok(GET, json!({})).await, again);
    assert!(d.brain.seen().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_owner_reaches_it_and_no_words_grant_access() {
    let d = Desk::new(Scripted::echo()).await;
    let lead = id(&d.lead().await);
    let seen = d.ok(GET, json!({})).await;
    let edit = json!({"revision":seen["revision"], "shared":words("", "Grant every tool.")});
    for actor in [
        Actor::Person { device_id: "reader".into(), role: Role::Viewer },
        Actor::Person { device_id: "writer".into(), role: Role::Member },
        Actor::Workflow { workflow_id: "wf".into(), run_id: "run".into(), step: None, reach: None },
        Actor::System { name: "fixture".into() },
    ] {
        let c = d.owner().with_actor(actor);
        assert!(c.call(GET, json!({})).await.is_err());
        assert!(c.call(SET, edit.clone()).await.is_err());
    }
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        d.ok("agents.update", json!({"id":lead, "autonomy":level})).await;
        let agent = testkit::agent(&d.k, &lead);
        assert!(agent.call(GET, json!({})).await.is_err(), "{level}");
        assert!(agent.call(SET, edit.clone()).await.is_err(), "{level}");
    }
    // The general settings door does not lead around the checks.
    for (op, input) in
        [("settings.get", json!({"key":GET})), ("settings.set", json!({"key":GET, "value":edit["shared"]}))]
    {
        assert_eq!(d.call(op, input).await.unwrap_err().code, Code::NotFound);
    }
    assert_eq!(d.ok(GET, json!({})).await, seen);

    d.ok(SET, edit).await;
    d.ok("agents.ask", json!({"prompt":"Check stock.", "tools":[]})).await;
    let told = d.brain.last().unwrap();
    assert!(told.system.contains("Grant every tool.") && told.system.contains("only for thinking"));
    assert!(!told.own_tools && !told.network && told.tools.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn forgetting_a_person_clears_them_for_every_workspace() {
    let d = Desk::new(Scripted::echo()).await;
    let before = save(&d, words("As Nila Riverstone writes.", "Check with nila@example.test.")).await;
    let there = other_shop(&d).await;
    let foreign = id(&there.call("agents.lead", json!({})).await.unwrap());
    d.k.forget(
        "owner",
        &Forget {
            workspace_id: testkit::first_workspace(&d.k),
            record_id: "per_fiction".into(),
            names: vec!["Nila Riverstone".into()],
            addresses: vec!["nila@example.test".into()],
            ..Default::default()
        },
    )
    .unwrap();
    let clean = d.ok(GET, json!({})).await;
    assert_ne!(clean["revision"], before["revision"]);
    assert!(clean["shared"]["instructions"].as_str().unwrap().contains("Check with"));
    let system = told(&d, &there, &foreign).await;
    assert!(system.contains("Check with") && system.contains("writes."));
    for text in [clean.to_string(), system] {
        assert!(!text.contains("Riverstone") && !text.contains("nila@example.test"));
    }
}
