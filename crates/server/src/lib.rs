//! The engine's doors. Every client speaks the same protocol, described in `docs/protocol.md`.
//!
//! - `GET /rpc` WebSocket: `{id, op, input, workspace}` in; `{id, ok}` or `{id, error}` out; plus
//!   `{event}` (durable, replayable from a sequence) and `{signal}` (live only) once subscribed.
//! - `POST /api/op/{name}` for scripts and one-off calls.
//! - Feature routes (`/mcp`, `/hooks`, `/files`) come from `Routes` implementations.
//! - `POST /api/pair` turns a one-time code into a device token (see `devices`).
//! - Every request passes the Host and Origin checks in `guard`; the engine listens only on this
//!   computer unless `allow_remote` is set.

mod account;
mod audit_forwarding;
pub use account::{clear_restored_account_credentials, desktop_scope as desktop_account_scope};
mod client_requests;
pub mod desktop_questions;
pub use client_requests::{RoutineScriptAgent, admit_client_request, check_client_request};
pub mod devices;
pub use devices::connections::ConnectionGuard;
mod follow_ups;
pub mod guard;
pub mod headers;
pub mod market_preview;
mod mcp_client;
pub use mcp_client::{MCP_REQUEST_PREFIX, McpTaskWork, mcp_run_current};
pub mod moving;
mod openai;
pub use openai::{MODEL_CHAT_PREFIX, ModelClientWork};
mod protocol;
pub mod pwa;
mod remote_parity;
pub mod resources;
mod routine_feed;
pub use routine_feed::RoutineCalendar;
mod saved_signins;
pub mod script_access;
pub mod servers;
pub mod teammates;
pub mod tls;
pub mod transfer;
pub mod web_photo;
pub mod workers;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chausar_kernel::{Actor, Code, Error, Kernel, Migration, Module, Result, Setup};
use futures::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::{broadcast, mpsc};

/// Extra HTTP routes contributed by a feature crate.
pub trait Routes: Send + Sync {
    fn routes(&self, k: &Kernel) -> Router;
}

/// Who is knocking: the actor, and the paired device if it is one (so a revoke can close it).
#[derive(Debug, Clone)]
pub struct Admitted {
    pub actor: Actor,
    pub device: Option<String>,
}
/// Who may connect. The owner token is created on first start and readable only by this user.
pub trait Gate: Send + Sync {
    /// The actor behind a bearer token, or `None`.
    fn admit(&self, k: &Kernel, token: &str) -> Option<Admitted>;
    /// A panel token must never work on the general API or WebSocket.
    fn admit_panel(&self, _k: &Kernel, _token: &str) -> Option<Admitted> {
        None
    }
}
pub struct OwnerToken(pub String);
impl Gate for OwnerToken {
    fn admit(&self, _: &Kernel, token: &str) -> Option<Admitted> {
        use sha2::{Digest, Sha256};
        // Compare digests so timing says nothing about the token.
        (!devices::model_keys::scoped_token(token)
            && Sha256::digest(token.as_bytes()) == Sha256::digest(self.0.as_bytes()))
        .then_some(Admitted { actor: Actor::Owner, device: None })
    }
}

