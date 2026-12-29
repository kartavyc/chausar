//! A connection to Codex's model that breaks in the middle of a turn, played by a local protocol
//! fixture: the work goes on at most once, in the same conversation, and only when nothing is in doubt.

mod support;

use chausar_kernel::{Code, Error, Result};
use chausar_providers::codex::{Codex, recovery};
use chausar_providers::runtime::*;
use chausar_providers::testkit::{Tools, request};
use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use support::*;

const PROMPT: &str = "Synthetic request about seven saplings";
const REASON: &str = "stream disconnected before completion: stream closed before response.completed";

fn drop_of(role: &str) -> Value {
    let (message, status) = match role {
        "limit_words" => ("stream disconnected before completion: connection rate limit reached", None),
        "unknown_words" => ("stream disconnected before completion: something else", None),
        "status" => (REASON, Some(429)),
        _ => (REASON, None),
    };
    let kind =
        if role == "other_kind" { "responseTooManyFailedAttempts" } else { "responseStreamDisconnected" };
    json!({ "message": message, "codexErrorInfo": { kind: { "httpStatusCode": status } } })
}

#[test]
fn fixture() {
    play(|role, io| {
        let log = std::env::var("FIXTURE_LOG").unwrap();
        let mut log = std::fs::OpenOptions::new().create(true).append(true).open(log).unwrap();
        let mut turns = 0;
        while let Some(m) = io.hear() {
            writeln!(log, "{m}").unwrap();
            let id = m["id"].clone();
            let ok = |io: &mut Line, v: Value| io.say(json!({ "id": id, "result": v }));
            match m["method"].as_str().unwrap_or("answer") {
                "initialized" | "answer" => {}
                "initialize" | "config/read" | "turn/interrupt" => ok(io, json!({})),
                "model/list" => ok(
                    io,
                    json!({ "data": [{ "id": "m", "model": "m", "isDefault": true,
                        "supportedReasoningEfforts": [{ "reasoningEffort": "low" }] }] }),
                ),
                "account/read" => {
                    let who = if role == "switched" && turns > 0 { "someone-else" } else { "asha" };
                    let plan = if role == "seat" { "business" } else { "plus" };
                    ok(
                        io,
                        json!({ "requiresOpenaiAuth": true, "account": {
                            "type": "chatgpt", "email": format!("{who}@example.com"), "planType": plan } }),
                    );
                }
                "thread/start" => ok(
                    io,
                    json!({ "thread": { "id": "t1" }, "model": "m", "activePermissionProfile": { "id": "chausar" } }),
                ),
                "thread/unsubscribe" => ok(io, json!({ "status": "unsubscribed" })),
                "turn/start" => {
                    turns += 1;
                    let turn = format!("u{turns}");
                    ok(io, json!({ "turn": { "id": turn, "status": "inProgress" } }));
                    if turns == 1 { first(role, io, &mut log) } else { second(role, io, &turn) }
                }
                other => panic!("unexpected request {other}"),
            }
        }
    });
}

fn note(io: &mut Line, turn: &str, method: &str, mut p: Value) {
    p["threadId"] = "t1".into();
    p["turnId"] = turn.into();
    io.say(json!({ "method": method, "params": p }));
}
fn done(io: &mut Line, turn: &str, item: Value) {
    note(io, turn, "item/completed", json!({ "item": item }));
}
fn used(io: &mut Line, turn: &str, n: u64) {
    let last = json!({ "totalTokens": n, "inputTokens": n, "cachedInputTokens": 0, "outputTokens": 1 });
    note(io, turn, "thread/tokenUsage/updated", json!({ "tokenUsage": { "last": last } }));
}
fn fail(io: &mut Line, turn: &str, error: Value) {
    note(io, turn, "turn/completed", json!({ "turn": { "id": turn, "status": "failed", "error": error } }));
}

