//! Who may knock: Host and Origin checks against DNS rebinding and cross-site use, and a rate
//! limit for the unauthenticated pairing door.

use crate::ApiError;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use chausar_kernel::{Code, Error};
use serde_json::json;
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Names and origins this engine answers to.
#[derive(Debug, Clone, Default)]
pub struct Allowed {
    /// Extra host names (`chausar.example.com`), from `--host` / `CHAUSAR_HOSTS`.
    pub hosts: Vec<String>,
    /// Extra browser origins (`http://localhost:5173`), from `--origins`.
    pub origins: Vec<String>,
}

fn host_name(h: &str) -> &str {
    let h = h.trim();
    if let Some(rest) = h.strip_prefix('[') {
        return rest.split(']').next().unwrap_or(rest);
    }
    match h.rsplit_once(':') {
        Some((name, port)) if port.chars().all(|c| c.is_ascii_digit()) => name,
        _ => h,
    }
}

pub(crate) const DESKTOP_ORIGINS: [&str; 3] =
    ["tauri://localhost", "http://tauri.localhost", "https://tauri.localhost"];

/// The report can remember a successful passcode check for its private controls
/// without sending the passcode itself back or giving this proof any other authority.
fn page_reader_mac(code_hash: &str) -> hmac::Hmac<sha2::Sha256> {
    use hmac::{KeyInit, Mac};
    let mut mac = hmac::Hmac::<sha2::Sha256>::new_from_slice(code_hash.as_bytes())
        .expect("HMAC keys can have any length");
    mac.update(b"chausar shared page reader state v1");
    mac
}

pub fn page_reader_proof(code_hash: &str) -> String {
    use hmac::Mac;
    hex::encode(page_reader_mac(code_hash).finalize().into_bytes())
}

pub fn accepts_page_reader_proof(code_hash: &str, proof: &str) -> bool {
    use hmac::Mac;
    let mut bytes = [0; 32];
    hex::decode_to_slice(proof, &mut bytes).is_ok() && page_reader_mac(code_hash).verify_slice(&bytes).is_ok()
}

impl Allowed {
    /// IP literals cannot be rebound and `localhost` names never leave the machine; any other name
    /// must be listed, otherwise a hostile page could point its own domain at 127.0.0.1.
    pub fn host_ok(&self, host: &str) -> bool {
        let name = host_name(host).to_ascii_lowercase();
        name.parse::<IpAddr>().is_ok()
            || name == "localhost"
            || name.ends_with(".localhost")
            || self.hosts.iter().any(|h| h.eq_ignore_ascii_case(&name))
    }
    /// Browsers send `Origin` on cross-origin requests and on every WebSocket. Same-origin pages,
    /// the desktop shell and listed development servers are fine; any other site is not.
    pub fn origin_ok(&self, origin: &str, host: Option<&str>) -> bool {
        let o = origin.trim_end_matches('/');
        if DESKTOP_ORIGINS.contains(&o) {
            return true;
        }
        if self.origins.iter().any(|x| x.trim_end_matches('/').eq_ignore_ascii_case(o)) {
            return true;
        }
        let Some(rest) = o.strip_prefix("http://").or_else(|| o.strip_prefix("https://")) else {
            return false;
        };
        host.is_some_and(|h| rest.eq_ignore_ascii_case(h.trim()))
    }
}

fn refuse(status: StatusCode, message: &str, recovery: &str) -> Response {
    let e = Error::new(Code::Denied, message).recovery(recovery);
    (status, axum::Json(json!({ "error": e }))).into_response()
}

// The Chrome side panel has one stable extension ID. It still needs a paired member
// token for every call and cannot use the normal desktop's origin exemption.
const PANEL: &str = "chrome-extension://dlafggcplmhdoobgmfgjbojhgldjjabj";

pub(crate) fn panel(headers: &HeaderMap) -> bool {
    headers.get(header::ORIGIN).is_some_and(|value| value == PANEL)
}

fn panel_route(req: &Request, host: Option<&str>) -> bool {
    direct_peer(req)
        && !req.headers().contains_key("x-chausar-relay")
        && host.is_some_and(|h| host_name(h) == "127.0.0.1")
        && req.method() == axum::http::Method::POST
        && matches!(
            req.uri().path(),
            "/api/pair"
                | "/api/op/devices.sign_out"
                | "/api/op/workspaces.list"
                | "/api/op/conversations.list"
                | "/api/op/conversations.create"
                | "/api/op/agents.list"
                | "/api/op/messages.list"
                | "/api/op/messages.send"
        )
}