/// The server's own tables and operations: devices and pairing, other engines, workspace
/// transfer, machine resources and test work. List it in the engine assembly.
#[derive(Default)]
pub struct ServerModule {
    pub sessions: Arc<devices::Sessions>,
    pub reach: Arc<devices::Reach>,
    tickets: Arc<remote_parity::TicketState>,
}
#[async_trait::async_trait]
impl Module for ServerModule {
    fn name(&self) -> &'static str {
        "server"
    }
    fn migrations(&self) -> Vec<Migration> {
        vec![
            Migration { module: "account", version: 1, sql: include_str!("account/account.sql") },
            Migration { module: "account", version: 2, sql: include_str!("account/deletion.sql") },
            Migration { module: "server", version: 1, sql: include_str!("server.sql") },
            Migration { module: "server", version: 2, sql: include_str!("server_2.sql") },
            // The lifecycles of other engines and of work given to them, under a name of their own.
            Migration { module: "servers", version: 1, sql: include_str!("servers_1.sql") },
            Migration { module: "server", version: 3, sql: teammates::MIGRATION },
            Migration { module: "server", version: 4, sql: devices::teams::MIGRATION },
            Migration { module: "server", version: 5, sql: include_str!("server_5.sql") },
            Migration { module: "server", version: 6, sql: include_str!("server_6.sql") },
            Migration { module: "server", version: 7, sql: include_str!("server_7.sql") },
            Migration { module: "server", version: 8, sql: include_str!("server_8.sql") },
            Migration { module: "server", version: 9, sql: include_str!("server_9.sql") },
            Migration { module: "server", version: 10, sql: include_str!("server_10.sql") },
            Migration { module: "server", version: 11, sql: include_str!("server_11.sql") },
            Migration { module: "server", version: 12, sql: devices::AGENT_ACCESS },
            Migration { module: "server", version: 13, sql: include_str!("server_13.sql") },
            Migration { module: "server", version: 14, sql: include_str!("server_14.sql") },
            Migration { module: "server", version: 15, sql: include_str!("server_15.sql") },
            Migration { module: "server", version: 16, sql: include_str!("server_16.sql") },
            Migration { module: "server", version: 17, sql: include_str!("server_17.sql") },
            Migration { module: "server", version: 18, sql: include_str!("server_18.sql") },
            Migration { module: "server", version: 19, sql: include_str!("server_19.sql") },
            Migration { module: "server", version: 20, sql: include_str!("server_20.sql") },
            Migration { module: "server", version: 21, sql: include_str!("server_21.sql") },
            Migration { module: "server", version: 22, sql: include_str!("server_22.sql") },
            Migration { module: "server", version: 23, sql: include_str!("server_23.sql") },
            Migration { module: "server", version: 24, sql: include_str!("server_24.sql") },
            Migration { module: "server", version: 25, sql: include_str!("server_25.sql") },
            Migration { module: "server", version: 26, sql: include_str!("server_26.sql") },
            Migration { module: "follow_ups", version: 1, sql: follow_ups::MIGRATION },
        ]
    }
    fn register(&self, s: &mut Setup) {
        s.provide(self.sessions.clone());
        s.provide(self.reach.clone());
        s.provide(self.tickets.clone());
        s.people(teammates::theirs);
        devices::register(s, self.sessions.clone(), self.reach.clone());
        account::register(s, self.sessions.clone());
        audit_forwarding::register(s);
        mcp_client::callback::register(s);
        follow_ups::register(s);
        resources::register(s);
        routine_feed::register(s);
        servers::register(s);
        remote_parity::register(s, self.tickets.clone());
        transfer::register(s);
    }
    async fn start(&self, k: &Kernel) -> Result<()> {
        account::on_start(k)?;
        devices::chrome::on_start(k)?;
        devices::scim::on_start(k)?;
        let k = k.clone();
        tokio::spawn(async move { moving::settle(&k).await });
        Ok(())
    }
    /// Powers that arrived switched off: consents, shared links, candidates' pages.
    fn waking(
        &self,
        c: &chausar_kernel::rusqlite::Connection,
        ws: &str,
    ) -> Result<Option<Vec<chausar_kernel::hold::Waking>>> {
        transfer::waking(c, ws).map(Some)
    }
    fn wake(&self, tx: &chausar_kernel::Tx, ws: &str, keep: &chausar_kernel::hold::Keep) -> Result<()> {
        transfer::wake(tx, ws, keep)
    }
}
/// Read or create the owner token in the engine's home.
pub fn owner_token(k: &Kernel) -> Result<String> {
    let path = k.home().root().join("owner.token");
    if let Ok(t) = std::fs::read_to_string(&path)
        && t.trim().len() >= 32
    {
        return Ok(t.trim().to_string());
    }
    let token = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    std::io::Write::write_all(&mut opts.open(&path)?, token.as_bytes())?;
    Ok(token)
}

