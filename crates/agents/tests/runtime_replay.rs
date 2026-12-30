//! The real turn opener and four program protocols. The executable speaks
//! only stdio and records just prompt text, never tool addresses or headers.
#![cfg(unix)]

mod common;
use chausar_kernel::{Clock, Home, MINUTE, testkit};
use chausar_providers::{
    ProviderHub,
    acp::{Acp, catalog::Program},
    backend::Backend,
    claude::Claude,
    codex::Codex,
    manage::{ProviderKind, Providers},
    process::Launch,
    testkit::Scripted,
};
use common::*;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, Write},
    os::unix::fs::PermissionsExt,
    path::Path,
    sync::Arc,
};

const ORIGINAL: &str = "Prepare a quote for twenty, draft only.";
const FIX: &str = "Correction. पंद्रह, only fifteen. Wait for approval.";
const NEXT: &str = "What quantity should the draft use?";
const LAST: &str = "Keep the draft here.";
const MODEL: &str = "fixture-model";

fn calls(dir: &Path) -> Vec<Value> {
    fs::read_to_string(dir.join("calls"))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}
fn log(dir: &Path, what: &str, id: &str, content: &Value) {
    let mut file = fs::OpenOptions::new().create(true).append(true).open(dir.join("calls")).unwrap();
    writeln!(file, "{}", json!([what, id, content])).unwrap();
}

fn fresh(dir: &Path) -> String {
    let id = uuid::Uuid::new_v4().to_string();
    log(dir, "new", &id, &Value::Null);
    id
}

fn reply(dir: &Path, session: &str, text: &Value) -> (String, u64) {
    if text.to_string().contains("This is a connection test.") {
        return ("ready".into(), 20);
    }
    log(dir, "prompt", session, text);
    let n = calls(dir).iter().filter(|c| c[0] == "prompt").count();
    match n {
        1 => (format!("Start of sample. {} End of sample.", "बुनाई cloth ".repeat(1300)), 8000),
        2 => ("Waiting for approval.".into(), 17_000),
        _ => ("Noted.".into(), 1000),
    }
}

