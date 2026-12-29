//! Request-mode Streamable HTTP as used by the events extension.

use super::{current, invalid_reply, server_changed};
use crate::mcp::{McpServer, Transport, http_credentials, legacy_sse, routing};
use chausar_kernel::{Code, Ctx, Error, Result};
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue};
use serde_json::{Value, json};
use std::time::Duration;
use url::Url;

pub(super) const LIMIT: usize = 256 * 1024;
pub(super) const EXTENSION: &str = "io.modelcontextprotocol/events";
const VERSION: &str = "2026-07-28";
const TIMEOUT: Duration = Duration::from_secs(20);

pub(super) struct Wire<'a> {
    ctx: &'a Ctx,
    server: &'a McpServer,
    epoch: &'a str,
    url: Url,
    http: reqwest::Client,
    headers: HeaderMap,
    hidden: Vec<String>,
}

impl<'a> Wire<'a> {
    pub async fn new(ctx: &'a Ctx, server: &'a McpServer, epoch: &'a str) -> Result<Self> {
        let Transport::Http { url, headers, legacy_sse: false } = &server.transport else {
            return Err(server_changed());
        };
        ctx.read(|db| current(db, &server.workspace_id, &server.id, epoch).map(drop))?;
        let place = crate::mcp_place::here(ctx, server).await;
        crate::mcp_place::check(ctx, server, &place)?;
        let address = Url::parse(url).map_err(|_| server_changed())?;
        let host = address.host_str().ok_or_else(server_changed)?.trim_matches(['[', ']']);
        // This address was explicitly added by the owner. Use the same pinned endpoint
        // rules as legacy HTTP, with no redirects or server-supplied URL.
        let guard = chausar_net::Guard { allowed_hosts: vec![host.to_owned()], allow_private: false };
        let addrs = chausar_net::resolve(&address, &guard).await?;
        let http = chausar_net::pinned(&address, &addrs, TIMEOUT)?;
        ctx.read(|db| current(db, &server.workspace_id, &server.id, epoch).map(drop))?;
        let (configured, oauth) = http_credentials(ctx, server, url, headers).await?;
        let mut hidden = Vec::new();
        let mut headers = HeaderMap::new();
        for (name, value) in configured {
            if let Ok(secret) = value.to_str() {
                if !secret.is_empty() {
                    hidden.push(secret.to_owned());
                }
                if name == AUTHORIZATION
                    && let Some((_, token)) = secret.split_once(' ')
                    && !token.is_empty()
                {
                    hidden.push(token.to_owned());
                }
            }
            if !matches!(
                name.as_str(),
                "host"
                    | "connection"
                    | "content-length"
                    | "transfer-encoding"
                    | "upgrade"
                    | "trailer"
                    | "te"
                    | "proxy-authorization"
                    | "accept"
                    | "content-type"
                    | "mcp-session-id"
                    | "mcp-protocol-version"
                    | "mcp-method"
                    | "mcp-name"
                    | "last-event-id"
            ) && !name.as_str().starts_with("mcp-param-")
            {
                headers.insert(name, value);
            }
        }
        if let Some((token, _)) = oauth
            && !headers.contains_key(AUTHORIZATION)
        {
            let mut value = HeaderValue::from_str(&format!("Bearer {}", token.expose()))
                .map_err(|_| server.require_sign_in())?;
            value.set_sensitive(true);
            headers.insert(AUTHORIZATION, value);
            hidden.push(token.expose().to_owned());
        }
        hidden.sort_unstable_by_key(|secret| std::cmp::Reverse(secret.len()));
        headers.insert(ACCEPT, HeaderValue::from_static("application/json, text/event-stream"));
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        headers.insert("mcp-protocol-version", HeaderValue::from_static(VERSION));
        Ok(Self { ctx, server, epoch, url: address, http, headers, hidden })
    }

    pub fn clean(&self, value: Value) -> Value {
        redact(value, &self.hidden)
    }

