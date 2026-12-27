//! No other site can show Chausar inside its own page, and only Chausar's own code runs in it.

use axum::http::header::{CONTENT_SECURITY_POLICY, HOST};
use axum::response::Html;
use chausar_kernel::{Kernel, testkit};
use chausar_server::devices::DeviceGate;
use chausar_server::{App, Config, Routes, ServerModule, owner_token, serve};
use std::sync::Arc;

struct Shared;
impl Routes for Shared {
    fn routes(&self, _: &Kernel) -> axum::Router {
        let own = [(CONTENT_SECURITY_POLICY, "default-src 'none'; style-src 'unsafe-inline'")];
        axum::Router::new()
            .route("/c/one", axum::routing::get(move || async move { (own, Html("<p>For a client</p>")) }))
    }
}

async fn engine() -> (tempfile::TempDir, String) {
    let ui = tempfile::tempdir().unwrap();
    std::fs::write(
        ui.path().join("index.html"),
        "<html><head><script>theme()</script></head><body><script type=\"module\" src=\"/app.js\"></script></body></html>",
    )
    .unwrap();
    std::fs::write(ui.path().join("app.js"), "go()").unwrap();
    let k = testkit::kernel(vec![Box::new(ServerModule::default())]).await;
    let owner = owner_token(&k).unwrap();
    let app = App { k, gate: Arc::new(DeviceGate { owner }) };
    let (tx, rx) = tokio::sync::oneshot::channel();
    let cfg = Config { ui: Some(ui.path().into()), ..Config::local("127.0.0.1:0".parse().unwrap()) };
    tokio::spawn(serve(app, vec![Box::new(Shared)], cfg, move |a| {
        let _ = tx.send(a);
    }));
    (ui, format!("http://{}", rx.await.unwrap()))
}

#[tokio::test]
async fn nothing_is_framed_and_only_our_code_runs() {
    let (_ui, url) = engine().await;
    let http = reqwest::Client::new();
    let policy = async |path: &str| {
        let r = http.get(format!("{url}{path}")).send().await.unwrap();
        let h = r.headers();
        assert_eq!(h["x-frame-options"], "DENY", "{path}");
        assert_eq!(h["x-content-type-options"], "nosniff", "{path}");
        let csp: Vec<_> = h.get_all("content-security-policy").iter().collect();
        assert_eq!(csp.len(), 1, "{path}");
        csp[0].to_str().unwrap().to_string()
    };
    // The app's pages, at whatever address, and the pairing page.
    for path in ["/", "/index.html", "/chat/cnv_1", "/pair"] {
        let p = policy(path).await;
        assert!(p.contains("frame-ancestors 'none'"), "{path}: {p}");
        let scripts = p.split("; ").find(|x| x.starts_with("script-src")).unwrap();
        assert!(scripts.starts_with("script-src 'self' 'sha256-"), "{path}: {scripts}");
        assert!(!scripts.contains("unsafe") && !scripts.contains('*'), "{path}: {scripts}");
        let host = url.trim_start_matches("http://");
        assert!(p.contains(&format!("connect-src 'self' ws://{host} wss://{host};")), "{path}: {p}");
    }
    for path in ["/app.js", "/health", "/nothing.json", "/icons/icon.svg"] {
        assert!(policy(path).await.contains("frame-ancestors 'none'"), "{path}");
    }
    assert!(policy("/sw.js").await.contains("connect-src 'self'"));
    // A page that says more about itself keeps that, and is not framed either.
    assert_eq!(policy("/c/one").await, "default-src 'none'; style-src 'unsafe-inline'");
    let refused = http.get(format!("{url}/")).header(HOST, "evil.example").send().await.unwrap();
    assert_eq!(
        (refused.status().as_u16(), &refused.headers()["x-frame-options"]),
        (421, &"DENY".parse().unwrap())
    );
}