#[test]
fn program() {
    let Some(root) = std::env::var_os("REPLAY_FIXTURE") else { return };
    println!();
    let dir = Path::new(&root);
    let kind = std::env::var("REPLAY_ADAPTER").unwrap();
    let mut session = String::new();
    for line in std::io::stdin().lock().lines() {
        let r: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let p = &r["params"];
        let ok = |result: Value| println!("{}", json!({"jsonrpc":"2.0","id":r["id"],"result":result}));
        let note = |method: &str, params: Value| {
            println!("{}", json!({"jsonrpc":"2.0","method":method,"params":params}))
        };
        if kind == "claude" {
            let id =
                std::env::var("REPLAY_RESUME").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| fresh(dir));
            let content = &r["message"]["content"];
            let command = content[0]["text"] == "/compact";
            let (answer, used) = if command {
                log(dir, "compact", &id, &json!(std::env::var("REPLAY_MODEL").unwrap()));
                if dir.join("hold").exists() {
                    std::thread::park();
                }
                // A successful result with no compaction confirmation.
                ("Unconfirmed.".into(), 0)
            } else {
                reply(dir, &id, content)
            };
            println!(
                "{}",
                json!({"type":"system","subtype":"init","session_id":id,"model":MODEL,
                "mcp_servers":[{"name":"chausar","status":"connected"}]})
            );
            for event in [
                json!({"type":"message_start","message":{"id":"msg","usage":{"input_tokens":used}}}),
                json!({"type":"message_stop"}),
            ] {
                println!("{}", json!({"type":"stream_event","session_id":id,"event":event}));
            }
            println!(
                "{}",
                json!({"type":"assistant","session_id":id,"message":{"id":"msg","role":"assistant","content":[{"type":"text","text":answer}]}})
            );
            println!(
                "{}",
                json!({"type":"result","subtype":"success","is_error":false,"session_id":id,"result":answer,
                 "user_message_uuid":r["uuid"],"user_message_uuids":[r["uuid"]],"stop_reason":"end_turn",
                 "modelUsage":{(MODEL):{"inputTokens":used,"contextWindow":20000}}})
            );
            break;
        }
        match r["method"].as_str().unwrap() {
            "initialize" if kind == "codex" => ok(json!({})),
            "initialized" => {}
            "config/read" => ok(json!({"config":{"cli_auth_credentials_store":"file"}})),
            "account/read" => ok(
                json!({"account":{"type":"chatgpt","email":"studio@example.test","planType":"plus"},"requiresOpenaiAuth":true}),
            ),
            "thread/start" | "thread/resume" => {
                session = p["threadId"].as_str().map(String::from).unwrap_or_else(|| fresh(dir));
                ok(
                    json!({"thread":{"id":session},"model":MODEL,"activePermissionProfile":{"id":p["config"]["default_permissions"]}}),
                );
            }
            "thread/inject_items" => {
                log(dir, "inject", &session, &p["items"]);
                ok(json!({}));
            }
            "turn/start" => {
                assert_eq!(p["threadId"], session);
                let (answer, used) = reply(dir, &session, &p["input"]);
                ok(json!({"turn":{"id":"work"}}));
                note(
                    "thread/tokenUsage/updated",
                    json!({"threadId":session,"turnId":"work","tokenUsage":{"modelContextWindow":20000,"last":{"totalTokens":used,"inputTokens":used}}}),
                );
                note(
                    "turn/completed",
                    json!({"threadId":session,"turn":{"id":"work","status":"completed","items":[{"type":"agentMessage","id":"msg","text":answer}]}}),
                );
            }
            "thread/unsubscribe" => ok(json!({"status":"unsubscribed"})),
            "initialize" => ok(json!({"protocolVersion":1,"agentInfo":{"name":kind},
                "agentCapabilities":{"sessionCapabilities":{"resume":{}},"mcpCapabilities":{"http":true}}})),
            "session/new" | "session/resume" => {
                session = p["sessionId"].as_str().map(String::from).unwrap_or_else(|| fresh(dir));
                ok(
                    json!({"sessionId":session,"models":{"currentModelId":MODEL,"availableModels":[{"modelId":MODEL,"name":"Fixture"}]}}),
                );
                // Even Pi listing a slash command must not make it an OpenCode extension.
                note(
                    "session/update",
                    json!({"sessionId":session,"update":{"sessionUpdate":"available_commands_update","availableCommands":[{"name":"compact"}]}}),
                );
            }
            "session/prompt" => {
                assert_eq!(p["sessionId"], session);
                let (answer, used) = reply(dir, &session, &p["prompt"]);
                for update in [
                    json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":answer}}),
                    json!({"sessionUpdate":"usage_update","used":used,"size":20000}),
                ] {
                    note("session/update", json!({"sessionId":session,"update":update}));
                }
                ok(json!({"stopReason":"end_turn"}));
            }
            other => panic!("unexpected request {other}"),
        }
    }
    std::process::exit(0);
}

