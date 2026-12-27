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
