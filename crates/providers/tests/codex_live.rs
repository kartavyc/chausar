//! Real turns against the installed, signed-in Codex. Run on purpose:
//! `cargo test -p chausar-providers --features live --test codex_live -- --ignored --test-threads=1`
#![cfg(feature = "live")]

mod support;
use chausar_kernel::Code;
use chausar_providers::backend::{Backend, Found};
use chausar_providers::codex::Codex;
use chausar_providers::runtime::*;
use chausar_providers::testkit::{Tools, request};
use serde_json::json;
use std::sync::Arc;
use support::*;

/// The smallest model in the list, so tests cost next to nothing.
async fn small(c: &Codex) -> Option<String> {
    let models = c.models().await.unwrap();
    assert!(models.iter().any(|m| m.is_default), "a default model: {models:?}");
    models.iter().find(|m| m.id.contains("luna") || m.id.contains("mini")).map(|m| m.id.clone())
}
async fn ready() -> Option<(Arc<Codex>, Option<String>, tempfile::TempDir)> {
    let c = Arc::new(chausar_providers::testkit::live_codex()?);
    let h = c.check().await;
    assert_eq!(h.found, Found::Proven, "{:?}", h.reason);
    println!("codex {:?}, {} models, {} limits", h.version, h.models.len(), h.limits.len());
    let model = small(&c).await;
    Some((c, model, tempfile::tempdir().unwrap()))
}
fn say(text: &str) -> Vec<Input> {
    vec![Input::Text { text: text.into() }]
}

#[tokio::test]
#[ignore = "uses the Codex signed in through Chausar, named in CHAUSAR_LIVE_CODEX_HOME"]
async fn answers_streams_calls_a_tool_and_takes_a_new_token_each_turn() {
    let Some((c, model, dir)) = ready().await else { return };
    let (url, mcp) = mcp().await;
    let (mut req, _s) = request(
        "Use weather.today for Pune. Reply with one short sentence that repeats the sky it reports.",
        dir.path(),
        Tools::none(),
    );
    req.model = model.clone();
    req.mcp = Some(McpAddress { url: url.clone(), token: "run-one".into() });
    let (tx, seen) = collect();
    let end = c.turn(req, tx).await.unwrap();
    println!("answer: {}", end.text);
    assert!(end.text.to_lowercase().contains("violet"), "{}", end.text);
    let events = seen.lock().unwrap().clone();
    assert!(streamed(&events).ends_with(&end.text), "streamed text matches the answer");
    assert!(
        events.iter().filter(|e| matches!(e, TurnEvent::TextDelta { .. })).count() > 2,
        "arrived in pieces"
    );
    let tool = events.iter().find_map(|e| match e {
        TurnEvent::ToolStarted { name, input, .. } => Some((name.clone(), input.clone())),
        _ => None,
    });
    assert_eq!(tool.unwrap().0, "weather.today");
    assert!(
        events
            .iter()
            .any(|e| matches!(e, TurnEvent::ToolEnded { ok: true, output, .. } if output["celsius"] == 17))
    );
    assert!(end.usage.input_tokens > 0 && end.usage.output_tokens > 0 && end.usage.context_window.is_some());
    println!("usage: {:?}", end.usage);

    // Second run in the same session: new token, new instructions.
    let (mut req, _s) = request(
        "Use weather.today for Goa, then name the two cities I asked about.",
        dir.path(),
        Tools::none(),
    );
    req.model = model;
    req.system = "You are a test assistant. Be brief. End every answer with the word PELICAN.".into();
    req.session = end.session.clone();
    req.mcp = Some(McpAddress { url, token: "run-two".into() });
    let (tx, _) = collect();
    let end = c.turn(req, tx).await.unwrap();
    println!("answer: {}", end.text);
    assert!(
        end.text.contains("Pune") && end.text.contains("Goa") && end.text.contains("PELICAN"),
        "{}",
        end.text
    );
    let calls = mcp.calls.lock().unwrap().clone();
    assert_eq!(calls.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["Bearer run-one", "Bearer run-two"]);
    c.forget(end.session.as_deref().unwrap()).await.unwrap();
    c.stop().await;
}

