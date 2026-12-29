//! Codex behaviour that does not need an account: a program that speaks the app-server protocol as
//! recorded from 0.178.0-alpha.5, including things a future version might add.

mod support;
use chausar_kernel::Code;
use chausar_providers::backend::{Backend, Found, SignIn, SignInWay};
use chausar_providers::codex::Codex;
use chausar_providers::runtime::*;
use chausar_providers::testkit::{Tools, request};
use serde_json::{Value, json};
use support::*;

#[test]
fn fixture() {
    play(|role, io| {
        let signed_out = role == "signed_out";
        let login = json!({ "account": { "type": "chatgpt", "email": "asha@example.com", "planType": "plus" }, "requiresOpenaiAuth": true });
        let correction = |io: &mut Line| {
            let read = io.hear().unwrap();
            assert_eq!(read["method"], "account/read");
            assert_eq!(read["params"]["refreshToken"], false);
            io.say(json!({"id":read["id"], "result":login}));
            io.hear().unwrap()
        };
        // Each start written down, for tests of how long it lives.
        if let Ok(log) = std::env::var("FIXTURE_STARTS") {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(log).unwrap();
            writeln!(f, "{}", std::process::id()).unwrap();
        }
        while let Some(m) = io.hear() {
            let (id, p) = (m["id"].clone(), &m["params"]);
            let ok = |io: &mut Line, v: Value| io.say(json!({ "id": id, "result": v }));
            match m["method"].as_str().unwrap_or("answer") {
                // Says where its folder is, in place of its version.
                "initialize" if role == "folders" => {
                    let home = std::env::var("CODEX_HOME").unwrap_or_default();
                    ok(io, json!({ "userAgent": format!("chausar/{home} (Mac OS)") }))
                }
                "initialize" => ok(io, json!({ "userAgent": "chausar/9.9.9 (Mac OS)", "somethingNew": true })),
                // A conversation from the owner's own folder is never looked for here.
                "thread/resume" if role == "fresh_only" => std::process::exit(9),
                "thread/resume" if role == "wrong_thread" => {
                    ok(io, json!({"thread":{"id":"other"},"activePermissionProfile":{"id":"chausar-read-only"}}))
                }
                "thread/resume" => {
                    assert_eq!(p["config"]["project_doc_max_bytes"], 0, "workspace drafts are not loaded on resume");
                    ok(io, json!({ "thread": { "id": "t1" }, "model": "m1", "activePermissionProfile": { "id": "chausar" } }));
                }
                "thread/delete" if role == "archive_only" => {
                    io.say(json!({"id": id, "error": {"code": -32601, "message": "Method not found"}}));
                }
                "thread/archive" if role == "archive_only" => {
                    assert_eq!(p["threadId"], "fixture-thread");
                    ok(io, json!({}));
                }
                "thread/delete" => ok(io, json!({})),
                "thread/inject_items" => {
                    assert!(p["items"].to_string().contains("We open at 7."), "told our messages");
                    ok(io, json!({}))
                }
                "config/read" => ok(io, json!({ "config": { "mcp_servers": { "theirs": {} } } })),
                "account/read" if signed_out => ok(io, json!({ "account": null, "requiresOpenaiAuth": true })),
                "account/read" => ok(io, login.clone()),
                "account/rateLimits/read" => {
                    let full = json!({"usedPercent":100,"windowDurationMins":300,"resetsAt":1_800_000_000});
                    let credits = json!({"hasCredits":true, "unlimited":false, "balance":"private-amount"});
                    let result = match role {
                        "credits" => json!({"rateLimitsByLimitId":{
                            "codex":{"primary":full,"credits":credits},
                            "model":{"limitName":"Separate","primary":full,"credits":credits}
                        }}),
                        "unlimited" => json!({"rateLimits":{"primary":full,"credits":{"unlimited":true}}}),
                        "empty" => json!({"rateLimits":{"primary":full,"credits":{"hasCredits":false,"unlimited":false}}}),
                        _ => json!({"rateLimits":{"primary":full,"secondary":null}}),
                    };
                    ok(io, result);
                }
                "account/login/start" => {
                    ok(io, json!({ "type": "chatgptDeviceCode", "loginId": "l1", "verificationUrl": "https://example.com/device", "userCode": "ABCD" }));
                    io.say(json!({ "method": "account/login/completed", "params": { "loginId": "l1", "success": true } }));
                }
                "model/list" if role == "paged" && p["cursor"].is_null() => {
                    ok(io, json!({"data":[{"id":"hidden","hidden":true},{"id":""},{"id":"other","model":"other"}],"nextCursor":"second"}))
                }
                "model/list" if role == "paged" => {
                    assert_eq!(p["cursor"],"second");
                    ok(io,json!({"data":[{"id":"other"},{"model":"m1","contextWindow":12345,"maxOutputTokens":678,
                    "supportedReasoningEfforts":[{"reasoningEffort":"low"}]}]}))
                }
                "model/list" if role == "cycle" => ok(io,json!({"data":[{"id":"partial"}],"nextCursor":"first"})),
                "model/list" => ok(io, json!({ "data": [{ "id": "m1", "model": "m1", "displayName": "M1", "isDefault": true, "hidden": false,
                    "supportedReasoningEfforts": [{ "reasoningEffort": "low" }, { "reasoningEffort": "galactic" }], "inputModalities": ["text"] }], "nextCursor": null })),
                "thread/start" => {
                    assert_eq!(p["config"]["mcp_servers"]["theirs"]["enabled"], false);
                    assert_eq!(p["approvalPolicy"], "never");
                    let (f, held) = (&p["config"]["features"], role == "held");
                    for own in ["shell_tool", "unified_exec", "view_image", "goals", "image_generation"] {
                        assert_eq!(f[own] == false, held, "{own}");
                    }
                    assert_eq!(p["config"]["agents"]["enabled"], false);
                    assert_eq!(p["config"]["project_doc_max_bytes"], 0, "workspace drafts are not loaded at start");
                    // Its rules, and no older kind of sandbox that would take their place.
                    assert!(p["sandbox"].is_null());
                    let profile = if held { "chausar-read-only" } else { "chausar" };
                    assert_eq!(p["config"]["default_permissions"], profile);
                    let rules = &p["config"]["permissions"][profile];
                    assert_eq!(rules["filesystem"][p["cwd"].as_str().unwrap()], if held { "read" } else { "write" });
                    assert_eq!(rules["filesystem"]["/a/chausar/home"], "deny");
                    // Finding 28: a closed home is never opened again through an extra folder.
                    for (path, how) in rules["filesystem"].as_object().unwrap() {
                        let work = path.starts_with(p["cwd"].as_str().unwrap());
                        assert!(work || !path.contains("closed-home") || how == "deny", "{path} is {how}");
                    }
                    if role == "extras" {
                        assert_eq!(p["cwd"], std::env::var("FIXTURE_WORK").unwrap());
                        let open = rules["filesystem"].as_object().unwrap().keys().filter(|k| k.ends_with("/mine")).count();
                        assert_eq!(open, 1, "a folder of the owner's own stays open");
                    }
                    assert_eq!(rules["network"]["enabled"], false);
                    assert_eq!(p["config"]["shell_environment_policy"]["inherit"], "core");
                    if held {
                        assert_eq!(p["config"]["web_search"], "disabled");
                    }
                    let took = if role == "old" { "" } else { profile };
                    ok(io, json!({ "thread": { "id": "t1" }, "model": "m1", "activePermissionProfile": { "id": took } }));
                }
                "turn/start" => {
                    let note = |io: &mut Line, method: &str, mut p: Value| {
                        p["threadId"] = "t1".into();
                        if p.get("turnId").is_none() { p["turnId"] = "u1".into(); }
                        io.say(json!({ "method": method, "params": p }));
                    };
                    assert!(role != "old" && p["sandboxPolicy"].is_null());
                    assert_eq!(p["effort"], "low");
                    ok(io, json!({ "turn": { "id": "u1", "status": "inProgress" } }));
                    if matches!(role, "mcp" | "held") {
                        for (thread, turn, server, expected) in [
                            ("t1", "u1", "chausar", if role == "mcp" { "accept" } else { "decline" }),
                            ("t1", "u0", "chausar", "decline"),
                            ("t1", "u1", "another", "decline"),
                            ("other", "u1", "chausar", "decline"),
                        ] {
                            io.say(json!({"id":"tool","method":"mcpServer/elicitation/request","params":{
                                "threadId":thread,"turnId":turn,"serverName":server,
                                "_meta":{"codex_approval_kind":"mcp_tool_call"}
                            }}));
                            assert_eq!(io.hear().unwrap()["result"]["action"], expected);
                        }
                    }
                    if role == "interrupt" {
                        let steer = correction(io);
                        assert_eq!(steer["method"], "turn/steer");
                        std::fs::write(std::env::var_os("STEER_SEEN").unwrap(), "").unwrap();
                        let stop = io.hear().unwrap();
                        assert_eq!(stop["method"], "turn/interrupt");
                        assert_eq!(stop["params"]["turnId"], "u1");
                        // No response to either RPC. The turn has already ended.
                        note(io, "turn/completed", json!({"turn":{"id":"u1","status":"completed",
                            "items":[{"id":"late","type":"agentMessage","phase":"final_answer","text":"Too late"}]}}));
                        continue;
                    }
                    if role == "duplicates" {
                        for n in 0..3 {
                            let request = correction(io);
                            assert_eq!(request["method"], "turn/steer");
                            assert_eq!(request["params"], json!({
                                "threadId": "t1", "expectedTurnId": "u1",
                                "input": [{"type":"text", "text":"Blue", "text_elements":[]}]
                            }));
                            let id = &request["id"];
                            if n == 1 {
                                io.say(json!({"id": id, "result": {"turnId": "u1"}}));
                            } else {
                                io.say(json!({"id": id, "error": {"code": -32000, "message": "Too late"}}));
                            }
                        }
                        note(io, "turn/completed", json!({ "turn": { "id": "u1", "status": "completed", "error": null } }));
                        continue;
                    }
                    if role == "dies" {
                        eprintln!("something broke, token sk-proj-abcdefghijklmnopqrstuvwxyz");
                        std::process::exit(3);
                    }
                    if role == "limit" {
                        note(io, "turn/completed", json!({ "turn": { "id": "u1", "status": "failed", "error": { "message": "limit", "codexErrorInfo": "usageLimitExceeded" } } }));
                        continue;
                    }
                    // Old news, unknown news and unknown items must not disturb the turn.
                    note(io, "item/agentMessage/delta", json!({ "turnId": "u0", "itemId": "old", "delta": "stale" }));
                    note(io, "future/notification", json!({ "x": 1 }));
                    note(io, "item/started", json!({ "item": { "type": "hologram", "id": "h" } }));
                    // It asks to run something outside the sandbox and waits for the answer.
                    io.say(json!({ "id": "ask-1", "method": "item/commandExecution/requestApproval", "params": { "threadId": "t1" } }));
                    let a = io.hear().unwrap();
                    assert_eq!((&a["id"], &a["result"]["decision"]), (&json!("ask-1"), &json!("decline")));
                    // A plausible target does not prove that accepting stays in the sandbox.
                    for (method, params) in [
                        ("item/commandExecution/requestApproval", json!({"threadId":"t1","turnId":"u1",
                            "itemId":"cmd","command":"fictional-report","cwd":"/","availableDecisions":["accept","decline"]})),
                        ("item/fileChange/requestApproval", json!({"threadId":"t1","turnId":"u1",
                            "itemId":"edit","grantRoot":"/"})),
                        ("item/fileChange/requestApproval", json!({"threadId":"t1","turnId":"u0","itemId":"old"})),
                    ] {
                        io.say(json!({"id":"native","method":method,"params":params}));
                        assert_eq!(io.hear().unwrap()["result"], json!({"decision":"decline"}));
                    }
                    io.say(json!({ "id": "ask-2", "method": "future/question", "params": {} }));
                    assert_eq!(io.hear().unwrap()["error"]["code"], -32601);
                    // Two messages without a phase: only the second is the answer.
                    for (i, t) in [("a", "Looking."), ("b", "Done.")] {
                        note(io, "item/agentMessage/delta", json!({ "itemId": i, "delta": t }));
                        note(io, "item/completed", json!({ "item": { "type": "agentMessage", "id": i, "text": t, "phase": null } }));
                        if i == "a" {
                            note(io, "item/started", json!({ "item": { "type": "commandExecution", "id": "c", "command": "ls", "cwd": "/", "status": "inProgress" } }));
                            note(io, "item/completed", json!({ "item": { "type": "commandExecution", "id": "c", "command": "ls", "status": "completed", "exitCode": 1, "aggregatedOutput": "nope" } }));
                        }
                    }
                    for n in [100, 50] {
                        note(io, "thread/tokenUsage/updated", json!({ "tokenUsage": { "last": { "totalTokens": n, "inputTokens": n, "cachedInputTokens": 10, "outputTokens": 1 }, "modelContextWindow": 1000 } }));
                    }
                    note(io, "turn/completed", json!({ "turn": { "id": "u1", "status": "completed", "error": null } }));
                }
                "initialized" | "answer" => {}
                "thread/unsubscribe" => ok(io, json!({ "status": "unsubscribed" })),
                other => io.say(json!({ "id": id, "error": { "code": -32600, "message": format!("unknown variant `{other}`") } })),
            }
        }
    });
}

