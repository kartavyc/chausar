//! The 2024-11-05 HTTP transport. A single GET carries server messages and
//! tells us where to POST. Losing that stream ends the session.

use super::{
    McpServer, REMOTE_TIMEOUT, START_TIMEOUT, dispatch, progress, restrictions::Live, result::WIRE_LIMIT,
};
use axum::body::Bytes;
use chausar_kernel::{Error, Result, Secret};
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue};
use reqwest::{Client, Response, StatusCode};
use rmcp::model::{ClientJsonRpcMessage, ServerJsonRpcMessage};
use rmcp::service::ClientInitializeError;
use rmcp::{RoleClient, transport::Transport};
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;
use url::Url;

const MAX_ENDPOINT: usize = 8 * 1024;
const MAX_POSTS: usize = 16;

#[derive(Debug)]
pub(super) enum WireError {
    Closed,
    Http(StatusCode),
    Invalid,
    Limit,
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Closed => f.write_str("MCP connection closed"),
            Self::Http(status) => write!(f, "MCP HTTP {}", status.as_u16()),
            Self::Invalid => f.write_str("Invalid MCP message"),
            Self::Limit => f.write_str("MCP transport limit reached"),
        }
    }
}

impl std::error::Error for WireError {}

fn unavailable(s: &McpServer) -> Error {
    Error::unavailable(format!("Could not reach {}.", s.title))
}

pub(super) fn initialize_error(s: &McpServer, e: ClientInitializeError) -> Error {
    if matches!(e, ClientInitializeError::TransportError { error, .. }
        if matches!(error.error.downcast_ref::<WireError>(), Some(WireError::Http(StatusCode::UNAUTHORIZED))))
    {
        s.require_sign_in().recovery("Use sign in on this server in Connections.")
    } else {
        unavailable(s)
    }
}

pub(super) async fn connect(
    server: &McpServer,
    address: &str,
    headers: HashMap<HeaderName, HeaderValue>,
    oauth: Option<Secret>,
    live: Live,
) -> Result<LegacySse> {
    let address = Url::parse(address).map_err(|_| unavailable(server))?;
    let host = address.host_str().ok_or_else(|| unavailable(server))?.trim_matches(['[', ']']);
    // This is the address the owner added. Pin its resolution within this session so
    // the server's endpoint event cannot cause a fresh lookup for the POSTs.
    let guard = chausar_net::Guard { allowed_hosts: vec![host.to_owned()], allow_private: false };
    let addresses = chausar_net::resolve(&address, &guard).await.map_err(|_| unavailable(server))?;
    let http = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .no_proxy()
        .pool_max_idle_per_host(0)
        .connect_timeout(START_TIMEOUT)
        .resolve_to_addrs(host, &addresses)
        .build()
        .map_err(|_| unavailable(server))?;

    let mut post_headers = HeaderMap::new();
    for (name, value) in headers {
        // Neither custom headers nor the endpoint event may change the request's authority,
        // framing or transport. Routing headers for the configured server travel as usual.
        if matches!(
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
                | "last-event-id"
        ) {
            return Err(unavailable(server));
        }
        post_headers.insert(name, value);
    }
    if let Some(token) = oauth {
        let mut value = HeaderValue::from_str(&format!("Bearer {}", token.expose()))
            .map_err(|_| server.require_sign_in())?;
        if post_headers.contains_key(AUTHORIZATION) {
            return Err(server.require_sign_in());
        }
        value.set_sensitive(true);
        post_headers.insert(AUTHORIZATION, value);
    }
    let carries_secrets = !post_headers.is_empty();
    let mut get_headers = post_headers.clone();
    get_headers.insert(ACCEPT, HeaderValue::from_static("text/event-stream"));
    post_headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    live.check()?;
    let response =
        http.get(address.clone()).headers(get_headers).send().await.map_err(|_| unavailable(server))?;
    if response.status() == StatusCode::UNAUTHORIZED {
        return Err(server.require_sign_in().recovery("Use sign in on this server in Connections."));
    }
    let sse = response.headers().get(CONTENT_TYPE).and_then(|h| h.to_str().ok()).is_some_and(|h| {
        h.split(';').next().is_some_and(|kind| kind.trim().eq_ignore_ascii_case("text/event-stream"))
    });
    if response.status() != StatusCode::OK || !sse {
        return Err(unavailable(server));
    }
    let mut events = Events::new(response, WIRE_LIMIT, None);
    let endpoint = match events.next().await {
        Ok(Some((Kind::Endpoint, data))) => posting_address(&address, &data),
        _ => None,
    }
    .ok_or_else(|| unavailable(server))?;
    if carries_secrets {
        chausar_net::secret::may_carry(&endpoint)?;
    }
    Ok(LegacySse {
        events: Some(events),
        http,
        endpoint,
        headers: post_headers,
        posts: Arc::new(Semaphore::new(MAX_POSTS)),
        stop: CancellationToken::new(),
        live,
    })
}

fn posting_address(base: &Url, data: &[u8]) -> Option<Url> {
    if data.is_empty()
        || data.len() > MAX_ENDPOINT
        || data.iter().any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
    {
        return None;
    }
    let uri = base.join(std::str::from_utf8(data).ok()?).ok()?;
    (uri.scheme() == base.scheme()
        && uri.origin() == base.origin()
        && uri.username().is_empty()
        && uri.password().is_none()
        && uri.fragment().is_none())
    .then_some(uri)
}

pub(super) struct LegacySse {
    events: Option<Events>,
    http: Client,
    endpoint: Url,
    headers: HeaderMap,
    posts: Arc<Semaphore>,
    stop: CancellationToken,
    live: Live,
}

