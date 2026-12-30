//! Shortening a session inside OpenCode, with a synthetic ACP program that keeps its sessions in a
//! file. No installation, account, model or service is used.
mod support;

use chausar_kernel::Code;
use chausar_providers::acp::{Acp, catalog};
use chausar_providers::backend::Backend;
use chausar_providers::runtime::*;
use chausar_providers::testkit::{Tools, request};
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use support::{Line, collect, play, program};

const CHOSEN: &str = "opencode/beam-free";
const USUAL: &str = "opencode-go/fixture";

#[test]
fn fixture() {
    play(|role, io| {
        let mut log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(std::env::var_os("FIXTURE_LOG").unwrap())
            .unwrap();
        let update = |io: &mut Line, session: &str, u: Value| {
            io.say(json!({ "jsonrpc": "2.0", "method": "session/update",
                "params": { "sessionId": session, "update": u } }));
        };
        let notice = |status: &str| {
            json!({ "sessionUpdate": "session_info_update", "_meta": {
                "opencode/compaction": { "status": status, "messageId": "fixture-message" } } })
        };
        let mut model = USUAL.to_owned();
        while let Some(m) = io.hear() {
            writeln!(log, "{m}").unwrap();
            let p = &m["params"];
            let text = p["prompt"].as_array().and_then(|b| b.last()).map(|b| b["text"].clone());
            let models = |now: &str| {
                json!([{ "category": "model", "id": "model", "type": "select", "currentValue": now,
                    "options": ([USUAL, CHOSEN].map(|id| json!({ "value": id, "name": id }))) }])
            };
            let method = m["method"].as_str().unwrap();
            let result = match method {
                "initialize" => json!({ "protocolVersion": 1, "authMethods": [], "agentCapabilities": {
                    "sessionCapabilities": { "resume": {}, "delete": {} } } }),
                "session/resume" if role == "refused" => {
                    io.say(json!({ "jsonrpc": "2.0", "id": m["id"],
                        "error": { "code": -32603, "message": "account unavailable" } }));
                    continue;
                }
                "session/resume" if role == "forgotten" => {
                    io.say(json!({ "jsonrpc": "2.0", "id": m["id"],
                        "error": { "code": -32602, "message": "session not found" } }));
                    continue;
                }
                "session/new" => json!({ "sessionId": "fixture", "configOptions": models(&model) }),
                "session/resume" => json!({ "configOptions": models(&model) }),
                "session/set_config_option" => {
                    if role != "keeps_its_model" || !log_has(&["session/resume"]) {
                        model = p["value"].as_str().unwrap().to_owned();
                    }
                    json!({ "configOptions": models(&model) })
                }
                "session/prompt" if text == Some("/compact".into()) => {
                    match role {
                        "shortens" | "saving" => {
                            // It must not matter what it says or asks for while it works.
                            io.say(json!({ "jsonrpc": "2.0", "id": "ask", "method": "session/request_permission",
                                "params": { "sessionId": "fixture", "toolCall": { "toolCallId": "t", "kind": "execute" },
                                    "options": [{ "optionId": "yes", "name": "Yes", "kind": "allow_once" }] } }));
                            assert!(io.hear().unwrap()["error"].is_object(), "nothing may be allowed");
                            update(io, "fixture", notice("completed"));
                        }
                        "shrinks" => {
                            update(
                                io,
                                "fixture",
                                json!({ "sessionUpdate": "usage_update", "used": 90, "size": 1000 }),
                            );
                        }
                        "fails" => update(io, "fixture", notice("failed")),
                        // The notice of a helper's session is not about this one.
                        "silent" => update(io, "helper", notice("completed")),
                        role => panic!("{role} was sent the command"),
                    }
                    json!({ "stopReason": "end_turn" })
                }
                "session/prompt" => {
                    if role == "by_itself" {
                        update(io, "fixture", notice("completed"));
                    }
                    update(
                        io,
                        "fixture",
                        json!({ "sessionUpdate": "agent_message_chunk",
                        "content": { "type": "text", "text": "ready" } }),
                    );
                    json!({ "stopReason": "end_turn" })
                }
                method => panic!("unexpected ACP method {method}"),
            };
            io.say(json!({ "jsonrpc": "2.0", "id": m["id"], "result": result }));
            if matches!(method, "session/new" | "session/resume") {
                let name = if role == "unlisted" { "review" } else { "compact" };
                update(
                    io,
                    "fixture",
                    json!({ "sessionUpdate": "available_commands_update",
                    "availableCommands": [{ "name": name, "description": "Fixture command" }] }),
                );
                update(io, "fixture", json!({ "sessionUpdate": "usage_update", "used": 900, "size": 1000 }));
            }
        }
        if role == "saving" {
            let log = PathBuf::from(std::env::var_os("FIXTURE_LOG").unwrap());
            std::fs::write(log.with_extension("saving"), "").unwrap();
            while !log.with_extension("release").exists() {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            std::fs::write(log.with_extension("saved"), "").unwrap();
        }
    });
}
/// Whether the program was asked for all of these, in this start or an earlier one.
fn log_has(methods: &[&str]) -> bool {
    let all = std::fs::read_to_string(std::env::var_os("FIXTURE_LOG").unwrap()).unwrap();
    methods.iter().all(|m| all.contains(&format!("\"method\":\"{m}\"")))
}

struct Desk {
    acp: Arc<Acp>,
    log: PathBuf,
    work: PathBuf,
    _tmp: tempfile::TempDir,
}
impl Desk {
    fn new(role: &str, id: &str) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let (log, work) = (root.join("log"), root.join("work"));
        std::fs::create_dir(&work).unwrap();
        let about = catalog::known().into_iter().find(|p| p.id == "opencode").unwrap();
        let about = catalog::Program { id: id.into(), ..about };
        let mut launch = program(role);
        launch.env.push(("FIXTURE_LOG".into(), log.to_string_lossy().into_owned()));
        Self { acp: Arc::new(Acp::new(about, Some(launch), root.join("home"))), log, work, _tmp: tmp }
    }
    async fn say(&self, text: &str, session: Option<String>) -> Ended {
        let (mut req, _steer) = request(text, &self.work, Tools::none());
        (req.model, req.session) = (Some(CHOSEN.into()), session);
        let (events, _seen) = collect();
        self.acp.turn(req, events).await.unwrap()
    }
    fn heard(&self) -> Vec<Value> {
        let all = std::fs::read_to_string(&self.log).unwrap_or_default();
        all.lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }
    fn commands(&self) -> usize {
        self.heard().iter().filter(|m| m["params"]["prompt"][0]["text"] == "/compact").count()
    }
    /// What the last message carried, instructions included.
    fn last_prompt(&self) -> String {
        self.heard().iter().rfind(|m| m["method"] == "session/prompt").unwrap()["params"]["prompt"]
            .to_string()
    }
}
fn same_folder(a: &Value, b: &Path) -> bool {
    Path::new(a.as_str().unwrap()).canonicalize().unwrap() == b
}

