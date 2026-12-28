//! Agent and owner operation calls against a synthetic adapter and a manual clock.
mod fake;

use chausar_computer::ComputerModule;
use chausar_computer::platform::windows::Session;
use chausar_computer::platform::{Guide, Permissions};
use chausar_kernel::{Autonomy, Code, Ctx, Kernel, testkit};
use fake::{Fake, PID, Swap, mail};
use serde_json::{Value, json};

const PRIVATE: &str = "/home/fixture/private-display";

fn permissions(platform: &str, control: bool, screen: bool, guide: &str) -> Permissions {
    Permissions {
        platform: platform.into(),
        control,
        screen,
        verified: false,
        guidance: vec![Guide {
            permission: guide.into(),
            steps: PRIVATE.into(),
            settings_url: Some(PRIVATE.into()),
        }],
    }
}

async fn enabled(app: &Fake) -> (Kernel, Ctx, Ctx) {
    let k =
        testkit::kernel(vec![Box::new(ComputerModule), Box::new(Swap(app.clone(), Autonomy::Prepare))]).await;
    let owner = testkit::owner(&k);
    owner
        .call(
            "computer.allow_app",
            json!({"app": "dev.example.fixture", "name": "Fixture Mail", "allowed": true}),
        )
        .await
        .unwrap();
    let agent = testkit::agent(&k, "agt_1");
    (k, owner, agent)
}

fn private(value: &Value) {
    let text = value.to_string();
    for machine_data in [PRIVATE, "Fixture Mail", "New message", "dev.example.fixture", "dev_fixture", "5151"]
    {
        assert!(!text.contains(machine_data), "{text}");
    }
}

