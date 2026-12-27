//! Real Chrome, synthetic pages and an isolated engine. All network listeners
//! and destinations are loopback. No visited page belongs to another profile.
#![cfg(unix)]
use axum::{Router, extract::Request, http::header, response::Html};
use chausar_browser::{BrowserModule, chrome};
use chausar_files::FilesModule;
use chausar_kernel::{Actor, Code, Kernel, testkit};
use serde_json::{Value, json};
use std::{
    fs,
    sync::{Arc, Mutex},
    time::Duration,
};

async fn setup() -> Kernel {
    testkit::kernel(vec![Box::new(FilesModule::default()), Box::new(BrowserModule)]).await
}

struct Site {
    url: String,
    visits: Arc<Mutex<Vec<(String, String)>>>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Site {
    fn drop(&mut self) {
        self.task.abort();
    }
}
async fn site() -> Site {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let visits = Arc::new(Mutex::new(Vec::new()));
    let seen = visits.clone();
    let app = Router::new().fallback(move |r: Request| {
        let cookie = r.headers().get(header::COOKIE).and_then(|v| v.to_str().ok()).unwrap_or("").to_owned();
        seen.lock().unwrap().push((r.uri().path().to_string(), cookie));
        async move {
            ([(header::SET_COOKIE, "temporary=yes; Path=/")], Html("<title>Fixture</title><input autofocus>"))
        }
    });
    let task = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    Site { url, visits, task }
}
async fn frame(k: &Kernel, tab: &Value, url: &str) -> Value {
    for _ in 0..40 {
        let view = testkit::owner(k).call("browser.private_frame", tab.clone()).await.unwrap();
        if view["url"] == url {
            assert!(view["data"].as_str().is_some_and(|s| s.starts_with("/9j/")));
            return view;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    panic!("no current frame");
}

#[tokio::test]
async fn rejects_unsafe_addresses_and_non_owner_without_launching() {
    let k = setup().await;
    let me = testkit::owner(&k);
    for url in [
        "",
        "file:///tmp/no",
        "javascript:void(0)",
        "chrome://version",
        "data:text/plain,1",
        "https://name@localhost/",
        "https://name:pass@localhost/",
    ] {
        assert!(me.call("browser.private_open", json!({"url":url})).await.is_err());
    }
    for c in [
        testkit::owner(&k).with_paired(true),
        testkit::owner(&k).with_remote_origin(true).with_remote_origin(false),
        testkit::agent(&k, "helper"),
    ] {
        assert_eq!(c.call("browser.status", json!({})).await.unwrap()["private_available"], false);
        for (op, input) in [
            ("browser.private_open", json!({"url":"http://127.0.0.1/"})),
            ("browser.private_frame", json!({"tab":"fixture"})),
            ("browser.private_act", json!({"tab":"fixture","action":{"kind":"back"}})),
            ("browser.private_close", json!({"tab":"fixture"})),
        ] {
            assert_eq!(c.call(op, input).await.unwrap_err().code, Code::Denied)
        }
    }
    assert!(!k.home().root().join("browser-temporary").exists());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fresh_cookies_in_each_tab_and_no_history_or_recording() {
    if chrome::find().is_none() {
        return;
    }
    let k = setup().await;
    let me = testkit::owner(&k);
    let other = me.call("workspaces.create", json!({"kind":"business","name":"Other room"})).await.unwrap();
    let other = k.ctx(Actor::Owner, other["id"].as_str());
    let local = site().await;
    let url = format!("{}/private-test-path", local.url);
    let open = json!({"url":url});
    assert_eq!(me.call("browser.status", json!({})).await.unwrap()["private_available"], true);
    let a = me.call("browser.private_open", open.clone()).await.unwrap();
    let before = frame(&k, &a, &url).await;
    assert!(other.call("browser.private_frame", a.clone()).await.is_err());
    assert!(other.call("browser.private_close", a.clone()).await.is_err());
    assert!(me.call("browser.tab", a.clone()).await.is_err());
    let control = |action: Value| json!({"tab":a["tab"],"action":action});
    assert!(
        me.call(
            "browser.private_act",
            control(json!({"kind":"input","document":before["document"],"event":{"kind":"script"}}))
        )
        .await
        .is_err()
    );
    me.call("browser.private_act",control(json!({"kind":"input","document":before["document"],"event":{"kind":"text","text":"unlogged-fixture"}}))).await.unwrap();
    let second = format!("{}/second", local.url);
    me.call("browser.private_act", control(json!({"kind":"navigate","url":second}))).await.unwrap();
    frame(&k, &a, &second).await;
    assert!(
        me.call(
            "browser.private_act",
            control(
                json!({"kind":"input","document":before["document"],"event":{"kind":"text","text":"stale"}})
            )
        )
        .await
        .is_err()
    );
    let b = me.call("browser.private_open", open).await.unwrap();
    frame(&k, &b, &url).await;
    {
        let log = local.visits.lock().unwrap();
        assert_eq!(
            log.iter().filter(|(path, cookie)| path == "/private-test-path" && cookie.is_empty()).count(),
            2
        );
        assert!(log.iter().any(|(path, cookie)| path == "/second" && cookie == "temporary=yes"));
    }
    me.call("browser.private_close", a.clone()).await.unwrap();
    assert!(me.call("browser.private_frame", a).await.is_err());
    frame(&k, &b, &url).await;
    me.call("browser.stop", json!({})).await.unwrap();
    assert!(me.call("browser.private_frame", b).await.is_err());
    let _running = me.call("browser.private_open", json!({"url":url})).await.unwrap();
    k.db().read(|db|{
        for t in ["browser_profiles","browser_tabs","browser_history","browser_steps","browser_annotations","browser_downloads"] {
            assert_eq!(db.query_row(&format!("SELECT count(*) FROM {t}"),[],|r|r.get::<_,i64>(0))?,0,"{t}");
        }
        assert_eq!(db.query_row("SELECT count(*) FROM events WHERE data LIKE '%private-test-path%' OR data LIKE '%unlogged-fixture%' OR topic LIKE 'browser_%'",[],|r|r.get::<_,i64>(0))?,0);
        Ok(())
    }).unwrap();
    k.shutdown().await;
    assert_eq!(fs::read_dir(k.home().root().join("browser-temporary")).unwrap().count(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_routing_is_inherited_and_a_missing_proxy_never_goes_direct() {
    if chrome::find().is_none() {
        return;
    }
    let k = setup().await;
    let me = testkit::owner(&k);
    let dest = site().await;
    let proxy = site().await;
    let profile =
        me.call("browser.profile_network", json!({"name":"Office","proxy":proxy.url})).await.unwrap();
    let url = format!("{}/private-network", dest.url);
    let input = json!({"url":url,"profile":profile["id"]});
    let other = me.call("workspaces.create", json!({"kind":"business","name":"Other room"})).await.unwrap();
    assert!(
        k.ctx(Actor::Owner, other["id"].as_str()).call("browser.private_open", input.clone()).await.is_err()
    );
    let tab = me.call("browser.private_open", input.clone()).await.unwrap();
    frame(&k, &tab, &url).await;
    assert!(proxy.visits.lock().unwrap().iter().any(|(path, _)| path == "/private-network"));
    me.call("browser.private_close", tab).await.unwrap();
    drop(proxy);
    let err = me.call("browser.private_open", input).await.unwrap_err();
    assert!(err.message.contains("company network"), "{err:?}");
    assert!(dest.visits.lock().unwrap().is_empty());
    assert_eq!(fs::read_dir(k.home().root().join("browser-temporary")).unwrap().count(), 0);
    k.shutdown().await;
}

#[tokio::test]
async fn startup_removes_only_stale_private_sessions_in_this_home() {
    use chausar_kernel::Clock;
    let home = testkit::temp_home();
    let root = home.root().join("browser-temporary");
    let folder = || {
        let p = root.join(uuid::Uuid::new_v4().simple().to_string());
        fs::create_dir_all(p.join("profile")).unwrap();
        fs::write(p.join("profile").join("Fixture"), b"discard").unwrap();
        let file = fs::File::create_new(p.join("lease")).unwrap();
        (p, file)
    };
    let (abandoned, old) = folder();
    drop(old);
    let (in_use, lock) = folder();
    lock.try_lock().unwrap();
    let normal = home.root().join("browser/profiles/fixture");
    fs::create_dir_all(&normal).unwrap();
    fs::write(normal.join("keep"), b"unrelated").unwrap();
    let symlink = root.join(uuid::Uuid::new_v4().simple().to_string());
    std::os::unix::fs::symlink(&normal, &symlink).unwrap();
    let k = testkit::open(
        home,
        Clock::manual(testkit::START),
        vec![Box::new(FilesModule::default()), Box::new(BrowserModule)],
    );
    k.start().await.unwrap();
    assert!(!abandoned.exists());
    assert!(in_use.join("profile/Fixture").is_file());
    assert!(normal.join("keep").is_file());
    assert!(symlink.is_symlink());
    k.shutdown().await;
}
