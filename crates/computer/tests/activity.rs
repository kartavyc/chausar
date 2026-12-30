//! Every action below is against Fixture Mail. Never interact with a real app.
mod fake;
use chausar_computer::ComputerModule;
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Module, Role};
use fake::{PID, fresh, mail};
use serde_json::{Value, json};

async fn status(owner: &Ctx) -> Value {
    owner.call("computer.status", json!({})).await.unwrap()
}

#[tokio::test]
async fn a_tray_stop_follows_one_live_revision_and_never_a_replacement() {
    let app = mail();
    let (k, owner, agent) = fresh(&app, Autonomy::Autonomous).await;
    let listed = owner.call("computer.sessions", json!({})).await.unwrap();
    let revision = listed["active"][0]["revision"].as_i64().unwrap();
    assert_eq!(status(&owner).await["revision"], revision);
    agent.call("computer.release", json!({})).await.unwrap();
    agent.call("computer.tree", json!({"pid":PID})).await.unwrap();
    let stale = json!({"expected_revision":revision});
    assert_eq!(owner.call("computer.stop", stale).await.unwrap_err().code, Code::Conflict);
    assert_eq!(status(&owner).await["state"], "agent");
    let listed = owner.call("computer.sessions", json!({})).await.unwrap();
    let current = json!({"expected_revision":listed["active"][0]["revision"].as_i64().unwrap()});
    assert_eq!(owner.call("computer.stop", current.clone()).await.unwrap()["state"], "stopped");
    assert_eq!(owner.call("computer.stop", current).await.unwrap_err().code, Code::Conflict);
    assert_eq!(owner.call("computer.stop", json!({})).await.unwrap()["state"], "stopped");
    assert!(
        owner.call("computer.sessions", json!({})).await.unwrap()["active"].as_array().unwrap().is_empty()
    );
    k.shutdown().await;
}

