use super::{PREFIX, Parameters};
use crate::mcp::{CALL_TIMEOUT, Client, McpServer, McpTool, Transport, dispatch, get, restrictions::Live};
use chausar_kernel::{Ctx, Effect, db::Db};
use reqwest::header::{HeaderName, HeaderValue};
use rmcp::model::{
    CallToolRequest, CallToolRequestParams, CallToolResult, CancelledNotificationParam, ClientJsonRpcMessage,
    ClientRequest, RequestId, ServerResult,
};
use rmcp::service::{Peer, PeerRequestOptions};
use rmcp::transport::common::client_side_sse::BoxedSseResponse;
use rmcp::transport::streamable_http_client::{
    StreamableHttpClient, StreamableHttpError, StreamableHttpPostResponse, StreamableHttpResponseLimits,
};
use rmcp::{RoleClient, ServiceError};
use std::collections::HashMap;
use std::sync::Arc;

type Headers = HashMap<HeaderName, HeaderValue>;
type HttpError = StreamableHttpError<reqwest::Error>;

/// Request extensions stay in process. Cloning or queueing an MCP request
/// carries its own values to the POST without sharing them with another call.
#[derive(Clone)]
struct Invocation {
    db: Db,
    workspace: String,
    server_id: String,
    uri: String,
    tool: String,
    access: Option<String>,
    definition: String,
    effect: Effect,
    headers: Headers,
}

impl Invocation {
    fn current(&self, uri: &str) -> bool {
        uri == self.uri
            && self
                .db
                .read(|db| {
                    let s = get(db, &self.workspace, &self.server_id)?;
                    Ok(s.available()
                        && matches!(&s.transport, Transport::Http { url, legacy_sse: false, .. } if url == uri)
                        && s.tools.iter().any(|t| {
                            t.tool == self.tool
                                && t.access_id == self.access
                                && t.definition == self.definition
                                && t.effect == self.effect
                        }))
                })
                .unwrap_or(false)
    }
}

pub(in crate::mcp) async fn call(
    client: &Client,
    ctx: &Ctx,
    s: &McpServer,
    t: &McpTool,
    request: CallToolRequestParams,
    parameters: Option<&Parameters<'_>>,
    pending: &dispatch::Pending,
) -> Result<CallToolResult, ServiceError> {
    let mut request = CallToolRequest::new(request);
    pending.attach(&mut request);
    if let Some(parameters) = parameters.filter(|p| !p.values.is_empty()) {
        request.extensions.insert(Invocation {
            db: ctx.k.db().clone(),
            workspace: s.workspace_id.clone(),
            server_id: s.id.clone(),
            uri: parameters.url.to_owned(),
            tool: t.tool.clone(),
            access: t.access_id.clone(),
            definition: t.definition.clone(),
            effect: t.effect,
            headers: parameters.headers().collect(),
        });
    }
    let handle = client
        .peer()
        .send_cancellable_request(
            ClientRequest::CallToolRequest(request),
            PeerRequestOptions::with_timeout(CALL_TIMEOUT),
        )
        .await?;
    let mut cancel = CancelOnDrop(client.peer().clone(), Some(handle.id.clone()));
    let result = handle.await_response().await;
    cancel.1 = None;
    // Keep the peer helper's treatment of contentless replies.
    match result? {
        ServerResult::CallToolResult(result) => Ok(result),
        ServerResult::EmptyResult(_) => {
            let mut result = CallToolResult::default();
            result.result_type = None;
            Ok(result)
        }
        ServerResult::TaskAckResult(ack) => {
            let mut result = CallToolResult::default();
            result.result_type = Some(ack.result_type);
            result.meta = ack.meta;
            Ok(result)
        }
        ServerResult::CustomResult(custom) if custom.0.as_object().is_some_and(|o| o.len() == 1) => {
            let mut result = CallToolResult::default();
            let meta = custom.0.get("_meta").ok_or(ServiceError::UnexpectedResponse)?;
            result.result_type = None;
            result.meta =
                Some(serde_json::from_value(meta.clone()).map_err(|_| ServiceError::UnexpectedResponse)?);
            Ok(result)
        }
        _ => Err(ServiceError::UnexpectedResponse),
    }
}

