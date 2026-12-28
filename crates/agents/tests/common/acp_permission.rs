//! A local ACP process for permission and recovery tests.

use chausar_providers::{
    PrivateDir,
    acp::{Acp, catalog::Program},
    process::Launch,
};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::Arc;

const FIXTURE: &str = "CHAUSAR_TEST_ACP_PERMISSION";
const OUTCOME: &str = "CHAUSAR_TEST_ACP_PERMISSION_OUTCOME";
pub const SESSION: &str = "sample-acp-permission-session";
pub const LOCATION: &str = "sample-private-permission-location.txt";
pub const PARTIAL: &str = "I have the sample ready.";
pub const COMMAND_MARKER: &str = "sample-declined-execute-canary";
pub const EDIT_MARKER: &str = "sample-declined-edit-canary";
pub const HELPER_MARKER: &str = "sample-declined-helper-canary";
pub const OBSERVED_COMMAND: &str = "printf 'Observed sample result'";
pub const DECLINED_REPLY: &str = "The sample requests were declined.";

pub fn runtime(role: &str, place: &PrivateDir) -> Arc<Acp> {
    let mut launch = Launch::new(
        std::env::current_exe().unwrap(),
        &["--exact", "acp_permission::fixture", "--nocapture", "--test-threads=1"],
    );
    launch.env.push((FIXTURE.into(), role.into()));
    launch.env.push((OUTCOME.into(), place.path().join("outcome").to_string_lossy().into_owned()));
    let about =
        Program { elsewhere: true, ..Program::custom("fixture-acp", "Fixture ACP", "fixture-acp", &[]) };
    Arc::new(Acp::new(about, Some(launch), place.path().into()))
}