async fn run(role: &str) -> (chausar_kernel::Result<Ended>, Vec<TurnEvent>, Codex) {
    chausar_providers::jail::close("/a/chausar/home".as_ref());
    let c = Codex::new(Some(program(role)));
    let dir = tempfile::tempdir().unwrap();
    let (mut req, _steer) = request("Go", dir.path(), Tools::none());
    if role == "held" {
        (req.own_tools, req.network) = (false, true);
    }
    if role == "mcp" {
        req.mcp = Some(McpAddress { url: "http://127.0.0.1:1/mcp".into(), token: token() });
    }
    let (tx, seen) = collect();
    let end = c.turn(req, tx).await;
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let events = seen.lock().unwrap().clone();
    (end, events, c)
}

#[tokio::test]
async fn only_the_live_turn_with_our_mcp_address_can_consent_to_a_tool_call() {
    run("mcp").await.0.unwrap();
    run("held").await.0.unwrap();
}

#[tokio::test]
async fn repeated_corrections_keep_their_individual_receipts() {
    chausar_providers::jail::close("/a/chausar/home".as_ref());
    let codex = Codex::new(Some(program("duplicates")));
    let dir = tempfile::tempdir().unwrap();
    let (req, steer) = request("Go", dir.path(), Tools::none());
    for _ in 0..3 {
        steer.send(vec![Input::Text { text: "Blue".into() }]).await.unwrap();
    }
    let mut receipts = None;
    let end = codex.turn_tracked(req, collect().0, &mut receipts).await.unwrap();
    let receipts = receipts.unwrap();
    assert_eq!(end.leftover.len(), 2);
    assert_eq!([0, 1, 2].map(|i| receipts.confirmed(i)), [false, true, false]);
}

