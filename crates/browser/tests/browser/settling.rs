use super::*;
use axum::{Router, response::Html, routing::get};
use chausar_browser::{hub::Hub, page::eval};
use chausar_kernel::{Autonomy, Module, Setup};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;
use tokio::sync::Notify;

struct Level(Autonomy);

#[async_trait::async_trait]
impl Module for Level {
    fn name(&self) -> &'static str {
        "level"
    }
    fn register(&self, s: &mut Setup) {
        let level = self.0;
        s.autonomy(move |_, _, _| Ok(level));
    }
}

#[derive(Default)]
struct Delay {
    loading: Notify,
    finish: Notify,
    posts: AtomicUsize,
}

// The document has committed, so navigation can release control, but Chrome cannot
// declare it loaded until the test releases the image request.
async fn serve() -> (String, Arc<Delay>) {
    let delay = Arc::new(Delay::default());
    let image = delay.clone();
    let form = delay.clone();
    let pending = Html("<title>Loading</title><p>Waiting</p><img src=/hold>");
    let app = Router::new()
        .route("/", get(|| async {
            Html("<a href=/slow>Next</a><form method=post action=/slow><button>Send message</button></form>")
        }))
        .route("/slow", get(move || async move { pending }).post(move || async move {
            form.posts.fetch_add(1, Ordering::SeqCst);
            pending
        }))
        .route("/hold", get(move || async move {
            image.loading.notify_one();
            image.finish.notified().await;
            "done"
        }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (base, delay)
}

#[tokio::test]
async fn a_takeover_while_settling_withholds_the_page_but_keeps_the_dispatch() {
    if chausar_browser::chrome::find().is_none() {
        eprintln!("SKIPPED: no Chrome or Chromium on this computer");
        return;
    }
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let k =
            testkit::kernel(vec![Box::new(BrowserModule), Box::new(fixture::Net), Box::new(Level(level))])
                .await;
        let owner = testkit::owner(&k);
        let agent = testkit::agent(&k, "sample");
        owner
            .call(
                "permissions.save",
                json!({"policy":{
                    "title":"Use the local fixture", "rule":"allow",
                    "scope":{"tools":["browser.click","browser.send","browser.navigate","browser.reload"]}
                }}),
            )
            .await
            .unwrap();
        for action in ["send", "navigate", "reload", "click"] {
            let (base, delay) = serve().await;
            fixture::known(&k, &base);
            let tab = open(&owner, &format!("{base}/")).await;
            let live = Hub::of(&k).unwrap().live(&tab).unwrap();
            let request = json!({"tab":tab});
            let (op, args) = match action {
                "navigate" => ("browser.navigate", json!({"tab":tab,"url":format!("{base}/slow")})),
                "reload" => {
                    eval(&live, "history.replaceState(null,'','/slow');true").await.unwrap();
                    ("browser.reload", request.clone())
                }
                _ => {
                    let (role, label) =
                        if action == "send" { ("button", "Send message") } else { ("link", "Next") };
                    let target = find(&snap(&agent, &tab).await, role, label);
                    ("browser.click", json!({"tab":tab,"ref":target}))
                }
            };
            let call = agent.call(op, args);
            tokio::pin!(call);
            tokio::select! {
                r = &mut call => panic!("{level:?} {action} ended before takeover: {r:?}"),
                () = async {
                    delay.loading.notified().await;
                    owner.call("browser.take", request.clone()).await.unwrap();
                } => {}
            }
            // Keep the original future suspended until the owner's changes are visible.
            eval(
                &live,
                r#"
                history.replaceState(null, '', '/owner-only');
                document.title = 'Owner title';
                document.querySelector('p').textContent = 'Owner text';
                document.body.insertAdjacentHTML('beforeend', '<a href="/?owner=only">Private link</a>');
                true
            "#,
            )
            .await
            .unwrap();
            if action == "click" {
                eval(&live, "setTimeout(()=>confirm('Owner dialog'),0);true").await.unwrap();
                testkit::eventually("the owner's dialog", || live.dialog.lock().unwrap().is_some()).await;
            } else {
                // Checking only the current driver would miss this change of hands.
                owner.call("browser.hand_back", request.clone()).await.unwrap();
            }
            delay.finish.notify_one();
            let done = tokio::time::timeout(Duration::from_secs(15), call).await.unwrap().unwrap();
            let steps = owner.call("browser.steps", request).await.unwrap();
            assert_eq!(steps.as_array().unwrap().len(), 2);
            assert!(!steps.to_string().contains("owner-only"));
            if action == "navigate" {
                let link = url::Url::parse(&format!("{base}/?owner=only")).unwrap();
                let verdict = k
                    .db()
                    .read(|db| chausar_net::seen::judge(db, agent.workspace()?, &link, k.now()))
                    .unwrap();
                assert!(verdict.sends(), "the owner's link must not become a known address");
            }
            if action == "send" {
                assert_eq!(delay.posts.load(Ordering::SeqCst), 1);
                let receipt = owner.call("receipts.get", json!({"id":done["receipt_id"]})).await.unwrap();
                assert_eq!(receipt["state"], "confirmed");
                assert_eq!(receipt["attempts"], 1);
                assert_eq!(receipt["response"], json!({}));
                assert_eq!(done, json!({"url":"","title":"","effect":"send","receipt_id":receipt["id"]}));
            } else {
                assert_eq!(done, json!({"url":"","title":""}), "{level:?} {action}");
            }
        }
        stop(&k).await;
        k.shutdown().await;
    }
}

#[tokio::test]
async fn opening_a_tab_never_returns_or_remembers_the_next_drivers_page() {
    let Some(k) = kernel().await else { return };
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "sample");
    for hand_back in [false, true] {
        let (base, delay) = serve().await;
        fixture::known(&k, &base);
        let url = format!("{base}/slow");
        let call = agent.call("browser.open", json!({"url":url}));
        tokio::pin!(call);
        let tab = tokio::select! {
            r = &mut call => panic!("open ended before takeover: {r:?}"),
            id = async {
                delay.loading.notified().await;
                let tabs = owner.call("browser.tabs", json!({})).await.unwrap();
                let row = tabs.as_array().unwrap().iter().find(|t| t["url"] == url).unwrap();
                let id = row["id"].as_str().unwrap().to_owned();
                owner.call("browser.take", json!({"tab":id})).await.unwrap();
                id
            } => id,
        };
        let live = Hub::of(&k).unwrap().live(&tab).unwrap();
        eval(
            &live,
            r#"
            history.replaceState(null, '', '/owner-only');
            document.title = 'Owner title';
            document.body.insertAdjacentHTML('beforeend', '<a href="/?owner=only">Private link</a>');
            true
        "#,
        )
        .await
        .unwrap();
        chausar_browser::hub::refresh(&k, owner.workspace().unwrap(), &live).await;
        if hand_back {
            owner.call("browser.hand_back", json!({"tab":tab})).await.unwrap();
        } else {
            eval(&live, "setTimeout(()=>confirm('Owner dialog'),0);true").await.unwrap();
            testkit::eventually("the owner's dialog", || live.dialog.lock().unwrap().is_some()).await;
        }
        delay.finish.notify_one();
        let opened = tokio::time::timeout(Duration::from_secs(15), call).await.unwrap().unwrap();
        assert_eq!(opened["id"], tab);
        assert_eq!(opened["url"], url);
        assert_eq!(opened["title"], "");
        assert!(opened["dialog"].is_null());
        assert_eq!(opened["state"], if hand_back { "agent" } else { "person" });
        let steps = owner.call("browser.steps", json!({"tab":tab})).await.unwrap();
        assert_eq!(steps.as_array().unwrap().len(), 1);
        assert_eq!(steps[0]["url"], url);
        let link = url::Url::parse(&format!("{base}/?owner=only")).unwrap();
        let verdict =
            k.db().read(|db| chausar_net::seen::judge(db, agent.workspace()?, &link, k.now())).unwrap();
        assert!(verdict.sends());
    }
    stop(&k).await;
}

