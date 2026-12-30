//! The engine as an installable web app: manifest, icons, a service worker for the shell and
//! saved read-only answers, the pairing page, and the built-in page at `/` when no UI is
//! installed. When a built UI is served, its `index.html` gets the manifest link and the service
//! worker registration added, so the UI build does not have to know about them.

use crate::headers;
use axum::Router;
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{MethodRouter, get};
use std::path::PathBuf;

const MANIFEST: &str = include_str!("../assets/manifest.webmanifest");
const SW: &str = include_str!("../assets/sw.js");
const SHELL: &str = include_str!("../assets/shell.html");
const PAIR: &str = include_str!("../assets/pair.html");
const PWA_JS: &str =
    "if('serviceWorker' in navigator){navigator.serviceWorker.register('/sw.js').catch(function(){});}\n";
const ICON_SVG: &str = include_str!("../assets/icon.svg");
const ICON_192: &[u8] = include_bytes!("../assets/icon-192.png");
const ICON_512: &[u8] = include_bytes!("../assets/icon-512.png");
const MASKABLE: &[u8] = include_bytes!("../assets/maskable-512.png");
const APPLE: &[u8] = include_bytes!("../assets/apple-touch-icon.png");

/// The built-in page, also used by the desktop app as its loader until the UI is bundled.
pub const SHELL_HTML: &str = SHELL;

fn typed(ct: &'static str, body: impl IntoResponse) -> Response {
    let mut r = body.into_response();
    r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(ct));
    r
}
fn no_cache(mut r: Response) -> Response {
    r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    r
}

/// One of our own pages, with the policy that lets it run.
fn page(html: String, request: &HeaderMap) -> Response {
    let policy = headers::page(&html, request);
    let mut r = no_cache(Html(html).into_response());
    r.headers_mut().insert(header::CONTENT_SECURITY_POLICY, policy);
    r
}
fn worker() -> Response {
    let mut r = no_cache(typed("text/javascript", SW));
    r.headers_mut().insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(headers::WORKER));
    r
}

pub fn routes(ui: Option<PathBuf>) -> Router {
    let png = |b: &'static [u8]| get(move || async move { typed("image/png", b) });
    let r = Router::new()
        .route("/manifest.webmanifest", get(|| async { typed("application/manifest+json", MANIFEST) }))
        .route("/sw.js", get(|| async { worker() }))
        .route("/pwa.js", get(|| async { typed("text/javascript", PWA_JS) }))
        .route("/pair", get(|h: HeaderMap| async move { page(PAIR.into(), &h) }))
        .route("/icons/icon.svg", get(|| async { typed("image/svg+xml", ICON_SVG) }))
        .route("/icons/icon-192.png", png(ICON_192))
        .route("/icons/icon-512.png", png(ICON_512))
        .route("/icons/maskable-512.png", png(MASKABLE))
        .route("/icons/apple-touch-icon.png", png(APPLE));
    match ui {
        Some(dir) => r
            .route("/", index_handler(dir.clone()))
            .route("/phone", get(|| async { axum::response::Redirect::temporary("/phone/") }))
            .route("/phone/", index_handler(dir.join("phone")))
            .route("/phone/index.html", index_handler(dir.join("phone")))
            // Web client route at /app and nested paths (OB-remote-016).
            .route("/app", index_handler(dir.clone()))
            .route("/app/{*rest}", index_handler(dir.clone()))
            // Uploads are posted to the address of the Files screen, and an address that only takes a POST answers
            // everything else with 405: reloading that screen showed an empty page.
            .route("/files", index_handler(dir.clone()))
            .route("/index.html", index_handler(dir)),
        None => r
            .route("/", get(|h: HeaderMap| async move { page(SHELL.into(), &h) }))
            .route("/app", get(|h: HeaderMap| async move { page(SHELL.into(), &h) }))
            .route("/app/{*rest}", get(|h: HeaderMap| async move { page(SHELL.into(), &h) })),
    }
}

/// The UI's `index.html` with the manifest and service worker added.
pub fn index_handler(dir: PathBuf) -> MethodRouter {
    get(move |h: HeaderMap| {
        let dir = dir.clone();
        async move {
            match tokio::fs::read_to_string(dir.join("index.html")).await {
                Ok(html) => page(inject(&html), &h),
                Err(_) => page(SHELL.into(), &h),
            }
        }
    })
}
pub fn inject(html: &str) -> String {
    let mut add = String::new();
    if !html.contains("rel=\"manifest\"") {
        add += "<link rel=\"manifest\" href=\"/manifest.webmanifest\">";
    }
    if !html.contains("/pwa.js") && !html.contains("serviceWorker") {
        add += "<script src=\"/pwa.js\" defer></script>";
    }
    match html.find("</head>") {
        Some(i) => format!("{}{add}{}", &html[..i], &html[i..]),
        None => format!("{add}{html}"),
    }
}
