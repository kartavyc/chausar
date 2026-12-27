//! The owner's hands (step 6 of docs/design/computer-control.md). The tap itself needs the
//! Accessibility permission and a real keyboard, so it is not run here; what it decides is tested in
//! `watch.rs`, and what that decision does is tested here.

mod fake;
use chausar_computer::watch::Says;
use chausar_kernel::{Autonomy, Code};
use fake::{PID, fresh, mail};
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn a_touch_while_the_agent_has_the_computer_hands_it_to_the_owner() {
    let app = mail();
    let (k, owner, agent) = fresh(&app, Autonomy::Autonomous).await;
    agent.call("computer.press", json!({"pid": PID, "ref": "a.3"})).await.unwrap();
    assert_eq!(owner.call("computer.status", json!({})).await.unwrap()["state"], "agent");
    chausar_computer::owner_said(&k, Says::Touched);
    let s = owner.call("computer.status", json!({})).await.unwrap();
    assert_eq!(s["state"], "person", "{s}");
    assert!(s["reason"].as_str().unwrap_or_default().contains("touched"), "{s}");
    // The agent waits; the owner hands it back with one button.
    let e = agent.call("computer.press", json!({"pid": PID, "ref": "a.3"})).await.unwrap_err();
    assert_ne!(e.code, Code::Internal, "{e:?}");
    assert_eq!(app.did(), ["press a.3"]);
    owner.call("computer.hand_back", json!({})).await.unwrap();
    agent.call("computer.press", json!({"pid": PID, "ref": "a.3"})).await.unwrap();
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn escape_twice_stops_and_a_touch_with_nobody_in_control_changes_nothing() {
    let app = mail();
    let (k, owner, agent) = fresh(&app, Autonomy::Autonomous).await;
    agent.call("computer.release", json!({})).await.unwrap();
    chausar_computer::owner_said(&k, Says::Touched);
    assert_eq!(owner.call("computer.status", json!({})).await.unwrap()["state"], "idle");
    chausar_computer::owner_said(&k, Says::Stop);
    assert_eq!(owner.call("computer.status", json!({})).await.unwrap()["state"], "stopped");
    let e = agent.call("computer.press", json!({"pid": PID, "ref": "a.3"})).await.unwrap_err();
    assert_ne!(e.code, Code::Internal);
    assert!(app.did().is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn an_all_workspace_login_still_cannot_read_the_computer_or_restart_it() {
    use chausar_kernel::{Actor, Role};
    let app = mail();
    let (k, owner, agent) = fresh(&app, Autonomy::Prepare).await;
    let remote = owner.clone().with_paired(true);
    let visible = remote.call("computer.sessions", json!({})).await.unwrap();
    assert_eq!(visible["active"][0]["app"], "Fixture Mail");
    assert_eq!(visible["starts"], 1);
    for role in [Role::Member, Role::Viewer] {
        let c =
            k.ctx(Actor::Person { device_id: "dev_legacy".into(), role }, owner.workspace_opt().as_deref());
        for (op, input) in [
            ("computer.status", json!({})),
            ("computer.ask_region", json!({"question":"What?", "region":[0.,0.,100.,100.]})),
            ("computer.sessions", json!({})),
            ("computer.screenshot", json!({"pid":PID})),
            ("computer.tree", json!({"pid":PID})),
            ("computer.history", json!({})),
            ("computer.hand_back", json!({})),
            ("computer.reset", json!({})),
            ("computer.stop_all", json!({})),
        ] {
            assert_eq!(c.call(op, input).await.unwrap_err().code, Code::Denied, "{op}");
        }
    }
    let other = owner.call("workspaces.create", json!({"kind":"business","name":"Second"})).await.unwrap();
    let second = k.ctx(Actor::Owner, other["id"].as_str());
    for _ in 0..2 {
        remote.call("computer.stop_all", json!({})).await.unwrap();
    }
    assert!(agent.call("computer.tree", json!({"pid":PID})).await.is_err());
    assert!(
        remote
            .call("computer.ask_region", json!({"question":"What?", "region":[0.,0.,100.,100.]}))
            .await
            .is_err()
    );
    assert_eq!(second.call("computer.status", json!({})).await.unwrap()["state"], "stopped");
    remote.call("computer.reset", json!({})).await.unwrap();
    assert_eq!(second.call("computer.status", json!({})).await.unwrap()["state"], "stopped");
    assert!(app.did().is_empty());
    agent.call("computer.tree", json!({"pid":PID})).await.unwrap();
    assert_eq!(owner.call("computer.sessions", json!({})).await.unwrap()["starts"], 2);
    k.shutdown().await;
}

#[tokio::test]
async fn idle_expiry_follows_last_activity_but_never_releases_the_owners_handover() {
    let app = mail();
    let (k, owner, agent) = fresh(&app, Autonomy::Prepare).await;
    k.clock().advance(59000);
    agent.call("computer.tree", json!({"pid":PID})).await.unwrap();
    k.clock().advance(2000);
    assert_eq!(owner.call("computer.sessions", json!({})).await.unwrap()["active"][0]["state"], "agent");
    k.clock().advance(58000);
    chausar_kernel::testkit::eventually("control released", || {
        k.db()
            .read(|db| {
                Ok(db.query_row("SELECT state='idle' FROM computer_control", [], |r| r.get::<_, bool>(0))?)
            })
            .unwrap()
    })
    .await;
    assert!(owner.call("computer.status", json!({})).await.unwrap()["app"].is_null());
    agent.call("computer.tree", json!({"pid":PID})).await.unwrap();
    owner.call("computer.hand_over", json!({"reason":"Enter details."})).await.unwrap();
    k.clock().advance(120000);
    assert!(agent.call("computer.release", json!({})).await.is_err());
    assert!(agent.call("computer.windows", json!({})).await.is_err());
    assert_eq!(owner.call("computer.sessions", json!({})).await.unwrap()["active"][0]["state"], "person");
    owner.call("computer.hand_back", json!({})).await.unwrap();
    agent.call("computer.release", json!({})).await.unwrap();
    k.shutdown().await;
}
