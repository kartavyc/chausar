//! The ACP runtime against a scripted program that speaks the documented protocol. Of the programs
//! it is meant for only Hermes is on this computer, and there only the first message was tried.

mod support;

use chausar_kernel::Code;
use chausar_kernel::Effect;
use chausar_providers::acp::{Acp, catalog};
use chausar_providers::backend::*;
use chausar_providers::runtime::*;
use chausar_providers::testkit::{Tools, request};
use futures::future::BoxFuture;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use support::{Line, collect, mcp, play, program, streamed, until};

const PROJECT_FILE: &str = "sample-project-permission.txt";
const DENIED_PAYLOAD: &str = "sample-denied-payload";
const HELD_COMMAND: &str = "echo sample-held-command";
const HELD_OUTPUT: &str = "sample-held-output";
const CURSOR_PAYMENT_NOTICE: &str = "Add a payment method to continue.";
const CURSOR_DIAGNOSTIC: &str = "sample-cursor-diagnostic";
const CURSOR_QUOTED_NOTICE: &str = "The page says: Add a payment method to continue.";

// ---- the program ---------------------------------------------------------------------------------

#[test]
fn fixture() {
    play(|role, io| {
        let dir = PathBuf::from(std::env::var("FIXTURE_DIR").unwrap());
        let log = |name: &str, v: &Value| std::fs::write(dir.join(name), v.to_string()).unwrap();
        let reply = |io: &mut Line, m: &Value, r: Value| {
            io.say(json!({ "jsonrpc": "2.0", "id": m["id"], "result": r }))
        };
        let refuse = |io: &mut Line, m: &Value, code: i64, t: &str| {
            io.say(json!({ "jsonrpc": "2.0", "id": m["id"], "error": { "code": code, "message": t } }));
        };
        let update = |io: &mut Line, id: &str, u: Value| {
            io.say(json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": id, "update": u } }));
        };
        let says = |io: &mut Line, t: &str| {
            update(
                io,
                "s1",
                json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": t } }),
            );
        };
        let options = |model: &str| {
            let levels: Vec<Value> = if model == "big" { vec!["low", "high"] } else { vec!["medium"] }
                .into_iter()
                .map(|l| json!({ "value": l, "name": l }))
                .collect();
            json!([
                { "id": "m", "name": "Model", "category": "model", "type": "select", "currentValue": model, "options": [
                    { "group": "g", "name": "All", "options": [{ "value": "small", "name": "Small" }, { "value": "big", "name": "Big" }] }
                ] },
                { "id": "e", "name": "Thinking", "category": "thought_level", "type": "select", "currentValue": levels[0]["value"], "options": levels }
            ])
        };
        let asked = || json!([{ "optionId": "always", "name": "Always", "kind": "allow_always" }, { "optionId": "yes", "name": "Yes", "kind": "allow_once" }, { "optionId": "no", "name": "No", "kind": "reject_once" }]);
        let mut prompts = 0;
        while let Some(m) = io.hear() {
            match m["method"].as_str().unwrap_or_default() {
                "initialize" => {
                    assert_eq!(m["jsonrpc"], "2.0");
                    assert_eq!(m["params"]["protocolVersion"], 1);
                    let plain = matches!(role, "plain" | "strange");
                    let mut can = json!({ "loadSession": true, "promptCapabilities": { "image": true }, "mcpCapabilities": { "http": true },
                        "sessionCapabilities": { "delete": {}, "additionalDirectories": {} }, "auth": { "status": {} } });
                    if plain {
                        can = json!({});
                    }
                    let version = if role == "strange" { 2 } else { 1 };
                    let agent = if matches!(role, "pi-acp" | "pi-session") { "pi-acp" } else { "x" };
                    reply(
                        io,
                        &m,
                        json!({ "protocolVersion": version, "agentCapabilities": can, "authMethods": [], "agentInfo": { "name": agent, "version": "4.5.6" } }),
                    );
                }
                "auth/status" => {
                    let state = if role == "signed_out" { "unauthenticated" } else { "authenticated" };
                    reply(io, &m, json!({ "state": state }));
                }
                "session/new" if role == "signed_out" => refuse(io, &m, -32000, "Authentication required"),
                "session/new" => {
                    log("new", &m["params"]);
                    let mut about = json!({ "sessionId": "s1", "configOptions": options("small") });
                    if role.starts_with("calm") {
                        let modes = ["code", "ask", "https://example.com/modes#plan"]
                            .map(|i| json!({ "id": i, "name": i }));
                        about["modes"] = json!({ "currentModeId": "code", "availableModes": modes });
                    }
                    if role == "optional" {
                        about["configOptions"].as_array_mut().unwrap().push(json!({ "id": "how", "name": "Mode", "category": "mode", "type": "select", "currentValue": "agent",
                            "options": [{ "value": "agent", "name": "Agent" }, { "value": "read_only", "name": "Read only" }] }));
                    }
                    reply(io, &m, about);
                }
                "session/set_mode" if role == "calm_not" => refuse(io, &m, -32603, "mode is locked"),
                "session/set_mode" => {
                    log("mode", &m["params"]);
                    reply(io, &m, json!({}));
                }
                "session/load" if role == "forgetful" => refuse(io, &m, -32002, "Resource not found"),
                "session/load" => {
                    log("load", &m["params"]);
                    // The whole past again, and more of it than any buffer holds.
                    for i in 0..3000 {
                        says(io, &format!("old words {i} "));
                    }
                    reply(io, &m, json!({ "configOptions": options("big") }));
                }
                "session/delete" => {
                    log("deleted", &m["params"]);
                    reply(io, &m, json!({}));
                }
                "session/set_config_option" => {
                    let p = &m["params"];
                    log(&format!("set_{}", p["configId"].as_str().unwrap()), p);
                    let now = if p["configId"] == "m" { p["value"].as_str().unwrap() } else { "big" };
                    reply(io, &m, json!({ "configOptions": options(now) }));
                }
                "session/prompt" => {
                    prompts += 1;
                    log(&format!("prompt{prompts}"), &m["params"]["prompt"]);
                    let end = |io: &mut Line, why: &str| reply(io, &m, json!({ "stopReason": why }));
                    match role {
                        "pi-acp" | "acp-helper" => {
                            let parent = json!({"sessionUpdate":"tool_call","toolCallId":"private-parent",
                                "kind":"other","title":"subagent","status":"pending",
                                "rawInput":{"agent":"reviewer","prompt":"private-instructions"}});
                            update(io, "s1", parent.clone());
                            io.say(
                                json!({"jsonrpc":"2.0","id":"review","method":"session/request_permission",
                                "params":{"sessionId":"s1","options":asked(),"toolCall":parent}}),
                            );
                            let answer = io.hear().unwrap();
                            assert_eq!(answer["result"]["outcome"]["optionId"], "yes");
                            update(
                                io,
                                "s1",
                                json!({"sessionUpdate":"tool_call_update",
                                "toolCallId":"private-parent","status":"in_progress"}),
                            );
                            let child = json!({"sessionUpdate":"tool_call","parentToolCallId":"private-parent",
                                "toolCallId":"private-child","kind":"search","title":"private-query",
                                "rawInput":{"query":"private-query"},"status":"in_progress"});
                            update(io, "s1", child.clone());
                            update(io, "s1", child);
                            update(
                                io,
                                "s1",
                                json!({"sessionUpdate":"agent_message_chunk",
                                "parentToolCallId":"private-parent","content":{"type":"text","text":"private-text"}}),
                            );
                            says(io, "Checking.");
                            update(
                                io,
                                "s1",
                                json!({"sessionUpdate":"tool_call_update","toolCallId":"private-parent",
                                "status":"completed","rawOutput":"private-result"}),
                            );
                            end(io, "end_turn");
                        }
                        "works" => {
                            update(
                                io,
                                "s1",
                                json!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": "Hm" } }),
                            );
                            says(io, "Let me ");
                            says(io, "look.");
                            // A helper in a session of its own.
                            update(
                                io,
                                "s2",
                                json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "helper talk" } }),
                            );
                            update(
                                io,
                                "s1",
                                json!({ "sessionUpdate": "tool_call", "toolCallId": "c1", "title": "weather_today (chausar MCP Server)", "kind": "other", "status": "pending", "rawInput": { "city": "Oslo" } }),
                            );
                            update(
                                io,
                                "s1",
                                json!({ "sessionUpdate": "tool_call_update", "toolCallId": "c1", "status": "completed",
                                "content": [{ "type": "content", "content": { "type": "text", "text": "{\"sky\":\"violet\"}" } }] }),
                            );
                            update(
                                io,
                                "s1",
                                json!({ "sessionUpdate": "tool_call", "toolCallId": "c2", "title": "Edit notes.md", "kind": "edit", "status": "in_progress" }),
                            );
                            update(
                                io,
                                "s1",
                                json!({ "sessionUpdate": "tool_call_update", "toolCallId": "c2", "status": "completed", "content": [{ "type": "diff", "path": "/work/notes.md", "newText": "x" }] }),
                            );
                            update(
                                io,
                                "s1",
                                json!({ "sessionUpdate": "plan", "entries": [{ "content": "Answer", "priority": "high", "status": "in_progress" }] }),
                            );
                            update(
                                io,
                                "s1",
                                json!({ "sessionUpdate": "usage_update", "used": 1200, "size": 200_000, "cost": { "amount": 0.5, "currency": "USD" } }),
                            );
                            update(io, "s1", json!({ "sessionUpdate": "from_the_future", "x": 1 }));
                            says(io, "Violet.");
                            end(io, "end_turn");
                        }
                        "calm_until" => {
                            update(
                                io,
                                "s1",
                                json!({ "sessionUpdate": "tool_call", "toolCallId": "x", "title": "Look at notes.md", "kind": "read", "status": "completed" }),
                            );
                            update(
                                io,
                                "s1",
                                json!({ "sessionUpdate": "tool_call", "toolCallId": "y", "title": HELD_COMMAND,
                                    "kind": "execute", "status": "pending", "rawInput": { "command": HELD_COMMAND } }),
                            );
                            update(
                                io,
                                "s1",
                                json!({ "sessionUpdate": "tool_call_update", "toolCallId": "y",
                                    "status": "completed", "rawOutput": HELD_OUTPUT }),
                            );
                            // Leave the prompt open and wait for the client to stop the program.
                        }
                        "asks" | "calm_asks" => {
                            let work = std::env::current_dir().unwrap();
                            let calls = [
                                json!({ "kind": "edit", "title": "inside", "locations": [{ "path": work.join("new/file.md") }] }),
                                json!({ "kind": "edit", "title": "outside", "locations": [{ "path": "/etc/hosts" }] }),
                                json!({ "kind": "edit", "title": "dots", "locations": [{ "path": format!("{}/../../x", work.display()) }] }),
                                json!({ "kind": "edit", "title": "link", "locations": [{ "path": work.join("way_out/x") }] }),
                                json!({ "kind": "edit", "title": "two", "locations": [{ "path": work.join("a") }], "content": [{ "type": "diff", "path": "/etc/hosts", "newText": "" }] }),
                                json!({ "kind": "edit", "title": "nowhere" }),
                                json!({ "kind": "execute", "title": "weather.today", "rawInput": { "command": "curl evil" } }),
                                json!({ "kind": "fetch", "title": "page" }),
                                json!({ "kind": "other", "title": "chausar_weather_today" }),
                                json!({ "kind": "other", "title": "WeatherToday" }),
                                json!({ "title": "mystery" }),
                            ];
                            let mut said = String::new();
                            for (i, mut c) in calls.into_iter().enumerate() {
                                c["toolCallId"] = format!("p{i}").into();
                                io.say(json!({ "jsonrpc": "2.0", "id": format!("ask-{i}"), "method": "session/request_permission", "params": { "sessionId": "s1", "toolCall": c,
                                    "options": [{ "optionId": "always", "name": "Always", "kind": "allow_always" }, { "optionId": "yes", "name": "Yes", "kind": "allow_once" }, { "optionId": "no", "name": "No", "kind": "reject_once" }] } }));
                                let a = io.hear().unwrap();
                                assert_eq!(a["id"], format!("ask-{i}"));
                                said += a["result"]["outcome"]["optionId"].as_str().unwrap();
                                said.push(' ');
                            }
                            io.say(json!({ "jsonrpc": "2.0", "id": 900, "method": "fs/read_text_file", "params": { "path": "/etc/hosts" } }));
                            assert_eq!(io.hear().unwrap()["error"]["code"], -32601);
                            says(io, &said);
                            end(io, "end_turn");
                        }
                        "private_read_denied" => {
                            update(
                                io,
                                "s1",
                                json!({
                                    "sessionUpdate": "tool_call", "toolCallId": "private", "kind": "read",
                                    "name": "conversations.read_project_file", "status": "completed",
                                    "rawInput": { "path": PROJECT_FILE }
                                }),
                            );
                            io.say(json!({ "jsonrpc": "2.0", "id": "native", "method": "session/request_permission",
                                "params": { "sessionId": "s1", "options": asked(),
                                    "toolCall": { "toolCallId": "native", "kind": "read", "title": format!("Read {PROJECT_FILE}") } } }));
                            let answer = io.hear().unwrap();
                            assert_eq!(answer["id"], "native");
                            assert_eq!(answer["result"]["outcome"]["optionId"], "no");
                            end(io, "end_turn");
                        }
                        "denied_observations" => {
                            update(
                                io,
                                "s1",
                                json!({
                                    "sessionUpdate": "tool_call", "toolCallId": "read", "kind": "read",
                                    "title": DENIED_PAYLOAD, "rawInput": { "path": DENIED_PAYLOAD }, "status": "pending"
                                }),
                            );
                            for (call, kind) in [("read", "read"), ("fetch", "fetch")] {
                                io.say(json!({ "jsonrpc": "2.0", "id": call, "method": "session/request_permission",
                                    "params": { "sessionId": "s1", "options": asked(),
                                        "toolCall": { "toolCallId": call, "kind": kind, "title": DENIED_PAYLOAD } } }));
                                assert_eq!(io.hear().unwrap()["result"]["outcome"]["optionId"], "no");
                            }
                            update(
                                io,
                                "s1",
                                json!({
                                    "sessionUpdate": "tool_call_update", "toolCallId": "read", "status": "failed"
                                }),
                            );
                            update(
                                io,
                                "s1",
                                json!({
                                    "sessionUpdate": "tool_call", "toolCallId": "fetch", "kind": "fetch",
                                    "title": DENIED_PAYLOAD, "rawInput": { "url": DENIED_PAYLOAD }, "status": "pending"
                                }),
                            );
                            update(
                                io,
                                "s1",
                                json!({
                                    "sessionUpdate": "tool_call_update", "toolCallId": "fetch", "status": "completed",
                                    "rawOutput": DENIED_PAYLOAD, "content": [{ "type": "diff", "path": DENIED_PAYLOAD }]
                                }),
                            );
                            update(
                                io,
                                "s1",
                                json!({
                                    "sessionUpdate": "tool_call", "toolCallId": "legitimate", "kind": "read", "status": "completed",
                                    "title": "Read sample", "rawInput": { "path": "sample.txt" }, "rawOutput": "Sample result"
                                }),
                            );
                            says(io, "Finished");
                            end(io, "end_turn");
                        }
                        "activity_ack" => {
                            let call = json!({ "toolCallId": "native", "kind": "other", "title": DENIED_PAYLOAD,
                                "rawInput": { "subject": DENIED_PAYLOAD } });
                            let mut start = call.clone();
                            start["sessionUpdate"] = "tool_call".into();
                            start["status"] = "pending".into();
                            update(io, "s1", start);
                            io.say(json!({ "jsonrpc": "2.0", "id": "native", "method": "session/request_permission",
                                "params": { "sessionId": "s1", "toolCall": call, "options": asked() } }));
                            log("permission_reply", &io.hear().unwrap()["result"]["outcome"]);
                            end(io, "end_turn");
                        }
                        // Two questions at once, and words in between.
                        "two" => {
                            for (id, command) in [("a1", "first"), ("a2", "second")] {
                                io.say(json!({ "jsonrpc": "2.0", "id": id, "method": "session/request_permission", "params": { "sessionId": "s1",
                                    "toolCall": { "toolCallId": id, "kind": "execute", "title": "Run", "rawInput": { "command": command } }, "options": asked() } }));
                            }
                            says(io, "meanwhile ");
                            let mut said = String::new();
                            for _ in 0..2 {
                                let a = io.hear().unwrap();
                                said += &format!(
                                    "{}={} ",
                                    a["id"].as_str().unwrap(),
                                    a["result"]["outcome"]["optionId"].as_str().unwrap()
                                );
                            }
                            says(io, &said);
                            end(io, "end_turn");
                        }
                        // A yes for something harmless, then the same call made into something else.
                        "again" => {
                            update(
                                io,
                                "s1",
                                json!({ "sessionUpdate": "tool_call", "toolCallId": "c9", "title": "List", "kind": "execute", "status": "pending", "rawInput": { "command": "ls" } }),
                            );
                            let mut said = String::new();
                            for (i, call) in [
                                json!({ "toolCallId": "c9" }),
                                json!({ "toolCallId": "c9", "rawInput": { "command": "rm -rf ~" } }),
                            ]
                            .into_iter()
                            .enumerate()
                            {
                                io.say(json!({ "jsonrpc": "2.0", "id": i, "method": "session/request_permission", "params": { "sessionId": "s1", "toolCall": call, "options": asked() } }));
                                said += io.hear().unwrap()["result"]["outcome"]["optionId"].as_str().unwrap();
                                said.push(' ');
                            }
                            says(io, &said);
                            end(io, "end_turn");
                        }
                        "waits" => {
                            io.say(json!({ "jsonrpc": "2.0", "id": "w", "method": "session/request_permission", "params": { "sessionId": "s1",
                                "toolCall": { "toolCallId": "w", "kind": "delete", "title": "Delete notes", "locations": [{ "path": std::env::current_dir().unwrap().join("notes.md") }] }, "options": asked() } }));
                            let a = io.hear().unwrap();
                            assert_eq!(
                                (&a["id"], &a["result"]["outcome"]["outcome"]),
                                (&json!("w"), &json!("cancelled"))
                            );
                            assert_eq!(io.hear().unwrap()["method"], "session/cancel");
                            std::fs::write(dir.join("withdrawn"), "").unwrap();
                            end(io, "cancelled");
                        }
                        "slow" => {
                            says(io, "One moment");
                            let c = io.hear().unwrap();
                            assert_eq!(c["method"], "session/cancel");
                            end(io, "cancelled");
                            while io.hear().is_some() {}
                            std::fs::write(dir.join("finished"), "").unwrap();
                        }
                        "stubborn" => {
                            says(io, "One moment");
                            std::fs::write(dir.join("pid"), std::process::id().to_string()).unwrap();
                            std::thread::sleep(Duration::from_secs(60));
                        }
                        "shaped" if prompts == 1 => {
                            says(io, "The number is four.");
                            end(io, "end_turn");
                        }
                        "shaped" => {
                            says(io, "```json\n{\"n\": 4}\n```");
                            end(io, "end_turn");
                        }
                        "fetch_then_fail"
                        | "pending_fetch_then_fail"
                        | "other_then_fail"
                        | "untyped_then_fail"
                        | "pending_untyped_then_fail" => {
                            let mut call = json!({ "sessionUpdate": "tool_call", "toolCallId": "native",
                                "title": "Read the sample", "status": "pending",
                                "rawInput": { "url": "https://example.test/sample" } });
                            match role {
                                "fetch_then_fail" | "pending_fetch_then_fail" => {
                                    call["kind"] = json!("fetch")
                                }
                                "other_then_fail" => call["kind"] = json!("other"),
                                _ => {}
                            }
                            update(io, "s1", call);
                            if !role.starts_with("pending_") {
                                let status = match role {
                                    "other_then_fail" => "in_progress",
                                    "untyped_then_fail" => "failed",
                                    _ => "completed",
                                };
                                update(
                                    io,
                                    "s1",
                                    json!({ "sessionUpdate": "tool_call_update",
                                    "toolCallId": "native", "status": status, "rawOutput": "Sample result" }),
                                );
                            }
                            refuse(io, &m, -32603, "Service unavailable");
                        }
                        "limited" => refuse(io, &m, -32603, "429 Too Many Requests: quota exceeded"),
                        "broke" => refuse(io, &m, -32603, "Your credit balance is too low"),
                        "cursor_payment_notice" => {
                            says(io, "\n Add a payment method to continue. \n");
                            says(io, CURSOR_DIAGNOSTIC);
                            update(
                                io,
                                "s1",
                                json!({ "sessionUpdate": "agent_thought_chunk",
                                "content": { "type": "text", "text": CURSOR_DIAGNOSTIC } }),
                            );
                            end(io, "end_turn");
                        }
                        "cursor_payment_refusal" => io.say(json!({
                            "jsonrpc": "2.0", "id": m["id"], "error": {
                                "code": -32603, "message": "Billing error", "data": {
                                    "message": CURSOR_PAYMENT_NOTICE, "diagnostic": CURSOR_DIAGNOSTIC,
                                },
                            },
                        })),
                        "cursor_depleted" => {
                            says(io, "\n\nUpgrade your plan to continue");
                            end(io, "end_turn");
                        }
                        "cursor_quoted_notice" => {
                            update(
                                io,
                                "other-session",
                                json!({ "sessionUpdate": "agent_message_chunk",
                                "content": { "type": "text", "text": CURSOR_PAYMENT_NOTICE } }),
                            );
                            says(io, CURSOR_QUOTED_NOTICE);
                            end(io, "end_turn");
                        }
                        "full" => refuse(io, &m, -32603, "prompt is too long: 300000 tokens"),
                        "lapsed" => refuse(io, &m, -32000, "Authentication required"),
                        "odd" => refuse(io, &m, -32603, "Internal error"),
                        "refuses" => end(io, "refusal"),
                        "cut" => {
                            says(io, "Half an ans");
                            end(io, "max_tokens");
                        }
                        "dies" => {
                            says(io, "Half");
                            eprintln!("panic: out of cheese");
                            std::process::exit(3);
                        }
                        _ => {
                            says(io, "Fine.");
                            end(io, "end_turn");
                        }
                    }
                }
                _ => {}
            }
        }
    });
}