async fn open(home: Home, clock: Clock, kind: &str) -> Desk {
    let brain = Scripted::echo();
    let world = Arc::new(World::default());
    fs::create_dir_all(home.root()).unwrap();
    let dir = home.root().canonicalize().unwrap();
    let path = dir.join("fixture.sh");
    fs::write(
        &path,
        r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo 2.1.999; exit 0; fi
while [ "$#" -gt 0 ]; do
    if [ "$1" = "--resume" ]; then export REPLAY_RESUME="$2"; fi
    if [ "$1" = "--model" ]; then export REPLAY_MODEL="$2"; fi
    shift
done
exec "$REPLAY_EXE" --exact program --nocapture --test-threads=1
"#,
    )
    .unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    let mut launch = Launch::new(path, &[]);
    launch.env.extend([
        ("REPLAY_EXE".into(), std::env::current_exe().unwrap().to_str().unwrap().into()),
        ("REPLAY_FIXTURE".into(), dir.to_str().unwrap().into()),
        ("REPLAY_ADAPTER".into(), kind.into()),
    ]);
    let place = dir.join("program");
    let runtime: Arc<dyn Backend> = match kind {
        "codex" => Arc::new(Codex::at(Some(launch), place)),
        "claude" => Arc::new(Claude::at(Some(launch), place)),
        _ => Arc::new(Acp::new(
            Program { elsewhere: true, ..Program::custom(kind, kind, kind, &[]) },
            Some(launch),
            place,
        )),
    };
    let k = if kind == "opencode" {
        // ACP can offer a model without reporting an account label.
        let providers = Providers::only(vec![(kind, kind, ProviderKind::Program, runtime)]);
        testkit::open(
            home.clone(),
            clock.clone(),
            vec![Box::new(providers), Box::new(Fixture(world.clone())), Box::new(chausar_agents::Agents)],
        )
    } else {
        let k = testkit::open(home.clone(), clock.clone(), modules(&brain, &world));
        k.ext::<ProviderHub>().unwrap().add(kind, kind, runtime);
        k
    };
    k.start().await.unwrap();
    Desk { k, home, clock, brain, world }
}

async fn restart(d: Desk, kind: &str) -> Desk {
    d.k.shutdown().await;
    drop(d.k);
    open(d.home, d.clock, kind).await
}

async fn ask(d: &Desk, chat: &str, text: &str) {
    let run = d.say(chat, text).await;
    let run = run["run_id"].as_str().unwrap();
    testkit::eventually("program answer", || {
        d.owner()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT state IN ('done','failed','stopped','waiting') FROM runs WHERE id=?",
                    [run],
                    |r| r.get(0),
                )?)
            })
            .unwrap()
    })
    .await;
    let result = d.run(run).await;
    assert_eq!(result["state"], "done", "{result}");
}