/// Finished work and the start of an answer, then the connection breaks for good.
fn first(role: &str, io: &mut Line, log: &mut std::fs::File) {
    let turn = "u1";
    if role != "unrecorded" {
        done(io, turn, json!({ "type": "userMessage", "id": "asked", "content": [] }));
    }
    if role.starts_with("steer") {
        let check = io.hear().unwrap();
        writeln!(log, "{check}").unwrap();
        assert_eq!(check["method"], "account/read");
        assert_eq!(check["params"]["refreshToken"], false);
        let who = if role == "steer_changed" { "other" } else { "asha" };
        io.say(json!({"id":check["id"],"result":{"requiresOpenaiAuth":true,"account":{
            "type":"chatgpt","email":format!("{who}@example.com"),"planType":"plus"}}}));
        if role == "steer_changed" {
            return;
        }
        let m = io.hear().unwrap();
        writeln!(log, "{m}").unwrap();
        assert_eq!((&m["method"], &m["params"]["expectedTurnId"]), (&json!("turn/steer"), &json!("u1")));
        io.say(json!({ "id": m["id"], "result": { "turnId": turn } }));
        if role == "steered" {
            done(io, turn, json!({ "type": "userMessage", "id": "corrected", "content": [] }));
        }
    }
    if role == "consented" {
        io.say(json!({ "id": "tool", "method": "mcpServer/elicitation/request", "params": {
            "threadId": "t1", "turnId": turn, "serverName": "chausar",
            "_meta": { "codex_approval_kind": "mcp_tool_call" } } }));
        assert_eq!(io.hear().unwrap()["result"]["action"], "accept");
    }
    done(io, turn, json!({ "type": "agentMessage", "id": "m0", "phase": "commentary", "text": "Looking." }));
    let command = json!({ "type": "commandExecution", "id": "c1", "command": "ls", "status": "inProgress" });
    note(io, turn, "item/started", json!({ "item": command }));
    if role != "open_tool" {
        done(
            io,
            turn,
            json!({ "type": "commandExecution", "id": "c1", "command": "ls", "status": "completed", "exitCode": 0 }),
        );
    }
    if role == "unknown_work" {
        note(io, turn, "item/started", json!({ "item": { "type": "hologram", "id": "h" } }));
    }
    used(io, turn, 100);
    match role {
        "answered" | "maybe_answered" => {
            let phase = if role == "answered" { json!("final_answer") } else { Value::Null };
            done(io, turn, json!({ "type": "agentMessage", "id": "m1", "phase": phase, "text": "Seven." }));
        }
        _ => {
            // Codex tries again by itself first, and its model starts the message over each time.
            note(io, turn, "item/agentMessage/delta", json!({ "itemId": "m1", "delta": "There are" }));
            note(io, turn, "error", json!({ "willRetry": true, "error": drop_of("") }));
            note(io, turn, "item/agentMessage/delta", json!({ "itemId": "m2", "delta": "There are sev" }));
        }
    }
    fail(io, turn, drop_of(role));
}

fn second(role: &str, io: &mut Line, turn: &str) {
    if role == "dies" {
        std::process::exit(3);
    }
    // Late news of the turn that ended.
    note(io, "u1", "item/agentMessage/delta", json!({ "itemId": "m2", "delta": "stale" }));
    done(io, turn, json!({ "type": "userMessage", "id": "note", "content": [] }));
    used(io, turn, 50);
    if role == "again" {
        return fail(io, turn, drop_of(""));
    }
    note(io, turn, "item/agentMessage/delta", json!({ "itemId": "m3", "delta": "There are seven." }));
    done(
        io,
        turn,
        json!({ "type": "agentMessage", "id": "m3", "phase": "final_answer", "text": "There are seven." }),
    );
    note(io, turn, "turn/completed", json!({ "turn": { "id": turn, "status": "completed" } }));
}

