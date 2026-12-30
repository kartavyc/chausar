//! Claude Code against a scripted program that speaks its documented protocol. Claude Code itself is
//! not on the computer this was written on, so nothing here proves the real thing.
#![cfg(unix)]

mod support;
#[path = "claude/turns.rs"]
mod turns;

use chausar_kernel::Code;
use chausar_providers::backend::*;
use chausar_providers::claude::Claude;
use chausar_providers::runtime::*;
use chausar_providers::testkit::{Tools, request};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;
use support::{Line, arguments, collect, command, mcp, play, streamed, until};

const SESSION: &str = "0f3c2a5e-8a51-4c8e-9d27-5d3b7c1a9e44";

/// Every file below a folder, with what is in it.
fn below(dir: &Path) -> Vec<(PathBuf, String)> {
    let mut all = vec![];
    for e in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
        match e.is_dir() {
            true => all.extend(below(&e)),
            false => all.push((e.clone(), std::fs::read_to_string(&e).unwrap())),
        }
    }
    all
}

// ---- the program ---------------------------------------------------------------------------------

#[test]
fn fixture() {
    play(|role, io| {
        let args = arguments();
        let dir = PathBuf::from(std::env::var("FIXTURE_DIR").unwrap());
        let after = |k: &str| args.iter().position(|a| a == k).map(|i| args[i + 1].clone());
        let read = |k: &str| after(k).map(|p| std::fs::read_to_string(p).unwrap()).unwrap_or_default();
        let resumed = after("--resume");
        let log = json!({
            "args": args, "settings": read("--settings"), "system": read("--append-system-prompt-file"),
            "folder": after("--settings"), "cwd": std::env::current_dir().unwrap(),
            "timeout": std::env::var("MCP_TOOL_TIMEOUT").unwrap_or_default(),
            "env": { "CLAUDE_CONFIG_DIR": std::env::var("CLAUDE_CONFIG_DIR").ok(), "ANTHROPIC_CONFIG_DIR": std::env::var("ANTHROPIC_CONFIG_DIR").ok() },
            "given": args.iter().rposition(|a| a == "--add-dir").map(|i| below(Path::new(&args[i + 1]))),
        });
        let n = (0..).find(|n| !dir.join(format!("run{n}")).exists()).unwrap();
        std::fs::write(dir.join(format!("run{n}")), log.to_string()).unwrap();

        if let ("forgetful" | "lost-workflow", Some(id)) = (role, &resumed) {
            eprintln!("No conversation found with session ID: {id}");
            std::process::exit(1);
        }
        if role == "old" {
            eprintln!("error: unknown option '--permission-prompts'");
            std::process::exit(1);
        }
        let first = io.hear().unwrap();
        std::fs::write(dir.join("heard"), first.to_string()).unwrap();
        let mut id = first["uuid"].as_str().unwrap().to_string();
        let says = |t: &str| json!({ "type": "text", "text": t });
        let key = if matches!(role, "metered" | "partial-usage") { "ANTHROPIC_API_KEY" } else { "none" };
        io.say(json!({ "type": "system", "subtype": "hook_started", "session_id": SESSION }));
        io.say(json!({
            "type": "system", "subtype": "init", "session_id": SESSION, "model": "claude-opus-5-5",
            "apiKeySource": key, "tools": ["Read", "Bash"], "cwd": ".", "claude_code_version": "2.1.340",
            "mcp_servers": [{ "name": "chausar", "status": if role == "deaf" { "failed" } else { "connected" } }]
        }));
        // Totals of the session: a resumed one starts from where it was.
        let base = if resumed.is_some() { 10_000 } else { 0 };
        let done = |io: &mut Line, ids: &[&str], extra: Value| {
            let mut r = json!({
                "type": "result", "subtype": "success", "is_error": false, "session_id": SESSION, "result": "",
                "user_message_uuid": ids.last(), "user_message_uuids": ids, "stop_reason": "end_turn",
                "usage": { "input_tokens": 1 }, "permission_denials": [],
                "total_cost_usd": 0.0123 + base as f64 / 1e6,
                "modelUsage": {
                    "claude-opus-5-5": { "inputTokens": 100 + base, "cacheReadInputTokens": 500, "cacheCreationInputTokens": 20,
                        "outputTokens": 40, "contextWindow": 1_000_000, "costUSD": 0.01, "costBasis": "list" },
                    "claude-haiku-5-5": { "inputTokens": 5, "cacheReadInputTokens": 0, "cacheCreationInputTokens": 0,
                        "outputTokens": 2, "contextWindow": 200_000, "costUSD": 0.0023 }
                }
            });
            r.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            io.say(r);
        };
        let failed = |io: &mut Line, ids: &[&str], kind: &str, text: &str, extra: Value| {
            io.say(
                json!({ "type": "assistant", "parent_tool_use_id": null, "error": kind, "session_id": SESSION,
                "message": { "id": "msg_x", "content": [says(text)] } }),
            );
            let mut more = json!({ "is_error": true, "result": text });
            more.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            done(io, ids, more);
        };
        let block = |io: &mut Line, msg: &str, b: Value| {
            io.say(json!({ "type": "assistant", "parent_tool_use_id": null, "session_id": SESSION,
                "message": { "id": msg, "role": "assistant", "content": [b] } }));
        };
        let event = |io: &mut Line, e: Value| {
            io.say(json!({ "type": "stream_event", "parent_tool_use_id": null, "session_id": SESSION, "event": e }))
        };
        let stream = |io: &mut Line, msg: &str, parts: &[&str]| {
            event(
                io,
                json!({ "type": "message_start", "message": { "id": msg, "usage": { "input_tokens": 10, "cache_read_input_tokens": 90, "output_tokens": 1 } } }),
            );
            event(
                io,
                json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }),
            );
            for p in parts {
                event(
                    io,
                    json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": p } }),
                );
            }
            block(io, msg, says(&parts.concat()));
            event(io, json!({ "type": "content_block_stop", "index": 0 }));
            event(
                io,
                json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn" }, "usage": { "output_tokens": 20 } }),
            );
            event(io, json!({ "type": "message_stop" }));
        };
        let results = |io: &mut Line, call: &str, bad: bool, c: Value| {
            io.say(json!({ "type": "user", "parent_tool_use_id": null, "session_id": SESSION, "message": { "role": "user",
                "content": [{ "type": "tool_result", "tool_use_id": call, "is_error": bad, "content": c }] } }));
        };
        match role {
            "saving" => {
                done(io, &[&id], json!({"result":"Saved"}));
                assert!(io.hear().is_none());
                std::fs::write(dir.join("saving"), "").unwrap();
                while !dir.join("release").exists() {
                    std::thread::sleep(Duration::from_millis(5));
                }
                std::fs::write(dir.join("saved"), "").unwrap();
            }
            "compact" => {
                let script: Value =
                    serde_json::from_str(&std::fs::read_to_string(dir.join("compact")).unwrap()).unwrap();
                for notice in script["notices"].as_array().unwrap() {
                    io.say(notice.clone());
                }
                done(io, &[&id], script["result"].clone());
            }
            "works" | "metered" | "forgetful" | "deaf" => {
                event(
                    io,
                    json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "thinking_delta", "thinking": "Looking up" } }),
                );
                stream(io, "msg_1", &["Let me ", "look."]);
                block(
                    io,
                    "msg_1",
                    json!({ "type": "tool_use", "id": "t1", "name": "mcp__chausar__weather_today", "input": { "city": "Oslo" } }),
                );
                // A helper's words are not the agent's words.
                io.say(json!({ "type": "assistant", "parent_tool_use_id": "t9", "message": { "id": "msg_h", "content": [says("helper talk")] } }));
                let config: Value = serde_json::from_str(&read("--mcp-config")).unwrap();
                let s = &config["mcpServers"]["chausar"];
                assert_eq!(s["type"], "http");
                results(
                    io,
                    "t1",
                    false,
                    call_mcp(s["url"].as_str().unwrap(), s["headers"]["Authorization"].as_str().unwrap()),
                );
                block(
                    io,
                    "msg_2",
                    json!({ "type": "tool_use", "id": "t2", "name": "Write", "input": { "file_path": "/work/notes.md", "content": "x" } }),
                );
                results(io, "t2", false, json!("File created"));
                block(
                    io,
                    "msg_2",
                    json!({ "type": "tool_use", "id": "t3", "name": "Bash", "input": { "command": "ls /etc/shadow" } }),
                );
                results(io, "t3", true, json!("Operation not permitted"));
                stream(io, "msg_3", &["Violet ", "drizzle."]);
                done(io, &[&id], json!({ "result": "Violet drizzle." }));
                assert!(io.hear().is_none(), "stdin should close");
                std::fs::write(dir.join("finished"), "").unwrap();
            }
            "partial-usage" => {
                stream(io, "main", &["Measured."]);
                event(io, json!({"type":"message_stop"}));
                done(io, &[&id], json!({"modelUsage":null,"total_cost_usd":null}));
            }
            "replayed" => {
                let tool =
                    json!({"type":"tool_use","name":"Read","id":"read","input":{"file_path":"fixture"}});
                block(io, "main", tool.clone());
                results(io, "read", false, json!("ok"));
                block(io, "main", tool);
                io.say(json!({"type":"assistant","session_id":"different","message":{"id":"other","content":[says("other session")]}}));
                done(io, &[&id], json!({"parent_tool_use_id":"helper","result":"other answer"}));
                stream(io, "main", &["Mine."]);
                done(
                    io,
                    &[&id],
                    json!({"modelUsage":{
                        "claude-opus-5-5":{"contextWindow":1234,"inputTokens":120,"outputTokens":20},
                        "helper":{"contextWindow":9876,"inputTokens":10,"outputTokens":2}
                    }}),
                );
            }
            "late-missing" => {
                block(
                    io,
                    "main",
                    json!({"type":"tool_use","name":"Bash","id":"run","input":{"command":"true"}}),
                );
                done(
                    io,
                    &[&id],
                    json!({"is_error":true,"result":format!("No conversation found with session ID: {SESSION}")}),
                );
            }
            "other-session" => done(io, &[&id], json!({"session_id":"other","result":"not ours"})),
            "unmatched" => done(io, &["wrong"], json!({"result":"not ours"})),
            "mixed" => done(io, &[&id, "wrong"], json!({"result":"not ours"})),
            "conflicting" => done(io, &[&id], json!({"user_message_uuid":"wrong"})),
            "out-of-order" => {
                let second = io.hear().unwrap();
                let third = io.hear().unwrap();
                for push in [&second, &third] {
                    assert_eq!(push["message"]["content"], json!([{"type": "text", "text": "Blue"}]));
                }
                done(io, &[&id, third["uuid"].as_str().unwrap()], json!({}));
                done(io, &[&id], json!({"is_error":true,"result":"stale failure"}));
                done(io, &[second["uuid"].as_str().unwrap()], json!({"is_error": true, "result": "Failed"}));
            }
            "steered" => {
                block(
                    io,
                    "msg_1",
                    json!({ "type": "tool_use", "id": "t1", "name": "Bash", "input": { "command": "sleep 1" } }),
                );
                let second = io.hear().unwrap(); // picked up between tools
                results(io, "t1", false, json!("done"));
                stream(io, "msg_2", &["Both, then."]);
                let third = io.hear().unwrap(); // came while answering: another turn follows
                done(io, &[&id, second["uuid"].as_str().unwrap()], json!({}));
                stream(io, "msg_3", &["All three."]);
                id = third["uuid"].as_str().unwrap().into();
                done(io, &[&id], json!({}));
            }
            "slow" => {
                stream(io, "msg_1", &["One ", "moment"]);
                let rt = tokio::runtime::Runtime::new().unwrap();
                rt.block_on(async {
                    let mut s =
                        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt()).unwrap();
                    std::fs::write(dir.join("ready"), "").unwrap();
                    s.recv().await;
                });
                std::fs::write(dir.join("interrupted"), "").unwrap();
                done(
                    io,
                    &[&id],
                    json!({ "subtype": "error_during_execution", "errors": ["aborted"], "terminal_reason": "aborted_streaming" }),
                );
            }
            "stubborn" => {
                // Deaf to both polite ways of asking.
                let rt = tokio::runtime::Runtime::new().unwrap();
                rt.block_on(async {
                    use tokio::signal::unix::{SignalKind, signal};
                    let _int = signal(SignalKind::interrupt()).unwrap();
                    let _term = signal(SignalKind::terminate()).unwrap();
                    std::fs::write(dir.join("pid"), std::process::id().to_string()).unwrap();
                    std::future::pending::<()>().await;
                });
            }
            "dies" => {
                stream(io, "msg_1", &["Half"]);
                eprintln!("Segmentation fault");
            }
            "uncorrelated" => io.say(
                json!({"type":"result","subtype":"success","is_error":false,"structured_output":{"n":4}}),
            ),
            "workflow" | "lost-workflow" => {
                let script: Value =
                    serde_json::from_str(&std::fs::read_to_string(dir.join("answer")).unwrap()).unwrap();
                stream(io, "draft", &[r#"{"n":1}"#]);
                block(
                    io,
                    "draft",
                    json!({"type":"tool_use","name":"StructuredOutput","id":"answer","input":{"n":2}}),
                );
                done(io, &[&id], json!({"parent_tool_use_id":"child","structured_output":{"n":3}}));
                done(io, &[&id], json!({"origin":{"kind":"task-notification"},"structured_output":{"n":3}}));
                done(io, &[&id], script);
            }
            "shaped" => done(io, &[&id], json!({ "structured_output": { "n": 4 } })),
            "shapeless" => done(
                io,
                &[&id],
                json!({ "subtype": "error_max_structured_output_retries", "is_error": true, "errors": ["no"] }),
            ),
            "signed_out" => {
                io.say(json!({ "type": "system", "subtype": "api_retry", "attempt": 1, "max_retries": 10, "retry_delay_ms": 60_000, "error_status": 401, "error": "authentication_failed" }));
                std::thread::sleep(Duration::from_secs(60));
            }
            "limited" => {
                io.say(json!({ "type": "rate_limit_event", "rate_limit_info": { "status": "rejected", "resetsAt": 1_800_000_000 } }));
                failed(
                    io,
                    &[&id],
                    "rate_limit",
                    "You've hit your session limit",
                    json!({ "api_error_status": 429 }),
                );
            }
            "broke" => failed(io, &[&id], "billing_error", "Credit balance is too low", json!({})),
            "no_model" => failed(
                io,
                &[&id],
                "model_not_found",
                "There's an issue with the selected model",
                json!({ "api_error_status": 404 }),
            ),
            "busy" => failed(io, &[&id], "server_error", "Overloaded", json!({ "api_error_status": 529 })),
            "full" => failed(
                io,
                &[&id],
                "invalid_request",
                "Prompt is too long",
                json!({ "terminal_reason": "prompt_too_long" }),
            ),
            "caged" => done(
                io,
                &[&id],
                json!({ "subtype": "error_during_execution", "is_error": true, "startup_failure_reason": "sandbox_required_unavailable", "errors": ["bwrap missing"] }),
            ),
            other => panic!("no such role: {other}"),
        }
    });
}
/// Use Chausar's tool the way the program would, over real HTTP.
fn call_mcp(url: &str, auth: &str) -> Value {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "weather.today", "arguments": { "city": "Oslo" } } });
        let r = reqwest::Client::new().post(url).header("authorization", auth).json(&body).send().await.unwrap();
        r.json::<Value>().await.unwrap()["result"]["content"].clone()
    })
}

