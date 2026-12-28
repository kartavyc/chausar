//! A local ACP process that asks without sending any tool updates.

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
    let mut lines = std::io::stdin().lock().lines();
    let send = |message: Value| {
        let mut out = std::io::stdout().lock();
        writeln!(out, "{message}").unwrap();
        out.flush().unwrap();
    };
    let reply = |id: &Value, result: Value| send(json!({"jsonrpc":"2.0","id":id,"result":result}));
    println!(); // End any partial line written by the test harness.
    let mut open_prompt = None;
    while let Some(line) = lines.next() {
        let msg: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let id = &msg["id"];
        match msg["method"].as_str().unwrap() {
            "initialize" => reply(id, json!({"protocolVersion":1,"agentCapabilities":{"loadSession":true}})),
            "session/new" => reply(
                id,
                json!({"sessionId":SESSION,"modes":{"currentModeId":"plan",
                "availableModes":[{"id":"plan","name":"Plan"}]}}),
            ),
            "session/load" if role == "restore-stall" => {
                assert_eq!(msg["params"]["sessionId"], SESSION);
                std::fs::write(&outcome, "restoring").unwrap();
            }
            "session/set_mode" | "session/delete" => reply(id, json!({})),
            "session/prompt" if role == "restore-stall" => {
                send(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":SESSION,
                    "update":{"sessionUpdate":"agent_message_chunk",
                        "content":{"type":"text","text":"Initial reply."}}}}));
                reply(id, json!({"stopReason":"end_turn"}));
            }
            "session/prompt" => {
                let tool = match role.as_str() {
                    "command" | "command-stall" => {
                        json!({"toolCallId":"command","kind":"execute","title":"Run sample",
                        "rawInput":{"command":"echo sample"}})
                    }
                    "wrapper" => json!({"toolCallId":"wrapped","kind":"read","title":"tools.call",
                        "locations":[{"path":LOCATION}]}),
                    _ => panic!("unknown fixture role"),
                };
                send(json!({"jsonrpc":"2.0","method":"session/request_permission","id":"permission",
                "params":{"sessionId":SESSION,"toolCall":tool,"options":[
                    {"optionId":"yes","kind":"allow_once","name":"Allow once"},
                    {"optionId":"no","kind":"reject_once","name":"Reject once"}
                ]}}));
                let answer: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
                assert_eq!(answer["id"], "permission");
                let outcome_value = &answer["result"]["outcome"];
                let choice = outcome_value["optionId"].as_str().unwrap_or_else(|| {
                    assert_eq!(outcome_value["outcome"], "cancelled");
                    "cancelled"
                });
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
                    reply(&prompt, json!({"stopReason":"cancelled"}));
                }
            }
            method => panic!("unexpected fixture method {method}"),
        }
    }
    std::process::exit(0);
}
