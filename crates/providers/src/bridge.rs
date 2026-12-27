//! Chausar's tools for programs that only take a tool server over standard streams.
//!
//! Every ACP program has to accept MCP servers over stdio, and may accept them over HTTP. For those
//! that do not, the program starts `chausar mcp`, which passes each message on to the engine's own
//! MCP address and writes the answer back. It decides nothing: the token names one turn's tools, so
//! the same permissions, approvals and records apply as over HTTP, and it is worth nothing once the
//! turn ends. It finds that token in a file that only this program's sandbox can read, and nothing
//! but protocol goes to standard output.

use crate::models::http::Events;
use crate::private::Private;
use crate::process::Launch;
use crate::runtime::McpAddress;
use chausar_kernel::{Error, Result};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::task::JoinSet;

/// The command of the `chausar` program that runs the bridge.
pub const COMMAND: &str = "mcp";
/// Where the file is. Not what is in it: every program here can read the environment of the others.
const FILE: &str = "CHAUSAR_MCP_FILE";
/// How often it looks whether its turn still goes on.
const PULSE: Duration = Duration::from_secs(20);
/// The engine sends a sign of life every 15 seconds while a tool works.
const QUIET: Duration = Duration::from_secs(120);

/// How a program starts the bridge: the engine is the `chausar` program itself. `None` when this
/// code runs inside something else, such as a test.
pub fn ours() -> Option<Launch> {
    let here = std::env::current_exe().ok()?;
    is_chausar(&here).then(|| Launch::new(here, &[COMMAND]))
}
fn is_chausar(p: &Path) -> bool {
    p.file_stem().is_some_and(|n| n == "chausar")
}
/// The bridge as an entry of ACP's `mcpServers`. `folder` goes with the turn.
pub(crate) fn server(bridge: &Launch, to: &McpAddress, folder: &Private) -> Result<Value> {
    let file = folder.put("tools.json", &json!({ "url": to.url, "token": to.token }).to_string())?;
    let env = bridge.env.iter().map(|(k, v)| (k.as_str(), v)).chain([(FILE, &file)]);
    Ok(json!({
        "name": "chausar",
        "command": bridge.program,
        "args": bridge.args,
        "env": env.map(|(k, v)| json!({ "name": k, "value": v })).collect::<Vec<_>>(),
    }))
}

/// What `chausar mcp` does.
pub async fn main() -> Result<()> {
    let told = std::env::var_os(FILE).and_then(|f| std::fs::read(f).ok());
    let told: Option<Value> = told.and_then(|t| serde_json::from_slice(&t).ok());
    let part = |n: &str| Some(told.as_ref()?.get(n)?.as_str()?.to_string());
    let (Some(url), Some(token)) = (part("url"), part("token")) else {
        return Err(Error::invalid("Chausar starts this by itself, for the AI programs it works with.")
            .recovery("There is nothing to run here by hand. Use `chausar call` for operations."));
    };
    run(&McpAddress { url, token }, tokio::io::stdin(), tokio::io::stdout(), PULSE).await
}