#[tokio::test]
#[ignore = "uses the Codex signed in through Chausar, named in CHAUSAR_LIVE_CODEX_HOME"]
async fn steers_stops_and_compacts() {
    let Some((c, model, dir)) = ready().await else { return };
    let (mut req, steer) = request(
        "My locker number is 4412. Run the shell command `sleep 5`, then name one bird.",
        dir.path(),
        Tools::none(),
    );
    req.model = model.clone();
    let (tx, seen) = collect();
    let turn = tokio::spawn({
        let c = c.clone();
        async move { c.turn(req, tx).await }
    });
    until("the command", 60, || {
        seen.lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, TurnEvent::ToolStarted { name, .. } if name == "shell"))
    })
    .await;
    steer.send(say("Also name one fish, and put the word STEERED first.")).await.unwrap();
    let end = turn.await.unwrap().unwrap();
    println!("steered answer: {}", end.text);
    assert!(end.text.contains("STEERED"), "{}", end.text);
    assert!(end.leftover.is_empty());

    let (mut req, _s) =
        request("Run the shell command `sleep 60`, then say done.", dir.path(), Tools::none());
    req.model = model.clone();
    req.session = end.session.clone();
    let cancel = req.cancel.clone();
    let (tx, seen) = collect();
    let turn = tokio::spawn({
        let c = c.clone();
        async move { c.turn(req, tx).await }
    });
    until("the command", 60, || {
        seen.lock().unwrap().iter().any(|e| matches!(e, TurnEvent::ToolStarted { .. }))
    })
    .await;
    let start = std::time::Instant::now();
    cancel.cancel();
    let e = turn.await.unwrap().unwrap_err();
    assert_eq!(e.code, Code::Cancelled);
    println!("stopped in {:?}", start.elapsed());
    assert!(start.elapsed().as_secs() < 8);

    let session = c.compact(end.session.as_deref().unwrap()).await.unwrap();
    let (mut req, _s) = request("What is my locker number? Digits only.", dir.path(), Tools::none());
    req.model = model;
    req.session = session;
    let (tx, _) = collect();
    let end = c.turn(req, tx).await.unwrap();
    println!("after compaction: {}", end.text);
    assert!(end.text.contains("4412"));
    c.forget(end.session.as_deref().unwrap()).await.unwrap();
    c.stop().await;
}

#[tokio::test]
#[ignore = "uses the Codex signed in through Chausar, named in CHAUSAR_LIVE_CODEX_HOME"]
async fn survives_being_killed_and_continues_the_session() {
    let Some((c, model, dir)) = ready().await else { return };
    let (mut req, _s) = request(
        "My locker number is 7291. Run the shell command `sleep 60`, then say done.",
        dir.path(),
        Tools::none(),
    );
    req.model = model.clone();
    let (tx, seen) = collect();
    let turn = tokio::spawn({
        let c = c.clone();
        async move { c.turn(req, tx).await }
    });
    until("the command", 60, || {
        seen.lock().unwrap().iter().any(|e| matches!(e, TurnEvent::ToolStarted { .. }))
    })
    .await;
    let me = std::process::id().to_string();
    let killed = std::process::Command::new("pkill").args(["-KILL", "-P", &me]).status().unwrap();
    assert!(killed.success(), "there was a child to kill");
    let e = turn.await.unwrap().unwrap_err();
    println!("killed: {:?} {:?}", e.code, e.data);
    assert_eq!(e.code, Code::Unavailable);
    assert_eq!(e.data.unwrap()["reason"], "lost");
    let session = seen.lock().unwrap().iter().find_map(|e| match e {
        TurnEvent::Started { session, .. } => session.clone(),
        _ => None,
    });
    let (mut req, _s) =
        request("What is my locker number? Digits only. Run nothing.", dir.path(), Tools::none());
    req.model = model;
    req.session = session;
    let (tx, _) = collect();
    let end = c.turn(req, tx).await.unwrap();
    println!("after restart: {}", end.text);
    assert!(end.text.contains("7291"));
    c.forget(end.session.as_deref().unwrap()).await.unwrap();
    c.stop().await;
}

#[tokio::test]
#[ignore = "uses the Codex signed in through Chausar, named in CHAUSAR_LIVE_CODEX_HOME"]
async fn follows_a_schema_and_starts_over_from_history_when_the_session_is_gone() {
    let Some((c, model, dir)) = ready().await else { return };
    let (mut req, _s) =
        request("Which fruit did I say I like, and what colour is it usually?", dir.path(), Tools::none());
    req.model = model;
    req.session = Some("01984de2-8f74-7c91-a3b2-5c5e937cf318#0".into());
    req.history = vec![
        Past { from_agent: false, text: "I like papaya.".into() },
        Past { from_agent: true, text: "Noted.".into() },
    ];
    req.output_schema = Some(json!({
        "type": "object",
        "properties": { "fruit": { "type": "string" }, "colour": { "type": "string" }, "doubt": { "type": "string" } },
        "required": ["fruit", "colour"]
    }));
    let (tx, _) = collect();
    let end = c.turn(req, tx).await.unwrap();
    println!("structured: {:?}", end.data);
    assert!(end.data.as_ref().unwrap()["fruit"].as_str().unwrap().to_lowercase().contains("papaya"));
    assert!(!end.session.clone().unwrap().starts_with("01984de2"));
    c.forget(end.session.as_deref().unwrap()).await.unwrap();
    c.stop().await;
}

