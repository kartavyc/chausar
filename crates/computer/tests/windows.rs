//! Synthetic Windows sessions. No native permissions, desktop, processes or network.
mod fake;

use chausar_computer::lists::Lists;
use chausar_computer::platform::windows::Session::{self, Locked, Unknown, Unlocked};
use chausar_kernel::{Autonomy, Code, Ctx, testkit};
use fake::{Fake, PID, fresh, mail};
use serde_json::{Value, json};
use std::time::Duration;

fn set(app: &Fake, session: Session) {
    app.0.lock().unwrap().session = Some(session);
}

fn windows() -> Fake {
    let app = mail();
    set(&app, Unlocked);
    app
}

async fn tree(c: &Ctx) -> chausar_kernel::Result<Value> {
    c.call("computer.tree", json!({"pid": PID})).await
}

fn assert_private(e: &chausar_kernel::Error) {
    assert_eq!(e.code, Code::NotAllowedNow, "{e:?}");
    assert!(e.message.contains("Windows"));
    assert!(e.data.is_none() && e.detail.is_none());
    for text in ["New message", "Fixture Mail", "Notify me", "base64", "5151", "iVBOR"] {
        assert!(!format!("{e:?}").contains(text));
    }
}

#[tokio::test]
async fn locked_or_unknown_withholds_desktop_and_prevents_approval_but_stop_still_works() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let app = windows();
        let (k, owner, agent) = fresh(&app, level).await;
        for session in [Locked, Unknown] {
            set(&app, session);
            for (op, input) in [
                ("computer.windows", json!({})),
                ("computer.apps", json!({})),
                ("computer.tree", json!({"pid":PID})),
                ("computer.menus", json!({"pid":PID})),
                ("computer.show", json!({"pid":PID,"ref":"a.4"})),
                ("computer.screenshot", json!({"pid":PID})),
                ("computer.ask_region", json!({"region":[0.,0.,10.,10.],"question":"Read"})),
                ("computer.press", json!({"pid":PID,"ref":"a.4"})),
            ] {
                assert_private(&owner.call(op, input).await.unwrap_err());
            }
            let input = json!({"pid":PID,"ref":"a.2"});
            assert_private(&agent.call("computer.send", input.clone()).await.unwrap_err());
            let (_, facts) = agent.facts("computer.send", &input).await.unwrap();
            assert!(facts.shown.is_empty() && facts.object_id.is_none() && facts.place.is_none());
            let status = owner.call("computer.status", json!({})).await.unwrap();
            assert_eq!(status["permissions"]["control"], false);
            assert!(status["app"].is_null() && status.get("allowed_apps").is_none());
            assert!(
                !owner
                    .call("computer.sessions", json!({}))
                    .await
                    .unwrap()
                    .to_string()
                    .contains("Fixture Mail")
            );
            assert!(k.ext::<Lists>().unwrap().ids().is_empty());
        }
        owner.call("computer.stop", json!({})).await.unwrap();
        set(&app, Unlocked);
        assert!(tree(&agent).await.is_err());
        assert!(app.did().is_empty());
        k.shutdown().await;
    }
}

#[tokio::test]
async fn loss_of_access_during_read_suppresses_metadata_and_pixels_before_save() {
    let app = windows();
    let (k, owner, agent) = fresh(&app, Autonomy::Prepare).await;
    let switch = app.clone();
    app.0.lock().unwrap().during_windows = Some(Box::new(move || set(&switch, Unknown)));
    assert_private(&agent.call("computer.windows", json!({})).await.unwrap_err());
    for (op, input) in [
        ("computer.screenshot", json!({"pid":PID,"save_as":"Shots/fixture.png"})),
        ("computer.ask_region", json!({"region":[0.,0.,600.,400.],"question":"Read"})),
    ] {
        set(&app, Unlocked);
        let switch = app.clone();
        {
            let mut w = app.0.lock().unwrap();
            w.nodes.truncate(6);
            w.picture = b"fictional pixels".to_vec();
            w.during_capture = Some(Box::new(move || set(&switch, Locked)));
        }
        assert_private(&owner.call(op, input).await.unwrap_err());
    }
    assert_eq!(app.did(), ["picture", "picture"]);
    assert!(owner.call("files.read", json!({"path":"Shots/fixture.png"})).await.is_err());
    k.shutdown().await;
}