#[derive(Clone)]
pub struct App {
    pub k: Kernel,
    pub gate: Arc<dyn Gate>,
}
impl App {
    /// The actor behind a request, from `Authorization: Bearer`.
    pub fn who(&self, headers: &HeaderMap) -> Result<Actor, ApiError> {
        Ok(self.admitted(headers)?.actor)
    }

    fn admitted(&self, headers: &HeaderMap) -> Result<Admitted, ApiError> {
        headers
            .get(header::AUTHORIZATION)
            .and_then(|h| h.to_str().ok())
            .and_then(|h| h.strip_prefix("Bearer "))
            .and_then(|t| {
                if guard::panel(headers) {
                    self.gate.admit_panel(&self.k, t)
                } else {
                    self.gate.admit(&self.k, t)
                }
            })
            .ok_or_else(|| {
                ApiError(Error::new(Code::AuthRequired, "This device is not connected to Chausar."))
            })
    }
}

pub struct ApiError(pub Error);
impl From<Error> for ApiError {
    fn from(e: Error) -> Self {
        ApiError(e)
    }
}
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = match self.0.code {
            Code::InvalidInput => StatusCode::BAD_REQUEST,
            Code::NotFound => StatusCode::NOT_FOUND,
            Code::Conflict | Code::NotAllowedNow | Code::Uncertain => StatusCode::CONFLICT,
            Code::Denied | Code::ApprovalRequired | Code::BudgetExceeded => StatusCode::FORBIDDEN,
            Code::AuthRequired => StatusCode::UNAUTHORIZED,
            Code::RateLimited => StatusCode::TOO_MANY_REQUESTS,
            Code::Missing | Code::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
            Code::Timeout => StatusCode::GATEWAY_TIMEOUT,
            Code::Cancelled | Code::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        };
        (status, Json(json!({ "error": public(self.0) }))).into_response()
    }
}
/// Log the private detail and strip it from what leaves the engine.
fn public(mut e: Error) -> Error {
    if let Some(d) = e.detail.take() {
        tracing::warn!(code = ?e.code, detail = %d, "{}", e.message);
    }
    e
}

pub struct Config {
    pub addr: SocketAddr,
    /// Built UI to serve at `/`. Without one, `/` is the built-in status and pairing page.
    pub ui: Option<PathBuf>,
    /// Development servers allowed to call across origins.
    pub origins: Vec<String>,
    /// Host names this engine answers to besides IP addresses and `localhost`.
    pub hosts: Vec<String>,
    /// Listen on addresses other computers can reach. Off unless asked for.
    pub allow_remote: bool,
    /// Expose the opt-in OpenAI-compatible bot API.
    pub openai_compat: bool,
    /// Expose the opt-in MCP client task API on a loopback listener.
    pub mcp_client: bool,
    /// Certificate chain and private key (PEM) to serve HTTPS directly.
    pub tls: Option<(PathBuf, PathBuf)>,
}
impl Config {
    pub fn local(addr: SocketAddr) -> Self {
        Self {
            addr,
            ui: None,
            origins: vec![],
            hosts: vec![],
            allow_remote: false,
            openai_compat: false,
            mcp_client: false,
            tls: None,
        }
    }
}

