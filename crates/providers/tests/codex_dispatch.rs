//! Exercise Codex's guarded writes with a local protocol fixture.

mod support;

use chausar_kernel::{Code, Error, Result, ToolSpec};
use chausar_providers::ProviderHub;
use chausar_providers::backend::Backend;
use chausar_providers::codex::{Codex, recovery};
use chausar_providers::runtime::{DispatchGuard, Past, Runtime, ToolHost};
use chausar_providers::testkit::request;
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const HISTORY: &str = "Synthetic conversation history";
const INSTRUCTIONS: &str = "Synthetic replacement instructions";
const PROMPT: &str = "Synthetic next prompt";

#[test]
fn fixture() {
    support::play(|hold_at, io| {
        let dir = PathBuf::from(std::env::var_os("FIXTURE_DIR").unwrap());
        let mut received = Vec::new();
        let mut switched = false;
        while let Some(frame) = io.hear() {
            let method = frame["method"].as_str().unwrap();
            let response = match method {
                "account/read" if hold_at.starts_with("login-") => {
                    assert_eq!(frame["params"]["refreshToken"], false);
                    if switched && hold_at == "login-unreadable" {
                        io.say(json!({"id":frame["id"],"error":{"code":-32000,"message":"unavailable"}}));
                        received.push(frame);
                        continue;
                    }
                    let mut login = json!({"type":"chatgpt","planType":"plus","email":"ira@example.test"});
                    if switched {
                        match hold_at {
                            "login-signout" => login = Value::Null,
                            "login-workspace" => login["workspaceName"] = "Other".into(),
                            _ => login["email"] = "other@example.test".into(),
                        }
                    }
                    json!({"account":login,"requiresOpenaiAuth":true})
                }
                "turn/start" => json!({"turn":{"id":"u1"}}),
                "initialize" | "config/read" | "thread/inject_items" => json!({}),
                "initialized" => continue,
                "account/read" => json!({"account":null,"requiresOpenaiAuth":false}),
                "thread/start" | "thread/resume" => {
                    json!({"thread":{"id":"t1"},"activePermissionProfile":{"id":"chausar"}})
                }
                "thread/unsubscribe" => {
                    // Unsubscribe follows the preceding writes on the same pipe.
                    fs::write(dir.join("received"), serde_json::to_vec(&received).unwrap()).unwrap();
                    fs::write(dir.join("unsubscribed"), "").unwrap();
                    json!({"status":"unsubscribed"})
                }
                _ => panic!("Unexpected fixture request {method}"),
            };
            switched |= match hold_at {
                "login-after-history" => method == "thread/inject_items",
                "login-stable" | "login-notice" => false,
                _ => matches!(method, "thread/start" | "thread/resume"),
            };
            let changed = hold_at == "login-notice" && method == "thread/start";
            if changed {
                io.say(json!({"method":"account/login/completed","params":{"success":true}}));
            }
            if method == hold_at || changed {
                fs::write(dir.join("held"), "").unwrap();
                let until = Instant::now() + Duration::from_secs(5);
                while !dir.join("release").exists() {
                    assert!(Instant::now() < until, "fixture was never released");
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
            io.say(json!({"id":frame["id"],"result":response}));
            if method == "turn/start" {
                io.say(json!({"method":"turn/completed","params":{"threadId":"t1","turn":{
                    "id":"u1","status":"completed","items":[{"id":"answer","type":"agentMessage","text":"OK"}]}}}));
            }
            received.push(frame);
        }
    });
}

struct Authority {
    allowed: bool,
    writable_dispatch: bool,
}

struct Host(Arc<Mutex<Authority>>);

fn revoked() -> Error {
    Error::new(Code::NotAllowedNow, "Synthetic grant revoked.")
}

#[async_trait::async_trait]
impl ToolHost for Host {
    async fn tools(&self) -> Result<Vec<ToolSpec>> {
        Ok(vec![])
    }

    async fn call(&self, _: &str, _: Value) -> Result<Value> {
        panic!("The fixture must never call a tool")
    }

    fn native_prompt_guard(&self, writable: bool) -> Result<Option<DispatchGuard>> {
        let authority = self.0.clone();
        Ok(Some(Arc::new(move |write| {
            let mut authority = authority.lock().unwrap();
            if !authority.allowed {
                return Err(revoked());
            }
            authority.writable_dispatch |= writable;
            write();
            Ok(())
        })))
    }
}

enum Case {
    RevokeHistory,
    RevokeReplacement,
    InterruptAfterInjection,
    LoginNotice,
}

async fn stop_while_held(case: Case) -> Vec<Value> {
    let hold_at = match case {
        Case::RevokeHistory => "thread/start",
        Case::RevokeReplacement => "thread/resume",
        Case::InterruptAfterInjection => "thread/inject_items",
        Case::LoginNotice => "login-notice",
    };
    let dir = tempfile::tempdir().unwrap();
    let mut launch = support::program(hold_at);
    launch.only_env = true;
    launch.env.push(("FIXTURE_DIR".into(), dir.path().display().to_string()));
    let codex = Arc::new(Codex::new(Some(launch)));
    let authority = Arc::new(Mutex::new(Authority { allowed: true, writable_dispatch: false }));
    let approval = Arc::new(Mutex::new(true));
    let (mut req, _steer) = request(PROMPT, dir.path(), Arc::new(Host(authority.clone())));
    if matches!(case, Case::RevokeReplacement) {
        req.session = Some("t1@chausar#previous".into());
        req.system = INSTRUCTIONS.into();
        let approval = approval.clone();
        req.prompt_guard =
            Some(Arc::new(move || if *approval.lock().unwrap() { Ok(()) } else { Err(revoked()) }));
    } else {
        req.history.push(Past { from_agent: false, text: HISTORY.into() });
    }
    req.effort = None;
    let cancel = req.cancel.clone();
    let mut changed = codex.changed().unwrap();
    let work = {
        let codex = codex.clone();
        let (events, _) = support::collect();
        tokio::spawn(async move { codex.turn(req, events).await })
    };

    support::until("the fixture holds its reply", 5, || dir.path().join("held").exists()).await;
    let expected = match case {
        Case::LoginNotice => {
            tokio::time::timeout(Duration::from_secs(3), changed.changed()).await.unwrap().unwrap();
            Code::Conflict
        }
        Case::RevokeHistory => {
            authority.lock().unwrap().allowed = false;
            Code::NotAllowedNow
        }
        Case::RevokeReplacement => {
            *approval.lock().unwrap() = false;
            Code::NotAllowedNow
        }
        Case::InterruptAfterInjection => {
            cancel.cancel();
            Code::Cancelled
        }
    };
    fs::write(dir.path().join("release"), "").unwrap();
    let error = tokio::time::timeout(Duration::from_secs(5), work).await.unwrap().unwrap().unwrap_err();
    assert_eq!(error.code, expected);
    assert!(!authority.lock().unwrap().writable_dispatch);
    support::until("Codex unsubscribes", 5, || dir.path().join("unsubscribed").exists()).await;
    let frames: Vec<Value> = serde_json::from_slice(&fs::read(dir.path().join("received")).unwrap()).unwrap();
    assert!(frames.iter().all(|f| f["method"] != "turn/start" && !f.to_string().contains(PROMPT)));
    frames
}

#[tokio::test]
async fn revoking_access_while_opening_a_thread_withholds_history_and_prompt() {
    let frames = stop_while_held(Case::RevokeHistory).await;
    assert!(frames.iter().all(|f| f["method"] != "thread/inject_items" && !f.to_string().contains(HISTORY)));
}

#[tokio::test]
async fn revoking_approval_while_resuming_withholds_replacement_instructions_and_prompt() {
    let frames = stop_while_held(Case::RevokeReplacement).await;
    assert!(
        frames.iter().all(|f| f["method"] != "thread/inject_items" && !f.to_string().contains(INSTRUCTIONS))
    );
}

#[tokio::test]
async fn interrupting_after_injection_keeps_writable_dispatch_unrecorded() {
    let frames = stop_while_held(Case::InterruptAfterInjection).await;
    assert!(frames.iter().any(|f| f["method"] == "thread/inject_items" && f.to_string().contains(HISTORY)));
}

#[tokio::test]
async fn another_sign_in_invalidates_the_turn_even_if_the_same_account_returns() {
    let frames = stop_while_held(Case::LoginNotice).await;
    assert!(frames.iter().all(|f| f["method"] != "thread/inject_items" && !f.to_string().contains(HISTORY)));
}

#[tokio::test]
async fn private_writes_require_the_same_login_even_without_a_reopen_receipt() {
    for role in [
        "login-prompt",
        "login-history",
        "login-after-history",
        "login-resume",
        "login-signout",
        "login-workspace",
        "login-unreadable",
        "login-stable",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut launch = support::program(role);
        launch.only_env = true;
        launch.env.push(("FIXTURE_DIR".into(), dir.path().display().to_string()));
        let codex = Codex::new(Some(launch));
        let authority = Arc::new(Mutex::new(Authority { allowed: true, writable_dispatch: false }));
        let (mut req, _steer) = request(PROMPT, dir.path(), Arc::new(Host(authority.clone())));
        req.effort = None;
        if role == "login-resume" {
            req.system = INSTRUCTIONS.into();
            req.session = Some("t1@chausar#previous".into());
        } else if matches!(role, "login-history" | "login-after-history" | "login-stable") {
            req.history.push(Past { from_agent: false, text: HISTORY.into() });
        }
        let (events, mut seen) = tokio::sync::mpsc::channel(16);
        let result = tokio::time::timeout(Duration::from_secs(5), codex.turn(req, events)).await.unwrap();
        let stable = role == "login-stable";
        if stable {
            assert_eq!(result.unwrap().text, "OK");
        } else {
            let error = result.unwrap_err();
            let reason = if role == "login-unreadable" { "account_unverified" } else { "account_changed" };
            assert_eq!(error.code, Code::Conflict, "{role}");
            assert_eq!(error.data, Some(json!({"provider":"codex","reason":reason})), "{role}");
            assert!(error.recovery.is_some());
            assert!(!ProviderHub::worth_falling_back(&error));
            assert!(!recovery::lost(&error) && !recovery::reopen_timeout(&error));
            assert!(!format!("{error:?}").contains("example.test"));
        }
        assert_eq!(authority.lock().unwrap().writable_dispatch, stable, "{role}");
        let mut accepted = false;
        while let Some(event) = seen.recv().await {
            accepted |= matches!(event, chausar_providers::runtime::TurnEvent::CodexAccepted(_));
        }
        assert_eq!(accepted, stable, "{role}");
        support::until("unsubscribe", 5, || dir.path().join("unsubscribed").exists()).await;
        let frames: Vec<Value> =
            serde_json::from_slice(&fs::read(dir.path().join("received")).unwrap()).unwrap();
        let sent = |needle: &str| frames.iter().any(|frame| frame.to_string().contains(needle));
        assert_eq!(sent(PROMPT), stable, "{role}");
        assert_eq!(sent("turn/start"), stable, "{role}");
        assert_eq!(sent(HISTORY), stable || role == "login-after-history", "{role}");
        assert!(!sent(INSTRUCTIONS), "{role}");
        assert!(!sent("account/login") && !sent("account/rateLimits"), "{role}");
    }
}
