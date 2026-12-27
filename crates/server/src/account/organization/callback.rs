use axum::extract::{Query, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri, header};
use axum::response::{Html, IntoResponse, Response};
use axum::{Router, routing::get};
use chausar_kernel::Secret;
use serde::Deserialize;
use std::sync::{Arc, Mutex};
use tokio::{net::TcpListener, sync::oneshot, time::Instant};
use tokio_util::sync::CancellationToken;

pub(super) const PATH: &str = "/organization/callback";

#[derive(Deserialize)]
struct QueryFields {
    state: String,
    code: Option<String>,
    error: Option<String>,
}

pub(super) enum Reply {
    Code(Secret),
    Cancelled,
    Rejected,
}

struct Return {
    host: String,
    state: String,
    expires: Instant,
    stop: CancellationToken,
    reply: Mutex<Option<oneshot::Sender<Reply>>>,
}

pub(super) fn listen(
    listener: TcpListener,
    host: String,
    state: String,
    expires: Instant,
    stop: CancellationToken,
) -> oneshot::Receiver<Reply> {
    let (reply, received) = oneshot::channel();
    let app = Router::new().route(PATH, get(receive)).with_state(Arc::new(Return {
        host,
        state,
        expires,
        stop: stop.clone(),
        reply: Mutex::new(Some(reply)),
    }));
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).with_graceful_shutdown(stop.cancelled_owned()).await;
    });
    received
}

async fn receive(
    State(attempt): State<Arc<Return>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    let bounced = || {
        page(StatusCode::BAD_REQUEST, "This sign-in return is invalid or has expired. Go back to Chausar.")
    };
    if attempt.stop.is_cancelled()
        || attempt.expires <= Instant::now()
        || method != Method::GET
        || headers.get(header::HOST).and_then(|h| h.to_str().ok()) != Some(&attempt.host)
        || uri.authority().is_some()
        || uri.query().is_none_or(|q| q.len() > 8192)
    {
        return bounced();
    }
    let Ok(Query(query)) = Query::<QueryFields>::try_from_uri(&uri) else { return bounced() };
    if query.state != attempt.state {
        return bounced();
    }
    let reply = match (query.code, query.error) {
        (Some(code), None)
            if code.len() <= 4096 && !code.is_empty() && code.bytes().all(|b| b.is_ascii_graphic()) =>
        {
            Reply::Code(Secret::new(code))
        }
        (None, Some(error)) if error == "access_denied" => Reply::Cancelled,
        (None, Some(error)) if !error.is_empty() => Reply::Rejected,
        _ => return bounced(),
    };
    let mut sender = attempt.reply.lock().unwrap_or_else(|e| e.into_inner());
    if sender.take().is_some_and(|s| s.send(reply).is_ok()) {
        page(StatusCode::OK, "Return to Chausar to check the result. You can close this tab.")
    } else {
        bounced()
    }
}

fn page(status: StatusCode, words: &'static str) -> Response {
    (
        status,
        [
            ("cache-control", "no-store"),
            ("referrer-policy", "no-referrer"),
            ("content-security-policy", "default-src 'none'; frame-ancestors 'none'; base-uri 'none'"),
        ],
        Html(format!("<!doctype html><meta charset=utf-8><title>Chausar sign-in</title><p>{words}</p>")),
    )
        .into_response()
}