pub fn router(app: App, extra: &[Box<dyn Routes>], cfg: &Config) -> Router {
    let limit = Arc::new(guard::RateLimit::pairing());
    let mut r = Router::new()
        .route("/rpc", get(rpc))
        .route(
            "/api/op/{name}",
            post(one_call).layer(axum::middleware::from_fn(saved_signins::ordinary_http)),
        )
        .route("/api/shutdown", post(shutdown))
        .route("/health", get(|| async { Json(json!({ "ok": true, "version": chausar_kernel::VERSION })) }))
        .route(saved_signins::PATH, axum::routing::any(|| async { StatusCode::NOT_FOUND }))
        .with_state(app.clone())
        .merge(
            Router::new()
                .route("/api/pair", post(devices::pair))
                .route("/api/pair/preview", post(devices::invites::preview))
                .layer(DefaultBodyLimit::max(4096))
                .layer(axum::middleware::map_response(|mut r: axum::response::Response| async move {
                    r.headers_mut().insert(
                        axum::http::header::CACHE_CONTROL,
                        axum::http::HeaderValue::from_static("no-store"),
                    );
                    r
                }))
                .with_state((app.clone(), limit)),
        )
        .merge(devices::scim::routes(app.k.clone()))
        .merge(pwa::routes(cfg.ui.clone()))
        .merge(transfer::http::routes(app.clone()));
    if cfg.addr.ip().is_loopback() {
        r = r.merge(
            Router::new()
                .route("/api/routine-calendar/{workspace}/{file}", get(routine_feed::get))
                .with_state(app.clone()),
        );
    }
    if cfg.openai_compat {
        r = r.merge(openai::routes(app.k.clone(), cfg.addr.ip().is_loopback()));
    }
    if cfg.mcp_client && cfg.addr.ip().is_loopback() {
        r = r.merge(mcp_client::routes(app.k.clone()));
    }
    for x in extra {
        r = r.merge(x.routes(&app.k));
    }
    if let Some(ui) = &cfg.ui {
        r = r.fallback_service(
            tower_http::services::ServeDir::new(ui).fallback(get(pwa::index_handler(ui.clone()))),
        );
    }
    let allowed = Arc::new(guard::Allowed { hosts: cfg.hosts.clone(), origins: cfg.origins.clone() });
    let origins: Vec<_> = cfg
        .origins
        .iter()
        .map(String::as_str)
        .chain(guard::DESKTOP_ORIGINS)
        .filter_map(|o| o.parse().ok())
        .collect();
    r.layer(DefaultBodyLimit::max(512 * 1024 * 1024))
        .layer(
            tower_http::cors::CorsLayer::new()
                .allow_origin(origins)
                .allow_methods(tower_http::cors::Any)
                .allow_headers(tower_http::cors::Any),
        )
        .layer(axum::middleware::from_fn_with_state(allowed, guard::check))
        .layer(axum::middleware::from_fn(headers::guard))
}

/// Refuse to listen beyond this computer unless asked, and say how.
pub fn check_reach(cfg: &Config) -> Result<()> {
    if cfg.openai_compat && !cfg.addr.ip().is_loopback() {
        return Err(Error::invalid("The OpenAI-compatible API requires a loopback address.")
            .recovery("Use --addr 127.0.0.1:4680 or turn off --openai-compat."));
    }
    if cfg.mcp_client && !cfg.addr.ip().is_loopback() {
        return Err(Error::invalid("The MCP client API requires a loopback address.")
            .recovery("Start Chausar with --addr 127.0.0.1:4680."));
    }
    if !cfg.addr.ip().is_loopback() && !cfg.allow_remote {
        return Err(Error::invalid(format!("Chausar would be reachable from other computers at {}.", cfg.addr))
            .recovery("Listen on 127.0.0.1, or turn remote access on deliberately with --allow-remote (and use TLS or a tunnel)."));
    }
    Ok(())
}