#[tokio::test]
async fn watching_a_slow_press_preserves_the_result_and_receipt_until_a_view_takes_control() {
    let Some(k) = kernel().await else { return };
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "sample");
    owner.call("permissions.save", json!({"policy":{
        "title":"Use the local form", "rule":"allow", "scope":{"tools":["browser.click","browser.send"]}
    }})).await.unwrap();
    for borrow in [false, true] {
        let (base, delay) = serve().await;
        fixture::known(&k, &base);
        let tab = open(&owner, &format!("{base}/")).await;
        let target = find(&snap(&agent, &tab).await, "button", "Send message");
        let call = agent.call("browser.click", json!({"tab":tab,"ref":target}));
        tokio::pin!(call);
        tokio::select! {
            r = &mut call => panic!("press ended before watching: {r:?}"),
            () = delay.loading.notified() => {}
        }
        let mut signals = k.signals();
        owner.call("browser.watch", json!({"tab":tab,"on":true})).await.unwrap();
        if borrow {
            let frame = std::iter::from_fn(|| signals.try_recv().ok())
                .find(|s| s.kind == "frame" && s.channel == tab)
                .unwrap();
            let press = json!({"tab":tab,"document":frame.data["document"],
                "events":[{"kind":"key","type":"keyDown","key":"Shift"}]});
            let lease = tokio::select! {
                r = &mut call => panic!("press ended before the view took control: {r:?}"),
                r = owner.call("browser.foreground", press) => r.unwrap(),
            };
            owner
                .call("browser.foreground", json!({"tab":tab,"lease":lease["lease"],"release":true}))
                .await
                .unwrap();
        }
        owner.call("browser.watch", json!({"tab":tab,"on":false})).await.unwrap();
        delay.finish.notify_one();
        let done = tokio::time::timeout(Duration::from_secs(15), call).await.unwrap().unwrap();
        let receipt = owner.call("receipts.get", json!({"id":done["receipt_id"]})).await.unwrap();
        assert_eq!(delay.posts.load(Ordering::SeqCst), 1);
        assert_eq!(receipt["state"], "confirmed");
        if borrow {
            assert_eq!(done["url"], "");
            assert_eq!(done["title"], "");
            assert_eq!(receipt["response"], json!({}));
        } else {
            assert_eq!(done["url"], format!("{base}/slow"));
            assert_eq!(done["title"], "Loading");
            assert_eq!(receipt["response"]["url"], done["url"]);
            assert!(receipt["response"]["page_says"].as_str().unwrap().contains("Waiting"), "{receipt}");
        }
    }
    stop(&k).await;
}