/// Pass messages on until the program closes its end, or the turn is over. Calls still running are
/// then given up; the engine finishes and records them anyway.
pub async fn run(
    to: &McpAddress,
    input: impl AsyncRead + Unpin,
    output: impl AsyncWrite + Unpin + Send + 'static,
    pulse: Duration,
) -> Result<()> {
    let link = Arc::new(Link::new(to)?);
    let output = Arc::new(tokio::sync::Mutex::new(output));
    let mut lines = BufReader::new(input).lines();
    let mut calls = JoinSet::new();
    let over = async { while link.lives(pulse).await {} };
    tokio::pin!(over);
    loop {
        tokio::select! {
            line = lines.next_line() => {
                let Some(line) = line? else { return Ok(()) };
                if line.trim().is_empty() {
                    continue;
                }
                let (link, output) = (link.clone(), output.clone());
                // Side by side: a tool that takes minutes must not hold up the next one.
                calls.spawn(async move {
                    let answer = match serde_json::from_str::<Value>(&line) {
                        Ok(m) => link.pass(&m).await,
                        Err(_) => Some(problem(Value::Null, -32700, "That is not JSON.")),
                    };
                    let Some(answer) = answer else { return Ok(()) };
                    let mut out = output.lock().await;
                    out.write_all(format!("{answer}\n").as_bytes()).await?;
                    out.flush().await
                });
            }
            // The program no longer listens.
            Some(Ok(Err(_))) = calls.join_next() => return Ok(()),
            // Some programs forget the servers they started. None of them outlives its turn.
            _ = &mut over => return Ok(()),
        }
    }
}
fn problem(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

struct Link {
    http: reqwest::Client,
    url: reqwest::Url,
    token: String,
}
impl Link {
    fn new(to: &McpAddress) -> Result<Self> {
        let wrong = || Error::invalid("This is not an address of Chausar on this computer.");
        let url = reqwest::Url::parse(&to.url).map_err(|_| wrong())?;
        // The token must never leave this computer, whoever wrote the address.
        let host = url.host_str().and_then(|h| h.trim_matches(['[', ']']).parse::<std::net::IpAddr>().ok());
        if url.scheme() != "http" || !host.is_some_and(|h| h.is_loopback()) {
            return Err(wrong());
        }
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| Error::internal("could not prepare the connection").detail(e))?;
        Ok(Self { http, url, token: to.token.clone() })
    }
    /// After a while, whether there is still somebody to pass messages to.
    async fn lives(&self, pulse: Duration) -> bool {
        tokio::time::sleep(pulse).await;
        let ping = json!({ "jsonrpc": "2.0", "id": "pulse", "method": "ping" });
        let asked = self.send(&ping).timeout(PULSE).send().await;
        match asked {
            Ok(r) => r.status().as_u16() != 401,
            Err(e) => e.is_timeout(), // busy, not gone
        }
    }
    fn send(&self, m: &Value) -> reqwest::RequestBuilder {
        self.http
            .post(self.url.clone())
            .bearer_auth(&self.token)
            .header("accept", "application/json, text/event-stream")
            .json(m)
    }
    /// One message to the engine, and its answer if it wants one.
    async fn pass(&self, m: &Value) -> Option<Value> {
        let sorry = |text: &str| {
            let id = m.get("id").filter(|i| !i.is_null() && m.get("method").is_some())?;
            Some(problem(id.clone(), -32000, text))
        };
        let r = match self.send(m).send().await {
            Ok(r) => r,
            Err(_) => return sorry("Chausar is not running, so its tools cannot be used now."),
        };
        match r.status().as_u16() {
            200 => {}
            202 => return None,
            401 => return sorry("This piece of work has ended, and Chausar's tools with it."),
            _ => return sorry("Chausar could not take this request."),
        }
        let streams = r
            .headers()
            .get("content-type")
            .and_then(|t| t.to_str().ok())
            .is_some_and(|t| t.starts_with("text/event-stream"));
        let answer =
            if streams { Events::new(r, QUIET).next().await.ok().flatten() } else { r.json().await.ok() };
        answer.or_else(|| {
            sorry("The connection to Chausar broke during this call. It may have been done: check before doing it again.")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_to_this_computer() {
        let to = |u: &str| Link::new(&McpAddress { url: u.into(), token: "t".into() }).is_ok();
        assert!(to("http://127.0.0.1:4711/mcp") && to("http://[::1]:4711/mcp"));
        for u in [
            "http://example.com/mcp",
            "http://127.0.0.1.example.com/mcp",
            "http://127.0.0.1@example.com/mcp",
            "https://127.0.0.1/mcp",
            "http://192.168.1.4/mcp",
            "http://localhost/mcp",
            "nonsense",
        ] {
            assert!(!to(u), "{u}");
        }
    }
    #[tokio::test]
    async fn it_goes_when_its_turn_is_over_even_if_the_program_forgot_it() {
        use axum::{Json, Router, http::StatusCode, routing::post};
        use std::sync::atomic::{AtomicBool, Ordering};
        let over = Arc::new(AtomicBool::new(false));
        let o = over.clone();
        let answer = post(move || {
            let code = if o.load(Ordering::SeqCst) { StatusCode::UNAUTHORIZED } else { StatusCode::OK };
            async move { (code, Json(json!({ "jsonrpc": "2.0", "id": "pulse", "result": {} }))) }
        });
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let to = McpAddress { url: format!("http://{}/mcp", l.local_addr().unwrap()), token: "t".into() };
        tokio::spawn(async move { axum::serve(l, Router::new().route("/mcp", answer)).await.unwrap() });
        let (_open, input) = tokio::io::duplex(64);
        let mut bridge =
            tokio::spawn(async move { run(&to, input, tokio::io::sink(), Duration::from_millis(20)).await });
        let wait = Duration::from_millis(200);
        assert!(tokio::time::timeout(wait, &mut bridge).await.is_err(), "it stays while the turn goes on");
        over.store(true, Ordering::SeqCst);
        tokio::time::timeout(Duration::from_secs(5), bridge).await.unwrap().unwrap().unwrap();
    }
    #[test]
    fn knows_itself() {
        assert!(is_chausar(Path::new("/Applications/Chausar.app/Contents/MacOS/chausar")));
        assert!(!is_chausar(Path::new("/x/target/debug/chausar-desktop")));
        assert!(!is_chausar(Path::new("/x/target/debug/deps/acp-0123")));
        assert!(!is_chausar(Path::new("/x/chausar_providers-0123")));
    }
}