// ---- the tests -----------------------------------------------------------------------------------

struct Place {
    dir: tempfile::TempDir,
}
impl Place {
    fn new() -> Self {
        let p = Place { dir: tempfile::tempdir().unwrap() };
        p.put("version", "2.1.340 (Claude Code)\n");
        p.put("status", r#"{"loggedIn":true,"authMethod":"claude.ai","email":"ada@example.com","subscriptionType":"max"}"#);
        std::fs::create_dir(p.work()).unwrap();
        p
    }
    fn put(&self, name: &str, text: &str) {
        std::fs::write(self.dir.path().join(name), text).unwrap();
    }
    fn work(&self) -> PathBuf {
        self.dir.path().join("work")
    }
    fn has(&self, name: &str) -> bool {
        self.dir.path().join(name).exists()
    }
    fn claude(&self, role: &str) -> Claude {
        let mut l = command(role, self.dir.path());
        // What the environment might say; Chausar's own folder wins.
        l.env.push(("CLAUDE_CONFIG_DIR".into(), "/Users/someone/.claude".into()));
        Claude::at(Some(l), self.dir.path().join("home"))
    }
    fn log(&self, n: usize) -> Value {
        serde_json::from_str(&std::fs::read_to_string(self.dir.path().join(format!("run{n}"))).unwrap())
            .unwrap()
    }
}
fn weather() -> std::sync::Arc<dyn ToolHost> {
    std::sync::Arc::new(Tools::default().with(
        "weather.today",
        "Weather.",
        json!({ "type": "object" }),
        |_| Ok(Value::Null),
    ))
}
async fn run(p: &Place, role: &str) -> chausar_kernel::Result<Ended> {
    let (req, _steer) = request("Hi", &p.work(), Tools::none());
    p.claude(role).turn(req, collect().0).await
}

#[tokio::test]
async fn a_turn_streams_uses_our_tools_and_counts_only_itself() {
    let p = Place::new();
    let (url, server) = mcp().await;
    let (mut req, _steer) = request("Weather?", &p.work(), weather());
    let token = support::token();
    req.mcp = Some(McpAddress { url, token: token.clone() });
    chausar_providers::jail::close(Path::new("/a/chausar/home"));
    req.model = Some("opus".into());
    req.extra_dirs = vec![p.dir.path().to_path_buf()];
    let (tx, seen) = collect();
    let end = p.claude("works").turn(req, tx).await.unwrap();
    assert_eq!((end.text.as_str(), end.model.as_deref()), ("Violet drizzle.", Some("claude-opus-5-5")));
    assert_eq!((end.usage.input_tokens, end.usage.cached_tokens, end.usage.output_tokens), (625, 500, 42));
    assert_eq!((end.usage.context_tokens, end.usage.context_window), (Some(120), Some(1_000_000)));
    assert_eq!(end.usage.cost_micros, None, "covered by a plan, so nothing was paid");
    assert_eq!(end.session.as_deref(), Some(&*format!("{SESSION}@chausar#625.500.42.12300")));
    assert_eq!(server.calls.lock().unwrap()[0], (format!("Bearer {token}"), json!({ "city": "Oslo" })));
    assert_eq!(*server.exposed.lock().unwrap(), Vec::<String>::new(), "the token is in no environment");

    tokio::task::yield_now().await;
    let seen = seen.lock().unwrap().clone();
    assert!(matches!(&seen[0], TurnEvent::Started { session: Some(s), .. } if s.starts_with(SESSION)));
    assert_eq!(streamed(&seen), "Let me look.Violet drizzle.");
    let said: Vec<_> = seen
        .iter()
        .filter_map(|e| {
            if let TurnEvent::Text { text, last, .. } = e { Some((text.as_str(), *last)) } else { None }
        })
        .collect();
    assert_eq!(said, [("Let me look.", false), ("Violet drizzle.", true)]);
    let names: Vec<_> = seen
        .iter()
        .filter_map(|e| {
            if let TurnEvent::ToolStarted { name, title, .. } = e {
                Some((name.as_str(), title.as_str()))
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        names,
        [("weather.today", "weather.today"), ("edit_files", "Edit notes.md"), ("shell", "ls /etc/shadow")]
    );
    let ended: Vec<_> = seen
        .iter()
        .filter_map(|e| {
            if let TurnEvent::ToolEnded { ok, output, .. } = e { Some((*ok, output.clone())) } else { None }
        })
        .collect();
    assert_eq!(ended[0], (true, json!({ "sky": "violet drizzle", "celsius": 17 })));
    assert!(!ended[2].0);
    assert!(
        seen.iter().any(
            |e| matches!(e, TurnEvent::Changed { paths } if paths == &[PathBuf::from("/work/notes.md")])
        )
    );
    assert!(p.has("finished"), "it was given time to save");
}

#[tokio::test]
async fn it_is_started_with_nothing_of_the_owners_and_no_way_around_us() {
    let p = Place::new();
    let (url, _server) = mcp().await;
    let (mut req, _steer) = request("Weather?", &p.work(), weather());
    req.mcp = Some(McpAddress { url, token: "fresh-token".into() });
    p.claude("works").turn(req, collect().0).await.unwrap();
    let log = p.log(0);
    let args: Vec<&str> = log["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
    let after = |k: &str| args[args.iter().position(|a| *a == k).unwrap_or_else(|| panic!("no {k}")) + 1];
    assert_eq!(after("--setting-sources"), "");
    assert_eq!(after("--permission-prompts"), "none");
    assert_eq!(after("--effort"), "low");
    assert!(args.contains(&"--strict-mcp-config"));
    for k in ["bypassPermissions", "--dangerously-skip-permissions", "fresh-token"] {
        assert!(!args.iter().any(|a| a.contains(k)), "{k} is on the command line");
    }
    let tools: Vec<&str> = after("--tools").split(',').collect();
    for outside in ["Artifact", "RemoteTrigger", "SendUserFile", "WebFetch", "WebSearch", "default"] {
        assert!(!tools.contains(&outside), "{outside} goes around Chausar");
    }
    let s: Value = serde_json::from_str(log["settings"].as_str().unwrap()).unwrap();
    assert_eq!(s["claudeMdExcludes"], json!(["**/CLAUDE.md", "**/CLAUDE.local.md"]));
    let b = &s["sandbox"];
    for (k, want) in [("enabled", true), ("failIfUnavailable", true), ("allowUnsandboxedCommands", false)] {
        assert_eq!(b[k], want, "{k}");
    }
    assert_eq!(b["network"]["strictAllowlist"], true);
    let folder = Path::new(log["folder"].as_str().unwrap()).parent().unwrap();
    let shut = b["filesystem"]["denyRead"].as_array().unwrap();
    assert!(shut.contains(&json!(folder)), "commands cannot read the token");
    assert!(shut.contains(&json!(std::env::home_dir().unwrap())), "nor the owner's home");
    assert!(shut.contains(&json!("/a/chausar/home")), "nor Chausar's");
    let open = b["filesystem"]["allowRead"].as_array().unwrap();
    assert!(open.contains(&json!(p.work().canonicalize().unwrap())), "only their own folder");
    assert_eq!(s["permissions"]["blockReadsOutsideWorkingDirectories"], true, "its file tools neither");
    assert!(!folder.exists(), "the token is gone with the turn");
    assert_eq!(log["timeout"], "86400000", "or tools that take over a minute are cut off");
    assert!(log["system"].as_str().unwrap().contains("test assistant"));
}

#[tokio::test]
async fn without_its_own_tools_only_ours_are_left() {
    let p = Place::new();
    let extra = p.work().join("more");
    std::fs::create_dir(&extra).unwrap();
    for (n, lend) in [true, false].into_iter().enumerate() {
        let (mut req, _steer) = request("Weather?", &p.work(), weather());
        req.mcp = lend.then(|| McpAddress { url: "http://127.0.0.1:1/mcp".into(), token: "t".into() });
        (req.own_tools, req.network) = (false, true);
        req.extra_dirs = vec![extra.clone()];
        p.claude("shaped").turn(req, collect().0).await.unwrap();
        let log = p.log(n);
        let args: Vec<&str> = log["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
        let after = |k: &str| args[args.iter().position(|a| *a == k).unwrap_or_else(|| panic!("no {k}")) + 1];
        assert_eq!(after("--tools"), "", "none of its own");
        assert_eq!(after("--permission-mode"), "default");
        assert_eq!(after("--permission-prompts"), "none");
        assert!(args.contains(&"--strict-mcp-config"));
        assert_eq!(args.contains(&"--mcp-config"), lend);
        let s: Value = serde_json::from_str(log["settings"].as_str().unwrap()).unwrap();
        let allow = if lend { json!(["mcp__chausar"]) } else { json!([]) };
        assert_eq!(s["permissions"]["allow"], allow);
        for t in ["Bash", "Read", "Edit", "Write", "WebFetch", "WebSearch", "WebFetch(domain:localhost)"] {
            assert!(s["permissions"]["deny"].as_array().unwrap().contains(&json!(t)), "{t}");
        }
        assert_eq!(s["sandbox"]["autoAllowBashIfSandboxed"], false);
        assert_eq!(s["sandbox"]["filesystem"]["allowWrite"], json!([]));
    }
}

#[tokio::test]
async fn resuming_charges_only_the_new_part_and_a_lost_conversation_is_retold() {
    let p = Place::new();
    let (url, _server) = mcp().await;
    let ask = |session: Option<String>| {
        let (mut req, steer) = request("And now?", &p.work(), weather());
        req.mcp = Some(McpAddress { url: url.clone(), token: "t".into() });
        req.history = vec![
            Past { from_agent: false, text: "My number is 7291.".into() },
            Past { from_agent: true, text: "Noted.".into() },
        ];
        req.session = session;
        (req, steer)
    };
    let before = format!("{SESSION}@chausar#10000.0.0.10000");
    let (req, _s) = ask(Some(before.clone()));
    let end = p.claude("metered").turn(req, collect().0).await.unwrap();
    assert_eq!((end.usage.input_tokens, end.usage.output_tokens), (625, 42));
    assert_eq!(end.usage.cost_micros, Some(12_300), "paid by the token, less what earlier turns cost");
    assert!(p.log(0)["args"].as_array().unwrap().contains(&json!(SESSION)));
    let heard = std::fs::read_to_string(p.dir.path().join("heard")).unwrap();
    assert!(!heard.contains("7291"), "it still knows the conversation");

    let (req, _s) = ask(Some(before));
    let end = p.claude("forgetful").turn(req, collect().0).await.unwrap();
    assert_eq!((end.text.as_str(), end.usage.input_tokens), ("Violet drizzle.", 625));
    let heard = std::fs::read_to_string(p.dir.path().join("heard")).unwrap();
    assert!(heard.contains("7291") && heard.contains("And now?"));
}

#[tokio::test]
async fn compact_requires_confirmation_for_the_resumed_session() {
    let p = Place::new();
    let claude = p.claude("compact");
    let session = format!("{SESSION}@chausar#10000.0.0.10000");
    let boundary = json!({"type":"system","subtype":"compact_boundary","session_id":SESSION,
        "compact_metadata":{"trigger":"manual","pre_tokens":9000}});
    let status = |result: &str| {
        json!({"type":"system","subtype":"status","session_id":SESSION,
        "status":null,"compact_result":result})
    };
    let script = |notices: Value, result: Value| {
        p.put("compact", &json!({"notices": notices, "result": result}).to_string());
    };
    for notice in [boundary.clone(), status("success")] {
        script(json!([notice]), json!({}));
        let shorter = claude.compact_on(&session, Some("opus")).await.unwrap().unwrap();
        assert_eq!(shorter, format!("{SESSION}@chausar#10625.500.42.22300"));
    }
    let heard: Value =
        serde_json::from_str(&std::fs::read_to_string(p.dir.path().join("heard")).unwrap()).unwrap();
    assert_eq!(heard["message"]["content"], json!([{"type":"text","text":"/compact"}]));
    let log = p.log(0);
    let args = log["args"].as_array().unwrap();
    let after = |flag: &str| &args[args.iter().position(|a| a == flag).unwrap() + 1];
    assert_eq!(after("--model"), "opus");
    assert_eq!(after("--resume"), SESSION);
    assert_eq!(after("--tools"), "");
    assert!(!args.contains(&json!("--mcp-config")));

    for notices in [
        json!([]),
        json!([{"type":"system","subtype":"status","session_id":SESSION,"status":"compacting"}]),
        json!([{"type":"system","subtype":"compact_boundary","session_id":"other"}]),
        json!([{"type":"system","subtype":"compact_boundary","session_id":SESSION,"parent_tool_use_id":"helper"}]),
    ] {
        script(notices, json!({"result":"Compacted"}));
        let e = claude.compact(&session).await.unwrap_err();
        assert_eq!(e.data.unwrap()["reason"], "protocol");
    }
    script(json!([boundary]), json!({"session_id":"other"}));
    assert_eq!(claude.compact(&session).await.unwrap_err().data.unwrap()["reason"], "protocol");
    for notices in [json!([boundary, status("failed")]), json!([status("failed"), boundary])] {
        script(notices, json!({}));
        assert_eq!(claude.compact(&session).await.unwrap_err().code, Code::Unavailable);
    }
    script(json!([boundary]), json!({"is_error":true,"api_error_status":401}));
    assert_eq!(claude.compact(&session).await.unwrap_err().code, Code::AuthRequired);
    script(json!([boundary]), json!({"subtype":"error_during_execution","api_error_status":429}));
    assert_eq!(claude.compact(&session).await.unwrap_err().code, Code::RateLimited);
}

#[tokio::test]
async fn compact_respects_program_limits_and_exclusive_session_access() {
    let p = Place::new();
    let session = format!("{SESSION}@chausar#1.2.3.4");
    p.put("version", "2.1.120 (Claude Code)\n");
    let old = p.claude("compact");
    assert_eq!(old.compact("bad@chausar#1.2.3.4").await.unwrap(), None);
    assert_eq!(old.compact(&session).await.unwrap_err().data.unwrap()["need"], "update");
    assert!(!p.has("run0"));

    let p = Place::new();
    let claude = p.claude("compact");
    p.put(
        "compact",
        &json!({"notices":[{"type":"system","subtype":"compact_boundary","session_id":SESSION}],"result":{}})
            .to_string(),
    );
    let (first, second) = tokio::join!(biased; claude.compact(&session), claude.compact(&session));
    assert_eq!(second.unwrap_err().code, Code::Conflict);
    assert!(first.unwrap().is_some());
    assert!(!p.has("run1"));
}

#[tokio::test]
async fn an_out_of_order_confirmation_survives_a_failed_turn() {
    let p = Place::new();
    let (req, steer) = request("First", &p.work(), Tools::none());
    for _ in 0..2 {
        steer.send(vec![Input::Text { text: "Blue".into() }]).await.unwrap();
    }
    let mut receipts = None;
    let claude = p.claude("out-of-order");
    claude.turn_tracked(req, collect().0, &mut receipts).await.unwrap_err();
    let receipts = receipts.unwrap();
    assert_eq!([0, 1].map(|i| receipts.confirmed(i)), [false, true]);
}

#[tokio::test]
async fn steering_joins_the_turn_or_starts_the_next_one_in_the_same_program() {
    let p = Place::new();
    let (req, steer) = request("First", &p.work(), Tools::none());
    let (tx, seen) = collect();
    let claude = p.claude("steered");
    let turn = tokio::spawn(async move { claude.turn(req, tx).await });
    let say = |t: &str| vec![Input::Text { text: t.into() }];
    let started = seen.clone();
    until("the tool", 10, || {
        started.lock().unwrap().iter().any(|e| matches!(e, TurnEvent::ToolStarted { .. }))
    })
    .await;
    steer.send(say("Second")).await.unwrap();
    let started = seen.clone();
    until("the answer", 10, || streamed(&started.lock().unwrap()).contains("Both")).await;
    steer.send(say("Third")).await.unwrap();
    let end = turn.await.unwrap().unwrap();
    assert_eq!(end.text, "All three.");
    assert!(end.leftover.is_empty());
    let seen = seen.lock().unwrap();
    let last: Vec<_> = seen
        .iter()
        .filter_map(
            |e| if let TurnEvent::Text { text, last: true, .. } = e { Some(text.as_str()) } else { None },
        )
        .collect();
    assert_eq!(last, ["All three."]);
}

#[tokio::test]
async fn stopping_is_orderly_when_it_listens_and_certain_when_it_does_not() {
    let p = Place::new();
    for (role, limit) in [("slow", 3), ("stubborn", 9)] {
        let (req, _steer) = request("Go", &p.work(), Tools::none());
        let cancel = req.cancel.clone();
        let (claude, (tx, seen)) = (p.claude(role), collect());
        let turn = tokio::spawn(async move { claude.turn(req, tx).await });
        until("the start", 10, || !seen.lock().unwrap().is_empty() && (role != "slow" || p.has("ready")))
            .await;
        let start = std::time::Instant::now();
        cancel.cancel();
        assert_eq!(turn.await.unwrap().unwrap_err().code, Code::Cancelled, "{role}");
        assert!(start.elapsed() < Duration::from_secs(limit), "{role}: {:?}", start.elapsed());
    }
    assert!(p.has("interrupted"));
    let pid: i32 = std::fs::read_to_string(p.dir.path().join("pid")).unwrap().parse().unwrap();
    let pid = rustix::process::Pid::from_raw(pid).unwrap();
    until("the stubborn one to be gone", 5, || rustix::process::test_kill_process(pid).is_err()).await;
}

#[tokio::test]
async fn failures_are_named() {
    let p = Place::new();
    for (role, code, reason) in [
        ("signed_out", Code::AuthRequired, None),
        ("limited", Code::RateLimited, None),
        ("broke", Code::BudgetExceeded, None),
        ("no_model", Code::NotFound, Some("model")),
        ("busy", Code::Unavailable, None),
        ("full", Code::InvalidInput, Some("context_full")),
        ("dies", Code::Unavailable, Some("lost")),
        ("old", Code::Missing, None),
        ("caged", Code::Missing, None),
    ] {
        let start = std::time::Instant::now();
        let e = run(&p, role).await.unwrap_err();
        assert_eq!(e.code, code, "{role}: {e:?}");
        assert!(e.recovery.is_some(), "{role}");
        let d = e.data.unwrap();
        assert_eq!((d["provider"].as_str(), d["reason"].as_str()), (Some("claude"), reason), "{role}");
        if role == "limited" {
            assert_eq!(d["retry_at"], 1_800_000_000_000_i64);
        }
        assert!(start.elapsed() < Duration::from_secs(9), "{role} took {:?}", start.elapsed());
    }
}

#[tokio::test]
async fn shaped_answers_and_missing_tools_are_reported_as_they_are() {
    let p = Place::new();
    let shape = json!({ "type": "object", "properties": { "n": { "type": "integer" } }, "required": ["n"] });
    for (role, data) in [("shaped", Some(json!({ "n": 4 }))), ("shapeless", None)] {
        let (mut req, _steer) = request("Count", &p.work(), Tools::none());
        req.output_schema = Some(shape.clone());
        assert_eq!(p.claude(role).turn(req, collect().0).await.unwrap().data, data, "{role}");
    }
    let (url, _server) = mcp().await;
    let (mut req, _steer) = request("Weather?", &p.work(), weather());
    req.mcp = Some(McpAddress { url, token: "t".into() });
    let (tx, seen) = collect();
    p.claude("deaf").turn(req, tx).await.unwrap();
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, TurnEvent::Notice { text } if text.contains("could not reach")))
    );
}

#[tokio::test]
async fn a_check_never_claims_more_than_it_saw() {
    let p = Place::new();
    let h = p.claude("works").check().await;
    assert_eq!((h.found, h.version.as_deref()), (Found::Unproven, Some("2.1.340")));
    assert_eq!(h.account.as_deref(), Some("ada@example.com, Claude max"));
    assert_eq!(h.fix.unwrap().kind, FixKind::Test);

    p.put("status", r#"{"loggedIn":false,"authMethod":"none"}"#);
    let h = p.claude("works").check().await;
    assert_eq!(h.found, Found::NeedsSignIn);
    assert_eq!(h.reason.as_deref(), Some(chausar_providers::claude::SIGNED_OUT));
    let login = h.fix.unwrap().command.unwrap();
    assert!(login.starts_with("CLAUDE_CONFIG_DIR=") && login.ends_with(" auth login"), "{login}");

    p.put("version", "2.0.14 (Claude Code)\n");
    let h = p.claude("works").check().await;
    assert_eq!((h.found, h.fix.unwrap().command.as_deref()), (Found::Broken, Some("claude update")));

    let gone = Claude::new(Some(chausar_providers::process::Launch::new("/nowhere/claude", &[])));
    let h = gone.check().await;
    assert_eq!((h.found, h.fix.unwrap().kind), (Found::NotInstalled, FixKind::Install), "{:?}", h.reason);
}

#[tokio::test]
async fn it_gets_a_copy_of_what_was_attached_and_an_old_version_gets_nothing() {
    let p = Place::new();
    p.put("plan.txt", "the plan");
    let path = p.dir.path().join("plan.txt");
    let (url, _server) = mcp().await;
    let (mut req, _steer) = request("Read it", &p.work(), weather());
    req.mcp = Some(McpAddress { url, token: "t".into() });
    req.input.push(Input::File { path: path.clone(), name: "../plan.txt".into(), mime: "text/plain".into() });
    p.claude("works").turn(req, collect().0).await.unwrap();
    let given: Vec<(PathBuf, String)> = serde_json::from_value(p.log(0)["given"].clone()).unwrap();
    assert_eq!(given.len(), 1);
    assert_eq!(given[0].1, "the plan");
    let heard = std::fs::read_to_string(p.dir.path().join("heard")).unwrap();
    assert!(heard.contains(given[0].0.to_str().unwrap()), "it is told where the copy is");
    assert!(!heard.contains(path.to_str().unwrap()) && path.exists() && !given[0].0.exists());

    // It would not know the limits it is given, and say nothing about it.
    p.put("version", "2.1.120 (Claude Code)\n");
    let e = run(&p, "works").await.unwrap_err();
    assert_eq!(e.data.unwrap()["need"], "update");
    assert!(!p.has("run1"), "it was never started");
}

#[tokio::test]
async fn forgetting_removes_that_conversation_and_nothing_else() {
    let p = Place::new();
    let dir = p.dir.path().join("home/projects/-work");
    std::fs::create_dir_all(dir.join(SESSION)).unwrap();
    let other = "1f3c2a5e-8a51-4c8e-9d27-5d3b7c1a9e44.jsonl";
    std::fs::write(dir.join(format!("{SESSION}.jsonl")), json!({ "cwd": p.work() }).to_string()).unwrap();
    std::fs::write(dir.join(other), "{}").unwrap();
    let claude = p.claude("works");
    assert!(claude.forget(&format!("{SESSION}@chausar#1.2.3.4")).await.unwrap());
    assert!(!dir.join(format!("{SESSION}.jsonl")).exists() && !dir.join(SESSION).exists());
    assert!(dir.join(other).exists());
    claude.forget("../../../../work").await.unwrap();
    assert!(p.work().exists(), "only real ids are looked for");
}

#[cfg(unix)]
#[tokio::test]
async fn forgetting_never_follows_a_project_or_transcript_symlink() {
    use std::{fs, os::unix::fs::symlink};

    let p = Place::new();
    let projects = p.dir.path().join("home/projects");
    let outside = p.dir.path().join("outside");
    let safe_project = projects.join("real");
    fs::create_dir_all(&safe_project).unwrap();
    fs::create_dir_all(outside.join(SESSION)).unwrap();
    let name = format!("{SESSION}.jsonl");
    fs::write(outside.join(&name), "outside transcript").unwrap();
    fs::write(outside.join(SESSION).join("kept"), "outside helper").unwrap();
    symlink(&outside, projects.join("linked")).unwrap();
    symlink(outside.join(&name), safe_project.join(&name)).unwrap();
    symlink(outside.join(SESSION), safe_project.join(SESSION)).unwrap();

    let claude = p.claude("works");
    assert!(!claude.forget(&format!("{SESSION}@chausar#0.0.0.0")).await.unwrap());
    assert!(outside.join(&name).is_file() && outside.join(SESSION).join("kept").is_file());
    assert!(safe_project.join(&name).is_symlink() && safe_project.join(SESSION).is_symlink());
}

/// Claude Code always gets Chausar's folder, and the owner's Anthropic profiles stay out of reach.
#[tokio::test]
async fn its_folder_is_ours_whatever_it_was_given() {
    assert!(!chausar_providers::process::KNOWN.contains(&"CLAUDE_CONFIG_DIR"));
    let p = Place::new();
    let (url, _server) = mcp().await;
    let (mut req, _s) = request("Weather?", &p.work(), weather());
    req.mcp = Some(McpAddress { url, token: "t".into() });
    p.claude("works").turn(req, collect().0).await.unwrap();
    let env = &p.log(0)["env"];
    let home = p.dir.path().join("home");
    assert_eq!(env["CLAUDE_CONFIG_DIR"], json!(home.to_string_lossy()));
    assert_eq!(env["ANTHROPIC_CONFIG_DIR"], json!(home.join("anthropic").to_string_lossy()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&home).unwrap().permissions().mode() & 0o777, 0o700);
    }
    // Signing in is to that folder too, never the owner's own.
    match p.claude("works").sign_in(SignInWay::Browser).await.unwrap() {
        SignIn::Command { command, .. } => {
            assert!(command.starts_with(&format!("CLAUDE_CONFIG_DIR='{}'", home.display())), "{command}");
            assert!(
                command.contains("ANTHROPIC_CONFIG_DIR=") && command.ends_with(" auth login"),
                "{command}"
            );
        }
        other => panic!("{other:?}"),
    }
}

/// A conversation kept in the owner's own `~/.claude` before Chausar had a folder of its own goes on
/// in a new one, told our messages, and forgetting it says plainly that it is still there.
#[tokio::test]
async fn a_conversation_from_the_old_folder_starts_anew_and_is_not_claimed_deleted() {
    let p = Place::new();
    let (url, _server) = mcp().await;
    let (mut req, _s) = request("And now?", &p.work(), weather());
    req.mcp = Some(McpAddress { url, token: "t".into() });
    req.session = Some(format!("{SESSION}#10.0.0.0"));
    req.history = vec![Past { from_agent: false, text: "My number is 7291.".into() }];
    let end = p.claude("works").turn(req, collect().0).await.unwrap();
    assert!(!p.log(0)["args"].as_array().unwrap().contains(&json!("--resume")), "never looked for");
    let heard = std::fs::read_to_string(p.dir.path().join("heard")).unwrap();
    assert!(heard.contains("7291"), "told our messages");
    assert!(end.session.unwrap().contains("@chausar#"));
    let claude = p.claude("works");
    assert!(!claude.forget(&format!("{SESSION}#1.2.3.4")).await.unwrap(), "not ours to delete");
    assert_eq!(claude.compact(&format!("{SESSION}#1.2.3.4")).await.unwrap(), None);
}

/// Finding 28 of the fourth safety review: an extra folder inside a closed home, or holding it, is
/// left out and the run says so. The work folder itself stays open.
#[tokio::test]
async fn an_extra_folder_never_opens_a_closed_home() {
    let p = Place::new();
    let home = p.dir.path().join("closed-home");
    let codex = home.join("programs/codex/home");
    std::fs::create_dir_all(&codex).unwrap();
    let mine = p.dir.path().join("mine");
    std::fs::create_dir_all(&mine).unwrap();
    chausar_providers::jail::close(&home);
    let (url, _server) = mcp().await;
    let (mut req, _s) = request("Weather?", &p.work(), weather());
    req.mcp = Some(McpAddress { url, token: "t".into() });
    req.extra_dirs = vec![codex.clone(), home.clone(), mine.clone()];
    let (tx, seen) = collect();
    p.claude("works").turn(req, tx).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let log = p.log(0);
    assert_eq!(log["cwd"], json!(p.work().canonicalize().unwrap()));
    let args = log["args"].as_array().unwrap();
    let extra = json!(mine.canonicalize().unwrap());
    assert!(args.windows(2).any(|entry| entry[0] == "--add-dir" && entry[1] == extra));
    let settings: Value = serde_json::from_str(log["settings"].as_str().unwrap()).unwrap();
    let fs = &settings["sandbox"]["filesystem"];
    let given = log["args"].to_string() + &fs["allowRead"].to_string() + &fs["allowWrite"].to_string();
    assert!(!given.contains("closed-home"), "{given}");
    assert!(fs["denyRead"].to_string().contains("closed-home"), "still shut");
    assert!(given.contains(&*mine.canonicalize().unwrap().to_string_lossy()), "the owner's own stays");
    let noted = seen
        .lock()
        .unwrap()
        .iter()
        .any(|e| matches!(e, TurnEvent::Notice { text } if text.contains("left out")));
    assert!(noted, "the run says so");
}

#[tokio::test]
async fn missing_totals_preserve_stream_measurements_and_unknown_cost() {
    let p = Place::new();
    let (mut req, _steer) = request("Again", &p.work(), Tools::none());
    req.session = Some(format!("{SESSION}@chausar#300.12.4.900"));
    let end = p.claude("partial-usage").turn(req, collect().0).await.unwrap();
    assert_eq!(end.session, Some(format!("{SESSION}@chausar#400.102.24.900")));
    let u = end.usage;
    assert_eq!((u.input_tokens, u.cached_tokens, u.output_tokens), (100, 90, 20));
    assert_eq!((u.context_tokens, u.context_window, u.cost_micros), (Some(120), None, None));
}

#[tokio::test]
async fn a_replayed_tool_and_foreign_answers_do_not_change_the_main_turn() {
    let p = Place::new();
    let (req, _steer) = request("Hi", &p.work(), Tools::none());
    let (tx, mut rx) = tokio::sync::mpsc::channel(32);
    let end = p.claude("replayed").turn(req, tx).await.unwrap();
    assert_eq!(end.text, "Mine.");
    assert_eq!(end.usage.context_window, Some(1234));
    assert_eq!(end.usage.input_tokens, 130);
    let mut events = vec![];
    while let Some(event) = rx.recv().await {
        events.push(event)
    }
    assert_eq!(events.iter().filter(|e| matches!(e, TurnEvent::ToolStarted { .. })).count(), 1);
    assert!(!json!(events).to_string().contains("other session"));
}

#[tokio::test]
async fn diagnostics_after_dispatch_and_unmatched_results_never_replay_work() {
    for role in ["late-missing", "other-session", "unmatched", "mixed", "conflicting"] {
        let p = Place::new();
        let (mut req, _steer) = request("Again", &p.work(), Tools::none());
        req.session = Some(format!("{SESSION}@chausar#0.0.0.0"));
        assert!(p.claude(role).turn(req, collect().0).await.is_err());
        assert!(!p.has("run1"), "{role}");
    }
}

#[tokio::test]
async fn malformed_versions_never_gain_permission_to_run_a_turn() {
    for version in ["2.1.bad", "bad.1.300", "2.0.0.0"] {
        let p = Place::new();
        p.put("version", version);
        let claude = p.claude("works");
        assert_eq!(claude.check().await.found, Found::Broken);
        let (req, _steer) = request("Never sent", &p.work(), Tools::none());
        assert_eq!(claude.turn(req, collect().0).await.unwrap_err().code, Code::NotAllowedNow);
        assert!(!p.has("run0"));
    }
}

#[tokio::test]
async fn a_first_turn_owns_its_session_until_the_program_has_saved_and_exited() {
    let p = Place::new();
    let claude = std::sync::Arc::new(p.claude("saving"));
    let (req, _steer) = request("First", &p.work(), Tools::none());
    let first = claude.clone();
    let task = tokio::spawn(async move { first.turn(req, collect().0).await });
    until("the program saving after EOF", 5, || p.has("saving")).await;
    let session = format!("{SESSION}@chausar#0.0.0.0");
    let (mut next, _steer) = request("Second", &p.work(), Tools::none());
    next.session = Some(session.clone());
    assert_eq!(claude.compact(&session).await.unwrap_err().code, Code::Conflict);
    assert_eq!(claude.forget(&session).await.unwrap_err().code, Code::Conflict);
    assert_eq!(claude.turn(next, collect().0).await.unwrap_err().code, Code::Conflict);
    assert!(!p.has("run1"));
    p.put("release", "");
    let end = task.await.unwrap().unwrap();
    assert!(p.has("saved"));
    let (mut next, _steer) = request("Second", &p.work(), Tools::none());
    next.session = end.session;
    claude.turn(next, collect().0).await.unwrap();
    assert!(p.log(1)["args"].as_array().unwrap().contains(&json!(SESSION)));
    assert!(!p.has("run2"));
}
