//! Computer control against a tiny window this test builds and starts itself. Nothing else on the
//! computer is touched. Where the Accessibility permission is missing, the test checks that every
//! action stops cleanly with guidance, and says so.

use chausar_computer::ComputerModule;
use chausar_kernel::{Code, Kernel, testkit};
use serde_json::{Value, json};
use std::time::Duration;

async fn kernel() -> Kernel {
    testkit::kernel(vec![Box::new(chausar_files::FilesModule::default()), Box::new(ComputerModule)]).await
}

#[tokio::test]
async fn machine_is_sound() {
    assert!(
        chausar_kernel::machine::describe::<chausar_computer::model::ControlMachine>().audit().is_empty()
    );
}

#[tokio::test]
async fn the_owner_can_find_and_revoke_saved_access_after_an_app_closes() {
    let k = kernel().await;
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "agent_a");
    let key = "example.closed.notes";
    for allowed in [true, false] {
        owner
            .call("computer.allow_app", json!({"app":key,"name":"Field notes","allowed":allowed}))
            .await
            .unwrap();
        let status = owner.call("computer.status", json!({})).await.unwrap();
        assert_eq!(status["allowed_apps"][key].as_str(), allowed.then_some("Field notes"));
        let restricted = agent.call("computer.status", json!({})).await.unwrap();
        assert!(restricted.get("allowed_apps").is_none());
    }
}

