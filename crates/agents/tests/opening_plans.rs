//! Server preferences affect the next request, never what has been approved.
mod common;

use chausar_kernel::{Actor, Code, Role, testkit};
use chausar_providers::testkit::{Scripted, Step, answer, call};
use common::*;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const GET: &str = "agents.opening_plans";
const SET: &str = "agents.set_opening_plans";
const PROMPT: &str = "Start longer jobs with a short plan.";

async fn host(d: &Desk, enabled: bool, pause: &str) -> Value {
    let previous = d.ok(GET, json!({})).await;
    d.ok(SET, json!({"scope":"server","previous":previous,"enabled":enabled,"pause":pause})).await
}

async fn own(d: &Desk, id: &str, on: Option<bool>) -> Value {
    let previous = d.ok(GET, json!({"agent_id":id})).await;
    d.ok(SET, json!({"scope":"agent","previous":previous,"override_on":on})).await
}

async fn asked(d: &Desk, chat: &str) -> bool {
    let run = text(&d.say(chat, "Review this order").await, "run_id");
    d.until(&run, "done").await;
    d.brain.last().unwrap().system.contains(PROMPT)
}

#[tokio::test(flavor = "multi_thread")]
async fn inherited_plans_and_explicit_choices_apply_on_the_next_request_and_survive_restart() {
    let d = Desk::new(Scripted::echo()).await;
    let lead = id(&d.lead().await);
    let chat = d.chat().await;
    let editor = id(&d.ok("agents.create", json!({"name":"Editor","brief_plan":true})).await);
    let other = id(&d.ok("workspaces.create", json!({"kind":"business","name":"Fictional workshop"})).await);
    let there = d.k.ctx(Actor::Owner, Some(&other));
    let peer = id(&there.call("agents.lead", json!({})).await.unwrap());
    assert!(!asked(&d, &chat).await);
    let saved = host(&d, true, "none").await;
    assert_eq!(there.call(GET, json!({})).await.unwrap(), saved);
    assert_eq!(there.call(GET, json!({"agent_id":peer})).await.unwrap()["default_on"], true);
    assert_eq!(d.call(GET, json!({"agent_id":peer})).await.unwrap_err().code, Code::NotFound);
    assert!(asked(&d, &chat).await);
    assert!(d.brain.last().unwrap().session.is_none());
    assert!(asked(&d, &chat).await);
    assert!(d.brain.last().unwrap().session.is_some());
    let pinned = own(&d, &lead, Some(false)).await;
    assert_eq!(pinned["override_on"], false);
    assert!(!asked(&d, &chat).await);
    assert!(d.brain.last().unwrap().session.is_none());
    let copy = id(&d.ok("agents.duplicate", json!({"id":lead})).await);
    assert_eq!(d.ok(GET, json!({"agent_id":copy})).await["override_on"], false);
    drop(there);
    let d = d.restart().await;
    assert_eq!(d.ok(GET, json!({"agent_id":lead})).await, pinned);
    assert!(own(&d, &lead, None).await["override_on"].is_null());
    assert!(asked(&d, &chat).await);
    host(&d, false, "none").await;
    assert!(!asked(&d, &chat).await);
    assert_eq!(d.ok(GET, json!({"agent_id":editor})).await["override_on"], true);
    d.ok("agents.update", json!({"id":lead,"brief_plan":false})).await;
    host(&d, true, "none").await;
    assert!(!asked(&d, &chat).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_host_can_save_the_reviewed_scope_and_no_setting_grants_access() {
    let d = Desk::new(Scripted::echo()).await;
    let blank = d.ok(GET, json!({})).await;
    let change = json!({"scope":"server","previous":blank,"enabled":true,"pause":"none"});
    let lead = id(&d.lead().await);
    let agent = d.ok(GET, json!({"agent_id":lead})).await;
    for caller in [
        d.owner().with_remote_origin(true),
        d.owner().with_paired(true),
        d.owner().with_actor(Actor::Person { device_id: "d".into(), role: Role::Member }),
        d.owner().with_actor(Actor::Workflow {
            workflow_id: "w".into(),
            run_id: "r".into(),
            step: None,
            reach: None,
        }),
    ] {
        assert!(caller.call(GET, json!({})).await.is_err());
        assert!(caller.call(SET, change.clone()).await.is_err());
    }
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        d.ok("agents.update", json!({"id":lead,"autonomy":level})).await;
        let caller = testkit::agent(&d.k, &lead);
        assert!(caller.call(GET, json!({})).await.is_err());
        assert!(caller.call(SET, change.clone()).await.is_err());
        assert!(
            caller.call(SET, json!({"scope":"agent","previous":agent,"override_on":true})).await.is_err()
        );
    }
    assert!(d.call("settings.get", json!({"key":GET})).await.is_err());
    assert!(d.call("settings.set", json!({"key":GET,"value":{}})).await.is_err());
    assert!(d.call(SET, json!({"scope":"agent","previous":blank,"override_on":true})).await.is_err());
    assert!(
        d.call(SET, json!({"scope":"server","previous":agent,"enabled":true,"pause":"none"})).await.is_err()
    );
    assert!(
        d.call(SET, json!({"scope":"agent","previous":agent,"override_on":true,"network":true}))
            .await
            .is_err()
    );
    let before = d.ok("agents.get", json!({"id":lead})).await;
    d.ok(SET, change.clone()).await;
    host(&d, false, "none").await;
    assert_eq!(d.call(SET, change).await.unwrap_err().code, Code::Conflict);
    assert_eq!(
        d.call(SET, json!({"scope":"agent","previous":agent,"override_on":false})).await.unwrap_err().code,
        Code::Conflict
    );
    own(&d, &lead, Some(true)).await;
    let after = d.ok("agents.get", json!({"id":lead})).await;
    for key in ["plan_first", "network", "autonomy", "tools", "steer", "extra_dirs", "management", "skills"] {
        assert_eq!(before[key], after[key], "{key}");
    }
    assert!(d.brain.seen().is_empty());
}

fn plan() -> Step {
    call("runs.plan", json!({"steps":[{"text":"Review the order","state":"active"}]}))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reading_pause_holds_the_first_outline_and_stop_cancels_the_turn() {
    let d =
        Desk::new(Scripted::new([plan(), call("fixture.note", json!({"text":"after"})), answer("Done.")]))
            .await;
    host(&d, true, "ten_seconds").await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Check the order").await, "run_id");
    let start = Instant::now();
    while d.run(&run).await["plan"].as_array().unwrap().is_empty() {
        assert!(start.elapsed() < Duration::from_secs(8));
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(d.run(&run).await["state"], "working");
    assert_eq!(d.noted(), 0);
    d.ok("runs.stop", json!({"id":run})).await;
    d.until(&run, "stopped").await;
    assert_eq!(d.noted(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_timed_outline_never_answers_a_required_approval() {
    let d = Desk::new(Scripted::new([
        plan(),
        call("fixture.note", json!({"text":"not yet"})),
        answer("Waiting."),
    ]))
    .await;
    let lead = id(&d.lead().await);
    host(&d, true, "five_seconds").await;
    d.plan_first(&lead, true).await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Check the order").await, "run_id");
    assert_eq!(d.until(&run, "waiting").await["plan_gate"], "asked");
    host(&d, false, "none").await;
    own(&d, &lead, Some(true)).await;
    assert!(!d.brain.last().unwrap().system.contains(PROMPT));
    assert_eq!(d.run(&run).await["plan_gate"], "asked");
    assert_eq!(d.noted(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_outline_can_continue_without_granting_a_new_permission() {
    let d = Desk::new(Scripted::new([
        plan(),
        call("fixture.send", json!({"to":"Fictional shop"})),
        answer("Waiting for permission."),
    ]))
    .await;
    host(&d, true, "five_seconds").await;
    let chat = d.chat().await;
    let start = Instant::now();
    let run = text(&d.say(&chat, "Check the order and send it").await, "run_id");
    let waiting = d.until(&run, "waiting").await;
    assert!(start.elapsed() >= Duration::from_secs(5));
    assert!(waiting["plan_gate"].is_null());
    assert_eq!(d.ok("approvals.list", json!({})).await.as_array().unwrap().len(), 1);
    assert_eq!(d.world.sent.load(std::sync::atomic::Ordering::SeqCst), 0);
}
