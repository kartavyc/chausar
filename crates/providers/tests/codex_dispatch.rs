//! Exercise Codex's guarded writes with a local protocol fixture.

mod support;

use chausar_kernel::{Code, Error, Result, ToolSpec};
use chausar_providers::codex::Codex;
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
        while let Some(frame) = io.hear() {
            let method = frame["method"].as_str().unwrap();
            let response = match method {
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
            if method == hold_at {
                fs::write(dir.join("held"), "").unwrap();
                let until = Instant::now() + Duration::from_secs(5);
                while !dir.join("release").exists() {
                    assert!(Instant::now() < until, "fixture was never released");
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
            io.say(json!({"id":frame["id"],"result":response}));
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
}

async fn stop_while_held(case: Case) -> Vec<Value> {
    let hold_at = match case {
        Case::RevokeHistory => "thread/start",
        Case::RevokeReplacement => "thread/resume",
        Case::InterruptAfterInjection => "thread/inject_items",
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
    let work = {
        let codex = codex.clone();
        let (events, _) = support::collect();
        tokio::spawn(async move { codex.turn(req, events).await })
    };

    support::until("the fixture holds its reply", 5, || dir.path().join("held").exists()).await;
    let expected = match case {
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