#[tokio::test]
async fn local_permissions_are_specific_and_screen_recording_is_optional_for_control() {
    let app = mail();
    app.0.lock().unwrap().permissions = Some(permissions("macos", false, false, "accessibility"));
    let (k, owner, agent) = enabled(&app).await;

    let status = agent.call("computer.status", json!({})).await.unwrap();
    let local = owner.call("computer.status", json!({})).await.unwrap();
    let guides = &status["permissions"]["guidance"];
    assert_eq!(guides[0]["permission"], "accessibility");
    assert_eq!(guides[1]["permission"], "screen_recording");
    assert!(guides[0]["steps"].as_str().unwrap().contains("System & App Protection Override"));
    assert!(guides[1]["steps"].as_str().unwrap().contains("Then quit and open Chausar again."));
    for (index, target) in [(0, "Privacy_Accessibility"), (1, "Privacy_ScreenCapture")] {
        assert_eq!(local["permissions"]["guidance"][index]["steps"], guides[index]["steps"]);
        assert!(local["permissions"]["guidance"][index]["settings_url"].as_str().unwrap().ends_with(target));
        assert!(guides[index]["settings_url"].is_null());
    }
    for (operation, input) in
        [("computer.tree", json!({"pid": PID})), ("computer.press", json!({"pid": PID, "ref": "a.2"}))]
    {
        let error = agent.call(operation, input).await.unwrap_err();
        assert_eq!(error.code, Code::Missing);
        assert!(error.message.contains("Accessibility"));
        assert_eq!(error.recovery.as_deref(), status["window_problem"].as_str());
        private(&json!(error));
    }
    assert_eq!(status["state"], "idle");
    private(&status);
    assert_eq!(
        agent.call("computer.open_settings", json!({"permission": "accessibility"})).await.unwrap_err().code,
        Code::Denied
    );

    app.0.lock().unwrap().permissions = Some(permissions("macos", true, false, "screen_recording"));
    let status = agent.call("computer.status", json!({})).await.unwrap();
    assert_eq!(status["permissions"]["control"], true);
    assert_eq!(status["permissions"]["guidance"].as_array().unwrap().len(), 1);
    let error = agent.call("computer.screenshot", json!({"pid": PID})).await.unwrap_err();
    assert_eq!(error.code, Code::Missing);
    assert!(error.message.contains("Screen & System Audio Recording"));
    assert_eq!(status["window_problem"], error.message);
    private(&json!(error));
    assert!(agent.call("computer.tree", json!({"pid": PID})).await.unwrap()["controls"].is_array());
    app.0.lock().unwrap().permissions = Some(permissions("macos", true, true, "screen_recording"));
    let refreshed = agent.call("computer.status", json!({})).await.unwrap();
    assert_eq!(refreshed["permissions"]["screen"], true);
    assert_eq!(refreshed["permissions"]["guidance"], json!([]));
    assert!(app.did().is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn a_locked_or_unknown_display_blocks_agent_reads_and_input_without_a_permission_prompt() {
    let app = mail();
    let (k, owner, agent) = enabled(&app).await;
    app.0.lock().unwrap().permissions = Some(permissions("windows", true, false, "none"));
    for (session, reason) in [(Session::Locked, "is locked"), (Session::Unknown, "signed-in desktop session")]
    {
        app.0.lock().unwrap().session = Some(session);
        let status = agent.call("computer.status", json!({})).await.unwrap();
        let local = owner.call("computer.status", json!({})).await.unwrap();
        let guide = &status["permissions"]["guidance"][0];
        assert_eq!(guide, &local["permissions"]["guidance"][0]);
        assert_eq!(guide["permission"], "session");
        assert!(guide["settings_url"].is_null());
        assert_eq!(status["permissions"]["control"], false);
        for (operation, input) in [
            ("computer.apps", json!({})),
            ("computer.screenshot", json!({"pid": PID})),
            ("computer.press", json!({"pid": PID, "ref": "a.2"})),
        ] {
            let error = agent.call(operation, input).await.unwrap_err();
            assert_eq!(error.code, Code::NotAllowedNow);
            assert!(error.message.contains(reason));
            assert_eq!(guide["steps"], error.message);
            private(&json!(error));
        }
        private(&status);
    }
    assert!(app.did().is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn a_server_reports_its_own_display_problem_and_keeps_controls_on_the_host() {
    let app = mail();
    let (k, owner, agent) = enabled(&app).await;
    let remote = owner.clone().with_device(Some("dev_fixture"), true).with_remote_origin(true);
    for (kind, reason) in [("session", "no X11 display"), ("wayland", "uses Wayland")] {
        app.0.lock().unwrap().permissions = Some(permissions("linux", false, false, kind));
        let status = agent.call("computer.status", json!({})).await.unwrap();
        let error = agent.call("computer.apps", json!({})).await.unwrap_err();
        assert_eq!(error.code, Code::Unavailable);
        assert!(error.message.contains(reason));
        if kind == "session" {
            assert!(error.message.contains("server without a desktop"));
            assert!(error.message.contains("connect to Chausar on a computer that has the app you need"));
            assert!(
                error.recovery.as_deref().unwrap().contains("A server connection uses the server’s desktop")
            );
        } else {
            assert!(error.message.contains("sign-in screen, choose an X11 or Xorg session"));
        }
        let guide = &status["permissions"]["guidance"][0];
        assert_eq!(guide["permission"], kind);
        assert_eq!(guide["steps"], error.message);
        assert!(guide["settings_url"].is_null());
        private(&status);
        private(&json!(error));
        let remote_status = remote.call("computer.sessions", json!({})).await.unwrap();
        assert_eq!(remote_status["view_role"], "viewer");
        assert_eq!(remote_status["window_problem"], status["window_problem"]);
        private(&remote_status);
    }
    app.0.lock().unwrap().permissions = Some(permissions("macos", true, true, "accessibility"));
    for (operation, input) in [
        ("computer.status", json!({})),
        ("computer.apps", json!({})),
        ("computer.open_settings", json!({"permission": "accessibility"})),
    ] {
        let error = remote.call(operation, input).await.unwrap_err();
        assert_eq!(error.code, Code::Denied);
        assert!(error.recovery.as_deref().unwrap().contains("A server connection uses the server’s desktop"));
        private(&json!(error));
    }
    assert!(app.did().is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn status_explains_app_access_even_when_screen_recording_is_off() {
    let app = mail();
    app.0.lock().unwrap().permissions = Some(permissions("macos", true, false, "screen_recording"));
    app.0.lock().unwrap().during_windows = Some(Box::new(|| panic!("status read windows")));
    let (k, owner, agent) = enabled(&app).await;
    owner
        .call(
            "computer.allow_app",
            json!({"app": "dev.example.fixture", "name": "Fixture Mail", "allowed": false}),
        )
        .await
        .unwrap();
    let status = agent.call("computer.status", json!({})).await.unwrap();
    assert_eq!(status["permissions"]["control"], true);
    assert_eq!(status["permissions"]["screen"], false);
    assert_eq!(status["permissions"]["guidance"][0]["permission"], "screen_recording");
    let app_access = &status["permissions"]["guidance"][1];
    assert_eq!(app_access["permission"], "app_access");
    assert!(app_access["steps"].as_str().unwrap().contains("Computer control in Settings"));
    assert!(app_access["settings_url"].is_null());
    private(&status);
    assert!(app.did().is_empty());
    k.shutdown().await;
}
