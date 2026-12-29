//! No session or workspace authority. A passcode unlocks only one reviewed document.
//! The static renderer runs in an opaque origin with no network, forms or storage.
use super::{history, links, projection};
use axum::{
    Form, Router,
    extract::{ConnectInfo, DefaultBodyLimit, Path, State},
    http::{HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use chausar_files::{Store, blocking};
use chausar_kernel::{Kernel, Result};
use chausar_server::{guard::RateLimit, headers};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use std::{net::SocketAddr, sync::Arc, time::Duration};

pub struct AppViewer;

#[derive(Clone)]
struct Reader {
    k: Kernel,
    attempts: Arc<RateLimit>,
}

impl chausar_server::Routes for AppViewer {
    fn routes(&self, k: &Kernel) -> Router {
        Router::new()
            .route("/app-view/{token}", get(open).post(unlock))
            .layer(DefaultBodyLimit::max(512))
            .with_state(Reader {
                k: k.clone(),
                attempts: Arc::new(RateLimit::new(8, 200, Duration::from_secs(60))),
            })
    }
}

#[derive(Deserialize)]
struct Unlock {
    passcode: String,
}

#[derive(PartialEq)]
struct Grant {
    workspace: String,
    app: String,
    version: u32,
    sha256: String,
    projection: String,
    generation: String,
}

fn grant(k: &Kernel, token: &str, code: Option<&str>) -> Result<Option<Grant>> {
    if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(None);
    }
    k.db().read(|db| {
        let row = db
            .query_row(
                "SELECT l.workspace_id,l.app_id,l.version,l.sha256,l.projection,l.generation
             FROM app_studio_links l JOIN files f ON f.workspace_id=l.workspace_id AND f.id=l.app_id
             JOIN files m ON m.workspace_id=l.workspace_id AND m.id=l.metadata_id
             JOIN file_versions v ON v.file_id=f.id AND v.version=l.version AND v.sha256=l.sha256
             WHERE l.token_hash=?1 AND l.expires_at>?2 AND (?3 IS NULL OR l.code_hash=?3)
             AND f.state='live' AND f.draft=0 AND f.withheld IS NULL AND f.path=v.path
             AND m.state='live' AND m.draft=0 AND m.withheld IS NULL
             AND m.path=substr(f.path,1,length(f.path)-8)||'project.json'",
                params![history::digest(token.as_bytes()), k.now(), code.map(|p| links::code_hash(token, p))],
                |r| {
                    Ok(Grant {
                        workspace: r.get(0)?,
                        app: r.get(1)?,
                        version: r.get(2)?,
                        sha256: r.get(3)?,
                        projection: r.get(4)?,
                        generation: r.get(5)?,
                    })
                },
            )
            .optional()?;
        if let Some(g) = &row
            && !links::active(db, &g.workspace)?
        {
            return Ok(None);
        }
        Ok(row)
    })
}

fn document(k: &Kernel, token: &str, code: &str) -> Result<Option<String>> {
    let Some(g) = grant(k, token, Some(code))? else { return Ok(None) };
    let store = Store::new(k.clone());
    let file = store.get(&g.workspace, &g.app)?;
    let bytes = store.read_bytes(&g.workspace, &file, Some(g.version), history::MAX_BLUEPRINT)?;
    if history::digest(&bytes) != g.sha256 {
        return Ok(None);
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| history::bad_project())?;
    let page = projection::project(text)?.to_string();
    if history::digest(page.as_bytes()) != g.projection || grant(k, token, Some(code))?.as_ref() != Some(&g) {
        return Ok(None);
    }
    Ok(Some(page))
}

const SCRIPT: &str = include_str!("viewer.js");
const STYLE: &str = include_str!("viewer.css");

// CSP policies are intersected. Keep the server's script hash check and additionally
// isolate the document from the host origin, including all same-origin requests.
fn viewer_policy() -> HeaderValue {
    let restricted = HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'; sandbox");
    let pinned = headers::shared_page(SCRIPT);
    let Ok(policy) = pinned.to_str() else { return restricted };
    HeaderValue::from_str(&format!(
        "{policy}, sandbox allow-scripts; connect-src 'none'; form-action 'none'; img-src 'none'"
    ))
    .unwrap_or(restricted)
}

fn respond(status: StatusCode, body: String, policy: HeaderValue) -> Response {
    let mut response = (status,Html(format!(
        "<!doctype html><html lang=en><meta charset=utf-8><meta name=viewport content=\"width=device-width, initial-scale=1\"><title>Chausar</title><style>{STYLE}</style><body><main>{body}</main></body></html>"
    ))).into_response();
    let h = response.headers_mut();
    h.insert(header::CONTENT_SECURITY_POLICY, policy);
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert("x-robots-tag", HeaderValue::from_static("noindex, noarchive, nofollow"));
    response
}

fn prompt(status: StatusCode, message: &str) -> Response {
    let form = if status == StatusCode::NOT_FOUND {
        ""
    } else {
        r#"<form method="post" autocomplete="off"><label>Passcode · <span lang="hi">पासकोड</span>
        <input type="password" name="passcode" required maxlength="64" autocomplete="off"></label>
        <button>Open app · <span lang="hi">ऐप खोलें</span></button></form>"#
    };
    respond(
        status,
        format!("<h1>Chausar</h1><p role=status>{message}</p>{form}"),
        HeaderValue::from_static(
            "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'",
        ),
    )
}

fn gone() -> Response {
    prompt(StatusCode::NOT_FOUND, "This link is unavailable. · यह लिंक उपलब्ध नहीं है।")
}

async fn open(State(r): State<Reader>, Path(token): Path<String>) -> Response {
    if grant(&r.k, &token, None).ok().flatten().is_some() { prompt(StatusCode::OK, "") } else { gone() }
}

async fn unlock(
    State(r): State<Reader>,
    Path(token): Path<String>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Form(input): Form<Unlock>,
) -> Response {
    if r.attempts.check(peer.ip()).is_err() {
        return prompt(StatusCode::TOO_MANY_REQUESTS, "Try again in a minute. · एक मिनट बाद फिर कोशिश करें।");
    }
    let k = r.k.clone();
    let id = token.clone();
    match blocking(move || document(&k, &id, &input.passcode)).await {
        Ok(Some(page)) => {
            r.attempts.success(peer.ip());
            // A text node, never code, HTML attributes or a script literal.
            let data = page.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
            respond(
                StatusCode::OK,
                format!("<div id=data hidden>{data}</div><script>{SCRIPT}</script>"),
                viewer_policy(),
            )
        }
        _ if grant(&r.k, &token, None).ok().flatten().is_some() => {
            r.attempts.failure(peer.ip());
            prompt(
                StatusCode::FORBIDDEN,
                "Check the passcode or ask for a new link. · पासकोड जाँचें या नया लिंक माँगें।",
            )
        }
        _ => gone(),
    }
}