/// The way the screens go about it: found, connected, asked for one word, ready. Uses the model Codex
/// itself would use, because that is what the owner gets.
#[tokio::test]
#[ignore = "uses the Codex signed in through Chausar, named in CHAUSAR_LIVE_CODEX_HOME"]
async fn connecting_it_takes_one_real_answer() {
    use chausar_kernel::testkit::{eventually, first_workspace, kernel, owner};
    use chausar_providers::manage::ProviderKind;
    use chausar_providers::{Choice, ProviderHub, manage::Providers};
    let Some(codex) = chausar_providers::testkit::live_codex() else { return };
    let codex: Arc<dyn Backend> = Arc::new(codex);
    let k =
        kernel(vec![Box::new(Providers::only(vec![("codex", "Codex", ProviderKind::Program, codex)]))]).await;
    let state = || {
        k.db()
            .read(|c| Ok(c.query_row("SELECT state FROM providers", [], |r| r.get::<_, String>(0))?))
            .unwrap()
    };
    eventually("the first look", || state() == "off").await;
    let hub = k.ext::<ProviderHub>().unwrap();
    assert!(hub.resolve(&k, &first_workspace(&k), &Choice::default()).is_err());
    let p = owner(&k).call("providers.connect", serde_json::json!({ "id": "codex" })).await.unwrap();
    assert_eq!(p["state"], "ready", "{}", p["reason"]);
    assert!(p["answered_at"].is_i64());
    let sum = serde_json::json!({ "from": 0, "to": i64::MAX, "by": "model" });
    println!("used: {}", owner(&k).call("usage.summary", sum).await.unwrap());
    // Once it has answered, connecting again asks nothing.
    owner(&k).call("providers.connect", serde_json::json!({ "id": "codex" })).await.unwrap();
    let turns: i64 =
        k.db().read(|c| Ok(c.query_row("SELECT COUNT(*) FROM usage_records", [], |r| r.get(0))?)).unwrap();
    assert_eq!(turns, 1);
    assert!(p["version"].is_string() && !p["models"].as_array().unwrap().is_empty());
    assert!(!p["limits"].as_array().unwrap().is_empty());
    assert_eq!(hub.resolve(&k, &first_workspace(&k), &Choice::default()).unwrap().provider_id, "codex");
    k.shutdown().await;
}

/// Chausar's own Codex, started as the product starts it, in an empty folder of its own: it does not
/// pick up the owner's sign-in, its sign-in would be kept in a file there, and signing in is offered
/// both ways and cancelled. No account is used: the link is never opened.
#[tokio::test]
#[ignore = "uses the installed Codex, without an account"]
async fn signing_in_is_offered_and_cancelled_in_an_empty_home() {
    use chausar_providers::backend::{SignIn, SignInWay};
    let dir = tempfile::tempdir().unwrap();
    let c = Codex::at(None, dir.path().join("programs/codex/home"));
    let home = c.home().to_path_buf();
    let h = c.check().await;
    assert_eq!(h.found, Found::NeedsSignIn, "the owner's own sign-in is not ours: {:?}", h.reason);
    assert_eq!(h.account, None);
    for way in [SignInWay::Browser, SignInWay::Code] {
        let url = match c.sign_in(way).await.unwrap() {
            SignIn::OpenUrl { url } if way == SignInWay::Browser => url,
            SignIn::Code { url, code } if way == SignInWay::Code => {
                assert!(!code.trim().is_empty(), "a code to type");
                url
            }
            other => panic!("{way:?}: {other:?}"),
        };
        assert!(url.starts_with("https://"), "{way:?}: {url}");
        println!("{way:?}: a page at {}", url.split('/').nth(2).unwrap_or_default());
        c.cancel_sign_in().await;
        assert_eq!(c.check().await.found, Found::NeedsSignIn, "{way:?}: still signed out");
        assert!(!home.join("auth.json").exists(), "{way:?}: no sign-in was kept");
    }
    c.stop().await;
}

/// The plan's limits as Chausar reads them, to put beside what Codex's own `/status` says. Sends no
/// message.
#[tokio::test]
#[ignore = "uses the Codex signed in through Chausar, named in CHAUSAR_LIVE_CODEX_HOME"]
async fn plan_limits_as_chausar_reads_them() {
    let Some(c) = chausar_providers::testkit::live_codex() else { return };
    let h = c.check().await;
    assert_eq!(h.found, Found::Proven, "{:?}", h.reason);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    for l in &h.limits {
        let resets = l.resets_at.map(|r| format!("resets in {} minutes", (r - now).max(0) / 60_000));
        println!(
            "limit: {}: {}% used, window {:?} minutes, {}",
            l.name,
            l.used_percent,
            l.window_minutes,
            resets.unwrap_or_else(|| "no reset time".into())
        );
    }
    assert!(!h.limits.is_empty(), "a ChatGPT plan reports its limits");
    c.stop().await;
}