#[test]
fn fixture() {
    let Ok(role) = std::env::var(FIXTURE) else { return };
    let outcome = PathBuf::from(std::env::var_os(OUTCOME).unwrap());
    #[cfg(unix)]
    let mut delay_exit = matches!(role.as_str(), "cancel-drain" | "initialize-drain").then(|| {
        use tokio::signal::unix::{SignalKind, signal};
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let mut terminate = runtime.block_on(async { signal(SignalKind::terminate()).unwrap() });
        move |outcome: &std::path::Path| -> ! {
            // Tell the test that shutdown began, then let it decide when the child may exit.
            let exit = outcome.with_file_name("exit");
            runtime.block_on(async {
                assert!(terminate.recv().await.is_some());
                std::fs::write(outcome.with_file_name("stopping"), b"received TERM").unwrap();
                while !exit.is_file() {
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
            });
            std::fs::write(outcome.with_file_name("exiting"), b"exiting").unwrap();
            std::process::exit(0)
        }
    });
    let mut lines = std::io::stdin().lock().lines();
    let send = |message: Value| {
        let mut out = std::io::stdout().lock();
        writeln!(out, "{message}").unwrap();
        out.flush().unwrap();
    };
    let reply = |id: &Value, result: Value| send(json!({"jsonrpc":"2.0","id":id,"result":result}));
    let update = |update: Value| {
        send(json!({"jsonrpc":"2.0","method":"session/update",
        "params":{"sessionId":SESSION,"update":update}}))
    };
    let ask = |id: &str, tool: Value| {
        send(json!({"jsonrpc":"2.0","method":"session/request_permission","id":id,
        "params":{"sessionId":SESSION,"toolCall":tool,"options":[
            {"optionId":"yes","kind":"allow_once","name":"Allow once"},
            {"optionId":"no","kind":"reject_once","name":"Reject once"}
        ]}}));
    };
    println!(); // End any partial line written by the test harness.
    let mut open_prompt = None;
    let mut cwd = None;
    while let Some(line) = lines.next() {
        let msg: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let id = &msg["id"];
        match msg["method"].as_str().unwrap() {
            #[cfg(unix)]
            "initialize" if role == "initialize-drain" => {
                std::fs::write(&outcome, "initializing").unwrap();
                delay_exit.as_mut().unwrap()(&outcome);
            }
            "initialize" => reply(id, json!({"protocolVersion":1,"agentCapabilities":{"loadSession":true}})),
            "session/new" => {
                cwd = Some(PathBuf::from(msg["params"]["cwd"].as_str().unwrap()));
                reply(
                    id,
                    json!({"sessionId":SESSION,"modes":{"currentModeId":"plan",
                    "availableModes":[{"id":"plan","name":"Plan"}]}}),
                );
            }
            "session/load" if role == "restore-stall" => {
                assert_eq!(msg["params"]["sessionId"], SESSION);
                std::fs::write(&outcome, "restoring").unwrap();
            }
            "session/set_mode" | "session/delete" => reply(id, json!({})),
            "session/prompt" if matches!(role.as_str(), "silent-stall" | "cancel-drain") => {
                // A local sentinel stands in for a native action, without any ACP tool event.
                std::fs::write(&outcome, "acted").unwrap();
                open_prompt = Some(id.clone());
            }
            "session/prompt" if role == "restore-stall" => {
                update(json!({"sessionUpdate":"agent_message_chunk",
                    "content":{"type":"text","text":"Initial reply."}}));
                reply(id, json!({"stopReason":"end_turn"}));
            }
            "session/prompt" if role == "declined-tools" => {
                let path = cwd.as_ref().unwrap().join(format!("{EDIT_MARKER}.txt"));
                for (call, details, option, status, output) in [
                    (
                        "execute",
                        json!({"kind":"execute","title":"Run a sample",
                        "rawInput":{"command":format!("echo {COMMAND_MARKER}")}}),
                        "no",
                        "failed",
                        COMMAND_MARKER,
                    ),
                    (
                        "edit",
                        json!({"kind":"edit","title":EDIT_MARKER,
                        "rawInput":{"path":path},"locations":[{"path":path}],
                        "content":[{"type":"diff","path":path,"newText":EDIT_MARKER}]}),
                        "no",
                        "failed",
                        EDIT_MARKER,
                    ),
                    (
                        "helper",
                        json!({"kind":"other","title":format!("delegate_task: {HELPER_MARKER}"),
                        "rawInput":{"subagent_type":"reviewer","prompt":HELPER_MARKER}}),
                        "no",
                        "failed",
                        HELPER_MARKER,
                    ),
                    (
                        "observed",
                        json!({"kind":"execute","title":"Print the observed sample",
                        "rawInput":{"command":OBSERVED_COMMAND}}),
                        "yes",
                        "completed",
                        "Observed sample result",
                    ),
                ] {
                    let mut announced = details;
                    announced["sessionUpdate"] = "tool_call".into();
                    announced["toolCallId"] = call.into();
                    announced["status"] = "pending".into();
                    update(announced);
                    ask(call, json!({"toolCallId":call}));
                    let answer: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
                    assert_eq!(answer["id"], call);
                    assert_eq!(answer["result"]["outcome"], json!({"outcome":"selected","optionId":option}));
                    update(json!({"sessionUpdate":"tool_call_update","toolCallId":call,
                        "status":status,"rawOutput":output}));
                }
                update(json!({"sessionUpdate":"agent_message_chunk",
                    "content":{"type":"text","text":DECLINED_REPLY}}));
                reply(id, json!({"stopReason":"end_turn"}));
            }
            "session/prompt" if role.starts_with("parallel-") => {
                let tool_ids = match role.as_str() {
                    "parallel-distinct" => [Some("call-a"), Some("call-b")],
                    "parallel-repeated" => [Some("call-a"), Some("call-a")],
                    "parallel-missing" => [None, None],
                    _ => panic!("unknown parallel fixture role"),
                };
                let request_ids = ["permission-a", "permission-b"];
                for (request_id, tool_id) in request_ids.into_iter().zip(tool_ids) {
                    let mut tool = json!({"kind":"execute","title":"Run sample",
                        "rawInput":{"command":"echo sample"}});
                    if let Some(tool_id) = tool_id {
                        tool["toolCallId"] = tool_id.into();
                    }
                    ask(request_id, tool);
                }
                let mut cancelled = false;
                for name in ["outcome", "outcome-second"] {
                    let answer: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
                    let request_id = answer["id"].as_str().unwrap();
                    assert!(request_ids.contains(&request_id));
                    cancelled |= answer["result"]["outcome"]["outcome"] == "cancelled";
                    std::fs::write(outcome.with_file_name(name), answer.to_string()).unwrap();
                }
                if !cancelled {
                    update(json!({"sessionUpdate":"agent_message_chunk",
                        "content":{"type":"text","text":"The sample requests were answered."}}));
                }
                reply(id, json!({"stopReason":"end_turn"}));
            }
            "session/prompt" => {
                if role == "command-stall" {
                    update(json!({"sessionUpdate":"agent_message_chunk",
                        "content":{"type":"text","text":PARTIAL}}));
                }
                let tool = match role.as_str() {
                    "command" | "command-stall" => {
                        json!({"toolCallId":"command","kind":"execute","title":"Run sample",
                        "rawInput":{"command":"echo sample"}})
                    }
                    "wrapper" => json!({"toolCallId":"wrapped","kind":"read","title":"tools.call",
                        "locations":[{"path":LOCATION}]}),
                    _ => panic!("unknown fixture role"),
                };
                ask("permission", tool);
                let answer: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
                assert_eq!(answer["id"], "permission");
                let outcome_value = &answer["result"]["outcome"];
                let choice = outcome_value["optionId"].as_str().unwrap_or_else(|| {
                    assert_eq!(outcome_value["outcome"], "cancelled");
                    "cancelled"
                });
                if choice == "yes" {
                    std::fs::write(outcome.with_file_name("acted"), b"allowed").unwrap();
                }
                std::fs::write(&outcome, choice).unwrap();
                if role == "command" {
                    send(
                        json!({"jsonrpc":"2.0","id":id,"error":{"code":-32603,"message":"Service unavailable"}}),
                    );
                } else {
                    open_prompt = Some(id.clone());
                }
            }
            "session/cancel" => {
                if let Some(prompt) = open_prompt.take() {
                    std::fs::write(outcome.with_file_name("cancelled"), b"received").unwrap();
                    reply(&prompt, json!({"stopReason":"cancelled"}));
                }
                #[cfg(unix)]
                if let Some(delay) = delay_exit.as_mut() {
                    delay(&outcome);
                }
            }
            method => panic!("unexpected fixture method {method}"),
        }
    }
    std::process::exit(0);
}
