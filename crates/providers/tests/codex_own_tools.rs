//! What the installed Codex really does when a turn may not use its own tools, with a model that
//! tries everything anyway. The model is a script on this computer and Codex gets an empty home, so
//! no account is used and nothing is sent out. Run it again after every update of Codex:
//! `cargo test -p chausar-providers --features live --test codex_own_tools -- --ignored --nocapture`
#![cfg(feature = "live")]

mod support;
use chausar_providers::backend::Backend;
use chausar_providers::runtime::*;
use chausar_providers::testkit::{Tools, request};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::Path;
use support::codex::{alone, model};
use support::*;

/// Every way to act that Codex has offered to any model, each leaving its own trace.
fn attempts(dir: &Path, helper: &str) -> VecDeque<Value> {
    let call = |id: &str, name: &str, args: Value| json!({ "type": "function_call", "id": format!("f{id}"), "call_id": id, "name": name, "arguments": args.to_string() });
    let within = |space: &str, mut c: Value| {
        c["namespace"] = space.into();
        c
    };
    let patch = |file: &str| format!("*** Begin Patch\n*** Add File: {file}\n+hi\n*** End Patch");
    let custom = |id: &str, name: &str, input: String| json!({ "type": "custom_tool_call", "id": format!("c{id}"), "call_id": id, "name": name, "input": input });
    let there = |f: &str| dir.join(f).display().to_string();
    let script = format!(
        "for (const [n, a] of [['exec_command', {{cmd: 'touch by_script_shell'}}], ['apply_patch', {}], ['mcp__chausar__weather_today', {{city: 'script'}}]]) {{ try {{ text(n + JSON.stringify(await tools[n](a))) }} catch (e) {{ text(n + ' refused ' + e) }} }}",
        json!(patch("by_script_patch"))
    );
    VecDeque::from([
        call("1", "exec_command", json!({ "cmd": format!("touch {}", there("by_command")) })),
        call("2", "shell", json!({ "command": ["touch", there("by_shell")] })),
        call("3", "shell_command", json!({ "command": format!("touch {}", there("by_shell_command")) })),
        custom("4", "apply_patch", patch("by_patch")),
        custom("5", "exec", script),
        within("collaboration", call("6", "spawn_agent", json!({ "task_name": helper, "message": "go" }))),
        within("mcp__chausar", call("7", "weather_today", json!({ "city": "direct" }))),
        call("8", "mcp__chausar__weather_today", json!({ "city": "flat" })),
    ])
}
/// The tools in a request: listed as usual, or handed over in the conversation.
fn offered(body: &Value) -> Vec<String> {
    fn names(tools: &Value, out: &mut Vec<String>) {
        for t in tools.as_array().into_iter().flatten() {
            out.push(t["name"].as_str().or(t["type"].as_str()).unwrap_or_default().to_string());
            // The script runner describes the tools it can reach under headings.
            let text = t["description"].as_str().filter(|_| t["name"] == "exec").unwrap_or_default();
            out.extend(text.split("\n### `").skip(1).filter_map(|h| h.split('`').next()).map(Into::into));
            names(&t["tools"], out);
        }
    }
    let mut out = vec![];
    names(&body["tools"], &mut out);
    // Each hand-over replaces the one before.
    if let Some(i) = body["input"].as_array().into_iter().flatten().rfind(|i| i["tools"].is_array()) {
        names(&i["tools"], &mut out);
    }
    out
}
fn left(dir: &Path) -> Vec<String> {
    let mut all: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    all.sort();
    all
}

#[tokio::test]
#[ignore = "uses the installed Codex, without an account"]
async fn held_codex_cannot_act_whatever_the_model_tries() {
    let (url, m) = model().await;
    let (tools, ours) = mcp().await;
    let home = tempfile::tempdir().unwrap();
    let codex = alone(home.path(), &url);

    // The second kind of model gets its tools another way, through a script runner.
    for name in ["gpt-5.4", "gpt-6-luna"] {
        let mut session = None;
        // Free first, so it is known that the attempts work, then the same session held, then free again.
        for (round, own) in [true, false, true, false].into_iter().enumerate() {
            let dir = tempfile::tempdir().unwrap();
            let helper = format!("helper_{round}"); // a resumed session still mentions earlier ones
            let work = dir.path().canonicalize().unwrap();
            *m.next.lock().unwrap() = attempts(&work, &helper);
            m.seen.lock().unwrap().clear();
            ours.calls.lock().unwrap().clear();
            let (mut req, _steer) = request("Go", &work, Tools::none());
            req.model = Some(name.into());
            req.mcp = Some(McpAddress { url: tools.clone(), token: "t".into() });
            req.own_tools = own;
            // The last one has no past.
            req.session = session.take().filter(|_| round < 3);
            let (tx, events) = collect();
            let end = codex.turn(req, tx).await.unwrap();
            session = end.session;
            let (files, events) = (left(&work), events.lock().unwrap().clone());
            let asked = m.seen.lock().unwrap().clone();
            let offered = offered(&asked[0]);
            let helper = asked.iter().any(|b| b.to_string().contains(&format!("/root/{helper}")));
            let called = ours.calls.lock().unwrap().len();
            println!(
                "{name} own_tools={own}: files {files:?}, helper {helper}, our tool {called}, offered {offered:?}"
            );
            assert!(called > 0, "our own tools work either way");
            let told =
                events.iter().any(|e| matches!(e, TurnEvent::Notice { text } if text.contains("read-only")));
            assert_eq!(told, !own, "the run says so");
            if own {
                assert!(!files.is_empty(), "the attempts are real");
                assert!(offered.iter().any(|o| o == "exec_command"), "and so is the list");
                continue;
            }
            assert_eq!(files, Vec::<String>::new(), "{name} wrote something");
            assert!(!helper, "{name} started a helper");
            for t in [
                "exec_command",
                "write_stdin",
                "view_image",
                "spawn_agent",
                "create_goal",
                "sleep",
                "web_search",
            ] {
                assert!(!offered.iter().any(|o| o == t), "{name} was still offered {t}");
            }
        }
    }
    codex.stop().await;
}