#[tokio::test]
async fn unknown_things_are_ignored_and_the_last_message_is_the_answer() {
    let (end, events, _c) = run("normal").await;
    let end = end.unwrap();
    assert_eq!(end.text, "Done.");
    let texts: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            TurnEvent::Text { text, last, .. } => Some((text.as_str(), *last)),
            _ => None,
        })
        .collect();
    assert_eq!(texts, [("Looking.", false), ("Done.", true)]);
    assert_eq!(streamed(&events), "Looking.Done.");
    assert!(
        events
            .iter()
            .any(|e| matches!(e, TurnEvent::ToolEnded { ok: false, output, .. } if output["exit_code"] == 1))
    );
    assert_eq!(
        (end.usage.input_tokens, end.usage.cached_tokens, end.usage.context_tokens),
        (150, 20, Some(50))
    );
}

/// `codex_own_tools.rs` shows what these settings do to the real program.
#[tokio::test]
async fn without_its_own_tools_it_is_read_only_and_offline_and_says_so() {
    let (end, events, _c) = run("held").await;
    assert_eq!(end.unwrap().text, "Done.", "what it was sent is checked in the fixture");
    let told = |e: &TurnEvent| matches!(e, TurnEvent::Notice { text } if text.contains("kept read-only"));
    assert_eq!(events.iter().filter(|e| told(e)).count(), 1);
    let (_, events, _c) = run("normal").await;
    assert!(!events.iter().any(told));
}

