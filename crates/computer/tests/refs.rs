//! The right control (step 2 of docs/design/computer-control.md): a ref acts only on the control
//! that was listed, in the app that was listed, read again right before the press.

mod fake;
use chausar_kernel::{Autonomy, Code};
use fake::{PID, fresh, mail, node, unread};
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn a_ref_that_was_never_read_is_refused() {
    let app = mail();
    let (k, owner, agent) = unread(&app, Autonomy::Autonomous).await;
    for who in [&owner, &agent] {
        let e = who.call("computer.press", json!({"pid": PID, "ref": "a.3"})).await.unwrap_err();
        assert_eq!(e.code, Code::Conflict, "{e:?}");
    }
    assert!(app.did().is_empty());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn another_control_at_the_same_place_in_the_tree_is_not_pressed() {
    let app = mail();
    let (k, _owner, agent) = fresh(&app, Autonomy::Autonomous).await;
    // The list showed a row at a.3; the window changed and a.3 is now "Delete all".
    app.0.lock().unwrap().nodes[4] = node("a.3", "AXButton", "Delete all", [10.0, 200.0, 300.0, 20.0]);
    let e = agent.call("computer.press", json!({"pid": PID, "ref": "a.3"})).await.unwrap_err();
    assert_eq!(e.code, Code::Conflict, "{e:?}");
    assert!(e.message.contains("not what was read"), "{e:?}");
    // The same kind and name, moved elsewhere in the window: refused too.
    app.0.lock().unwrap().nodes[4] = node("a.3", "AXRow", "", [10.0, 260.0, 300.0, 20.0]);
    let e = agent.call("computer.press", json!({"pid": PID, "ref": "a.3"})).await.unwrap_err();
    assert_eq!(e.code, Code::Conflict);
    assert!(app.did().is_empty(), "{:?}", app.did());
    // Read again, it is what the list says and goes.
    app.0.lock().unwrap().nodes[4] = node("a.3", "AXRow", "", [10.0, 200.0, 300.0, 20.0]);
    agent.call("computer.press", json!({"pid": PID, "ref": "a.3"})).await.unwrap();
    assert_eq!(app.did(), ["press a.3"]);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_process_id_that_now_belongs_to_another_app_is_refused() {
    let app = mail();
    let (k, owner, agent) = fresh(&app, Autonomy::Autonomous).await;
    // The app quit and the same process id came back as another allowed app.
    {
        let mut w = app.0.lock().unwrap();
        w.app.name = "Other Notes".into();
        w.app.bundle_id = Some("dev.example.other".into());
    }
    owner
        .call(
            "computer.allow_app",
            json!({"app": "dev.example.other", "name": "Other Notes", "allowed": true}),
        )
        .await
        .unwrap();
    let e = agent.call("computer.press", json!({"pid": PID, "ref": "a.3"})).await.unwrap_err();
    assert_eq!(e.code, Code::Conflict);
    assert!(e.message.contains("another app"), "{e:?}");
    assert!(app.did().is_empty());
    k.shutdown().await;
}

/// The window changes between the check and the press: read once more right before it.
#[tokio::test(flavor = "multi_thread")]
async fn the_last_look_is_right_before_the_press() {
    let app = mail();
    let (k, _owner, agent) = fresh(&app, Autonomy::Autonomous).await;
    app.0.lock().unwrap().moves_after = Some(0);
    let e = agent.call("computer.press", json!({"pid": PID, "ref": "a.3"})).await.unwrap_err();
    assert_eq!(e.code, Code::Conflict, "{e:?}");
    assert!(app.did().is_empty(), "{:?}", app.did());
    k.shutdown().await;
}

/// The window changes while the owner reads the question: the approved press is not made on what
/// is there now.
#[tokio::test(flavor = "multi_thread")]
async fn a_yes_presses_only_the_control_that_was_listed() {
    let app = mail();
    let (k, owner, agent) = fresh(&app, Autonomy::Prepare).await;
    let e = agent.call("computer.press", json!({"pid": PID, "ref": "a.2"})).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired);
    let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let q = owner.call("approvals.get", json!({"id": id})).await.unwrap();
    app.0.lock().unwrap().nodes[3].frame = Some([320.0, 300.0, 60.0, 30.0]);
    let _ =
        owner.call("approvals.answer", json!({"id": id, "approve": true, "seen": q["facts"]["bound"]})).await;
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    assert!(app.did().is_empty(), "{:?}", app.did());
    k.shutdown().await;
}