#[tokio::test]
async fn a_held_checkbox_stays_used_after_watching_or_taking_over() {
    let Some(k) = kernel().await else { return };
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "sample");
    for take in [false, true] {
        let (base, delay) = serve().await;
        fixture::known(&k, &base);
        let tab = open(&owner, &format!("{base}/")).await;
        let live = Hub::of(&k).unwrap().live(&tab).unwrap();
        owner
            .call("browser.site_use", json!({"profile":live.profile_id,"site":"127.0.0.1","use":"money"}))
            .await
            .unwrap();
        // Only request the delayed resource after the gate has held the POST.
        eval(
            &live,
            r#"
            document.body.innerHTML = '<label><input type="checkbox"> In stock</label>';
            document.querySelector('input').onchange = () =>
                fetch('/slow', {method:'POST'}).catch(() => fetch('/hold'));
            true
        "#,
        )
        .await
        .unwrap();
        let target = find(&snap(&agent, &tab).await, "checkbox", "In stock");
        let backend = live.refs.lock().unwrap().by_ref[&target].backend;
        let call = agent.call("browser.click", json!({"tab":tab,"ref":target}));
        tokio::pin!(call);
        tokio::select! {
            r = &mut call => panic!("checkbox ended before its request was held: {r:?}"),
            () = delay.loading.notified() => {}
        }
        if take {
            // Continue polling until the press has released the dispatch lock.
            tokio::select! {
                r = &mut call => panic!("checkbox ended before takeover: {r:?}"),
                r = owner.call("browser.take", json!({"tab":tab})) => { r.unwrap(); }
            }
            owner.call("browser.hand_back", json!({"tab":tab})).await.unwrap();
        } else {
            for on in [true, false] {
                owner.call("browser.watch", json!({"tab":tab,"on":on})).await.unwrap();
            }
        }
        delay.finish.notify_one();
        let done = call.await.unwrap();
        assert_eq!(delay.posts.load(Ordering::SeqCst), 0);
        assert!(live.tried.lock().unwrap().contains(&backend));
        if take {
            assert_eq!(done, json!({"url":"","title":""}));
        } else {
            assert_eq!(done["ask_with"], "browser.pay");
            assert!(!done["held"].as_array().unwrap().is_empty());
        }
    }
    stop(&k).await;
}

#[tokio::test]
async fn replacing_a_watcher_during_scroll_keeps_the_result_but_discards_the_old_views_picture() {
    let Some(k) = kernel().await else { return };
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "sample");
    let (base, delay) = serve().await;
    fixture::known(&k, &base);
    let tab = open(&agent, &format!("{base}/")).await;
    let live = Hub::of(&k).unwrap().live(&tab).unwrap();
    eval(
        &live,
        "document.body.style.height='4000px'; addEventListener('scroll',()=>fetch('/hold'),{once:true});true",
    )
    .await
    .unwrap();
    let watch = |on: bool| owner.call("browser.watch", json!({"tab":tab,"on":on}));
    watch(true).await.unwrap();
    let scroll = agent.call("browser.scroll", json!({"tab":tab,"dy":400}));
    tokio::pin!(scroll);
    tokio::select! {
        r = &mut scroll => panic!("scroll finished before the page moved: {r:?}"),
        () = delay.loading.notified() => {}
    }
    watch(false).await.unwrap();
    watch(true).await.unwrap();
    let mut signals = k.signals();
    delay.finish.notify_one();
    assert_eq!(scroll.await.unwrap()["url"], format!("{base}/"));
    while let Ok(signal) = signals.try_recv() {
        assert_ne!(signal.data["after_scroll"], true);
    }
    stop(&k).await;
}