#[tokio::test]
async fn handoff_survives_restart_and_only_a_current_review_hands_it_back() {
    let app = mail();
    let (k, owner, agent) = fresh(&app, Autonomy::Autonomous).await;
    let started = status(&owner).await;
    assert_eq!(started["agent_id"], "agt_1");
    assert_eq!(started["app"], "Fixture Mail");
    assert_eq!(started["began_at"], k.now());
    k.clock().advance(500);
    agent.call("computer.hand_over", json!({"reason":"Check private words."})).await.unwrap();
    let waiting = status(&owner).await;
    assert_eq!(waiting["state"], "person");
    assert_eq!(waiting["began_at"], started["began_at"]);
    assert_eq!(waiting["last_active_at"], k.now());
    assert_eq!(waiting["reason"], "Check private words.");
    assert!(!owner.call("computer.activity", json!({})).await.unwrap().to_string().contains("private"));
    ComputerModule.start(&k).await.unwrap();
    let recovered = status(&owner).await;
    assert_eq!(recovered["state"], "person");
    assert!(agent.call("computer.tree", json!({"pid":PID})).await.is_err());
    let stale = json!({"expected_revision":waiting["revision"]});
    assert_eq!(owner.call("computer.hand_back", stale).await.unwrap_err().code, Code::Conflict);
    owner.call("computer.hand_back", json!({"expected_revision":recovered["revision"]})).await.unwrap();
    assert_eq!(status(&owner).await["state"], "agent");
    ComputerModule.start(&k).await.unwrap();
    assert_eq!(status(&owner).await["state"], "idle");
    assert!(app.did().is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn revocation_ends_a_handover_and_an_old_button_cannot_resume_a_new_one() {
    let app = mail();
    let (k, owner, agent) = fresh(&app, Autonomy::Autonomous).await;
    owner.call("computer.hand_over", json!({"reason":"First."})).await.unwrap();
    let first = status(&owner).await;
    for allowed in [false, true] {
        owner
            .call(
                "computer.allow_app",
                json!({"app":"dev.example.fixture","name":"Fixture Mail","allowed":allowed}),
            )
            .await
            .unwrap();
        assert_eq!(status(&owner).await["state"], "stopped");
        assert!(agent.call("computer.tree", json!({"pid":PID})).await.is_err());
    }
    let stopped = status(&owner).await;
    owner.call("computer.reset", json!({"expected_revision":stopped["revision"]})).await.unwrap();
    agent.call("computer.tree", json!({"pid":PID})).await.unwrap();
    agent.call("computer.hand_over", json!({"reason":"Second."})).await.unwrap();
    let stale = json!({"expected_revision":first["revision"]});
    assert_eq!(owner.call("computer.hand_back", stale).await.unwrap_err().code, Code::Conflict);
    let second = status(&owner).await;
    assert_eq!(second["state"], "person");
    assert_eq!(second["last_active_at"], first["last_active_at"]);
    owner.call("computer.stop", json!({})).await.unwrap();
    let old_reset = json!({"expected_revision":stopped["revision"]});
    assert_eq!(owner.call("computer.reset", old_reset).await.unwrap_err().code, Code::Conflict);
    assert!(app.did().is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn activity_is_scoped_paged_and_hides_the_contents_of_legacy_actions() {
    let app = mail();
    let (k, owner, agent) = fresh(&app, Autonomy::Autonomous).await;
    assert!(agent.call("computer.activity", json!({})).await.is_err());
    let member = k.ctx(
        Actor::Person { device_id: "member".into(), role: Role::Member },
        owner.workspace_opt().as_deref(),
    );
    assert_eq!(member.call("computer.activity", json!({})).await.unwrap_err().code, Code::Denied);
    let other = owner.call("workspaces.create", json!({"name":"Other","kind":"business"})).await.unwrap();
    let other = k.ctx(Actor::Owner, other["id"].as_str());
    owner.write(|tx| {
        for n in 0..510 {
            tx.execute("INSERT INTO computer_actions(workspace_id,actor,app,action,outcome,at) VALUES(?,'agent:agt_1','/private/app',?,?,?)",
                rusqlite::params![owner.workspace()?,json!({"do":"menu","path":"private menu","text":"private text"}).to_string(), if n==1 {"failed"} else {"done"},tx.now])?;
        }
        Ok(())
    }).unwrap();
    let mut cursor = Value::Null;
    let mut ids = std::collections::HashSet::new();
    loop {
        let report = owner.call("computer.activity", json!({"before":cursor})).await.unwrap();
        assert!(!report.to_string().contains("private"));
        let rows = report["items"].as_array().unwrap();
        assert!(!rows.is_empty() && rows.len() <= 25);
        for row in rows {
            assert!(ids.insert(row["id"].as_i64().unwrap()));
            assert_eq!(row["agent_id"], "agt_1");
            assert!(matches!(row["action"].as_str(), Some("menu" | "tree")));
        }
        cursor = report["before"].clone();
        if cursor.is_null() {
            break;
        }
    }
    assert_eq!(ids.len(), 511);
    let report = owner.call("computer.activity", json!({"problems":true})).await.unwrap();
    assert_eq!(report["items"].as_array().unwrap().len(), 1);
    assert_eq!(report["items"][0]["outcome"], "failed");
    assert!(!owner.call("computer.history", json!({})).await.unwrap().to_string().contains("private"));
    assert_eq!(other.call("computer.activity", json!({})).await.unwrap()["items"], json!([]));
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn approval_before_stop_does_not_survive_a_new_session_in_the_same_app() {
    let app = mail();
    let (k, owner, agent) = fresh(&app, Autonomy::Prepare).await;
    let e = agent.call("computer.press", json!({"pid":PID,"ref":"a.2"})).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired);
    let id = e.data.unwrap()["approval_id"].clone();
    let q = owner.call("approvals.get", json!({"id":id})).await.unwrap();
    owner.call("computer.stop", json!({})).await.unwrap();
    owner.call("computer.reset", json!({})).await.unwrap();
    agent.call("computer.tree", json!({"pid":PID})).await.unwrap();
    let result =
        owner.call("approvals.answer", json!({"id":id,"approve":true,"seen":q["facts"]["bound"]})).await;
    if let Err(e) = result {
        assert_ne!(e.code, Code::Internal);
    }
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    assert!(app.did().is_empty(), "{:?}", app.did());
    k.shutdown().await;
}

#[tokio::test]
async fn names_are_a_local_choice_and_disappear_at_handover() {
    let app = mail();
    let (k, owner, agent) = fresh(&app, Autonomy::Autonomous).await;
    let op = "computer.set_tray_names";
    for caller in [agent.clone(), owner.clone().with_paired(true), owner.clone().with_local_script()] {
        assert!(caller.call(op, json!({"enabled":true})).await.is_err());
    }
    let list = || owner.call("computer.sessions", json!({}));
    let unnamed = list().await.unwrap();
    assert_eq!(unnamed["tray_names"], false);
    assert!(unnamed["active"][0].get("tray_agent").is_none());
    owner.call(op, json!({"enabled":true})).await.unwrap();
    assert_eq!(list().await.unwrap()["active"][0]["tray_agent"], "Fixture helper");
    if let Ok(remote) = owner.clone().with_paired(true).call("computer.sessions", json!({})).await {
        assert!(remote.get("tray_names").is_none());
        assert!(!remote.to_string().contains("Fixture helper"));
    }
    agent.call("computer.hand_over", json!({"reason":"Review this step."})).await.unwrap();
    assert!(list().await.unwrap()["active"][0].get("tray_agent").is_none());
    owner.call(op, json!({"enabled":false})).await.unwrap();
    assert_eq!(list().await.unwrap()["tray_names"], false);
    k.shutdown().await;
}