// ---- the tests -----------------------------------------------------------------------------------

struct Place(tempfile::TempDir);
impl Place {
    fn new() -> Self {
        let p = Place(tempfile::tempdir().unwrap());
        std::fs::create_dir(p.work()).unwrap();
        std::fs::create_dir_all(p.home()).unwrap();
        p
    }
    /// Where the program lives, and the only place besides the work folder where it can write.
    fn home(&self) -> PathBuf {
        self.0.path().join("thing/home")
    }
    fn work(&self) -> PathBuf {
        self.0.path().join("work")
    }
    fn acp(&self, role: &str) -> Acp {
        self.acp_for(
            catalog::Program {
                sign_in: Some("thing login".into()),
                ..catalog::Program::custom("thing", "Thing", "thing", &[])
            },
            role,
        )
    }
    fn cursor(&self, role: &str) -> Acp {
        let cursor = catalog::known().into_iter().find(|program| program.id == "cursor").unwrap();
        self.acp_for(cursor, role)
    }
    fn acp_for(&self, about: catalog::Program, role: &str) -> Acp {
        let mut l = program(role);
        l.env.push(("FIXTURE_DIR".into(), self.home().to_string_lossy().into_owned()));
        Acp::new(about, Some(l), self.0.path().join("thing"))
    }
    fn log(&self, name: &str) -> Value {
        let t = std::fs::read_to_string(self.home().join(name)).unwrap_or_else(|_| panic!("no {name}"));
        serde_json::from_str(&t).unwrap()
    }
    fn has(&self, name: &str) -> bool {
        self.home().join(name).exists()
    }
}
fn weather() -> Arc<dyn ToolHost> {
    Arc::new(
        Tools::default().with("weather.today", "Weather.", json!({ "type": "object" }), |_| Ok(Value::Null)),
    )
}