#[tokio::test]
async fn it_shortens_its_own_session_and_hears_the_instructions_again() {
    for role in ["shortens", "shrinks"] {
        let d = Desk::new(role, "opencode");
        assert!(!d.acp.capabilities().compact, "nothing is promised before it lists the command");
        let session = d.say("Hello", None).await.session.unwrap();
        assert!(d.acp.capabilities().compact);
        assert_eq!(d.heard()[0]["params"]["clientCapabilities"]["session"]["compaction"], json!({}));

        d.say("Again", Some(session.clone())).await;
        assert!(!d.last_prompt().contains("<instructions>"), "it still knows them");

        let before = d.heard().len();
        let shorter = d.acp.compact(&session).await.unwrap().unwrap();
        let all = d.heard();
        let asked = &all[before..];
        let methods: Vec<_> = asked.iter().filter_map(|m| m["method"].as_str()).collect();
        assert_eq!(methods, ["initialize", "session/resume", "session/set_config_option", "session/prompt"]);
        assert_eq!(asked[1]["params"]["sessionId"], "fixture");
        assert_eq!(asked[1]["params"]["mcpServers"], json!([]));
        assert!(same_folder(&asked[1]["params"]["cwd"], &d.work));
        assert_eq!(asked[2]["params"]["value"], CHOSEN);
        assert_eq!(d.commands(), 1);

        assert_ne!(shorter, session);
        let next = d.say("And now", Some(shorter)).await.session.unwrap();
        assert!(d.last_prompt().contains("<instructions>"), "its summary may have dropped them");
        assert_eq!(next, session, "the same session, told again");
    }
}

#[tokio::test]
async fn a_turn_in_which_it_shortened_itself_repeats_the_instructions_next_time() {
    let d = Desk::new("by_itself", "opencode");
    let session = d.say("Hello", None).await.session.unwrap();
    d.say("Again", Some(session)).await;
    assert!(d.last_prompt().contains("<instructions>"));
    assert_eq!(d.commands(), 0);
}

