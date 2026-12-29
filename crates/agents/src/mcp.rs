//! Chausar's tools for agent runtimes, over MCP (streamable HTTP).
//!
//! Each turn gets its own random token, held in memory only. It names one turn's `Toolbox`, so a
//! runtime can do exactly what that agent may do, and it stops working the moment the turn ends.
//! Runtimes are given a private address on this computer, so it works whatever the main server
//! listens on; the same endpoint is also at `/mcp` there.

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use chausar_kernel::{Effect, Error, Kernel, Result, ToolSpec};
use chausar_providers::runtime::{McpAddress, ToolHost};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::OnceCell;

const VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

#[derive(Default)]
pub struct Desk {
    /// By digest, so a token is never kept.
    hosts: Mutex<HashMap<[u8; 32], Arc<dyn ToolHost>>>,
    private: OnceCell<SocketAddr>,
}
impl Desk {
    fn hosts(&self) -> MutexGuard<'_, HashMap<[u8; 32], Arc<dyn ToolHost>>> {
        self.hosts.lock().unwrap_or_else(|p| p.into_inner())
    }
    fn who(&self, h: &HeaderMap) -> Option<Arc<dyn ToolHost>> {
        let token = h.get(header::AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ")?;
        self.hosts().get(&<[u8; 32]>::from(Sha256::digest(token))).cloned()
    }
    async fn address(self: &Arc<Self>, k: &Kernel) -> Result<SocketAddr> {
        self.private
            .get_or_try_init(|| async {
                let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
                let addr = listener.local_addr()?;
                let (app, stop) = (routes(self.clone()), k.stopping());
                tokio::spawn(async move {
                    if let Err(e) = axum::serve(listener, app)
                        .with_graceful_shutdown(async move { stop.cancelled().await })
                        .await
                    {
                        tracing::error!(error = ?e, "the tool address stopped");
                    }
                });
                Ok::<_, Error>(addr)
            })
            .await
            .copied()
    }
}

/// Access to one turn's tools. Dropping it ends the access.
pub struct Lease {
    pub address: McpAddress,
    desk: Arc<Desk>,
    key: [u8; 32],
}
impl Drop for Lease {
    fn drop(&mut self) {
        self.desk.hosts().remove(&self.key);
    }
}
pub async fn lend(k: &Kernel, host: Arc<dyn ToolHost>) -> Result<Lease> {
    let desk = k.ext::<Desk>().ok_or_else(|| Error::internal("agents module is not registered"))?;
    let addr = desk.address(k).await?;
    let token = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    let key = <[u8; 32]>::from(Sha256::digest(&token));
    desk.hosts().insert(key, host);
    Ok(Lease { address: McpAddress { url: format!("http://{addr}/mcp"), token }, desk, key })
}

pub struct Mcp;
impl chausar_server::Routes for Mcp {
    fn routes(&self, k: &Kernel) -> Router {
        k.ext::<Desk>().map(routes).unwrap_or_default()
    }
}
fn routes(desk: Arc<Desk>) -> Router {
    Router::new().route("/mcp", post(handle).get(no_stream).delete(no_stream)).with_state(desk)
}
/// We never start a conversation with the client, and there is no session to end.
async fn no_stream() -> StatusCode {
    StatusCode::METHOD_NOT_ALLOWED
}

async fn handle(State(desk): State<Arc<Desk>>, headers: HeaderMap, body: Bytes) -> Response {
    // Agent runtimes are programs. A browser page has no business here.
    if headers.contains_key(header::ORIGIN) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(host) = desk.who(&headers) else {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "This access has ended." })))
            .into_response();
    };
    let Ok(msg) = serde_json::from_slice::<Value>(&body) else {
        return (StatusCode::BAD_REQUEST, Json(problem(&Value::Null, -32700, "That is not JSON.")))
            .into_response();
    };
    if let Value::Array(all) = msg {
        let mut out = vec![];
        for m in all {
            out.extend(answer(&host, m).await);
        }
        return if out.is_empty() { StatusCode::ACCEPTED.into_response() } else { Json(out).into_response() };
    }
    let streams = headers
        .get(header::ACCEPT)
        .and_then(|a| a.to_str().ok())
        .is_some_and(|a| a.contains("text/event-stream"));
    if streams && msg["method"] == "tools/call" {
        // Finishes even if the client hangs up, so the record of what happened is complete.
        let work = tokio::spawn(async move { answer(&host, msg).await });
        let stream = futures::stream::once(async move {
            let v = work
                .await
                .ok()
                .flatten()
                .unwrap_or_else(|| problem(&Value::Null, -32603, "The call was cut off."));
            Ok::<_, Infallible>(Event::default().event("message").data(v.to_string()))
        });
        return Sse::new(stream)
            .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
            .into_response();
    }
    match answer(&host, msg).await {
        Some(v) => Json(v).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}
fn problem(id: &Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

async fn answer(host: &Arc<dyn ToolHost>, msg: Value) -> Option<Value> {
    let id = msg.get("id").filter(|i| !i.is_null())?.clone(); // notifications need no answer
    let p = &msg["params"];
    let result = match msg["method"].as_str().unwrap_or_default() {
        "initialize" => {
            let want = p["protocolVersion"].as_str().unwrap_or_default();
            let version = VERSIONS.iter().find(|v| **v == want).unwrap_or(&VERSIONS[1]);
            json!({
                "protocolVersion": version,
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": { "name": "chausar", "version": env!("CARGO_PKG_VERSION") },
                "instructions": "Chausar's tools. If tools_search is among them, the list is short: find more with it and use them with tools_call.",
            })
        }
        "ping" => json!({}),
        "tools/list" => match host.tools().await {
            Ok(t) => json!({ "tools": t.iter().map(listed).collect::<Vec<_>>() }),
            Err(e) => return Some(problem(&id, -32603, &e.message)),
        },
        "tools/call" => {
            let Some(name) = p["name"].as_str() else {
                if let Err(e) = host.refused_call() {
                    return Some(problem(&id, -32603, &e.message));
                }
                return Some(problem(&id, -32602, "Say which tool."));
            };
            match host.call(name, p["arguments"].clone()).await {
                Ok(v) => json!({ "content": [{ "type": "text", "text": text(&v) }], "isError": false }),
                Err(e) => {
                    let way = e.recovery.map(|r| format!(" {r}")).unwrap_or_default();
                    json!({ "content": [{ "type": "text", "text": format!("{}{way}", e.message) }], "isError": true })
                }
            }
        }
        _ => return Some(problem(&id, -32601, "Chausar does not do that.")),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}
fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        v => v.to_string(),
    }
}
fn listed(t: &ToolSpec) -> Value {
    json!({
        "name": t.name.replace('.', "_"),
        "title": t.title,
        "description": t.description,
        "inputSchema": if t.input_schema.is_object() { t.input_schema.clone() } else { json!({ "type": "object" }) },
        "annotations": {
            "title": t.title,
            "readOnlyHint": t.effect <= Effect::Fetch,
            "destructiveHint": t.effect == Effect::Delete,
            "idempotentHint": t.idempotent,
            "openWorldHint": t.effect == Effect::Fetch || t.effect.leaves_chausar(),
        }
    })
}