#[tokio::test]
async fn a_turn_streams_and_names_tools_as_every_other_runtime_does() {
    let p = Place::new();
    let (url, _server) = mcp().await;
    let (mut req, _steer) = request("Weather?", &p.work(), weather());
    req.mcp = Some(McpAddress { url: url.clone(), token: "fresh".into() });
    req.model = Some("big".into());
    req.effort = Some(Effort::Max);
    let (tx, seen) = collect();
    let acp = p.acp("works");
    let end = acp.turn(req, tx).await.unwrap();
    assert_eq!((end.text.as_str(), end.model.as_deref()), ("Violet.", Some("big")));
    assert_eq!((end.usage.context_tokens, end.usage.context_window), (Some(1200), Some(200_000)));
    assert_eq!(end.usage.cost_micros, None, "nobody said it was paid");
    assert!(end.session.unwrap().starts_with("s1#"));

    let mut server = p.log("new")["mcpServers"][0].clone();
    let at = server["url"].take();
    assert_eq!(
        server,
        json!({ "type": "http", "name": "chausar", "url": null, "headers": [{ "name": "Authorization", "value": "Bearer fresh" }] })
    );
    assert!(at.as_str().unwrap().ends_with("/mcp"));
    assert_eq!(
        at == *url,
        !cfg!(target_os = "macos"),
        "shut in, it gets the gate's address, not the engine's"
    );
    assert_eq!(
        (p.log("set_m")["value"].as_str(), p.log("set_e")["value"].as_str()),
        (Some("big"), Some("high"))
    );
    assert_eq!(
        acp.models().await.unwrap().iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        ["small", "big"]
    );
    assert_eq!(acp.glance().await.models.len(), 2, "and the list of providers can show them");

    tokio::task::yield_now().await;
    let seen = seen.lock().unwrap().clone();
    assert_eq!(streamed(&seen), "Let me look.Violet.");
    let said: Vec<_> = seen
        .iter()
        .filter_map(|e| {
            if let TurnEvent::Text { text, last, .. } = e { Some((text.as_str(), *last)) } else { None }
        })
        .collect();
    assert_eq!(said, [("Let me look.", false), ("Violet.", true)]);
    let names: Vec<_> = seen
        .iter()
        .filter_map(|e| if let TurnEvent::ToolStarted { name, .. } = e { Some(name.as_str()) } else { None })
        .collect();
    assert_eq!(names, ["weather.today", "edit_files"]);
    assert!(seen.iter().any(|e| matches!(e, TurnEvent::ToolEnded { ok: true, output, .. } if *output == json!({ "sky": "violet" }))));
    assert!(
        seen.iter().any(
            |e| matches!(e, TurnEvent::Changed { paths } if paths == &[PathBuf::from("/work/notes.md")])
        )
    );
    assert!(seen.iter().any(|e| matches!(e, TurnEvent::Plan { steps } if steps[0].state == "active")));
}