#[tokio::test]
async fn the_command_is_never_sent_as_an_ordinary_message() {
    let d = Desk::new("unlisted", "opencode");
    let session = d.say("Hello", None).await.session.unwrap();
    assert!(!d.acp.capabilities().compact);
    assert_eq!(d.acp.compact(&session).await.unwrap(), None);

    // A session that is gone, or one this engine never opened.
    let d = Desk::new("forgotten", "opencode");
    let session = d.say("Hello", None).await.session.unwrap();
    assert_eq!(d.acp.compact(&session).await.unwrap(), None);
    assert_eq!(d.acp.compact("unknown#00000000").await.unwrap(), None);
    assert_eq!(d.commands(), 0);

    // Another program with the same command has not been checked.
    let d = Desk::new("shortens", "another");
    let session = d.say("Hello", None).await.session.unwrap();
    assert!(!d.acp.capabilities().compact);
    assert_eq!(d.acp.compact(&session).await.unwrap(), None);
    assert_eq!(d.commands(), 0);
}

#[tokio::test]
async fn it_is_not_shortened_on_a_model_the_owner_did_not_choose() {
    let d = Desk::new("keeps_its_model", "opencode");
    let session = d.say("Hello", None).await.session.unwrap();
    assert_eq!(d.acp.compact(&session).await.unwrap_err().code, Code::NotFound);
    assert_eq!(d.commands(), 0);
}

#[tokio::test]
async fn no_success_is_claimed_without_word_of_it() {
    let d = Desk::new("silent", "opencode");
    let session = d.say("Hello", None).await.session.unwrap();
    let e = d.acp.compact(&session).await.unwrap_err();
    assert_eq!(e.code, Code::Unavailable);
    assert!(e.recovery.unwrap().contains("Update OpenCode"));
    // It is not asked a second time, which could only cost more.
    assert!(!d.acp.capabilities().compact);
    assert_eq!(d.acp.compact(&session).await.unwrap(), None);
    assert_eq!(d.commands(), 1);

    let d = Desk::new("fails", "opencode");
    let session = d.say("Hello", None).await.session.unwrap();
    assert_eq!(d.acp.compact(&session).await.unwrap_err().code, Code::Unavailable);
    assert!(d.acp.capabilities().compact, "one failure does not mean that it cannot");
    // Switched off, nothing it said counts any more.
    d.acp.clear().await;
    assert!(!d.acp.capabilities().compact);
}

#[tokio::test]
async fn an_opencode_session_cannot_be_shortened_or_reopened_while_it_is_saving() {
    let d = Desk::new("saving", "opencode");
    let (mut req, _steer) = request("First", &d.work, Tools::none());
    req.model = Some(CHOSEN.into());
    let acp = d.acp.clone();
    let task = tokio::spawn(async move { acp.turn(req, collect().0).await });
    support::until("the session saving", 5, || d.log.with_extension("saving").exists()).await;
    let session = "fixture#0";
    assert_eq!(d.acp.compact(session).await.unwrap_err().code, Code::Conflict);
    assert_eq!(d.acp.forget(session).await.unwrap_err().code, Code::Conflict);
    let (mut req, _steer) = request("Second", &d.work, Tools::none());
    req.session = Some(session.into());
    assert_eq!(d.acp.turn(req, collect().0).await.unwrap_err().code, Code::Conflict);
    assert_eq!(d.heard().iter().filter(|m| m["method"] == "initialize").count(), 1);
    std::fs::write(d.log.with_extension("release"), "").unwrap();
    let first = task.await.unwrap().unwrap().session.unwrap();
    assert!(d.log.with_extension("saved").exists());
    let shorter = d.acp.compact(&first).await.unwrap().unwrap();
    d.say("Second", Some(shorter)).await;
    assert_eq!(d.commands(), 1);
    assert_eq!(d.heard().iter().filter(|m| m["method"] == "session/prompt").count(), 3);
}

#[tokio::test]
async fn a_refusal_does_not_start_a_fresh_paid_request_or_resend_history() {
    let d = Desk::new("refused", "opencode");
    let first = d.say("First", None).await.session.unwrap();
    assert!(d.acp.compact(&first).await.is_err());
    let (mut req, _steer) = request("Second", &d.work, Tools::none());
    req.history.push(Past { text: "Private order".into(), from_agent: false });
    req.session = Some(first);
    assert!(d.acp.turn(req, collect().0).await.is_err());
    let heard = d.heard();
    assert_eq!(heard.iter().filter(|m| m["method"] == "session/new").count(), 1);
    assert_eq!(heard.iter().filter(|m| m["method"] == "session/prompt").count(), 1);
    assert!(!json!(heard).to_string().contains("Private order"));
}