/// Serve until the kernel stops. Returns the bound address through `ready`.
pub async fn serve(
    app: App,
    extra: Vec<Box<dyn Routes>>,
    cfg: Config,
    ready: impl FnOnce(SocketAddr),
) -> Result<()> {
    check_reach(&cfg)?;
    let acceptor = match &cfg.tls {
        Some((cert, key)) => Some(tls::acceptor(cert, key)?),
        None => None,
    };
    let listener = tokio::net::TcpListener::bind(cfg.addr).await.map_err(|e| {
        Error::unavailable(format!("Port {} is already in use.", cfg.addr.port()))
            .recovery("Stop whatever is using it, or choose another port with --addr.")
            .detail(e)
    })?;
    let local = listener.local_addr()?;
    if let Some(reach) = app.k.ext::<devices::Reach>() {
        let scheme = if acceptor.is_some() { "https" } else { "http" };
        let origin = format!("{scheme}://{local}");
        let loopback = local.ip().is_loopback();
        *reach.hosts.write().unwrap_or_else(|p| p.into_inner()) = cfg.hosts.clone();
        *reach.url.write().unwrap_or_else(|p| p.into_inner()) = Some(origin.clone());
        *reach.client_endpoints.write().unwrap_or_else(|p| p.into_inner()) =
            devices::model_keys::ClientEndpoints {
                mcp: (loopback && cfg.mcp_client).then(|| format!("{origin}{}", mcp_client::PATH)),
                model: (loopback && cfg.openai_compat).then(|| format!("{origin}/v1")),
            };
    }
    let stop = app.k.stopping();
    let private = match saved_signins::transport::bind(app.clone(), local, stop.child_token()).await {
        Ok(private) => Some(private),
        Err(error) => {
            tracing::warn!(%error, "saved sign-in listener unavailable");
            None
        }
    };
    let r = router(app, &extra, &cfg);
    ready(local);
    let ordinary = async move {
        match acceptor {
            Some(a) => {
                let service = r
                    .layer(axum::middleware::from_fn(tls::peer_addr))
                    .into_make_service_with_connect_info::<tls::Peer>();
                axum::serve(tls::TlsListener::new(listener, a)?, service)
                    .with_graceful_shutdown(async move { stop.cancelled().await })
                    .await
            }
            None => {
                let service = r.into_make_service_with_connect_info::<SocketAddr>();
                axum::serve(listener, service)
                    .with_graceful_shutdown(async move { stop.cancelled().await })
                    .await
            }
        }
    };
    if let Some(private) = private {
        tokio::pin!(ordinary);
        tokio::select! {
            result = &mut ordinary => result?,
            () = private => ordinary.await?,
        }
    } else {
        ordinary.await?;
    }
    Ok(())
}

/// `POST /api/shutdown`: the owner (the desktop app, `chausar stop`) asks the engine to stop.
async fn shutdown(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    if app.who(&headers)? != Actor::Owner {
        return Err(ApiError(Error::new(Code::Denied, "Only the owner can stop Chausar.")));
    }
    tracing::info!("stop requested over the API");
    let k = app.k.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        k.shutdown().await;
    });
    Ok(Json(json!({ "ok": true })))
}