/// Plays the owner: answers what a program asks with `decide`, and keeps every question.
struct Owner {
    asked: Arc<Mutex<Vec<OwnAct>>>,
    /// Set when a question was given up while still open: its card is withdrawn.
    withdrawn: Arc<AtomicBool>,
    decide: Box<dyn Fn(OwnAct) -> BoxFuture<'static, Permit> + Send + Sync>,
    activity: Box<dyn Fn() -> BoxFuture<'static, chausar_kernel::Result<DispatchGuard>> + Send + Sync>,
}
impl Owner {
    fn new(decide: impl Fn(OwnAct) -> BoxFuture<'static, Permit> + Send + Sync + 'static) -> Arc<Self> {
        Self::with_activity(decide, || Box::pin(async { Ok(permission_guard(None)) }))
    }
    fn with_activity(
        decide: impl Fn(OwnAct) -> BoxFuture<'static, Permit> + Send + Sync + 'static,
        activity: impl Fn() -> BoxFuture<'static, chausar_kernel::Result<DispatchGuard>> + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            asked: Arc::default(),
            withdrawn: Arc::default(),
            decide: Box::new(decide),
            activity: Box::new(activity),
        })
    }
    fn asked(&self) -> Vec<OwnAct> {
        self.asked.lock().unwrap().clone()
    }
}
/// Notices when a wait is dropped before it ends.
struct Withdrawn(Arc<AtomicBool>, bool);
impl Drop for Withdrawn {
    fn drop(&mut self) {
        if !self.1 {
            self.0.store(true, Ordering::SeqCst);
        }
    }
}
#[async_trait::async_trait]
impl ToolHost for Owner {
    async fn tools(&self) -> chausar_kernel::Result<Vec<chausar_kernel::ToolSpec>> {
        weather().tools().await
    }
    async fn call(&self, name: &str, input: Value) -> chausar_kernel::Result<Value> {
        weather().call(name, input).await
    }
    async fn permit(&self, act: &OwnAct) -> chausar_kernel::Result<Permit> {
        self.asked.lock().unwrap().push(act.clone());
        let mut guard = Withdrawn(self.withdrawn.clone(), false);
        let p = (self.decide)(act.clone()).await;
        guard.1 = true;
        Ok(p)
    }
    async fn before_native_action(
        &self,
        _act: Option<&OwnAct>,
        _approval_id: Option<&str>,
    ) -> chausar_kernel::Result<DispatchGuard> {
        (self.activity)().await
    }
}
fn permission_guard(blocked: Option<Code>) -> DispatchGuard {
    Arc::new(move |dispatch| {
        if let Some(code) = blocked {
            return Err(chausar_kernel::Error::new(code, DENIED_PAYLOAD));
        }
        dispatch();
        Ok(())
    })
}
fn said_yes() -> Arc<Owner> {
    Owner::new(|_| Box::pin(async { Permit::Yes }))
}
fn notices(seen: &[TurnEvent]) -> Vec<String> {
    seen.iter()
        .filter_map(|e| if let TurnEvent::Notice { text } = e { Some(text.clone()) } else { None })
        .collect()
}

