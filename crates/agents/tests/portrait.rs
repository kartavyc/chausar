//! Only a human in this workspace can see the picture. An owner may replace or remove
//! exactly the one in view. A portrait isn't part of a portable profile or the event log.
mod common;
use chausar_kernel::{Actor, Code, Role};
use chausar_providers::testkit::Scripted;
use common::*;
use serde_json::json;

const SAVE: &str = "agents.set_portrait";
const GET: &str = "agents.portrait";

#[tokio::test(flavor = "multi_thread")]
async fn pictures_are_for_this_team_and_survive_restart_without_entering_profiles_or_events() {
    let d = Desk::new(Scripted::echo()).await;
    let agent = d.agent("Portrait").await;
    let pixels = "508fc9ff".repeat(96 * 96);
    let save = json!({"id":agent,"previous":"","rgba":pixels});
    let revision = d.ok(SAVE, save.clone()).await;
    let d = d.restart().await;
    let request = json!({"id":agent,"revision":revision});
    assert_eq!(d.ok(GET, request.clone()).await, pixels);
    assert_eq!(d.ok("agents.get", json!({"id":agent})).await["portrait"], revision);
    for op in ["agents.get", "agents.list", "agents.export"] {
        let input = if op == "agents.get" { json!({"id":agent}) } else { json!({}) };
        assert!(!d.ok(op, input).await.to_string().contains(&pixels[..64]));
    }
    let events: i64 = d
        .k
        .db()
        .read(|db| {
            Ok(db.query_row("SELECT count(*) FROM events WHERE instr(data,?) > 0", [&pixels[..64]], |r| {
                r.get(0)
            })?)
        })
        .unwrap();
    assert_eq!(events, 0);
    let other = id(&d.ok("workspaces.create", json!({"name":"Elsewhere","kind":"business"})).await);
    let outside = d.k.ctx(Actor::Owner, Some(&other));
    assert_eq!(outside.call(GET, request.clone()).await.unwrap_err().code, Code::NotFound);
    assert_eq!(outside.call(SAVE, save.clone()).await.unwrap_err().code, Code::NotFound);
    for role in [Role::Viewer, Role::Member] {
        let other = d.owner().with_actor(Actor::Person { device_id: "dev_view".into(), role });
        assert_eq!(other.call(GET, request.clone()).await.unwrap(), pixels);
        assert_eq!(other.call(SAVE, save.clone()).await.unwrap_err().code, Code::Denied);
    }
    let robot = d.owner().with_actor(Actor::Agent { agent_id: agent.clone(), run_id: "run_picture".into() });
    assert_eq!(robot.call(GET, request).await.unwrap_err().code, Code::Denied);
    assert_eq!(robot.call(SAVE, save).await.unwrap_err().code, Code::Denied);
    let copy = d.ok("agents.duplicate", json!({"id":agent})).await;
    assert!(copy["portrait"].is_null());
}

#[tokio::test(flavor = "multi_thread")]
async fn malformed_input_and_stale_edits_fail_and_removal_deletes_the_pixels() {
    let d = Desk::new(Scripted::echo()).await;
    let agent = d.agent("Portrait").await;
    let pixels = "ffaa00ff".repeat(96 * 96);
    for wrong in [
        "https://example.invalid".into(),
        "abcd".into(),
        "zzzz".repeat(96 * 96 * 2),
        "00000000".repeat(96 * 96),
    ] {
        assert!(d.call(SAVE, json!({"id":agent,"previous":"","rgba":wrong})).await.is_err());
    }
    let first = d.ok(SAVE, json!({"id":agent,"previous":"","rgba":pixels})).await;
    let second = d.ok(SAVE, json!({"id":agent,"previous":first,"rgba":pixels})).await;
    assert_ne!(first, second);
    assert_eq!(d.call(GET, json!({"id":agent,"revision":first})).await.unwrap_err().code, Code::Conflict);
    assert_eq!(
        d.call(SAVE, json!({"id":agent,"previous":first,"rgba":null})).await.unwrap_err().code,
        Code::Conflict
    );
    assert_eq!(d.ok(GET, json!({"id":agent,"revision":second})).await, pixels);
    d.ok(SAVE, json!({"id":agent,"previous":second,"rgba":null})).await;
    let empty = || {
        d.k.db()
            .read(|db| Ok(db.query_row("SELECT count(*) FROM agent_portraits", [], |r| r.get::<_, i64>(0))?))
            .unwrap()
            == 0
    };
    assert!(empty());
    d.ok(SAVE, json!({"id":agent,"previous":"","rgba":pixels})).await;
    d.ok("agents.remove", json!({"id":agent})).await;
    assert!(empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn reply_colour_is_separate_from_avatar_and_respects_old_clients_and_editors() {
    let d = Desk::new(Scripted::echo()).await;
    let id = d.agent("Colour").await;
    let change = |from: &str, to: &str| json!({"id":id,"chat_color":to,"expected_chat_color":from});
    let revision = d.ok(SAVE, json!({"id":id,"previous":"","rgba":"7788ffff".repeat(96*96)})).await;
    for wrong in ["#1234", "javascript:alert(1)", "#fffffff", "var(--bg)"] {
        assert!(d.call("agents.update", change("", wrong)).await.is_err());
    }
    let edit = change("", "#1144ff");
    let me = d.owner();
    let member = d.owner().with_actor(Actor::Person { device_id: "dev_view".into(), role: Role::Member });
    assert_eq!(member.call("agents.update", edit.clone()).await.unwrap_err().code, Code::Denied);
    let (_, facts) = me.facts("agents.update", &edit).await.unwrap();
    assert!(facts.shown.iter().any(|line| line.label == "Reply colour" && line.text == "#1144ff"));
    d.ok("agents.update", edit).await;
    assert_eq!(d.call("agents.update", change("", "#ff2211")).await.unwrap_err().code, Code::Conflict);
    assert!(d.call("agents.update", json!({"id":id,"chat_color":"#ababab"})).await.is_err());
    let old = d.ok("agents.update", json!({"id":id,"avatar":{"color":"#cc4422"}})).await;
    assert_eq!(old["portrait"], revision);
    assert_eq!(old["chat_color"], "#1144ff");
    let d = d.restart().await;
    let bundle = d.ok("agents.export", json!({"ids":[id]})).await;
    assert_eq!(bundle["agents"][0]["agent"]["chat_color"], "#1144ff");
    let copy = d.ok("agents.duplicate", json!({"id":id})).await;
    assert_eq!(copy["chat_color"], "#1144ff");
    assert!(copy["portrait"].is_null());
    let clear = d.ok("agents.update", change("#1144ff", "")).await;
    assert!(clear["chat_color"].is_null());
    assert_eq!(clear["portrait"], revision);
    assert_eq!(clear["avatar"]["color"], "#cc4422");
}