/// Only the socket peer can establish loopback. Never trust a forwarding header
/// as evidence of locality. An unmarked local tunnel is indistinguishable from
/// a local client, so the host's unpaired owner credential must stay on the host.
#[derive(Clone, Copy)]
pub(crate) struct DirectHost;

fn direct_peer(req: &Request) -> bool {
    req.extensions()
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .is_some_and(|peer| peer.0.ip().is_loopback())
        && !req.headers().keys().any(|h| {
            matches!(h.as_str(), "forwarded" | "x-real-ip" | "via") || h.as_str().starts_with("x-forwarded-")
        })
}

fn direct(req: &Request, host: Option<&str>) -> bool {
    let loopback = |h: &str| {
        let h = host_name(h);
        h.eq_ignore_ascii_case("localhost") || h.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
    };
    direct_peer(req)
        && !(req.uri().path() == "/rpc" && req.headers().contains_key("x-chausar-relay"))
        && host.is_some_and(loopback)
        && req.headers().get(header::ORIGIN).is_none_or(|o| {
            o.to_str().is_ok_and(|origin| {
                DESKTOP_ORIGINS.contains(&origin)
                    || origin
                        .strip_prefix("http://")
                        .or_else(|| origin.strip_prefix("https://"))
                        .is_some_and(loopback)
            })
        })
}

pub async fn check(State(allowed): State<Arc<Allowed>>, mut req: Request, next: Next) -> Response {
    let headers: &HeaderMap = req.headers();
    let host = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .map(str::to_string)
        .or_else(|| req.uri().authority().map(|a| a.to_string()));
    if let Some(h) = &host
        && !allowed.host_ok(h)
    {
        return refuse(
            StatusCode::MISDIRECTED_REQUEST,
            "This Chausar does not answer to that address.",
            "If you reach it through your own domain name, start it with --host <name> (or CHAUSAR_HOSTS).",
        );
    }
    // A website's enquiry form posts here from the client's own domain. That address acts as
    // nobody and takes no credentials (`sites` limits what it keeps), so the site is no reason to refuse.
    let public_form = req.method() == axum::http::Method::POST && req.uri().path().starts_with("/f/");
    let origin = headers.get(header::ORIGIN).and_then(|o| o.to_str().ok());
    let origin_ok = match origin {
        Some(PANEL) => panel_route(&req, host.as_deref()),
        None | Some("null") => true,
        Some(origin) => public_form || allowed.origin_ok(origin, host.as_deref()),
    };
    if !origin_ok {
        return refuse(
            StatusCode::FORBIDDEN,
            "Another website tried to reach Chausar.",
            "If this is your own development server, start the engine with --origins <url>.",
        );
    }
    if direct(&req, host.as_deref()) {
        req.extensions_mut().insert(DirectHost);
    }
    next.run(req).await
}

