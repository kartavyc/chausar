//! Three distinct responders on loopback. Two play trusted company proxies
//! and the third would see the request only if Chrome went direct.
use axum::{Router, response::Html};
use chausar_browser::{BrowserModule, chrome, hub::Hub};
use chausar_files::FilesModule;
use chausar_kernel::testkit;
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

struct Responder {
    url: String,
    hits: Arc<AtomicUsize>,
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
    let hits = Arc::new(AtomicUsize::new(0));
    let seen = hits.clone();
    let app = Router::new().fallback(move |req: axum::extract::Request| {
        if req.uri().path().starts_with("/company") {
            seen.fetch_add(1, Ordering::SeqCst);
        }
        async move { Html(format!("<title>{title}</title><main>{title}</main>")) }
    });
    let task = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    Responder { url, hits, task }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chrome_keeps_routes_separate_on_restart_and_when_a_proxy_goes_away() {
    if chrome::find().is_none() {
        return;
    }
    let (direct, one, two) = (site("Direct").await, site("First").await, site("Second").await);
    let k = testkit::kernel(vec![Box::new(FilesModule::default()), Box::new(BrowserModule)]).await;
    let hub = Hub::of(&k).unwrap();
    let me = testkit::owner(&k);
    let url = format!("{}/company", direct.url);
    let mut ids = vec![];
    for (name, proxy) in [("First", &one), ("Second", &two)] {
        let r = me.call("browser.profile_network", json!({"name":name,"proxy":proxy.url})).await.unwrap();
        let id = r["id"].as_str().unwrap().to_owned();
        let tab = me.call("browser.open", json!({"url":url,"profile":id})).await.unwrap();
        assert_eq!(tab["title"], name, "{tab}");
        ids.push(id);
    }
    assert!(one.hits.load(Ordering::SeqCst) > 0 && two.hits.load(Ordering::SeqCst) > 0);
    hub.stop_profile(&ids[0]).await;
    one.task.abort();
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let error =
        me.call("browser.open", json!({"url":format!("{url}/new"),"profile":ids[0]})).await.unwrap_err();
    assert!(error.message.contains("company network"), "{error:?}");
    assert_eq!(direct.hits.load(Ordering::SeqCst), 0);
    let good = me.call("browser.open", json!({"url":format!("{url}/new"),"profile":ids[1]})).await.unwrap();
    assert_eq!(good["title"], "Second");
    hub.stop_all().await;
    k.shutdown().await;
}