/// Dropping a pending call should still notify the peer, as with Peer::call_tool.
struct CancelOnDrop(Peer<RoleClient>, Option<RequestId>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if let Some(id) = self.1.take() {
            let peer = self.0.clone();
            tokio::spawn(async move {
                let _ = peer.notify_cancelled(CancelledNotificationParam::new(Some(id), None)).await;
            });
        }
    }
}

fn is_routing(name: &HeaderName) -> bool {
    name.as_str().starts_with(PREFIX)
}

#[derive(Clone)]
pub(in crate::mcp) struct HttpClient {
    http: reqwest::Client,
    /// Keep these even when the SDK makes a conflicting guess from its cache.
    configured: Arc<Headers>,
    live: Live,
}

impl HttpClient {
    pub(in crate::mcp) fn new(http: reqwest::Client, headers: &Headers, live: Live) -> Self {
        let configured = headers
            .iter()
            .filter(|(name, _)| is_routing(name))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        Self { http, configured: Arc::new(configured), live }
    }

    fn check(&self) -> Result<(), HttpError> {
        self.live.check().map_err(|err| StreamableHttpError::UnexpectedServerResponse(err.message.into()))
    }
}

impl StreamableHttpClient for HttpClient {
    type Error = reqwest::Error;

    async fn post_message(
        &self,
        uri: Arc<str>,
        message: ClientJsonRpcMessage,
        session: Option<Arc<str>>,
        auth: Option<String>,
        headers: Headers,
    ) -> Result<StreamableHttpPostResponse, HttpError> {
        self.post_message_with_response_limits(uri, message, session, auth, headers, Default::default()).await
    }

    async fn post_message_with_max_sse_event_size(
        &self,
        uri: Arc<str>,
        message: ClientJsonRpcMessage,
        session: Option<Arc<str>>,
        auth: Option<String>,
        headers: Headers,
        max_sse_event_size: usize,
    ) -> Result<StreamableHttpPostResponse, HttpError> {
        let mut limits = StreamableHttpResponseLimits::default();
        limits.max_sse_event_size = max_sse_event_size;
        self.post_message_with_response_limits(uri, message, session, auth, headers, limits).await
    }

    async fn post_message_with_response_limits(
        &self,
        uri: Arc<str>,
        message: ClientJsonRpcMessage,
        session: Option<Arc<str>>,
        auth: Option<String>,
        mut headers: Headers,
        limits: StreamableHttpResponseLimits,
    ) -> Result<StreamableHttpPostResponse, HttpError> {
        // The SDK also generates routing headers on newer protocol versions.
        // Only the reviewed invocation may supply these values.
        headers.retain(|name, _| !is_routing(name));
        headers.extend(self.configured.iter().map(|(k, v)| (k.clone(), v.clone())));
        if let ClientJsonRpcMessage::Request(r) = &message
            && let ClientRequest::CallToolRequest(call) = &r.request
            && let Some(routing) = call.extensions.get::<Invocation>()
        {
            if !routing.current(&uri) || routing.headers.keys().any(|name| headers.contains_key(name)) {
                return Err(StreamableHttpError::UnexpectedServerResponse(
                    "The tool's routing changed.".into(),
                ));
            }
            headers.extend(routing.headers.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
        self.live
            .check_send(dispatch::handoff(&message))
            .map_err(|err| StreamableHttpError::UnexpectedServerResponse(err.message.into()))?;
        self.http.post_message_with_response_limits(uri, message, session, auth, headers, limits).await
    }

    async fn get_stream(
        &self,
        uri: Arc<str>,
        session: Option<Arc<str>>,
        last_id: Option<String>,
        auth: Option<String>,
        headers: Headers,
    ) -> Result<BoxedSseResponse, HttpError> {
        self.check()?;
        self.http.get_stream(uri, session, last_id, auth, headers).await
    }

    async fn get_stream_with_max_sse_event_size(
        &self,
        uri: Arc<str>,
        session: Option<Arc<str>>,
        last_id: Option<String>,
        auth: Option<String>,
        headers: Headers,
        limit: usize,
    ) -> Result<BoxedSseResponse, HttpError> {
        self.check()?;
        self.http.get_stream_with_max_sse_event_size(uri, session, last_id, auth, headers, limit).await
    }

    async fn delete_session(
        &self,
        uri: Arc<str>,
        session: Arc<str>,
        auth: Option<String>,
        headers: Headers,
    ) -> Result<(), HttpError> {
        self.check()?;
        self.http.delete_session(uri, session, auth, headers).await
    }
}