async fn one_call(
    State(app): State<App>,
    Path(name): Path<String>,
    local: Option<axum::Extension<guard::DirectHost>>,
    tls: Option<axum::Extension<axum::extract::ConnectInfo<tls::Peer>>>,
    headers: HeaderMap,
    body: Option<Json<Value>>,
) -> Result<impl IntoResponse, ApiError> {
    let Admitted { actor, device } = app.admitted(&headers)?;
    let invalid_ticket =
        || ApiError(Error::new(Code::AuthRequired, "This connection ticket is invalid or expired."));
    let mut ticket_headers = headers.get_all("x-chausar-route-ticket").iter();
    let ticket = if let Some(value) = ticket_headers.next() {
        if ticket_headers.next().is_some() {
            return Err(invalid_ticket());
        }
        let raw = value.to_str().map_err(|_| invalid_ticket())?;
        Some(
            app.k
                .ext::<remote_parity::TicketState>()
                .and_then(|ts| ts.verify_and_attach(raw, device.as_deref().unwrap_or("host"), app.k.now()))
                .ok_or_else(invalid_ticket)?,
        )
    } else {
        None
    };
    let connection = devices::connections::attach(&app.k, &actor, device.as_deref(), guard::panel(&headers))?;
    let ws = headers.get("x-chausar-workspace").and_then(|h| h.to_str().ok());
    let relay = headers.get("x-chausar-relay");
    let ctx = app
        .k
        .ctx(actor, ws)
        .with_device(
            device.as_deref(),
            (local.is_some() || tls.is_some()) && relay.is_none_or(|r| r == "local"),
        )
        .with_remote_origin(local.is_none() || relay.is_some());
    let ctx = if name == "routines.run_now" && ctx.is_host_owner() && !headers.contains_key(header::ORIGIN) {
        ctx.with_local_script()
    } else {
        ctx
    };
    let call = async {
        let task = ctx.call(&name, body.map_or(Value::Null, |b| b.0));
        match ticket {
            Some(stop) => tokio::select! {biased;
                _=stop.cancelled()=>Err(Error::new(Code::AuthRequired,"This connection ticket is invalid or expired.")),
                result=task=>result,
            },
            None => task.await,
        }
    };
    let out = match connection {
        Some(connection) if !matches!(name.as_str(), "devices.sign_out" | "devices.leave_server") => {
            tokio::select! {
                biased;
                _ = connection.cancelled() => return Err(ApiError(Error::new(Code::AuthRequired,
                    "This device was disconnected by the owner."))),
                result = call => result?,
            }
        }
        // Signing out or leaving rechecks the grant inside the write. Its HTTP request
        // must be able to return the result and is not a session it closed.
        other => {
            drop(other);
            call.await?
        }
    };
    // A reply can include a one-use window picture, including inside a
    // servers.call reply. Never let an HTTP cache retain an operation result.
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(json!({ "ok": out }))))
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Incoming {
    /// First message on every socket.
    Hello {
        token: String,
        #[serde(default)]
        protocol: Option<Value>,
        #[serde(default)]
        ticket: Option<String>,
    },
    Probe {
        id: u64,
        probe: bool,
    },
    Subscribe {
        id: u64,
        subscribe: Subscribe,
    },
    Cancel {
        cancel: u64,
    },
    Call {
        id: u64,
        op: String,
        #[serde(default)]
        input: Value,
        #[serde(default)]
        workspace: Option<String>,
    },
}
#[derive(Deserialize)]
struct Subscribe {
    /// Replay durable events after this sequence first. Leave out to start from now.
    #[serde(default)]
    from: Option<i64>,
    /// Live signal channels to follow. `*` follows all.
    #[serde(default)]
    channels: Vec<String>,
}

async fn rpc(
    State(app): State<App>,
    local: Option<axum::Extension<guard::DirectHost>>,
    tls: Option<axum::Extension<axum::extract::ConnectInfo<tls::Peer>>>,
    ws: WebSocketUpgrade,
) -> Response {
    ws.max_message_size(64 * 1024 * 1024).on_upgrade(move |s| socket(app, s, local.is_none(), tls.is_some()))
}

