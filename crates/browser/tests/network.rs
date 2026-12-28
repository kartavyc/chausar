//! Two company proxies answer locally without forwarding anything. The third
//! listener would see a request only if Chrome bypassed the selected proxy.
#[allow(dead_code)]
mod fixture;

use axum::{Router, http::header, response::Html, routing::get};
use chausar_browser::{BrowserModule, chrome, hub::Hub};
use chausar_files::FilesModule;
use chausar_kernel::{Code, Ctx, testkit};
use serde_json::json;
use tokio_util::sync::CancellationToken;

struct Responder {
    url: String,
    hits: fixture::Seen,
    stop: CancellationToken,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Responder {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn site(title: &'static str) -> Responder {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let hits = fixture::Seen::default();
    let seen = hits.clone();
    let app = Router::new().route(
        "/company/{*page}",
        get(move |req: axum::extract::Request| {
            // A proxy receives the absolute target, a direct server just the path.
            seen.0.lock().unwrap().push(req.uri().to_string());
            async move {
                (
                    [(header::CACHE_CONTROL, "no-store")],
                    Html(format!("<title>{title}</title><main>{title}</main>")),
                )
            }
        }),
    );
    let stop = CancellationToken::new();
    let shutdown = stop.clone().cancelled_owned();
    let task = tokio::spawn(async move {
        axum::serve(listener, app).with_graceful_shutdown(shutdown).await.unwrap();
    });
    Responder { url, hits, stop, task }
}

async fn grant(owner: &Ctx, name: &str, proxy: &Responder) -> String {
    let r = owner.call("browser.profile_network", json!({"name":name,"proxy":proxy.url})).await.unwrap();
    let id = r["id"].as_str().unwrap();
    owner.call("browser.profile_agents", json!({"id":id,"agents":["agt_finch"]})).await.unwrap();
    id.to_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chrome_keeps_routes_separate_on_restart_and_when_a_proxy_goes_away() {
    if chrome::find().is_none() {
        eprintln!("SKIPPED: no Chrome or Chromium on this computer");
        return;
    }
    let (direct, mut one, two) = (site("Direct").await, site("First").await, site("Second").await);
    let k = testkit::kernel(vec![
        Box::new(FilesModule::default()),
        Box::new(BrowserModule),
        Box::new(fixture::Net),
    ])
    .await;
    let hub = Hub::of(&k).unwrap();
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "agt_finch");
    let base = format!("{}/company", direct.url);
    fixture::known(&k, &base);
    let article = format!("{base}/article");
    let form = format!("{base}/form");
    let first = grant(&owner, "First", &one).await;
    let second = grant(&owner, "Second", &two).await;
    let pick = "browser.profile_default_set";
    let choice = |from: &str, to: &str| json!({"agent":"agt_finch","expected":from,"choice":to});
    owner.call(pick, choice("shared", &first)).await.unwrap();
    let tab = agent.call("browser.open", json!({"url":article})).await.unwrap();
    assert_eq!(tab["profile_id"], first);
    assert_eq!(tab["title"], "First", "{tab}");
    assert_eq!(one.hits.all(), [article.as_str()]);
    assert!(two.hits.all().is_empty());
    assert!(direct.hits.all().is_empty());

    // A route is fixed for the profile. Switching the default while a request
    // awaits approval must invalidate the old review, even with both grants.
    let edit = json!({"id":first,"network_proxy":two.url});
    assert_eq!(owner.call("browser.profile_update", edit).await.unwrap_err().code, Code::InvalidInput);
    let pending = agent.call("browser.open", json!({"url":format!("{article}?review=1")})).await.unwrap_err();
    assert_eq!(pending.code, Code::ApprovalRequired, "{pending:?}");
    let id = pending.data.unwrap()["approval_id"].as_str().unwrap().to_owned();
    let seen = testkit::seen(&id);
    assert!(!seen.is_empty());
    owner.call(pick, choice(&first, &second)).await.unwrap();
    let stale =
        owner.call("approvals.answer", json!({"id":id,"seen":seen,"approve":true})).await.unwrap_err();
    assert_eq!(stale.code, Code::Conflict, "{stale:?}");
    assert_ne!(testkit::seen(&id), seen);
    owner.call("approvals.answer", json!({"id":id,"approve":false})).await.unwrap();
    let other = agent.call("browser.open", json!({"url":form})).await.unwrap();
    assert_eq!(other["profile_id"], second);
    assert_eq!(other["title"], "Second", "{other}");
    assert_eq!(two.hits.all(), [form.as_str()]);

    // Removing access blocks the default, an explicit retry and the live tab.
    // The other profile is still granted and running, but cannot take over.
    owner.call(pick, choice(&second, &first)).await.unwrap();
    owner.call("browser.profile_agents", json!({"id":first,"agents":[]})).await.unwrap();
    assert!(hub.is_running(&first) && hub.is_running(&second));
    let denied = agent.call("browser.open", json!({"url":form})).await.unwrap_err();
    assert_eq!(denied.code, Code::NotAllowedNow, "{denied:?}");
    let retry = agent.call("browser.open", json!({"url":form,"profile":first})).await.unwrap_err();
    assert_eq!(retry.code, Code::Denied, "{retry:?}");
    let go = json!({"tab":tab["id"],"url":form});
    assert_eq!(agent.call("browser.navigate", go.clone()).await.unwrap_err().code, Code::Denied);

    // Drain existing proxy connections before testing both a live navigation
    // and a fresh Chrome launch against the unavailable endpoint.
    one.stop.cancel();
    tokio::time::timeout(std::time::Duration::from_secs(10), &mut one.task).await.unwrap().unwrap();
    let failure = owner.call("browser.navigate", go).await.unwrap_err();
    assert_eq!(failure.code, Code::Unavailable, "{failure:?}");
    assert!(failure.message.contains("company network"), "{failure:?}");
    hub.stop_profile(&first).await;
    assert!(!hub.is_running(&first));
    let error = owner.call("browser.open", json!({"url":form,"profile":first})).await.unwrap_err();
    assert_eq!(error.code, Code::Unavailable, "{error:?}");
    assert!(error.message.contains("company network"), "{error:?}");
    owner.call(pick, choice(&first, &second)).await.unwrap();
    let good = agent.call("browser.open", json!({"url":article})).await.unwrap();
    assert_eq!(good["title"], "Second", "{good}");
    hub.stop_all().await;
    k.shutdown().await;
    assert_eq!(one.hits.all(), [article.as_str()]);
    assert_eq!(two.hits.all(), [form, article]);
    assert_eq!(direct.hits.all(), Vec::<String>::new());
}