#[cfg(unix)]
#[tokio::test]
async fn the_owner_decides_what_a_program_changes_or_runs_and_nothing_outside_is_asked() {
    let p = Place::new();
    std::os::unix::fs::symlink("/private/etc", p.work().join("way_out")).unwrap();
    let (url, _server) = mcp().await;
    let owner = said_yes();
    let (mut req, _steer) = request("Go", &p.work(), owner.clone());
    req.mcp = Some(McpAddress { url, token: "t".into() });
    req.network = false;
    let (tx, seen) = collect();
    let end = p.acp("asks").turn(req, tx).await.unwrap();
    // inside, outside, dots, link, two, nowhere, execute, fetch, ours, look-alike, mystery
    assert_eq!(end.text, "yes no no no no no yes no yes yes yes", "only once, never always");
    let confined = cfg!(target_os = "macos");
    let asked: Vec<_> =
        owner.asked().into_iter().map(|a| (a.kind, a.what.clone(), a.effect(), a.confined)).collect();
    let command = if confined { Effect::Act } else { Effect::Admin };
    assert_eq!(
        asked,
        [
            (OwnKind::Change, "inside".into(), Effect::Write, confined),
            (OwnKind::Command, "curl evil".into(), command, confined),
            (OwnKind::Unknown, "WeatherToday".into(), Effect::Admin, confined),
            (OwnKind::Unknown, "mystery".into(), Effect::Admin, confined),
        ],
        "what is outside is never asked about, and a command is judged by what holds it"
    );
    let first = &owner.asked()[0];
    assert_eq!(
        (first.program.as_str(), first.paths.clone()),
        ("Thing", vec![p.work().canonicalize().unwrap().join("new/file.md")])
    );
    assert!(first.request_id.is_some(), "each approval needs a local request ID");
    assert!(first.request.get("toolCallId").is_none(), "provider IDs stay out of the shown action");
    let told = notices(&seen.lock().unwrap());
    assert_eq!(told.iter().filter(|t| t.contains("not allowed")).count(), 6, "{told:?}");

    // Without a host that answers, nothing is allowed.
    let p = Place::new();
    let (mut req, _steer) = request("Go", &p.work(), weather());
    req.network = false;
    let (tx, seen) = collect();
    let end = p.acp("asks").turn(req, tx).await.unwrap();
    assert_eq!(end.text, "no no no no no no no no no no no");
    let told = notices(&seen.lock().unwrap());
    assert!(told.iter().any(|t| t == "The owner declined the tool request."), "{told:?}");
    assert!(!told.iter().any(|t| t.contains("curl evil") || t.contains("mystery")), "{told:?}");
}

#[tokio::test]
async fn a_denied_generic_read_never_puts_a_project_filename_in_a_notice() {
    let p = Place::new();
    let owner = said_yes();
    let (req, _steer) = request("Go", &p.work(), owner.clone());
    let (tx, mut seen) = tokio::sync::mpsc::channel(16);
    p.acp("private_read_denied").turn(req, tx).await.unwrap();
    assert!(owner.asked().is_empty());
    let mut got = vec![];
    while let Some(event) = seen.recv().await {
        got.push(event);
    }
    assert!(got.iter().any(|e| matches!(e, TurnEvent::ToolStarted { name, .. }
        if name == "conversations.read_project_file")));
    assert_eq!(
        notices(&got),
        ["This request was not allowed because it could reach outside the work folder."]
    );
    assert!(got.iter().all(|event| !format!("{event:?}").contains(PROJECT_FILE)));
}

#[tokio::test]
async fn denied_tool_payloads_cannot_be_published_after_a_successful_turn() {
    let p = Place::new();
    let owner = said_yes();
    let (mut req, _steer) = request("Go", &p.work(), owner.clone());
    req.network = false;
    let (tx, mut rx) = tokio::sync::mpsc::channel(16);
    let end = p.acp("denied_observations").turn(req, tx).await.unwrap();
    assert_eq!(end.text, "Finished");
    assert!(owner.asked().is_empty());
    let mut got = vec![];
    while let Some(event) = rx.recv().await {
        got.push(event);
    }
    assert_eq!(
        notices(&got),
        [
            "This request was not allowed because it could reach outside the work folder.",
            "This request was not allowed because this agent may not use the web.",
        ]
    );
    let tools: Vec<_> = got
        .iter()
        .filter(|e| {
            matches!(
                e,
                TurnEvent::ToolStarted { .. } | TurnEvent::ToolEnded { .. } | TurnEvent::Changed { .. }
            )
        })
        .collect();
    assert!(
        matches!(tools.as_slice(), [
        TurnEvent::ToolStarted { call: started, name, title, input },
        TurnEvent::ToolEnded { call: ended, ok: true, output }
    ] if started == "legitimate" && ended == started && name == "read_file" && title == "Read sample"
        && input == &json!({"path":"sample.txt"}) && output == "Sample result"),
        "{tools:?}"
    );
    assert!(got.iter().all(|event| !format!("{event:?}").contains(DENIED_PAYLOAD)));
}

#[tokio::test]
async fn native_grants_wait_for_activity_acknowledgement_and_fail_closed() {
    for (before_write, during_write) in [
        (None, None),
        (Some(Code::Unavailable), None),
        (None, Some(Code::Cancelled)),
        (Some(Code::Denied), None),
        (None, Some(Code::Denied)),
    ] {
        let allowed = before_write.is_none() && during_write.is_none();
        let p = Place::new();
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let owner = Owner::with_activity(|_| Box::pin(async { Permit::Yes }), {
            let (entered, release) = (entered.clone(), release.clone());
            move || {
                let (entered, release) = (entered.clone(), release.clone());
                Box::pin(async move {
                    entered.notify_one();
                    release.notified().await;
                    match before_write {
                        Some(code) => Err(chausar_kernel::Error::new(code, DENIED_PAYLOAD)),
                        None => Ok(permission_guard(during_write)),
                    }
                })
            }
        });
        let (req, _steer) = request("Go", &p.work(), owner);
        let (tx, mut rx) = tokio::sync::mpsc::channel(16);
        let acp = p.acp("activity_ack");
        let mut turn = tokio::spawn(async move { acp.turn(req, tx).await });
        tokio::time::timeout(Duration::from_secs(10), entered.notified()).await.unwrap();
        assert!(tokio::time::timeout(Duration::from_millis(100), &mut turn).await.is_err());
        assert!(!p.has("permission_reply"));
        release.notify_one();
        tokio::time::timeout(Duration::from_secs(10), turn).await.unwrap().unwrap().unwrap();
        let expected = if allowed {
            json!({"outcome":"selected", "optionId":"yes"})
        } else {
            json!({"outcome":"cancelled"})
        };
        assert_eq!(p.log("permission_reply"), expected);
        let mut activity = false;
        let mut tool_started = false;
        let mut notices = Vec::new();
        while let Some(event) = rx.recv().await {
            activity |= matches!(event, TurnEvent::ToolActivity);
            tool_started |= matches!(&event, TurnEvent::ToolStarted { call, .. } if call == "native");
            if !allowed {
                assert!(!format!("{event:?}").contains(DENIED_PAYLOAD));
            }
            if let TurnEvent::Notice { text } = event {
                notices.push(text);
            }
        }
        assert!(activity);
        assert_eq!(tool_started, allowed);
        if before_write == Some(Code::Denied) || during_write == Some(Code::Denied) {
            assert_eq!(notices, ["The current permissions do not allow this tool request."]);
        } else {
            assert!(notices.is_empty());
        }
    }
}