async fn socket(app: App, socket: WebSocket, remote: bool, tls: bool) {
    let (mut sink, mut stream) = socket.split();
    let hello = tokio::time::timeout(std::time::Duration::from_secs(10), stream.next()).await;
    let admitted = match hello {
        Ok(Some(Ok(Message::Text(t)))) => match serde_json::from_str::<Incoming>(&t) {
            Ok(Incoming::Hello { token, protocol, ticket }) => {
                app.gate.admit(&app.k, &token).map(|who| (who, protocol, ticket))
            }
            _ => None,
        },
        _ => None,
    };
    let Some((Admitted { actor, device }, offer, ticket)) = admitted else {
        let e = Error::new(Code::AuthRequired, "This device is not connected to Chausar.");
        let _ = sink.send(Message::Text(json!({ "error": e }).to_string().into())).await;
        return;
    };
    let ticket_cancel = match ticket {
        Some(raw) => {
            let subject = device.as_deref().unwrap_or("host");
            match app
                .k
                .ext::<remote_parity::TicketState>()
                .and_then(|ts| ts.verify_and_attach(&raw, subject, app.k.now()))
            {
                Some(tok) => Some(tok),
                None => {
                    let e = Error::new(Code::AuthRequired, "This connection ticket is invalid or expired.");
                    let _ = sink.send(Message::Text(json!({ "error": e }).to_string().into())).await;
                    return;
                }
            }
        }
        None => None,
    };
    let agreed = match protocol::select(offer, app.k.db().last_seq().unwrap_or(0)) {
        Ok(agreed) => agreed,
        Err(e) => {
            let _ = sink.send(Message::Text(json!({ "error": e }).to_string().into())).await;
            return;
        }
    };
    let (tx, mut rx) = mpsc::channel::<Value>(1024);
    let _ = tx.send(json!({ "hello": agreed.hello })).await;
    // A paired device's sockets close the moment it is revoked, or its role or workspaces change.
    let sessions = app.k.ext::<devices::Sessions>();
    let session = match (&device, &sessions) {
        (Some(d), Some(s)) => {
            let (id, stop) = s.open(d);
            if !devices::connections::current(&app.k, d, Some(&actor)).unwrap_or(false) {
                s.close(d, id);
                return;
            }
            Some((id, stop))
        }
        _ => None,
    };
    let revoked = session.as_ref().map(|(_, t)| t.child_token()).unwrap_or_default();
    let _stop_ticket_monitor = revoked.clone().drop_guard();
    if let Some(d) = device.as_deref()
        && devices::connections::expire_machine(&app.k, d, &revoked).is_err()
    {
        if let (Some((id, _)), Some(s)) = (&session, &sessions) {
            s.close(d, *id);
        }
        return;
    }
    if let Some(stop) = ticket_cancel {
        let cut = revoked.clone();
        tokio::spawn(async move {
            tokio::select! {
                _=cut.cancelled()=>{},
                _=stop.cancelled()=>cut.cancel(),
            }
        });
    }
    let closed = app.k.stopping().child_token();
    let _reader_life = closed.clone().drop_guard();
    let writer_life = closed.clone().drop_guard();
    let client = chausar_kernel::kernel::ClientConnection::new(closed.clone());
    // From that moment nothing more goes out but the goodbye: no news, no answer still under way.
    let cut = revoked.clone();
    let writer = tokio::spawn(async move {
        let _writer_life = writer_life;
        loop {
            let v = tokio::select! {
                biased;
                _ = cut.cancelled() => break,
                v = rx.recv() => match v { Some(v) => v, None => return },
            };
            if cut.is_cancelled() {
                break;
            }
            if sink.send(Message::Text(v.to_string().into())).await.is_err() {
                return;
            }
        }
        let e = Error::new(Code::AuthRequired, "This device was disconnected by the owner.");
        let _ = sink.send(Message::Text(json!({ "error": e }).to_string().into())).await;
        let _ = sink.close().await;
    });
    let mut feed: Option<tokio::task::JoinHandle<()>> = None;
    let calls: Arc<std::sync::Mutex<std::collections::HashMap<u64, tokio::task::AbortHandle>>> =
        Arc::default();
    // A full output queue must not trap the reader in a reply when access ends.
    let respond = |value| revoked.run_until_cancelled(tx.send(value));
    loop {
        let msg = tokio::select! {
            biased;
            _ = revoked.cancelled() => {
                closed.cancel();
                // The feed and every call still under way stop first; the writer says goodbye.
                if let Some(f) = feed.take() {
                    f.abort();
                }
                for (_, h) in calls.lock().unwrap_or_else(|p| p.into_inner()).drain() {
                    h.abort();
                }
                devices::connections::finish_writer(writer).await;
                if let (Some(d), Some(s), Some((id, _))) = (&device, &sessions, &session) {
                    s.close(d, *id);
                }
                return;
            }
            m = stream.next() => m,
        };
        let Some(Ok(msg)) = msg else { break };
        if matches!(&msg, Message::Close(_)) {
            closed.cancel();
        }
        let Message::Text(text) = msg else { continue };
        match serde_json::from_str::<Incoming>(&text) {
            Ok(Incoming::Call { id, op, input, workspace }) => {
                if let Err(error) = chausar_kernel::saved_signins::check_indirect(&op, &input) {
                    let _ = respond(json!({ "id": id, "error": error })).await;
                    continue;
                }
                let ctx = app
                    .k
                    .ctx(actor.clone(), workspace.as_deref())
                    .with_device(device.as_deref(), !remote || tls)
                    .with_remote_origin(remote)
                    .with_client_connection(client.clone());
                let (tx, done) = (tx.clone(), calls.clone());
                let cut = revoked.clone();
                let task = tokio::spawn(async move {
                    let result = tokio::select! {
                        biased;
                        _ = cut.cancelled() => return,
                        result = ctx.call(&op, input) => result,
                    };
                    let reply = match result {
                        Ok(v) => json!({ "id": id, "ok": v }),
                        Err(e) => json!({ "id": id, "error": public(e) }),
                    };
                    done.lock().unwrap_or_else(|p| p.into_inner()).remove(&id);
                    let _ = tx.send(reply).await;
                });
                calls.lock().unwrap_or_else(|p| p.into_inner()).insert(id, task.abort_handle());
            }
            Ok(Incoming::Cancel { cancel }) => {
                if let Some(h) = calls.lock().unwrap_or_else(|p| p.into_inner()).remove(&cancel) {
                    h.abort();
                }
            }
            Ok(Incoming::Probe { id, probe }) => {
                let answer = if probe && agreed.probe {
                    json!({ "id": id, "ok": true })
                } else {
                    let error =
                        Error::invalid("This connection does not support a separate connection check.");
                    json!({ "id": id, "error": error })
                };
                let _ = respond(answer).await;
            }
            Ok(Incoming::Subscribe { id, subscribe }) => {
                if let Some(f) = feed.take() {
                    f.abort();
                }
                // A still tab may send just one frame. Listen before acknowledging the
                // subscription, even when the feed task has not started running yet.
                let signals = app.k.signals();
                if !matches!(respond(json!({ "id": id, "ok": true })).await, Some(Ok(()))) {
                    continue;
                }
                feed =
                    Some(tokio::spawn(follow(app.k.clone(), actor.clone(), subscribe, tx.clone(), signals)));
            }
            Ok(Incoming::Hello { .. }) => {}
            Err(e) => {
                let e = Error::invalid("That message is not understood.").recovery(e.to_string());
                let _ = respond(json!({ "error": e })).await;
            }
        }
    }
    closed.cancel();
    if let Some(f) = feed {
        f.abort();
    }
    if let (Some(d), Some(s), Some((id, _))) = (&device, &sessions, &session) {
        s.close_at(d, *id, Some(app.k.now()));
    }
    writer.abort();
}