type Seen = (HashMap<IpAddr, Vec<Instant>>, Vec<Instant>);
/// Failed attempts per address and overall, over a sliding window.
pub struct RateLimit {
    per_ip: usize,
    overall: usize,
    window: Duration,
    /// Failures per address, and all failures.
    seen: Mutex<Seen>,
}
impl RateLimit {
    pub fn new(per_ip: usize, overall: usize, window: Duration) -> Self {
        Self { per_ip, overall, window, seen: Mutex::default() }
    }
    pub fn pairing() -> Self {
        Self::new(5, 30, Duration::from_secs(60))
    }
    pub fn check(&self, ip: IpAddr) -> Result<(), ApiError> {
        let mut g = self.seen.lock().unwrap_or_else(|p| p.into_inner());
        let now = Instant::now();
        let window = self.window;
        g.1.retain(|t| now.duration_since(*t) < window);
        let mine = g.0.entry(ip).or_default();
        mine.retain(|t| now.duration_since(*t) < window);
        if mine.len() >= self.per_ip || g.1.len() >= self.overall {
            return Err(ApiError(
                Error::new(Code::RateLimited, "Too many wrong codes. Wait a minute and try again.")
                    .data(json!({ "retry_after_secs": window.as_secs() })),
            ));
        }
        Ok(())
    }
    pub fn failure(&self, ip: IpAddr) {
        let mut g = self.seen.lock().unwrap_or_else(|p| p.into_inner());
        let now = Instant::now();
        g.0.entry(ip).or_default().push(now);
        g.1.push(now);
    }
    pub fn success(&self, ip: IpAddr) {
        self.seen.lock().unwrap_or_else(|p| p.into_inner()).0.remove(&ip);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_only_controls_require_a_direct_local_request() {
        let mut r = Request::new(axum::body::Body::empty());
        let host = Some("127.0.0.1:4000");
        assert!(!direct(&r, host));
        let peer = |s: &str| axum::extract::ConnectInfo(s.parse::<std::net::SocketAddr>().unwrap());
        r.extensions_mut().insert(peer("192.0.2.4:42100"));
        assert!(!direct(&r, host));
        r.extensions_mut().insert(peer("127.0.0.1:45210"));
        assert!(direct(&r, host));
        assert!(!direct(&r, Some("server.example")));
        assert!(!direct(&r, None));
        r.extensions_mut().insert(peer("[::1]:42000"));
        for origin in DESKTOP_ORIGINS {
            r.headers_mut().insert(header::ORIGIN, origin.parse().unwrap());
            assert!(direct(&r, Some("[::1]:4000")));
        }
        r.headers_mut().insert(header::ORIGIN, "https://remote.example".parse().unwrap());
        assert!(!direct(&r, host));
        r.headers_mut().remove(header::ORIGIN);
        for name in ["forwarded", "x-forwarded-for", "via", "x-real-ip"] {
            r.headers_mut().insert(name, "127.0.0.1".parse().unwrap());
            assert!(!direct(&r, host));
            r.headers_mut().remove(name);
        }
    }
    #[test]
    fn panel_needs_a_local_peer_even_with_the_right_address() {
        let host = Some("127.0.0.1:4000");
        let mut req =
            Request::post("/api/pair").header(header::ORIGIN, PANEL).body(axum::body::Body::empty()).unwrap();
        for (ip, accepted) in [("192.0.2.3:44100", false), ("127.0.0.1:44100", true)] {
            req.extensions_mut()
                .insert(axum::extract::ConnectInfo(ip.parse::<std::net::SocketAddr>().unwrap()));
            assert_eq!(panel_route(&req, host), accepted);
            assert!(!direct(&req, host));
        }
        for name in ["x-forwarded-host", "x-chausar-relay"] {
            req.headers_mut().insert(name, "local".parse().unwrap());
            assert!(!panel_route(&req, host));
            req.headers_mut().remove(name);
        }
    }

    #[test]
    fn hosts_and_origins() {
        let a = Allowed {
            hosts: vec!["chausar.example.org".into()],
            origins: vec!["http://localhost:5173".into()],
        };
        for ok in [
            "127.0.0.1:4680",
            "localhost:4680",
            "[::1]:4680",
            "app.localhost",
            "192.168.1.9",
            "chausar.example.org",
        ] {
            assert!(a.host_ok(ok), "{ok}");
        }
        for bad in ["evil.example.com", "evil.example.com:4680", "127.0.0.1.nip.io"] {
            assert!(!a.host_ok(bad), "{bad}");
        }
        assert!(a.origin_ok("http://127.0.0.1:4680", Some("127.0.0.1:4680")));
        assert!(a.origin_ok("tauri://localhost", Some("127.0.0.1:4680")));
        assert!(a.origin_ok("http://localhost:5173", Some("127.0.0.1:4680")));
        assert!(!a.origin_ok("https://evil.example.com", Some("127.0.0.1:4680")));
        assert!(!a.origin_ok("http://127.0.0.1:9999", Some("127.0.0.1:4680")));
    }
    #[tokio::test]
    async fn only_a_website_form_is_open_to_other_sites() {
        use axum::routing::{get, post};
        let allowed = Arc::new(Allowed { hosts: vec![], origins: vec![] });
        let app = axum::Router::new()
            .route("/f/{key}", post(|| async { "kept" }))
            .route("/api/op/{name}", post(|| async { "ran" }))
            .route("/f/{key}/x", get(|| async { "read" }))
            .layer(axum::middleware::from_fn_with_state(allowed, check));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let http = reqwest::Client::new();
        let send = |m: reqwest::Method, path: &str| {
            http.request(m, format!("http://{at}{path}"))
                .header("origin", "https://www.client.example")
                .send()
        };
        assert_eq!(send(reqwest::Method::POST, "/f/abc").await.unwrap().status(), 200);
        assert_eq!(send(reqwest::Method::POST, "/api/op/x").await.unwrap().status(), 403);
        assert_eq!(send(reqwest::Method::GET, "/f/abc/x").await.unwrap().status(), 403);
    }
    #[test]
    fn pairing_is_rate_limited_per_address() {
        let r = RateLimit::new(3, 5, Duration::from_secs(60));
        let (a, b): (IpAddr, IpAddr) = ("10.0.0.1".parse().unwrap(), "10.0.0.2".parse().unwrap());
        for _ in 0..3 {
            r.check(a).map_err(|_| ()).unwrap();
            r.failure(a);
        }
        assert!(r.check(a).is_err());
        r.check(b).map_err(|_| ()).unwrap();
        r.failure(b);
        r.failure(b);
        assert!(r.check(b).is_err(), "overall limit");
    }
}
