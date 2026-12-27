//! Shared by the integration tests: a program that plays a runtime, an MCP server, and helpers.
#![allow(dead_code)]

pub mod api;
#[cfg(feature = "live")]
pub mod codex;
pub mod desk;
pub mod theft;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::post};
use chausar_providers::process::Launch;
use chausar_providers::runtime::*;
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

/// Run this test binary again as a child program playing `role`. The test that declares
/// `#[test] fn fixture() { support::play(...) }` is the program's `main`.
pub fn program(role: &str) -> Launch {
    let mut l = Launch::new(
        std::env::current_exe().unwrap(),
        &["--exact", "fixture", "--nocapture", "--test-threads=1"],
    );
    l.env.push(("FIXTURE_ROLE".into(), role.into()));
    l
}
/// Like `program`, for runtimes that pass arguments: those end up in `arguments()`. A script in
/// `dir` answers the quick questions itself, with the words in the files `version` and `status`.
#[cfg(unix)]
pub fn command(role: &str, dir: &std::path::Path) -> Launch {
    use std::os::unix::fs::PermissionsExt;
    let script = dir.join("program");
    let own = std::env::current_exe().unwrap();
    let text = format!(
        "#!/bin/sh\ncd_to='{dir}'\ncase \"$1\" in\n--version) cat \"$cd_to/version\"; exit 0;;\n\
         auth) cat \"$cd_to/status\"; grep -q '\"loggedIn\":true' \"$cd_to/status\"; exit $?;;\nesac\n\
         FIXTURE_ARGS=\"$(printf '%s\\037' \"$@\")\" exec '{own}' --exact fixture --nocapture --test-threads=1\n",
        dir = dir.display(),
        own = own.display()
    );
    std::fs::write(&script, text).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut l = Launch::new(script, &[]);
    l.env.push(("FIXTURE_ROLE".into(), role.into()));
    l.env.push(("FIXTURE_DIR".into(), dir.to_string_lossy().into_owned()));
    l
}
pub fn arguments() -> Vec<String> {
    let all = std::env::var("FIXTURE_ARGS").unwrap_or_default();
    all.split_terminator('\u{1f}').map(str::to_string).collect()
}
/// Call from the `fixture` test. Does nothing in an ordinary test run.
pub fn play(f: impl FnOnce(&str, &mut Line)) {
    if let Ok(role) = std::env::var("FIXTURE_ROLE") {
        println!(); // the test harness has written half a line before we start
        // `cargo test` gives us plenty of these. None of our environment is for the programs we start.
        let ours: Vec<_> = std::env::vars().map(|(k, _)| k).filter(|k| k.starts_with("CARGO")).collect();
        assert!(ours.is_empty(), "it was given {ours:?}");
        f(&role, &mut Line);
        std::process::exit(0);
    }
}
pub struct Line;
impl Line {
    pub fn say(&mut self, v: Value) {
        let mut out = std::io::stdout().lock();
        writeln!(out, "{v}").unwrap();
        out.flush().unwrap();
    }
    pub fn hear(&mut self) -> Option<Value> {
        let mut s = String::new();
        loop {
            s.clear();
            if std::io::stdin().lock().read_line(&mut s).ok()? == 0 {
                return None;
            }
            if let Ok(v) = serde_json::from_str(&s) {
                return Some(v);
            }
        }
    }
}

/// Collect events as they come, so a full channel never blocks the runtime.
pub fn collect() -> (mpsc::Sender<TurnEvent>, Arc<Mutex<Vec<TurnEvent>>>) {
    let (tx, mut rx) = mpsc::channel(64);
    let seen: Arc<Mutex<Vec<TurnEvent>>> = Arc::default();
    let s = seen.clone();
    tokio::spawn(async move {
        while let Some(e) = rx.recv().await {
            s.lock().unwrap().push(e);
        }
    });
    (tx, seen)
}
pub async fn until(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
    let start = std::time::Instant::now();
    while !f() {
        assert!(start.elapsed().as_secs() < secs, "timed out waiting for {what}");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}
pub fn streamed(events: &[TurnEvent]) -> String {
    events
        .iter()
        .filter_map(|e| match e {
            TurnEvent::TextDelta { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

#[derive(Clone, Default)]
pub struct Mcp {
    /// Bearer token and tool arguments of every call.
    pub calls: Arc<Mutex<Vec<(String, Value)>>>,
    /// Programs that showed the token of a call to every other program, while it was made.
    pub exposed: Arc<Mutex<Vec<String>>>,
}
/// A key nobody else on this computer has, not even the shell that started the tests.
pub fn token() -> String {
    format!("token-{}-{:?}", std::process::id(), std::time::Instant::now())
        .replace(|c: char| !c.is_alphanumeric(), "-")
}
/// The programs on this computer that have `key` in their arguments or environment, where every
/// other program can read it, a confined one included.
#[cfg(unix)]
pub fn showing(key: &str) -> Vec<String> {
    let all = std::process::Command::new("/bin/ps").args(["axeww", "-o", "pid=,command="]).output().unwrap();
    let all = String::from_utf8_lossy(&all.stdout).into_owned();
    all.lines().filter(|l| l.contains(key)).map(|l| l.chars().take(300).collect()).collect()
}
#[cfg(not(unix))]
pub fn showing(_: &str) -> Vec<String> {
    vec![]
}
/// A small MCP server over streamable HTTP with one tool whose answer no model could guess.
pub async fn mcp() -> (String, Mcp) {
    let state = Mcp::default();
    let app = Router::new().route("/mcp", post(serve_mcp)).with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, state)
}
async fn serve_mcp(State(s): State<Mcp>, headers: HeaderMap, Json(b): Json<Value>) -> Response {
    let token = headers.get("authorization").and_then(|h| h.to_str().ok()).unwrap_or_default().to_string();
    if !token.starts_with("Bearer ") {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Some(id) = b.get("id") else { return StatusCode::ACCEPTED.into_response() };
    let result = match b["method"].as_str() {
        Some("initialize") => json!({
            "protocolVersion": b["params"]["protocolVersion"],
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "chausar", "version": "0" }
        }),
        Some("tools/list") => json!({ "tools": [{
            "name": "weather.today",
            "description": "Today's weather for a city.",
            "inputSchema": { "type": "object", "properties": { "city": { "type": "string" } }, "required": ["city"] }
        }] }),
        Some("tools/call") => {
            // Everything that has to do with the turn is running now.
            if token.len() > 15 {
                s.exposed.lock().unwrap().extend(showing(token.trim_start_matches("Bearer ")));
            }
            s.calls.lock().unwrap().push((token, b["params"]["arguments"].clone()));
            json!({ "content": [{ "type": "text", "text": "{\"sky\":\"violet drizzle\",\"celsius\":17}" }], "isError": false })
        }
        _ => return Json(
            json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "Method not found" } }),
        )
        .into_response(),
    };
    Json(json!({ "jsonrpc": "2.0", "id": id, "result": result })).into_response()
}