#[tokio::test]
async fn late_native_input_is_uncertain_and_needs_a_post_completion_tree() {
    let app = windows();
    let (k, owner, agent) = fresh(&app, Autonomy::Suggest).await;
    let (release, wait) = std::sync::mpsc::channel();
    let (arrived, late) = tokio::sync::oneshot::channel();
    app.0.lock().unwrap().during_press = Some(Box::new(move || {
        wait.recv_timeout(Duration::from_secs(30)).unwrap();
        let _ = arrived.send(());
    }));
    let old = json!({"pid": PID, "ref":"a.4"});
    let err = owner.call("computer.press", old.clone()).await.unwrap_err();
    assert_eq!(err.code, Code::Uncertain, "{err:?}");
    assert!(err.message.contains("may have reached"));
    assert!(err.recovery.unwrap().contains("computer.tree"));
    assert!(app.did().is_empty());
    assert!(k.ext::<Lists>().unwrap().ids().is_empty());
    assert!(tree(&owner).await.is_err(), "a read before late input cannot restore access");
    let history = owner.call("computer.history", json!({})).await.unwrap();
    assert_eq!(history[0]["outcome"], "uncertain");
    let activity = owner.call("computer.activity", json!({"problems":true})).await.unwrap();
    assert_eq!(activity["items"][0]["outcome"], "uncertain");
    release.send(()).unwrap();
    late.await.unwrap();
    // The late worker must return before a tree can be used.
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if owner.call("computer.tree", json!({"pid":PID,"find":"absent"})).await.is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    owner.call("computer.windows", json!({})).await.unwrap();
    for (op, input) in [
        ("computer.press", old.clone()),
        ("computer.key", json!({"pid":PID,"key":"return"})),
        ("computer.scroll", json!({"pid":PID,"x":10,"y":10})),
        ("computer.click", json!({"pid":PID,"x":10,"y":10})),
        ("computer.launch", json!({"app":"dev.example.fixture"})),
        ("computer.type", json!({"pid":PID,"text":"demo"})),
        ("computer.send", json!({"pid":PID,"do":"key","key":"return"})),
        ("computer.delete", json!({"pid":PID,"do":"key","key":"return"})),
    ] {
        for c in [&owner, &agent] {
            let e = c.call(op, input.clone()).await.unwrap_err();
            assert_eq!(e.code, Code::NotAllowedNow, "{op}: {e:?}");
        }
    }
    assert_eq!(app.did(), ["press a.4"]);
    let fresh = tree(&owner).await.unwrap();
    let r = &fresh["controls"].as_array().unwrap().iter().find(|i| i["name"] == "Notify me").unwrap()["ref"];
    assert_ne!(r, "a.4");
    assert!(owner.call("computer.press", old).await.is_err());
    owner.call("computer.press", json!({"pid":PID,"ref":r})).await.unwrap();
    assert_eq!(app.did(), ["press a.4", "press a.4"]);
    k.shutdown().await;
}

#[tokio::test]
async fn locking_during_input_discards_the_result_and_invalidates_pending_approval() {
    let app = windows();
    let (k, owner, agent) = fresh(&app, Autonomy::Suggest).await;
    let scroll = json!({"pid":PID,"x":10,"y":10});
    let ask = agent.call("computer.scroll", scroll.clone()).await.unwrap_err();
    assert_eq!(ask.code, Code::ApprovalRequired);
    let id = ask.data.unwrap()["approval_id"].clone();
    let review = owner.call("approvals.get", json!({"id":id})).await.unwrap();
    let switch = app.clone();
    app.0.lock().unwrap().during_press = Some(Box::new(move || {
        switch.0.lock().unwrap().windows[0].title = Some("Hidden result".into());
        set(&switch, Locked);
    }));
    let e = owner.call("computer.press", json!({"pid":PID,"ref":"a.4"})).await.unwrap_err();
    assert_eq!(e.code, Code::Uncertain);
    assert!(!format!("{e:?}").contains("Hidden result"));
    assert!(k.ext::<Lists>().unwrap().ids().is_empty());
    set(&app, Unlocked);
    assert_eq!(agent.call("computer.scroll", scroll.clone()).await.unwrap_err().code, Code::NotAllowedNow);
    // A Windows text observation restores eligibility, never a previous yes.
    app.0.lock().unwrap().nodes = vec![fake::node("w.1", "ControlType.Text", "Ready", [0.; 4])];
    let observed = tree(&agent).await.unwrap();
    assert_eq!(observed["controls"][0]["name"], "Ready");
    let now = agent.facts("computer.scroll", &scroll).await.unwrap().1;
    assert_ne!(json!(now.content), review["facts"]["content"]);
    let rejected = owner
        .call("approvals.answer", json!({"id":id,"approve":true,"seen":review["facts"]["bound"]}))
        .await
        .unwrap_err();
    assert_eq!(rejected.code, Code::Conflict);
    assert_eq!(app.did(), ["press a.4"]);

    let home = testkit::power_cut(&k).home(&k).await;
    let restarted = testkit::open(
        home,
        k.clock().clone(),
        vec![
            Box::new(chausar_computer::ComputerModule),
            Box::new(fake::Swap(app.clone(), Autonomy::Suggest)),
        ],
    );
    restarted.start().await.unwrap();
    let owner = testkit::owner(&restarted);
    assert_eq!(owner.call("computer.scroll", scroll).await.unwrap_err().code, Code::NotAllowedNow);
    let again = tree(&owner).await.unwrap();
    assert_ne!(observed["controls"][0]["ref"], again["controls"][0]["ref"]);
    assert_eq!(app.did(), ["press a.4"]);
    restarted.shutdown().await;
}
