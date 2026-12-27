//! A starting preference can never silently broaden an existing agent.
mod common;
use chausar_kernel::{Actor, Role};
use chausar_providers::testkit::{Scripted, Step, answer};
use common::*;
use serde_json::{Value, json};

fn initial() -> Value {
    json!({"plan_first":false,"steer":true,"notify":"needs_you"})
}
fn quiet() -> Value {
    json!({"plan_first":true,"steer":false,"notify":"nothing"})
}
fn snapshot(a: &Value) -> Value {
    json!({"plan_first":a["plan_first"],"steer":a["steer"],"notify":a["notify"]})
}
fn apply(to: &Value, expected: &Value) -> Value {
    json!({"expected":expected,"agents":[{"id":to["id"],"current":snapshot(to)}],"notify":true,"steer":true,"plan_first":true})
}

#[tokio::test(flavor = "multi_thread")]
async fn owner_defaults_survive_restart_and_do_not_rewrite_copies_or_other_workspaces() {
    let d = Desk::new(Scripted::echo()).await;
    let existing = d.ok("agents.create", json!({"name":"First","skills":["@none"]})).await;
    assert_eq!(snapshot(&existing), initial());
    let other = id(&d.ok("workspaces.create", json!({"kind":"business","name":"Second shop"})).await);
    let change = json!({"previous":initial(),"defaults":quiet()});
    for actor in [
        Actor::Person { device_id: "d1".into(), role: Role::Member },
        Actor::Person { device_id: "d2".into(), role: Role::Viewer },
        Actor::Agent { agent_id: id(&existing), run_id: "r".into() },
    ] {
        let caller = d.owner().with_actor(actor);
        for (op, input) in [
            ("agents.defaults", json!({})),
            ("agents.set_defaults", change.clone()),
            ("agents.apply_defaults", apply(&existing, &initial())),
        ] {
            assert!(caller.call(op, input).await.is_err(), "{op}");
        }
    }
    d.ok("agents.set_defaults", change.clone()).await;
    assert!(d.call("agents.set_defaults", change).await.is_err());
    let d = d.restart().await;
    let remote = d.k.ctx(Actor::Owner, Some(&other));
    assert_eq!(remote.call("agents.defaults", json!({})).await.unwrap(), initial());
    let foreign = remote.call("agents.create", json!({"name":"Private"})).await.unwrap();
    assert!(d.call("agents.apply_defaults", apply(&foreign, &quiet())).await.is_err());
    assert_eq!(d.ok("agents.defaults", json!({})).await, quiet());
    let current = d.ok("agents.get", json!({"id":existing["id"]})).await;
    assert_eq!(snapshot(&current), initial());
    assert_eq!(snapshot(&d.ok("agents.duplicate", json!({"id":existing["id"]})).await), initial());
    let new = d.ok("agents.create", json!({"name":"New"})).await;
    assert_eq!(snapshot(&new), quiet());
    let explicit = d.ok("agents.create", json!({"name":"Personal","steer":true,"plan_first":false})).await;
    assert_eq!(snapshot(&explicit), json!({"plan_first":false,"steer":true,"notify":"nothing"}));
    let edit = apply(&existing, &quiet());
    let mut wrong = edit.clone();
    wrong["agents"].as_array_mut().unwrap().push(json!({"id":new["id"],"current":initial()}));
    assert!(d.call("agents.apply_defaults", wrong).await.is_err());
    assert_eq!(snapshot(&d.ok("agents.get", json!({"id":existing["id"]})).await), initial());
    assert_eq!(d.ok("agents.apply_defaults", edit.clone()).await, 1);
    assert!(d.call("agents.apply_defaults", edit).await.is_err());
    let after = d.ok("agents.get", json!({"id":existing["id"]})).await;
    assert_eq!(snapshot(&after), quiet());
    for key in ["autonomy", "tools", "skills", "network", "provider_id", "budget"] {
        assert_eq!(after[key], existing[key], "{key}");
    }
    d.ok("agents.set_defaults", json!({"previous":quiet(),"defaults":initial()})).await;
    let mut selected = apply(&after, &initial());
    selected["notify"] = json!(false);
    assert_eq!(d.ok("agents.apply_defaults", selected).await, 1);
    assert_eq!(
        snapshot(&d.ok("agents.get", json!({"id":existing["id"]})).await),
        json!({"steer":true,"plan_first":true,"notify":"nothing"})
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_busy_agent_queues_when_asked_and_cannot_be_changed_by_a_batch() {
    let d = Desk::new(Scripted::new([Step::AwaitSteer, answer("Done")])).await;
    let mut preference = initial();
    preference["steer"] = json!(false);
    d.ok("agents.set_defaults", json!({"previous":initial(),"defaults":preference})).await;
    let a = d.ok("agents.create", json!({"name":"Careful"})).await;
    let chat = id(&d.ok("conversations.create", json!({"agent_ids":[a["id"]]})).await);
    let run = text(&d.say(&chat, "Start work").await, "run_id");
    d.turns(1).await;
    assert_eq!(d.say(&chat, "Another request").await["delivery"], "queued");
    d.ok("agents.set_defaults", json!({"previous":preference,"defaults":quiet()})).await;
    assert!(d.call("agents.apply_defaults", apply(&a, &quiet())).await.is_err());
    assert_eq!(d.run(&run).await["state"], "working");
    d.ok("runs.stop", json!({"id":run})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn applying_plan_review_stops_real_changes_until_the_owner_answers() {
    use chausar_providers::testkit::call;
    let note = || call("fixture.note", json!({"text":"Check the schedule"}));
    let d = Desk::new(Scripted::new([
        note(),
        call("runs.plan", json!({"steps":[{"text":"Save a reminder","state":"active"}]})),
        answer("Waiting."),
    ]))
    .await;
    d.brain.then([note(), answer("Done.")]);
    let agent = d.ok("agents.create", json!({"name":"Helper","autonomy":"autonomous"})).await;
    d.ok("agents.set_defaults", json!({"previous":initial(),"defaults":quiet()})).await;
    d.ok("agents.apply_defaults", apply(&agent, &quiet())).await;
    let conv = id(&d.ok("conversations.create", json!({"agent_ids":[agent["id"]]})).await);
    let run = text(&d.say(&conv, "Save a reminder").await, "run_id");
    assert_eq!(d.until(&run, "waiting").await["plan_gate"], "asked");
    assert_eq!(d.noted(), 0);
    d.answer(&d.plan(&conv).await, "Yes, start").await.unwrap();
    d.until(&run, "done").await;
    assert_eq!(d.noted(), 1);
}