fn codex(role: &str, dir: &Path) -> Codex {
    let mut launch = program(role);
    launch.env.push(("FIXTURE_LOG".into(), dir.join("log").display().to_string()));
    Codex::new(Some(launch))
}
/// What the program was asked, by method.
fn asked(dir: &Path, method: &str) -> Vec<Value> {
    let all = std::fs::read_to_string(dir.join("log")).unwrap();
    let all = all.lines().map(|l| serde_json::from_str::<Value>(l).unwrap());
    all.filter(|m| m["method"] == method).map(|m| m["params"].clone()).collect()
}
struct Played {
    end: Result<Ended>,
    events: Vec<TurnEvent>,
    starts: Vec<Value>,
}
async fn run(role: &str) -> Played {
    let dir = tempfile::tempdir().unwrap();
    let (mut req, _steer) = request(PROMPT, dir.path(), Tools::none());
    if role == "consented" {
        req.mcp = Some(McpAddress { url: "http://127.0.0.1:1/mcp".into(), token: token() });
    }
    let (tx, seen) = collect();
    let end = codex(role, dir.path()).turn(req, tx).await;
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let events = seen.lock().unwrap().clone();
    assert_eq!(asked(dir.path(), "thread/start").len(), 1, "never another conversation");
    assert!(asked(dir.path(), "thread/inject_items").is_empty());
    Played { end, events, starts: asked(dir.path(), "turn/start") }
}

#[tokio::test]
async fn a_dropped_stream_goes_on_once_without_repeating_the_request_the_text_or_the_tools() {
    let p = run("drop").await;
    let end = p.end.unwrap();
    assert_eq!(end.text, "There are seven.");
    assert_eq!((end.usage.input_tokens, end.usage.output_tokens), (150, 2), "both parts are counted");
    assert!(end.session.unwrap().starts_with("t1@chausar#"));

    let [first, next] = p.starts.as_slice() else { panic!("{:?}", p.starts) };
    assert!(first["input"].to_string().contains(PROMPT));
    assert!(!next.to_string().contains(PROMPT), "the request is not sent again");
    assert!(next["input"][0]["text"].as_str().unwrap().starts_with("[From Chausar]"));
    assert_eq!((&next["threadId"], &next["effort"]), (&json!("t1"), &first["effort"]));

    let texts: Vec<_> = p
        .events
        .iter()
        .filter_map(|e| match e {
            TurnEvent::Text { item, text, last } => Some((item.as_str(), text.as_str(), *last)),
            _ => None,
        })
        .collect();
    // The whole answer takes the place of the part that was already on the screen.
    assert_eq!(texts, [("m0", "Looking.", false), ("m1", "There are seven.", true)]);
    assert_eq!(streamed(&p.events), "There are");
    let count = |f: fn(&TurnEvent) -> bool| p.events.iter().filter(|e| f(e)).count();
    assert_eq!(count(|e| matches!(e, TurnEvent::ToolStarted { .. })), 1);
    assert_eq!(count(|e| matches!(e, TurnEvent::ToolEnded { .. })), 1);
    assert_eq!(count(|e| matches!(e, TurnEvent::CodexAccepted(_))), 1, "the receipt of the request stays");
}

#[tokio::test]
async fn a_second_break_ends_it_and_leaves_no_automatic_retry() {
    for role in ["again", "dies"] {
        let p = run(role).await;
        let e = p.end.unwrap_err();
        assert_eq!(e.code, Code::Uncertain, "{role}");
        assert_eq!(recovery::lost(&e), role == "dies", "{role}");
        assert_eq!(p.starts.len(), 2, "{role}");
    }
}

#[tokio::test]
async fn anything_in_doubt_is_not_continued() {
    for role in [
        "open_tool",
        "unknown_work",
        "consented",
        "unrecorded",
        "answered",
        "maybe_answered",
        "limit_words",
        "unknown_words",
        "status",
        "other_kind",
        "seat",
    ] {
        let p = run(role).await;
        let e = p.end.unwrap_err();
        let expected = if role == "status" { Code::RateLimited } else { Code::Unavailable };
        assert_eq!((e.code, p.starts.len()), (expected, 1), "{role}");
    }
}