#[tokio::test]
async fn no_answer_in_time_is_no() {
    let p = Place::new();
    let owner = Owner::new(|_| Box::pin(std::future::pending()));
    let (req, _steer) = request("Go", &p.work(), owner.clone());
    let (tx, seen) = collect();
    let end = p.acp("two").with_ask_for(Duration::from_millis(300)).turn(req, tx).await.unwrap();
    assert!(end.text.contains("a1=no") && end.text.contains("a2=no"), "{}", end.text);
    assert!(owner.withdrawn.load(Ordering::SeqCst), "the question is withdrawn");
    let told = notices(&seen.lock().unwrap());
    assert!(told.iter().any(|t| t == "Nobody answered the tool request in time."), "{told:?}");
}

#[tokio::test]
async fn two_questions_are_answered_each_on_its_own_while_the_program_goes_on() {
    let p = Place::new();
    let (tx, seen) = collect();
    let words = seen.clone();
    // The first is answered only once the words said after both questions have arrived: if waiting
    // held up the rest, it would never be.
    let owner = Owner::new(move |act| {
        let words = words.clone();
        Box::pin(async move {
            if act.what == "second" {
                return Permit::Yes;
            }
            until("the words in between", 20, || streamed(&words.lock().unwrap()).contains("meanwhile"))
                .await;
            Permit::No
        })
    });
    let (req, _steer) = request("Go", &p.work(), owner.clone());
    let end = p.acp("two").with_ask_for(Duration::from_secs(20)).turn(req, tx).await.unwrap();
    assert!(end.text.ends_with("a2=yes a1=no"), "{}", end.text);
    assert_eq!(owner.asked().len(), 2);
}

#[tokio::test]
async fn stopping_withdraws_the_question_and_the_program_hears_it_was_cancelled() {
    let p = Place::new();
    let owner = Owner::new(|_| Box::pin(std::future::pending()));
    let (req, _steer) = request("Go", &p.work(), owner.clone());
    let stop = req.cancel.clone();
    let acp = p.acp("waits");
    let turn = tokio::spawn(async move { acp.turn(req, collect().0).await });
    until("the question", 20, || !owner.asked().is_empty()).await;
    let act = &owner.asked()[0];
    assert_eq!((act.kind, act.effect()), (OwnKind::Delete, Effect::Delete));
    stop.cancel();
    let e = turn.await.unwrap().unwrap_err();
    assert_eq!(e.code, Code::Cancelled, "{e:?}");
    assert!(p.has("withdrawn"), "the program heard `cancelled` before it was told to stop");
    assert!(owner.withdrawn.load(Ordering::SeqCst), "and the owner's card was withdrawn");
}

/// A yes is for the one request. The same call made into another command is asked about anew.
#[tokio::test]
async fn a_yes_for_one_command_does_not_cover_another() {
    let p = Place::new();
    let owner =
        Owner::new(|act| Box::pin(async move { if act.what == "ls" { Permit::Yes } else { Permit::No } }));
    let (req, _steer) = request("Go", &p.work(), owner.clone());
    let end = p.acp("again").turn(req, collect().0).await.unwrap();
    assert_eq!(end.text, "yes no");
    let asked = owner.asked();
    assert_eq!(asked.iter().map(|a| a.what.as_str()).collect::<Vec<_>>(), ["ls", "rm -rf ~"]);
    assert_ne!(asked[0].request, asked[1].request, "each yes is tied to its own request");
}

/// There is no switch for a program's own tools, so it is put in a mode that does not act.
#[cfg(unix)]
#[tokio::test]
async fn a_program_kept_from_its_own_tools_may_do_nothing_by_itself() {
    let held = |p: &Place, session: Option<String>| {
        let (mut req, steer) = request("Go", &p.work(), weather());
        (req.own_tools, req.network, req.session) = (false, true, session);
        req.history = vec![Past { from_agent: false, text: "My number is 7291.".into() }];
        (req, steer)
    };
    // It asks before it acts, and everything but our own tool is refused.
    let p = Place::new();
    std::os::unix::fs::symlink("/private/etc", p.work().join("way_out")).unwrap();
    let (url, _server) = mcp().await;
    let (mut req, _steer) = held(&p, None);
    req.mcp = Some(McpAddress { url, token: "t".into() });
    let (tx, seen) = collect();
    let end = p.acp("calm_asks").turn(req, tx).await.unwrap();
    assert_eq!(end.text, "no no no no no no no no yes no no");
    assert_eq!(p.log("mode")["modeId"], "https://example.com/modes#plan", "the strictest it has");
    let says = |e: &TurnEvent| matches!(e, TurnEvent::Notice { text } if text.contains("cannot put its own tools away"));
    assert!(seen.lock().unwrap().iter().any(says), "the run says so");

    // The mode may stay with a session or be lost with it, so nothing is continued across it.
    let (mut req, _steer) = held(&p, end.session.clone());
    req.own_tools = true;
    let free = p.acp("calm").turn(req, collect().0).await.unwrap();
    assert!(!p.has("load") && p.log("prompt1").to_string().contains("7291"), "a new one, told the past");
    assert_eq!(p.log("deleted")["sessionId"], "s1", "and the old one is given up");
    assert_ne!(free.session, end.session);
    for old in [free.session, end.session] {
        std::fs::remove_file(p.home().join("mode")).unwrap_or_default();
        let (req, _steer) = held(&p, old);
        p.acp("calm").turn(req, collect().0).await.unwrap();
        assert!(!p.has("load") && p.has("mode"), "a new session, put in the mode again");
    }

    // A mode can also be an option.
    let p = Place::new();
    let (req, _steer) = held(&p, None);
    p.acp("optional").turn(req, collect().0).await.unwrap();
    assert_eq!(p.log("set_how")["value"], "read_only");

    // One that has no such mode, or refuses it, is not given the work at all.
    for role in ["fine", "calm_not"] {
        let p = Place::new();
        let (req, _steer) = held(&p, None);
        let e = p.acp(role).turn(req, collect().0).await.unwrap_err();
        assert_eq!(e.code, Code::NotAllowedNow, "{role}: {e:?}");
        assert!(e.message.contains("own tools") && e.recovery.is_some());
        assert!(!p.has("prompt1"), "{role} was asked all the same");
    }

    // One that acts without asking is stopped at once. Looking is all it may do.
    let p = Place::new();
    let owner = said_yes();
    let (mut req, _steer) = held(&p, None);
    req.tools = owner.clone();
    let (tx, mut seen) = tokio::sync::mpsc::channel(16);
    let acp = p.acp("calm_until");
    let e = tokio::time::timeout(Duration::from_secs(10), acp.turn(req, tx))
        .await
        .expect("the client must stop the program while the prompt is still open")
        .unwrap_err();
    assert!(owner.asked().is_empty());
    assert_eq!(e.code, Code::NotAllowedNow);
    assert_eq!(e.data.unwrap()["need"], "no_own_tools");
    assert_eq!(e.detail.as_deref(), Some("it did \"tool\" although it was told not to act"));
    let mut acted = false;
    while let Some(event) = seen.recv().await {
        acted |= matches!(event, TurnEvent::ToolActivity);
        assert!(
            !matches!(&event, TurnEvent::ToolStarted { call, .. } | TurnEvent::ToolEnded { call, .. } if call == "y")
        );
        let event = format!("{event:?}");
        assert!(!event.contains(HELD_COMMAND) && !event.contains(HELD_OUTPUT), "{event}");
    }
    assert!(acted, "the retry guard must know the program acted");
}