impl LegacySse {
    pub(super) fn stop_token(&self) -> CancellationToken {
        self.stop.clone()
    }
}

impl Transport<RoleClient> for LegacySse {
    type Error = WireError;

    fn send(
        &mut self,
        item: ClientJsonRpcMessage,
    ) -> impl Future<Output = Result<(), WireError>> + Send + 'static {
        let http = self.http.clone();
        let endpoint = self.endpoint.clone();
        let headers = self.headers.clone();
        let posts = self.posts.clone();
        let stop = self.stop.clone();
        let live = self.live.clone();
        async move {
            let _permit = posts.try_acquire_owned().map_err(|_| WireError::Limit)?;
            let body = serde_json::to_vec(&item).map_err(|_| WireError::Invalid)?;
            if body.len() > WIRE_LIMIT {
                return Err(WireError::Limit);
            }
            // Some servers acknowledge the POST only after streaming the tool result.
            let timeout =
                if dispatch::handoff(&item).is_some() { progress::HTTP_TIMEOUT } else { REMOTE_TIMEOUT };
            let request = http.post(endpoint).headers(headers).body(body).timeout(timeout);
            let response = tokio::select! {
                biased;
                _ = stop.cancelled() => return Err(WireError::Closed),
                response = async move {
                    live.check_send(dispatch::handoff(&item)).map_err(|_| WireError::Closed)?;
                    request.send().await.map_err(|_| WireError::Closed)
                } => response?,
            };
            // Replies arrive only on the stream. Ignore the POST response body and never replay.
            if response.status().is_success() { Ok(()) } else { Err(WireError::Http(response.status())) }
        }
    }

    async fn receive(&mut self) -> Option<ServerJsonRpcMessage> {
        let events = self.events.as_mut()?;
        let message = match events.next().await {
            Ok(Some((Kind::Message, data))) => serde_json::from_slice(&data).ok(),
            // A second endpoint event cannot change where we are allowed to POST.
            _ => None,
        };
        if message.is_none() {
            self.stop.cancel();
            self.events = None;
        }
        message
    }

    async fn close(&mut self) -> Result<(), WireError> {
        self.stop.cancel();
        self.events.take();
        Ok(())
    }
}

#[derive(Clone, Copy, Default)]
pub(super) enum Kind {
    #[default]
    Message,
    Endpoint,
    Ignored,
}

pub(super) struct Events {
    response: Response,
    chunk: Bytes,
    line: Vec<u8>,
    data: Vec<u8>,
    kind: Kind,
    first_line: bool,
    skip_lf: bool,
    event_bytes: usize,
    max_event: usize,
    remaining: Option<usize>,
}

impl Events {
    pub(super) fn new(response: Response, max_event: usize, remaining: Option<usize>) -> Self {
        Self {
            response,
            chunk: Bytes::new(),
            line: Vec::new(),
            data: Vec::new(),
            kind: Kind::default(),
            first_line: true,
            skip_lf: false,
            event_bytes: 0,
            max_event,
            remaining,
        }
    }

    fn consume(&mut self, bytes: usize) -> Result<(), WireError> {
        if let Some(left) = &mut self.remaining {
            *left = left.checked_sub(bytes).ok_or(WireError::Limit)?;
        }
        Ok(())
    }

    // Keep all partial input here so polling receive alongside outgoing messages is safe.
    pub(super) async fn next(&mut self) -> Result<Option<(Kind, Vec<u8>)>, WireError> {
        loop {
            if self.chunk.is_empty() {
                let Some(chunk) = self.response.chunk().await.map_err(|_| WireError::Closed)? else {
                    return Ok(None);
                };
                self.chunk = chunk;
                continue;
            }
            if std::mem::take(&mut self.skip_lf) && self.chunk[0] == b'\n' {
                self.consume(1)?;
                let _ = self.chunk.split_to(1);
                continue;
            }
            let end = self.chunk.iter().position(|b| matches!(b, b'\r' | b'\n'));
            let len = end.unwrap_or(self.chunk.len());
            self.consume(len + usize::from(end.is_some()))?;
            if self.event_bytes + self.line.len() + len > self.max_event {
                return Err(WireError::Limit);
            }
            self.line.extend_from_slice(&self.chunk.split_to(len));
            if end.is_none() {
                continue;
            }
            self.skip_lf = self.chunk.split_to(1)[0] == b'\r';
            let line = if std::mem::take(&mut self.first_line) {
                self.line.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&self.line)
            } else {
                &self.line
            };
            if line.is_empty() {
                self.event_bytes = 0;
                self.line.clear();
                let kind = std::mem::take(&mut self.kind);
                if self.data.pop().is_some() && !matches!(kind, Kind::Ignored) {
                    return Ok(Some((kind, std::mem::take(&mut self.data))));
                }
                self.data.clear();
                continue;
            }
            if !line.starts_with(b":") {
                self.event_bytes += self.line.len() + 1;
                let colon = line.iter().position(|&b| b == b':');
                let (name, value) = match colon {
                    Some(at) => (&line[..at], &line[at + 1..]),
                    None => (line, &[][..]),
                };
                let value = value.strip_prefix(b" ").unwrap_or(value);
                match name {
                    b"event" => {
                        self.kind = match value {
                            _ if self.remaining.is_some() => Kind::Message,
                            b"" | b"message" => Kind::Message,
                            b"endpoint" => Kind::Endpoint,
                            _ => Kind::Ignored,
                        }
                    }
                    b"data" => {
                        self.data.extend_from_slice(value);
                        self.data.push(b'\n');
                    }
                    _ => {}
                }
            }
            self.line.clear();
        }
    }
}