async fn check(kind: &str) {
    let d = open(testkit::temp_home(), Clock::manual(testkit::START), kind).await;
    if kind == "opencode" {
        testkit::eventually("program detected", || {
            d.owner()
                .read(|db| {
                    Ok(db.query_row(
                        "SELECT glanced_at IS NOT NULL FROM providers WHERE id='opencode'",
                        [],
                        |row| row.get(0),
                    )?)
                })
                .unwrap()
        })
        .await;
        let list = d.ok("providers.list", json!({})).await;
        let before = &list[0];
        d.ok(
            "providers.connect",
            json!({"id":kind, "agreed":true, "reviewed_access":before["before_connect"]}),
        )
        .await;
        let result = d.ok("providers.test", json!({"id":kind, "model":MODEL})).await;
        assert_eq!(result["ok"], true, "{result}");
        assert!(result["provider"]["account"].is_null());
        let listed = d.ok("providers.list", json!({})).await;
        d.ok("providers.allow_work", json!({"id":kind,"allowed":true,"reviewed":listed[0]["work_revision"]}))
            .await;
    }
    let chat = d.chat().await;
    d.ok("conversations.choose_ai", json!({"id":chat,"choice":{"provider_id":kind,"model":MODEL}})).await;
    ask(&d, &chat, ORIGINAL).await;
    ask(&d, &chat, FIX).await;
    let view = d.ok("conversations.context", json!({"id":chat})).await;
    assert_eq!(view["agents"][0]["percent"], 85, "{view}");
    let before = calls(d.home.root());
    let d = restart(d, kind).await;
    d.clock.advance(MINUTE);
    testkit::eventually("idle planning finished", || {
        d.owner()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM jobs WHERE kind='agents.prepare_replay' AND state='done')",
                    [],
                    |r| r.get(0),
                )?)
            })
            .unwrap()
    })
    .await;
    assert_eq!(calls(d.home.root()), before);
    assert!(
        d.owner()
            .read(|db| Ok(db.query_row(
                "SELECT usage->>'$.prepared_replay' IS NOT NULL FROM agent_sessions",
                [],
                |r| r.get::<_, bool>(0)
            )?))
            .unwrap(),
        "{kind}"
    );
    let d = restart(d, kind).await;
    ask(&d, &chat, NEXT).await;
    let d = restart(d, kind).await;
    ask(&d, &chat, LAST).await;
    let all = calls(d.home.root());
    let prompts = all.iter().filter(|c| c[0] == "prompt").collect::<Vec<_>>();
    assert_eq!(prompts.len(), 4);
    assert_eq!(prompts[0][1], prompts[1][1]);
    assert_ne!(prompts[1][1], prompts[2][1]);
    assert_eq!(prompts[2][1], prompts[3][1]);
    let replay = all
        .iter()
        .filter(|c| c[1] == prompts[2][1] && c != &prompts[3])
        .map(|c| c[2].to_string())
        .collect::<String>();
    assert!(replay.find(ORIGINAL).unwrap() < replay.find(FIX).unwrap());
    assert!(replay.find(FIX).unwrap() < replay.find(NEXT).unwrap());
    assert!(replay.contains("Middle of earlier reply omitted") && replay.contains("End of sample."));
    assert!(replay.contains("Waiting for approval.") && !replay.contains(&"बुनाई cloth ".repeat(100)));
    assert_eq!(replay.matches(FIX).count(), 1);
    assert!(!prompts[3].to_string().contains(FIX));
    assert_eq!(all.iter().filter(|c| c.to_string().contains(FIX)).count(), 2);
    assert!(!all.iter().any(|c| c.to_string().contains("/compact")));
    assert!(d.brain.seen().is_empty());
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claude_replay() {
    check("claude").await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn codex_replay() {
    check("codex").await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pi_replay() {
    check("pi-acp").await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn opencode_replay() {
    check("opencode").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn interrupted_or_unconfirmed_pressure_never_retries_or_reuses_the_affected_session() {
    for cancel in [true, false] {
        let d = open(testkit::temp_home(), Clock::manual(testkit::START), "claude").await;
        let chat = d.chat().await;
        d.ok("conversations.choose_ai", json!({"id":chat,"choice":{"provider_id":"claude","model":MODEL}}))
            .await;
        ask(&d, &chat, ORIGINAL).await;
        ask(&d, &chat, FIX).await;
        if cancel {
            fs::write(d.home.root().join("hold"), "").unwrap();
        }
        // No idle interval. Native shortening runs ahead of this request.
        let sent = d.say(&chat, NEXT).await;
        let run = sent["run_id"].as_str().unwrap();
        if cancel {
            testkit::eventually("compaction started", || {
                fs::read_to_string(d.home.root().join("calls")).unwrap().contains("\"compact\"")
            })
            .await;
            d.ok("runs.stop", json!({"id":run})).await;
            d.until(run, "stopped").await;
        } else {
            d.until(run, "failed").await;
        }
        let d = restart(d, "claude").await;
        let before = calls(d.home.root());
        assert_eq!(before.iter().filter(|c| c[0] == "prompt").count(), 2);
        assert_eq!(before.last().unwrap()[2], MODEL);
        assert!(
            !d.ok("conversations.context", json!({"id":chat})).await["agents"][0]["session"]
                .as_bool()
                .unwrap()
        );
        ask(&d, &chat, LAST).await;
        let all = calls(d.home.root());
        assert_eq!(all.iter().filter(|c| c[0] == "compact").count(), 1);
        let last = all.last().unwrap();
        assert_eq!(last[0], "prompt");
        assert_ne!(last[1], before.last().unwrap()[1]);
        assert!(last[2].to_string().contains(FIX));
        d.k.shutdown().await;
    }
}