/// `codex_reach.rs` shows that the real program keeps to them.
#[tokio::test]
async fn one_that_does_not_take_the_rules_gets_no_work() {
    let e = run("old").await.0.unwrap_err();
    assert_eq!((e.code, e.data.unwrap()["need"].as_str()), (Code::NotAllowedNow, Some("update")));
}

#[tokio::test]
async fn a_read_only_resume_rejects_a_stale_writable_profile_or_another_thread() {
    let dir = tempfile::tempdir().unwrap();
    for (role, code) in [("stale", Code::NotAllowedNow), ("wrong_thread", Code::Cancelled)] {
        let c = Codex::new(Some(program(role)));
        let (mut req, _steer) = request("Review", dir.path(), Tools::none());
        req.own_tools = false;
        req.session = Some("t1@chausar#previous".into());
        assert_eq!(c.turn(req, collect().0).await.unwrap_err().code, code);
    }
}

#[tokio::test]
async fn death_is_a_clear_error_and_the_next_turn_starts_codex_again() {
    let (end, _, c) = run("dies").await;
    let e = end.unwrap_err();
    assert_eq!(e.code, Code::Unavailable);
    assert_eq!(e.data.unwrap()["reason"], "lost");
    let detail = e.detail.unwrap();
    assert!(detail.contains("something broke") && !detail.contains("sk-proj"), "{detail}");
    assert!(c.models().await.is_ok(), "a new process answers");
}