struct Fixture(std::process::Child);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(target_os = "macos")]
fn fixture() -> Option<Fixture> {
    let out = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("FixtureNotes");
    let src = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixture/FixtureNotes.swift");
    let ok = std::process::Command::new("swiftc")
        .args(["-O", src, "-o"])
        .arg(&out)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        eprintln!("SKIPPED: swiftc could not build the fixture window");
        return None;
    }
    Some(Fixture(std::process::Command::new(&out).spawn().expect("fixture starts")))
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn controls_only_what_the_owner_allowed() {
    let Some(fx) = fixture() else { return };
    let pid = fx.0.id() as i32;
    let k = kernel().await;
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "agent_a");

    let st = owner.call("computer.status", json!({})).await.unwrap();
    let control = st["permissions"]["control"].as_bool().unwrap();
    assert_eq!(st["state"], "idle");
    assert_eq!(st["permissions"]["verified"], false);
    if !control {
        assert_eq!(st["permissions"]["guidance"][0]["permission"], "accessibility");
        assert!(
            st["permissions"]["guidance"][0]["settings_url"]
                .as_str()
                .unwrap()
                .contains("Privacy_Accessibility")
        );
    }

    // The fixture's window shows up; the agent cannot see apps it was not given.
    let mut app: Option<Value> = None;
    for _ in 0..50 {
        let apps = owner.call("computer.apps", json!({})).await.unwrap();
        app = apps.as_array().unwrap().iter().find(|a| a["pid"] == pid).cloned();
        if app.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let app = app.expect("fixture window listed");
    assert_eq!(app["allowed"], false);
    assert!(agent.call("computer.apps", json!({})).await.unwrap().as_array().unwrap().is_empty());
    let e = agent.call("computer.tree", json!({"pid": pid})).await.unwrap_err();
    assert_eq!(e.code, Code::Denied);

    // Sensitive apps cannot be allowed at all.
    let e = owner
        .call(
            "computer.allow_app",
            json!({"app": "com.apple.keychainaccess", "name": "Keychain Access", "allowed": true}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::Denied);
    owner
        .call("computer.allow_app", json!({"app": app["key"], "name": app["name"], "allowed": true}))
        .await
        .unwrap();
    assert_eq!(agent.call("computer.apps", json!({})).await.unwrap().as_array().unwrap().len(), 1);

    if control {
        let tree = agent.call("computer.tree", json!({"pid": pid})).await.unwrap();
        let nodes = tree["controls"].as_array().unwrap();
        let find = |role: &str| {
            nodes.iter().find(|n| n["role"] == role).and_then(|n| n["ref"].as_str()).unwrap().to_string()
        };
        agent
            .call("computer.set_value", json!({"pid": pid, "ref": find("TextField"), "text": "Asha"}))
            .await
            .unwrap();
        // App access doesn't authorize a button with an unknown effect. Exercise
        // the same review and replay path the user sees, on the fixture only.
        let request =
            agent.call("computer.press", json!({"pid": pid, "ref": find("Button")})).await.unwrap_err();
        assert_eq!(request.code, Code::ApprovalRequired);
        let id = request.data.unwrap()["approval_id"].clone();
        let review = owner.call("approvals.get", json!({"id":id})).await.unwrap();
        assert!(review["facts"]["shown"].to_string().contains("Say hello"));
        let greeted = |tree: &serde_json::Value| {
            tree["controls"]
                .as_array()
                .unwrap()
                .iter()
                .any(|n| n["value"] == "Hello Asha" || n["name"] == "Hello Asha")
        };
        assert!(!greeted(&agent.call("computer.tree", json!({"pid":pid})).await.unwrap()));
        owner
            .call("approvals.answer", json!({"id":id,"approve":true,"seen":review["facts"]["bound"]}))
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while !greeted(&agent.call("computer.tree", json!({"pid":pid})).await.unwrap()) {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .expect("the approved greeting appears in the fixture");
        if st["permissions"]["screen"].as_bool().unwrap() {
            let shot = agent
                .call("computer.screenshot", json!({"pid": pid, "save_as": "Shots/fixture.png"}))
                .await
                .unwrap();
            assert_eq!(shot["mime"], "image/png");
        }
    } else {
        // Without the permission every action stops cleanly and says what to do.
        let e = agent.call("computer.tree", json!({"pid": pid})).await.unwrap_err();
        assert_eq!(e.code, Code::Missing, "{e:?}");
        assert!(e.recovery.as_deref().unwrap().contains("Accessibility"));
        let e = agent.call("computer.press", json!({"pid": pid, "ref": "a.0.0"})).await.unwrap_err();
        assert_eq!(e.code, Code::Missing);
        let status = owner.call("computer.status", json!({})).await.unwrap();
        assert_eq!(status["state"], "idle", "missing permission never claims control");
        k.shutdown().await;
        return;
    }
    let st = owner.call("computer.status", json!({})).await.unwrap();
    assert_eq!(st["state"], "agent", "in control is visible");

    // Hand over, and the agent waits.
    agent.call("computer.hand_over", json!({"reason": "Please sign in"})).await.unwrap();
    let e = agent.call("computer.click", json!({"pid": pid, "ref": "a.0"})).await.unwrap_err();
    assert_eq!(e.code, Code::NotAllowedNow);
    owner.call("computer.hand_back", json!({})).await.unwrap();

    // Emergency stop by operation, by anyone; only the owner clears it.
    agent.call("computer.stop", json!({})).await.unwrap();
    let e = agent.call("computer.tree", json!({"pid": pid})).await.unwrap_err();
    assert_eq!(e.code, Code::NotAllowedNow);
    assert_eq!(agent.call("computer.reset", json!({})).await.unwrap_err().code, Code::Denied);
    owner.call("computer.reset", json!({})).await.unwrap();

    // Points outside the allowed app are refused (checked before any input is sent).
    if control {
        let e =
            agent.call("computer.click", json!({"pid": pid, "x": 5000.0, "y": 5000.0})).await.unwrap_err();
        assert_eq!(e.code, Code::Denied);
    }
    let h = owner.call("computer.history", json!({})).await.unwrap();
    assert!(h.as_array().unwrap().iter().any(|x| x["action"]["do"] == "stop"));
    // Each action is also in the activity log.
    let log = owner.call("activity.list", json!({"limit": 100})).await.unwrap();
    assert!(log.as_array().unwrap().iter().any(|e| e["topic"] == "computer_actions"), "{log}");
    drop(fx);
}