#[tokio::test]
async fn a_used_up_budget_or_withdrawn_permission_stops_the_continuation() {
    for budget in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let (mut req, _steer) = request(PROMPT, dir.path(), Tools::none());
        let allowed = Arc::new(AtomicBool::new(true));
        let now = allowed.clone();
        req.prompt_guard = Some(Arc::new(move || {
            if now.load(Ordering::SeqCst) {
                Ok(())
            } else {
                Err(Error::new(Code::NotAllowedNow, "Synthetic permission withdrawn."))
            }
        }));
        // Like the harness, which looks at the limits when it reads what was used.
        let (tx, mut rx) = tokio::sync::mpsc::channel(64);
        let cancel = req.cancel.clone();
        tokio::spawn(async move {
            while let Some(e) = rx.recv().await {
                if matches!(e, TurnEvent::Usage(_)) {
                    if budget { cancel.cancel() } else { allowed.store(false, Ordering::SeqCst) }
                }
            }
        });
        let e = codex("drop", dir.path()).turn(req, tx).await.unwrap_err();
        assert_eq!(e.code, if budget { Code::Cancelled } else { Code::NotAllowedNow });
        assert_eq!(asked(dir.path(), "turn/start").len(), 1);
    }
}

#[tokio::test]
async fn a_correction_keeps_its_receipt_and_must_be_in_the_conversation() {
    for (role, starts) in [("steered", 2), ("steer_unseen", 1)] {
        let dir = tempfile::tempdir().unwrap();
        let (req, steer) = request(PROMPT, dir.path(), Tools::none());
        steer.send(vec![Input::Text { text: "Count the oaks too".into() }]).await.unwrap();
        let mut receipts = None;
        let end = codex(role, dir.path()).turn_tracked(req, collect().0, &mut receipts).await;
        assert_eq!(end.is_ok(), role == "steered", "{role}");
        assert!(end.is_err() || end.unwrap().leftover.is_empty());
        assert!(receipts.unwrap().confirmed(0), "{role}");
        assert_eq!(asked(dir.path(), "turn/steer").len(), 1, "{role}");
        assert_eq!(asked(dir.path(), "turn/start").len(), starts, "{role}");
    }
}

#[tokio::test]
async fn changed_login_neither_continues_nor_retries_on_a_backup() {
    let p = run("switched").await;
    let error = p.end.unwrap_err();
    assert_eq!(error.code, Code::Conflict);
    assert!(!chausar_providers::ProviderHub::worth_falling_back(&error));
    assert!(!recovery::lost(&error) && !recovery::reopen_timeout(&error));
    assert_eq!(p.starts.len(), 1);
}

#[tokio::test]
async fn a_changed_login_keeps_the_correction_pending_and_interrupts_the_turn() {
    let dir = tempfile::tempdir().unwrap();
    let (req, steer) = request(PROMPT, dir.path(), Tools::none());
    steer.send(vec![Input::Text { text: "Private correction".into() }]).await.unwrap();
    let mut receipts = None;
    let runtime = codex("steer_changed", dir.path());
    let error = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        runtime.turn_tracked(req, collect().0, &mut receipts),
    )
    .await
    .unwrap()
    .unwrap_err();
    assert_eq!(error.code, Code::Conflict);
    assert_eq!(error.data.unwrap()["reason"], "account_changed");
    assert!(!receipts.unwrap().confirmed(0));
    until("unsubscribe", 5, || {
        std::fs::read_to_string(dir.path().join("log")).unwrap().lines().any(|line| {
            serde_json::from_str::<Value>(line).is_ok_and(|m| m["method"] == "thread/unsubscribe")
        })
    })
    .await;
    assert_eq!(asked(dir.path(), "turn/start").len(), 1);
    assert_eq!(asked(dir.path(), "turn/interrupt").len(), 1);
    assert!(asked(dir.path(), "turn/steer").is_empty());
    assert!(!std::fs::read_to_string(dir.path().join("log")).unwrap().contains("Private correction"));
}