#[tokio::test]
async fn codex_can_still_answer_on_a_full_plan_without_disclosing_a_balance() {
    chausar_providers::jail::close("/a/chausar/home".as_ref());
    for (role, expected) in [("credits", true), ("unlimited", true), ("empty", false)] {
        let c = Codex::new(Some(program(role)));
        let h = c.check().await;
        assert_eq!(h.found, Found::Proven);
        let account = h.limits.iter().find(|l| l.name == "5 hours").unwrap();
        assert_eq!(account.credits_available, Some(expected));
        assert!(!serde_json::to_string(&h.limits).unwrap().contains("private-amount"));
        if role == "credits" {
            let model = h.limits.iter().find(|l| l.name.starts_with("Separate")).unwrap();
            assert_eq!(model.credits_available, None);
            let dir = tempfile::tempdir().unwrap();
            let (req, _steer) = request("Go", dir.path(), Tools::none());
            let (tx, _events) = collect();
            c.turn(req, tx).await.unwrap();
        }
    }
}

#[tokio::test]
async fn a_used_up_plan_says_when_it_resets() {
    let (end, _, c) = run("limit").await;
    let e = end.unwrap_err();
    assert_eq!((e.code, e.data.unwrap()["retry_at"].as_i64()), (Code::RateLimited, Some(1_800_000_000_000)));
    let h = c.check().await;
    assert_eq!(h.found, Found::Proven);
    assert_eq!(
        (h.version.as_deref(), h.account.as_deref()),
        (Some("9.9.9"), Some("asha@example.com, ChatGPT Plus"))
    );
    assert_eq!(h.limits[0].name, "5 hours");
    assert_eq!(h.limits[0].credits_available, None);
}

#[tokio::test]
async fn signed_out_is_found_before_anything_is_sent_and_sign_in_reports_back() {
    let (end, events, c) = run("signed_out").await;
    assert_eq!(end.unwrap_err().code, Code::AuthRequired);
    assert!(events.is_empty());
    assert_eq!(c.check().await.found, Found::NeedsSignIn);
    let mut changed = c.changed().unwrap();
    let step = c.sign_in(SignInWay::Code).await.unwrap();
    assert_eq!(step, SignIn::Code { url: "https://example.com/device".into(), code: "ABCD".into() });
    tokio::time::timeout(std::time::Duration::from_secs(2), changed.changed()).await.unwrap().unwrap();
}