/// Replay, then follow. Durable events never skip: a slow reader is caught up from the log. Someone
/// who is not the owner hears only their workspaces' news; `*` is all that they may hear. Their
/// workspaces are read once: changing them ends the device's sockets.
async fn follow(
    k: Kernel,
    actor: Actor,
    s: Subscribe,
    tx: mpsc::Sender<Value>,
    mut signals: broadcast::Receiver<Arc<chausar_kernel::Signal>>,
) {
    let mut events = k.db().watch();
    let mut cursor = s.from.unwrap_or_else(|| k.db().last_seq().unwrap_or(0));
    let all = s.channels.iter().any(|c| c == "*");
    let theirs = match k.theirs(&actor, None) {
        Ok(t) => t,
        Err(e) => return tracing::warn!(error = ?e, "could not tell which workspaces a client sees"),
    };
    loop {
        match k.db().events_after(cursor, 500) {
            Ok(batch) if !batch.is_empty() => {
                for e in batch {
                    cursor = e.seq;
                    let Some(e) = k.event_for(&actor, &theirs, e) else {
                        continue;
                    };
                    if tx.send(json!({ "event": e })).await.is_err() {
                        return;
                    }
                }
                continue;
            }
            Ok(_) => {}
            Err(e) => tracing::warn!(error = ?e, "could not read events for a client"),
        }
        loop {
            tokio::select! {
                r = events.recv() => match r {
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => break,
                    Err(broadcast::error::RecvError::Closed) => return,
                },
                r = signals.recv() => match r {
                    Ok(sig) if (all || s.channels.contains(&sig.channel)) && k.may_hear_signal(&actor, &theirs, &sig) => {
                        if tx.send(json!({ "signal": &*sig })).await.is_err() { return; }
                    }
                    Err(broadcast::error::RecvError::Closed) => return,
                    _ => {}
                },
            }
        }
    }
}