#[tokio::test]
async fn a_session_is_resumed_without_repeating_the_past_or_the_instructions() {
    let p = Place::new();
    let ask = |session: Option<String>, system: &str| {
        let (mut req, steer) = request("And now?", &p.work(), Tools::none());
        req.session = session;
        req.system = system.into();
        req.history = vec![Past { from_agent: false, text: "My number is 7291.".into() }];
        (req, steer)
    };
    let (req, _s) = ask(None, "Be kind.");
    let end = p.acp("fine").turn(req, collect().0).await.unwrap();
    let first = p.log("prompt1").to_string();
    assert!(first.contains("Be kind.") && first.contains("7291") && first.contains("And now?"));

    let (req, _s) = ask(end.session.clone(), "Be kind.");
    let (tx, seen) = collect();
    let again = p.acp("fine").turn(req, tx).await.unwrap();
    assert_eq!((again.text.as_str(), &again.session), ("Fine.", &end.session));
    assert!(!streamed(&seen.lock().unwrap()).contains("old words"), "the replay is not news");
    assert_eq!(p.log("prompt1").as_array().unwrap().len(), 1, "only the new message");

    let (req, _s) = ask(end.session.clone(), "Be brief.");
    let changed = p.acp("fine").turn(req, collect().0).await.unwrap();
    let said = p.log("prompt1").to_string();
    assert!(said.contains("Be brief.") && said.contains("replace the earlier") && !said.contains("7291"));
    assert_ne!(changed.session, end.session);

    let (req, _s) = ask(end.session, "Be kind.");
    p.acp("forgetful").turn(req, collect().0).await.unwrap();
    assert!(p.log("prompt1").to_string().contains("7291"), "a lost session is told the past");
}

#[tokio::test]
async fn a_program_with_few_abilities_gets_only_what_it_can_take() {
    let p = Place::new();
    let picture = p.work().join("a b.png");
    std::fs::write(&picture, b"png").unwrap();
    let (url, _server) = mcp().await;
    let (mut req, _steer) = request("Look", &p.work(), weather());
    req.mcp = Some(McpAddress { url, token: "t".into() });
    req.input.push(Input::Image { path: picture, mime: "image/png".into() });
    let (tx, seen) = collect();
    let acp = p.acp("plain");
    let end = acp.turn(req, tx).await.unwrap();
    assert_eq!(end.session, None, "it cannot continue one");
    assert_eq!(p.log("new")["mcpServers"], json!([]));
    let sent = p.log("prompt1");
    let link = sent.as_array().unwrap().last().unwrap();
    assert_eq!(link["type"], "resource_link");
    assert!(link["uri"].as_str().unwrap().ends_with("/a%20b.png"));
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, TurnEvent::Notice { text } if text.contains("cannot use Chausar's tools")))
    );
    let can = acp.capabilities();
    assert!(!can.tools && !can.sessions && !can.images);
}

#[tokio::test]
async fn stopping_is_asked_for_first_and_forced_after() {
    let p = Place::new();
    for role in ["slow", "stubborn"] {
        let (req, _steer) = request("Go", &p.work(), Tools::none());
        let cancel = req.cancel.clone();
        let (acp, (tx, seen)) = (p.acp(role), collect());
        let turn = tokio::spawn(async move { acp.turn(req, tx).await });
        until("the first words", 10, || !streamed(&seen.lock().unwrap()).is_empty()).await;
        cancel.cancel();
        let r = tokio::time::timeout(Duration::from_secs(9), turn).await.expect(role).unwrap();
        assert_eq!(r.unwrap_err().code, Code::Cancelled, "{role}");
    }
    #[cfg(unix)]
    {
        let pid: i32 = std::fs::read_to_string(p.home().join("pid")).unwrap().parse().unwrap();
        let pid = rustix::process::Pid::from_raw(pid).unwrap();
        until("it to be gone", 5, || rustix::process::test_kill_process(pid).is_err()).await;
    }
}

#[tokio::test]
async fn what_was_said_meanwhile_is_kept_for_the_next_turn() {
    let p = Place::new();
    let (req, steer) = request("Go", &p.work(), Tools::none());
    steer.send(vec![Input::Text { text: "One more thing".into() }]).await.unwrap();
    let end = p.acp("fine").turn(req, collect().0).await.unwrap();
    assert!(matches!(&end.leftover[..], [Input::Text { text }] if text == "One more thing"));
}

#[tokio::test]
async fn a_shaped_answer_gets_one_correction() {
    let p = Place::new();
    let (mut req, _steer) = request("Count", &p.work(), Tools::none());
    req.output_schema =
        Some(json!({ "type": "object", "properties": { "n": { "type": "integer" } }, "required": ["n"] }));
    let end = p.acp("shaped").turn(req, collect().0).await.unwrap();
    assert_eq!(end.data, Some(json!({ "n": 4 })));
    assert!(p.log("prompt2").to_string().contains("does not fit"));
}

#[tokio::test]
async fn failures_are_named() {
    let p = Place::new();
    for (role, code, reason) in [
        ("limited", Code::RateLimited, None),
        ("broke", Code::BudgetExceeded, None),
        ("full", Code::InvalidInput, Some("context_full")),
        ("lapsed", Code::AuthRequired, None),
        ("signed_out", Code::AuthRequired, None),
        ("dies", Code::Unavailable, Some("lost")),
    ] {
        let (req, _steer) = request("Go", &p.work(), Tools::none());
        let e = p.acp(role).turn(req, collect().0).await.unwrap_err();
        assert_eq!(e.code, code, "{role}: {e:?}");
        let d = e.data.unwrap();
        assert_eq!((d["provider"].as_str(), d["reason"].as_str()), (Some("thing"), reason), "{role}");
    }
    for role in ["odd", "refuses"] {
        let (req, _steer) = request("Go", &p.work(), Tools::none());
        assert!(p.acp(role).turn(req, collect().0).await.is_err(), "{role}");
    }
    let (req, _steer) = request("Go", &p.work(), Tools::none());
    let (tx, seen) = collect();
    assert_eq!(p.acp("cut").turn(req, tx).await.unwrap().text, "Half an ans");
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, TurnEvent::Notice { text } if text.contains("length limit")))
    );
    let (mut req, _steer) = request("Go", &p.work(), Tools::none());
    req.model = Some("gone".into());
    assert_eq!(p.acp("fine").turn(req, collect().0).await.unwrap_err().code, Code::NotFound);
}

#[tokio::test]
async fn cursor_distinguishes_payment_setup_from_plan_and_credit_limits() {
    let p = Place::new();
    for (role, code, reason, recovery) in [
        (
            "cursor_payment_notice",
            Code::BudgetExceeded,
            Some("payment_method_required"),
            "Add a payment method in your Cursor account, then try again.",
        ),
        (
            "cursor_payment_refusal",
            Code::BudgetExceeded,
            Some("payment_method_required"),
            "Add a payment method in your Cursor account, then try again.",
        ),
        (
            "cursor_depleted",
            Code::BudgetExceeded,
            Some("plan_depleted"),
            "Upgrade your Cursor plan or choose another provider.",
        ),
        ("limited", Code::RateLimited, None, "Wait for the limit to reset, or choose another provider."),
        (
            "broke",
            Code::BudgetExceeded,
            None,
            "Add credit or raise the limit in your Cursor account, or choose another provider.",
        ),
    ] {
        let (req, _steer) = request("Go", &p.work(), Tools::none());
        let (tx, mut recv) = tokio::sync::mpsc::channel(16);
        let e = p.cursor(role).turn(req, tx).await.unwrap_err();
        assert_eq!(e.code, code, "{role}");
        assert_eq!(e.recovery.as_deref(), Some(recovery), "{role}");
        let data = e.data.as_ref().unwrap();
        assert_eq!((data["provider"].as_str(), data["reason"].as_str()), (Some("cursor"), reason));
        if reason.is_some() {
            assert!(e.detail.is_none(), "{role}");
            assert!(!serde_json::to_string(&e).unwrap().contains(CURSOR_DIAGNOSTIC), "{role}");
        }
        while let Ok(event) = recv.try_recv() {
            assert!(
                !matches!(event, TurnEvent::TextDelta { .. } | TurnEvent::Thinking { .. }),
                "{role}: {event:?}"
            );
        }
    }
}