    pub async fn send(
        &self,
        method: &'static str,
        mut params: Value,
        mut headers: HeaderMap,
        before: impl FnOnce() -> Result<()>,
    ) -> Result<Value> {
        params["_meta"] = json!({
            "io.modelcontextprotocol/clientCapabilities": { "extensions": { (EXTENSION): {} } },
            "io.modelcontextprotocol/protocolVersion": VERSION,
            "io.modelcontextprotocol/clientInfo": { "name": "Chausar", "version": env!("CARGO_PKG_VERSION") },
        });
        if let Some(name) = params["name"].as_str() {
            headers.insert(
                "mcp-name",
                routing::encode(name, &reqwest::header::HeaderName::from_static("mcp-name"), &mut 0)?,
            );
        }
        headers.insert("mcp-method", HeaderValue::from_static(method));
        let request = self
            .http
            .post(self.url.clone())
            .headers(self.headers.clone())
            .headers(headers)
            .json(&json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}));
        self.ctx.read(|db| current(db, &self.server.workspace_id, &self.server.id, self.epoch).map(drop))?;
        before()?;
        let response = request.send().await.map_err(|_| unavailable())?;
        let status = response.status();
        if status.as_u16() == 401 || status.as_u16() == 403 {
            return Err(self.server.require_sign_in());
        }
        if matches!(status.as_u16(), 408 | 429) || status.is_server_error() {
            return Err(unavailable());
        }
        let reply = match response_body(response).await {
            Ok(reply) => reply,
            Err(_) if method == "server/discover" && matches!(status.as_u16(), 400 | 404) => {
                return Ok(Value::Null);
            }
            Err(error) => return Err(error),
        };
        let code = reply.pointer("/error/code").and_then(Value::as_i64);
        match code {
            Some(-32601 | -32022) if method == "server/discover" => return Ok(Value::Null),
            None if method == "server/discover" && matches!(status.as_u16(), 400 | 404) => {
                return Ok(Value::Null);
            }
            Some(-32025) => return Err(unavailable()),
            Some(-32602 | -32026) if method == "events/poll" && params["cursor"].is_string() => {
                return Err(super::stale_cursor());
            }
            Some(-32602) => return Err(Error::invalid("The MCP server rejected the event arguments.")),
            Some(-32023 | -32026) => return Err(server_changed()),
            Some(-32024) => return Err(Error::new(Code::Denied, "The MCP server refused event access.")),
            _ => {}
        }
        if !status.is_success()
            || reply["jsonrpc"] != "2.0"
            || reply["id"] != 1
            || reply.get("method").is_some()
            || reply.get("error").is_some()
        {
            return Err(invalid_reply());
        }
        reply.get("result").cloned().ok_or_else(invalid_reply)
    }
}

pub(super) fn redact(value: Value, hidden: &[String]) -> Value {
    match value {
        Value::String(mut text) => {
            for secret in hidden {
                text = text.replace(secret, "[redacted]");
            }
            Value::String(text)
        }
        Value::Array(items) => Value::Array(items.into_iter().map(|item| redact(item, hidden)).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .into_iter()
                .filter_map(|(key, value)| {
                    if hidden.iter().any(|secret| key.contains(secret)) {
                        return None;
                    }
                    let value = if chausar_kernel::shown::secret_field(&key) {
                        json!("[redacted]")
                    } else {
                        redact(value, hidden)
                    };
                    Some((key, value))
                })
                .collect(),
        ),
        other => other,
    }
}

fn unavailable() -> Error {
    Error::unavailable("Could not read MCP events. Try again.")
}

async fn response_body(mut response: reqwest::Response) -> Result<Value> {
    let stream = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.split(';').next())
        .is_some_and(|h| h.trim().eq_ignore_ascii_case("text/event-stream"));
    if stream {
        let mut events = legacy_sse::Events::new(response, LIMIT, Some(LIMIT));
        while let Some((_, data)) = events.next().await.map_err(|e| match e {
            legacy_sse::WireError::Limit => too_large(),
            _ => unavailable(),
        })? {
            let value: Value = serde_json::from_slice(&data).map_err(|_| invalid_reply())?;
            if value["id"] == 1 {
                return Ok(value);
            }
        }
        return Err(invalid_reply());
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| unavailable())? {
        if body.len() + chunk.len() > LIMIT {
            return Err(too_large());
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body).map_err(|_| invalid_reply())
}

fn too_large() -> Error {
    Error::unavailable("The MCP event response is too large.")
}
