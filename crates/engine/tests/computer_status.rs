//! Probe results pass through a real agent turn without a native desktop or provider.
#[path = "../../computer/tests/fake/mod.rs"]
mod fake;

use chausar_computer::ComputerModule;
use chausar_computer::ops::Native;
use chausar_computer::platform::{Guide, Permissions, windows::Session};
use chausar_kernel::{Code, Ctx, Module, Setup, testkit};
use chausar_providers::testkit::{Scripted, answer, call};
use fake::Fake;
use serde_json::{Value, json};
use std::sync::Arc;

const PRIVATE: &str = "/tmp/fictional-private-display";

struct Probe(Fake);

impl Module for Probe {
    fn name(&self) -> &'static str {
        "synthetic_desktop_probe"
    }

    fn register(&self, s: &mut Setup) {
        s.provide(Arc::new(Native(Box::new(self.0.clone()))));
    }
}

fn probe(platform: &str, control: bool, screen: bool, kind: &str, session: Option<Session>) -> Fake {
    Fake::with(|world| {
        world.permissions = Some(Permissions {
            platform: platform.into(),
            control,
            screen,
            verified: false,
            guidance: vec![Guide {
                permission: kind.into(),
                steps: PRIVATE.into(),
                settings_url: Some(PRIVATE.into()),
            }],
        });
        world.session = session;
        world.during_windows = Some(Box::new(|| panic!("status read windows")));
    })
}

async fn send(c: &Ctx, chat: &Value) {
    c.call(
        "messages.send",
        json!({"conversation_id":chat["id"], "text":"Why can't you use the desktop app?"}),
    )
    .await
    .unwrap();
}

async fn setup(probe: &Fake, brain: &Arc<Scripted>, allowed_app: bool) -> (Ctx, Value) {
    let k = testkit::kernel(vec![
        Box::new(chausar_providers::testkit::module(brain.clone())),
        Box::new(chausar_agents::Agents),
        Box::new(ComputerModule),
        Box::new(Probe(probe.clone())),
    ])
    .await;
    let c = testkit::owner(&k);
    if allowed_app {
        c.call(
            "computer.allow_app",
            json!({"app":"dev.example.fixture", "name":"Fixture Mail", "allowed":true}),
        )
        .await
        .unwrap();
    }
    let chat = c.call("conversations.create", json!({})).await.unwrap();
    (c, chat)
}

#[tokio::test]
async fn the_agent_discovers_and_reads_the_host_specific_reason() {
    for (desktop, paired, allowed_app, control, expected) in [
        (
            probe("macos", false, false, "accessibility", None),
            false,
            true,
            false,
            &[
                ("accessibility", "System & App Protection Override"),
                ("screen_recording", "Then quit and open Chausar again."),
            ][..],
        ),
        (
            probe("macos", true, false, "screen_recording", None),
            false,
            true,
            true,
            &[("screen_recording", "Screen & System Audio Recording")][..],
        ),
        (
            probe("linux", false, false, "session", None),
            true,
            true,
            false,
            &[("session", "no X11 display"), ("session", "server without a desktop")][..],
        ),
        (
            probe("linux", false, false, "wayland", None),
            false,
            true,
            false,
            &[("wayland", "choose an X11 or Xorg session and reopen Chausar")][..],
        ),
        (
            probe("windows", true, false, "none", Some(Session::Locked)),
            false,
            true,
            false,
            &[("session", "Ask the person at that computer to unlock it.")][..],
        ),
        (
            probe("windows", true, false, "none", Some(Session::Unknown)),
            false,
            true,
            false,
            &[("session", "signed-in desktop session")][..],
        ),
        (
            probe("windows", true, false, "none", Some(Session::Unlocked)),
            false,
            true,
            true,
            &[("none", "usual access"), ("window", "cannot share window pictures")][..],
        ),
        (
            probe("macos", true, false, "screen_recording", None),
            false,
            false,
            true,
            &[("app_access", "Check Computer control in Settings")][..],
        ),
    ] {
        let brain = Scripted::new([
            call("tools.search", json!({"query":"computer status"})),
            call("tools.call", json!({"name":"computer_status", "input":{}})),
            call("computer.open_settings", json!({"permission":"accessibility"})),
            answer("I checked the desktop status."),
        ]);
        let (c, chat) = setup(&desktop, &brain, allowed_app).await;
        send(&c.clone().with_paired(paired).with_remote_origin(paired), &chat).await;
        testkit::eventually("computer status tool results", || {
            brain.last().is_some_and(|s| s.results.len() == 3)
        })
        .await;
        let turn = brain.last().unwrap();
        assert!(turn.tools.iter().any(|t| t == "computer.status"));
        assert!(
            turn.results[0]
                .as_ref()
                .unwrap()
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["name"] == "computer.status")
        );
        let text = turn.results[1].as_ref().unwrap().as_str().unwrap();
        let body = text
            .strip_prefix("<outside source=\"computer.status\">\n")
            .unwrap()
            .strip_suffix("\n</outside>")
            .unwrap();
        let status: Value = serde_json::from_str(body).unwrap();
        assert_eq!(status["permissions"]["control"], control);
        assert_eq!(status["permissions"]["screen"], false);
        let guides = status["permissions"]["guidance"].as_array().unwrap();
        for &(kind, reason) in expected {
            assert!(
                guides
                    .iter()
                    .any(|g| g["permission"] == kind && g["steps"].as_str().unwrap().contains(reason)),
                "{text}"
            );
        }
        assert!(guides.iter().all(|g| g["settings_url"].is_null()));
        for private in [PRIVATE, "Fixture Mail", "New message", "allowed_apps", "x-apple.systempreferences"] {
            assert!(!text.contains(private), "{text}");
        }
        assert_eq!(turn.results[2].as_ref().unwrap_err().code, Code::Denied);
        assert!(desktop.did().is_empty());
        c.k.shutdown().await;
    }
}

#[tokio::test]
async fn disabled_controls_can_be_explained_without_enabling_them() {
    for profile_disabled in [false, true] {
        let desktop = probe("macos", true, true, "none", None);
        let brain = Scripted::new([
            call("computer.status", json!({})),
            call("computer.apps", json!({})),
            answer("Computer control is unavailable."),
        ]);
        let (c, chat) = setup(&desktop, &brain, true).await;
        if profile_disabled {
            c.call("agents.update", json!({"id":chat["agent_ids"][0], "tools":["agents.list"]}))
                .await
                .unwrap();
        } else {
            c.call("computer.stop", json!({})).await.unwrap();
        }
        send(&c, &chat).await;
        testkit::eventually("disabled computer tool results", || {
            brain.last().is_some_and(|s| s.results.len() == 2)
        })
        .await;
        let turn = brain.last().unwrap();
        assert!(turn.tools.iter().any(|t| t == "computer.status"));
        let status = turn.results[0].as_ref().unwrap_err();
        let apps = turn.results[1].as_ref().unwrap_err();
        if profile_disabled {
            assert_eq!(status.code, Code::Denied);
            assert!(status.message.contains("This agent’s tools"));
            assert!(status.recovery.as_deref().unwrap().contains("What it may do"));
            assert_eq!(apps.code, Code::Denied);
        } else {
            assert_eq!(status.code, Code::NotAllowedNow);
            assert!(status.message.contains("Computer control, and choose Allow again"));
            assert_eq!(apps.code, Code::NotAllowedNow);
        }
        assert!(desktop.did().is_empty());
        c.k.shutdown().await;
    }
}