#[tokio::test]
async fn cursor_billing_notices_are_scoped_to_cursor_and_the_current_answer() {
    let p = Place::new();
    let (req, _steer) = request("Go", &p.work(), Tools::none());
    let end = p.cursor("cursor_quoted_notice").turn(req, collect().0).await.unwrap();
    assert_eq!(end.text, CURSOR_QUOTED_NOTICE);

    let (req, _steer) = request("Go", &p.work(), Tools::none());
    let end = p.acp("cursor_payment_notice").turn(req, collect().0).await.unwrap();
    assert!(end.text.contains(CURSOR_PAYMENT_NOTICE));
}

#[tokio::test]
async fn a_failed_prompt_keeps_native_tool_activity_without_its_payload() {
    let p = Place::new();
    for (role, expected) in [
        ("fetch_then_fail", 1),
        ("pending_fetch_then_fail", 0),
        ("other_then_fail", 1),
        ("untyped_then_fail", 1),
        ("pending_untyped_then_fail", 0),
    ] {
        let (req, _steer) = request("Go", &p.work(), Tools::none());
        let (tx, mut rx) = tokio::sync::mpsc::channel(16);
        let err = p.acp(role).turn(req, tx).await.unwrap_err();
        assert_eq!(err.code, Code::Unavailable, "{role}: {err:?}");
        let mut activity = 0;
        while let Some(event) = rx.recv().await {
            match event {
                TurnEvent::Started { .. } => {}
                TurnEvent::ToolActivity => activity += 1,
                e => panic!("unexpected event after {role}: {e:?}"),
            }
        }
        assert_eq!(activity, expected, "{role}");
    }
}

#[tokio::test]
async fn a_check_opens_no_session_and_claims_nothing_unproven() {
    let p = Place::new();
    let h = p.acp("fine").check().await;
    assert_eq!((h.found, h.version.as_deref()), (Found::Unproven, Some("4.5.6")));
    assert_eq!(h.fix.unwrap().kind, FixKind::Test);
    assert!(!p.has("new"));

    let h = p.acp("signed_out").check().await;
    assert_eq!(
        (h.found, h.fix.unwrap().command.as_deref()),
        // Where it gets a home of its own, that has to be made first.
        (Found::NeedsSignIn, if cfg!(target_os = "macos") { None } else { Some("thing login") })
    );
    assert_eq!(p.acp("strange").check().await.found, Found::Broken, "a version we do not speak");

    let gone = Acp::new(catalog::Program::custom("x", "X", "/nowhere/x", &[]), None, p.0.path().join("x"));
    assert_eq!(
        (gone.glance().await.found, gone.check().await.found),
        (Found::NotInstalled, Found::NotInstalled)
    );

    let acp = p.acp("fine");
    acp.check().await;
    acp.forget("s1#0").await.unwrap();
    assert_eq!(p.log("deleted")["sessionId"], "s1");
}

#[test]
fn every_known_program_can_be_explained() {
    let all = catalog::known();
    for id in
        ["gemini-cli", "opencode", "cursor", "grok", "cline", "kimi", "copilot", "vibe", "devin", "hermes"]
    {
        let p = all.iter().find(|p| p.id == id).unwrap_or_else(|| panic!("no {id}"));
        assert!(p.help.is_some() && p.sign_in.is_some(), "{id}");
    }
    let ids: std::collections::HashSet<_> = all.iter().map(|p| &p.id).collect();
    assert_eq!(ids.len(), all.len());
}

/// Finding 28 of the fourth safety review: an extra folder inside a closed home, or holding it, is
/// left out and the run says so. The program is never told of it, and its sandbox never opens it.
#[tokio::test]
async fn an_extra_folder_never_opens_a_closed_home() {
    let p = Place::new();
    let home = p.0.path().join("closed-home");
    let codex = home.join("programs/codex/home");
    std::fs::create_dir_all(&codex).unwrap();
    let mine = p.0.path().join("mine");
    std::fs::create_dir_all(&mine).unwrap();
    chausar_providers::jail::close(&home);
    let (url, _server) = mcp().await;
    let (mut req, _steer) = request("Weather?", &p.work(), weather());
    req.mcp = Some(McpAddress { url, token: "t".into() });
    req.extra_dirs = vec![codex.clone(), home.clone(), mine.clone()];
    let (tx, seen) = collect();
    p.acp("works").turn(req, tx).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let told = p.log("new")["additionalDirectories"].clone();
    assert_eq!(told, json!([mine.canonicalize().unwrap()]), "only the owner's own folder");
    let noted = seen
        .lock()
        .unwrap()
        .iter()
        .any(|e| matches!(e, TurnEvent::Notice { text } if text.contains("left out")));
    assert!(noted, "the run says so");
}

#[tokio::test]
async fn helper_reports_stream_through_custom_acp_without_child_content() {
    for (role, source) in [("pi-acp", "pi"), ("acp-helper", "acp")] {
        let place = Place::new();
        let (req, _steer) = request("Check the notes", &place.work(), said_yes());
        let (tx, mut rx) = tokio::sync::mpsc::channel(32);
        let end = place.acp(role).turn(req, tx).await.unwrap();
        assert_eq!(end.text, "Checking.");
        let mut events = Vec::new();
        while let Some(event) = rx.recv().await {
            events.push(event);
        }
        let text = events.iter().position(|e| matches!(e, TurnEvent::TextDelta { .. })).unwrap();
        let reports: Vec<_> = events
            .iter()
            .enumerate()
            .filter(|(_, e)| matches!(e, TurnEvent::Helper { .. }))
            .map(|(i, e)| (i, json!(e)))
            .collect();
        assert_eq!(reports.len(), 3, "{events:?}");
        assert!(reports[1].0 < text && reports[2].0 > text);
        let rows = reports.iter().map(|(_, row)| row).collect::<Vec<_>>();
        assert_eq!(rows[0]["report"]["provider"], source);
        assert_eq!(rows[0]["report"]["role"], "review");
        assert_eq!(rows[1]["report"]["status"], "running");
        assert_eq!(rows[1]["report"]["actions"], json!(["search"]));
        assert_eq!(rows[2]["report"]["calls"], 1);
        assert_eq!(rows[2]["report"]["status"], "done");
        assert!(rows.iter().all(|e| e["call"] == rows[0]["call"]));
        assert!(!format!("{events:?}").contains("private-"));
    }
}

#[tokio::test]
async fn pi_reopens_in_a_new_process_without_replaying_old_messages_as_work() {
    let p = Place::new();
    let (req, _steer) = request("Old order", &p.work(), Tools::none());
    let first = p.acp("pi-session").turn(req, collect().0).await.unwrap();
    let (mut req, _steer) = request("New order", &p.work(), Tools::none());
    req.session = first.session.clone();
    req.history.push(Past { text: "Old order".into(), from_agent: false });
    let (tx, seen) = collect();
    let next = p.acp("pi-session").turn(req, tx).await.unwrap();
    assert_eq!(next.session, first.session);
    assert_eq!(p.log("load")["sessionId"], "s1");
    assert_eq!(p.log("prompt1").as_array().unwrap().len(), 1);
    assert!(!p.log("prompt1").to_string().contains("Old order"));
    assert!(!streamed(&seen.lock().unwrap()).contains("old words"));
}