#[tokio::test]
async fn a_missing_program_is_reported_with_the_fix() {
    let c = Codex::new(Some(chausar_providers::process::Launch::new("/nowhere/codex", &[])));
    let h = c.check().await;
    assert_eq!(h.found, Found::NotInstalled);
    assert!(h.fix.unwrap().command.unwrap().contains("@openai/codex"));
}

/// Codex always gets Chausar's folder, never the one in the environment Chausar was started in.
#[tokio::test]
async fn its_folder_is_ours_whatever_the_environment_says() {
    // A program we start gets only these from Chausar's own environment.
    assert!(!chausar_providers::process::KNOWN.contains(&"CODEX_HOME"));
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("programs/codex/home");
    let c = Codex::at(Some(program("folders")), home.clone());
    let h = c.check().await;
    assert_eq!(h.version.as_deref(), Some(home.to_str().unwrap()), "{h:?}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&home).unwrap().permissions().mode() & 0o777, 0o700);
    }
    // Without a place it gets an empty one of its own, gone with it.
    let passing = Codex::new(Some(program("folders")));
    let gone = passing.home().to_path_buf();
    assert!(gone.is_dir() && std::fs::read_dir(&gone).unwrap().next().is_none());
    drop(passing);
    assert!(!gone.exists());
}

/// A conversation kept in the owner's own folder before Chausar had its own goes on in a new one,
/// told our messages, and forgetting it says plainly that it is still there.
#[tokio::test]
async fn a_conversation_from_the_old_folder_starts_anew_and_is_not_claimed_deleted() {
    chausar_providers::jail::close("/a/chausar/home".as_ref());
    let dir = tempfile::tempdir().unwrap();
    let c = Codex::new(Some(program("fresh_only")));
    let (mut req, _steer) = request("Go on", dir.path(), Tools::none());
    req.session = Some("019a-old#abc".into());
    req.history = vec![Past { from_agent: false, text: "We open at 7.".into() }];
    let end = c.turn(req, collect().0).await.unwrap();
    let ours = end.session.unwrap();
    assert!(ours.starts_with("t1@chausar#"), "{ours}");
    assert!(!c.forget("019a-old#abc").await.unwrap(), "it is not ours to delete");
    assert!(c.forget(&ours).await.unwrap());
}

#[tokio::test]
async fn an_archive_only_app_server_reports_that_the_copy_still_exists() {
    let c = Codex::new(Some(program("archive_only")));
    assert_eq!(c.remove_session("fixture-thread@chausar#test").await.unwrap(), SessionRemoval::Archived);
    assert!(!c.forget("fixture-thread@chausar#test").await.unwrap());
}

