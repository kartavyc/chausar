use super::ceremony::{BrowserReply, Phase};
use axum::body::to_bytes;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderName, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::{Json, Router, routing::get, routing::post};
use serde_json::json;
use std::sync::{Arc, Mutex};
use tokio::{net::TcpListener, time::Instant};
use tokio_util::sync::CancellationToken;

const LIMIT: usize = 64 * 1024;

struct Page {
    host: String,
    origin: String,
    phase: Arc<Mutex<Phase>>,
    expires: Instant,
    stop: CancellationToken,
}

pub(super) fn listen(
    listener: TcpListener,
    host: String,
    path: &str,
    phase: Arc<Mutex<Phase>>,
    expires: Instant,
    stop: CancellationToken,
) {
    let page = Arc::new(Page { origin: format!("http://{host}"), host, phase, expires, stop: stop.clone() });
    let phase = page.phase.clone();
    let app = Router::new()
        .route(path, get(html))
        .route(&format!("{path}ceremony.js"), get(script))
        .route(&format!("{path}options"), post(options))
        .route(&format!("{path}response"), post(response))
        .fallback(|| async { secure(StatusCode::NOT_FOUND) })
        .with_state(page);
    tokio::spawn(async move {
        let end = async move {
            tokio::select! {
                _ = tokio::time::sleep_until(expires) => stop.cancel(),
                _ = stop.cancelled() => {}
            }
            *phase.lock().unwrap_or_else(|e| e.into_inner()) = Phase::Rejected;
        };
        let _ = axum::serve(listener, app).with_graceful_shutdown(end).await;
    });
}

fn header_value(headers: &HeaderMap, name: HeaderName) -> Option<&str> {
    let mut values = headers.get_all(name).iter();
    let first = values.next()?.to_str().ok()?;
    values.next().is_none().then_some(first)
}

impl Page {
    fn active(&self) -> bool {
        !self.stop.is_cancelled() && Instant::now() < self.expires
    }

    fn same_host(&self, req: &Request) -> bool {
        self.active()
            && header_value(req.headers(), header::HOST) == Some(self.host.as_str())
            && req.uri().authority().is_none()
            && req.uri().query().is_none()
    }

    fn same_origin(&self, req: &Request) -> bool {
        self.same_host(req)
            && header_value(req.headers(), header::ORIGIN) == Some(self.origin.as_str())
            && header_value(req.headers(), header::CONTENT_TYPE) == Some("application/json")
    }
}

async fn html(State(page): State<Arc<Page>>, req: Request) -> Response {
    if !page.same_host(&req) {
        return secure(StatusCode::NOT_FOUND);
    }
    secure(Html(include_str!("browser.html")))
}

async fn script(State(page): State<Arc<Page>>, req: Request) -> Response {
    if !page.same_host(&req) {
        return secure(StatusCode::NOT_FOUND);
    }
    secure(([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("browser.js")))
}

async fn options(State(page): State<Arc<Page>>, req: Request) -> Response {
    if !page.same_origin(&req) {
        return secure(StatusCode::FORBIDDEN);
    }
    let phase = page.phase.lock().unwrap_or_else(|e| e.into_inner());
    if !page.active() {
        return secure(StatusCode::GONE);
    }
    match &*phase {
        Phase::Waiting(step) => secure(Json(&step.options)),
        _ => secure(StatusCode::GONE),
    }
}

async fn response(State(page): State<Arc<Page>>, req: Request) -> Response {
    if !page.same_origin(&req) {
        return secure(StatusCode::FORBIDDEN);
    }
    let Ok(Ok(bytes)) = tokio::time::timeout_at(page.expires, to_bytes(req.into_body(), LIMIT)).await else {
        return secure(StatusCode::BAD_REQUEST);
    };
    let Ok(reply) = serde_json::from_slice::<BrowserReply>(&bytes) else {
        return secure(StatusCode::BAD_REQUEST);
    };
    let mut phase = page.phase.lock().unwrap_or_else(|e| e.into_inner());
    if !page.active() || !matches!(&*phase, Phase::Waiting(step) if step.options.request == reply.request) {
        return secure(StatusCode::GONE);
    }
    let Phase::Waiting(step) = std::mem::replace(&mut *phase, Phase::Rejected) else {
        return secure(StatusCode::GONE);
    };
    let Some(result) = step.accept(reply) else {
        return secure(StatusCode::BAD_REQUEST);
    };
    if !page.active() {
        return secure(StatusCode::GONE);
    }
    let more = matches!(result, Phase::Waiting(_));
    *phase = result;
    secure(Json(json!({ "more": more })))
}

fn secure(response: impl IntoResponse) -> Response {
    (
        [
            ("cache-control", "no-store"),
            ("referrer-policy", "no-referrer"),
            ("content-security-policy", "default-src 'none'; script-src 'self'; connect-src 'self'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'"),
            ("permissions-policy", "publickey-credentials-create=(self), publickey-credentials-get=(self)"),
            ("cross-origin-resource-policy", "same-origin"),
            ("cross-origin-opener-policy", "same-origin"),
            ("x-content-type-options", "nosniff"),
        ],
        response,
    )
        .into_response()
}