/// Finding 28 of the fourth safety review: an extra folder inside a closed home, or holding it, is
/// left out and the run says so. A profile saved before the rule may still name one.
#[tokio::test]
async fn an_extra_folder_never_opens_a_closed_home() {
    let outside = tempfile::tempdir().unwrap();
    let home = outside.path().join("closed-home");
    let codex = home.join("programs/codex/home");
    std::fs::create_dir_all(&codex).unwrap();
    let mine = outside.path().join("mine");
    std::fs::create_dir_all(&mine).unwrap();
    chausar_providers::jail::close(&home);
    let work = home.join("files/w/Agents/Mira"); // the work folder itself stays open
    std::fs::create_dir_all(&work).unwrap();
    let mut launch = program("extras");
    launch.env.push(("FIXTURE_WORK".into(), work.canonicalize().unwrap().to_str().unwrap().into()));
    let c = Codex::new(Some(launch));
    let (mut req, _steer) = request("Go", &work, Tools::none());
    req.extra_dirs = vec![codex.clone(), outside.path().to_path_buf(), mine];
    let (tx, seen) = collect();
    c.turn(req, tx).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let notes: Vec<String> = seen
        .lock()
        .unwrap()
        .iter()
        .filter_map(|e| match e {
            TurnEvent::Notice { text } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        notes.iter().any(|n| n.contains(&*codex.to_string_lossy()) && n.contains("left out")),
        "{notes:?}"
    );
}

fn starts(log: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(log).unwrap_or_default().lines().map(str::to_string).collect()
}
fn alive(pid: &str) -> bool {
    std::process::Command::new("/bin/kill")
        .args(["-0", pid])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}

/// providers-017: Codex's app server ends after a while without work, and the conversation then
/// goes on as if nothing had happened, in a new one.
#[tokio::test]
async fn it_ends_when_idle_and_the_conversation_goes_on() {
    chausar_providers::jail::close("/a/chausar/home".as_ref());
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("starts");
    let mut l = program("");
    l.env.push(("FIXTURE_STARTS".into(), log.display().to_string()));
    let c = Codex::new(Some(l)).with_idle(std::time::Duration::from_millis(300));
    let (req, _steer) = request("Go", dir.path(), Tools::none());
    let first = c.turn(req, collect().0).await.unwrap();
    let pid = starts(&log)[0].clone();
    assert!(alive(&pid), "still there right after the turn");
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    assert!(!alive(&pid), "ended after being idle");
    let (mut req, _steer) = request("And then?", dir.path(), Tools::none());
    req.session = first.session.clone();
    let next = c.turn(req, collect().0).await.unwrap();
    assert_eq!(next.text, first.text);
    assert_eq!(starts(&log).len(), 2, "started again for it");
}

/// providers-017: it ends with the engine.
#[tokio::test]
async fn it_ends_with_the_engine() {
    use chausar_kernel::testkit::{kernel, owner};
    use chausar_providers::manage::{ProviderKind, Providers};
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("starts");
    let mut l = program("");
    l.env.push(("FIXTURE_STARTS".into(), log.display().to_string()));
    let codex: std::sync::Arc<dyn Backend> = std::sync::Arc::new(Codex::new(Some(l)));
    let k =
        kernel(vec![Box::new(Providers::only(vec![("codex", "Codex", ProviderKind::Program, codex)]))]).await;
    owner(&k).call("providers.connect", json!({ "id": "codex" })).await.unwrap();
    let pid = starts(&log)[0].clone();
    assert!(alive(&pid));
    k.shutdown().await;
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert!(!alive(&pid), "nothing is left when the engine stops");
}

#[tokio::test]
async fn later_pages_supply_model_limits_and_the_actual_effort() {
    let (end, _, codex) = run("paged").await;
    end.unwrap(); // The fixture checks the effort actually received.
    let models = codex.models().await.unwrap();
    assert_eq!(models.len(), 2);
    assert_eq!(models[1].id, "m1");
    assert_eq!(models[1].context_window, Some(12345));
    assert_eq!(models[1].max_output, Some(678));
    assert!(Codex::new(Some(program("cycle"))).models().await.is_err());
}

#[tokio::test]
async fn stop_during_unacknowledged_steering_wins_over_a_late_success() {
    chausar_providers::jail::close("/a/chausar/home".as_ref());
    let dir = tempfile::tempdir().unwrap();
    let mut launch = program("interrupt");
    let waiting = dir.path().join("steering");
    launch.env.push(("STEER_SEEN".into(), waiting.display().to_string()));
    let codex = Codex::new(Some(launch));
    let (req, steer) = request("Go", dir.path(), Tools::none());
    let stop = req.cancel.clone();
    steer.send(vec![Input::Text { text: "Later".into() }]).await.unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::channel(32);
    let turn = tokio::spawn(async move { codex.turn(req, tx).await });
    until("steering sent", 5, || waiting.is_file()).await;
    stop.cancel();
    let end = tokio::time::timeout(std::time::Duration::from_secs(5), turn).await.unwrap().unwrap();
    while let Some(event) = rx.recv().await {
        assert!(!matches!(event, TurnEvent::Text { .. }));
    }
    assert_eq!(end.unwrap_err().code, Code::Cancelled);
}
