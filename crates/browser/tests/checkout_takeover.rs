//! Fictional checkout preparation and verification on loopback. There is no charge endpoint.
#[allow(dead_code)]
mod fixture;

use axum::Router;
use axum::response::{Html, Redirect};
use axum::routing::{get, post};
use chausar_browser::{BrowserModule, chrome, hub::Hub};
use chausar_files::FilesModule;
use chausar_kernel::{Ctx, testkit};
use serde_json::{Value, json};
use std::time::Duration;

const VERIFY_PATH: &str = "/fictional-verification?session=fixture-only-marker";
const OWNER_TEXT: &str = "fictional-owner-input";

async fn until(mut read: impl AsyncFnMut() -> Option<Value>) -> Value {
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            if let Some(v) = read().await {
                return v;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("the checkout reached the expected state")
}

async fn tab(me: &Ctx, id: &Value) -> Value {
    me.call("browser.tab", json!({"tab":id})).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn checkout_verification_stays_with_the_owner_until_the_page_is_discarded() {
    if chrome::find().is_none() {
        eprintln!("skipped: no Chrome here");
        return;
    }
    let site = Router::new()
        .route(
            "/cart",
            get(|| async {
                Html(
                    r#"<!doctype html><h1>Fictional checkout</h1>
                <p>Merchant: Paper Garden</p><p>Total: INR 500.00</p>
                <form method=post action=/prepare><button>Pay now</button></form>"#,
                )
            }),
        )
        .route("/prepare", post(|| async { Redirect::to(VERIFY_PATH) }))
        .route(
            "/fictional-verification",
            get(|| async {
                Html(
                    r#"<!doctype html><title>Private fixture page</title>
                <h1>Verify your identity</h1><p id=merchant>Merchant: Paper Garden</p>
                <p id=total>Total: ₹500</p>
                <label>Verification code <input id=code autofocus autocomplete=one-time-code></label>
                <script>
                  code.oninput = () => {
                    merchant.textContent = 'Merchant: Different Shop';
                    total.textContent = 'Total: INR 750';
                    document.title = code.value;
                  };
                </script>"#,
                )
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cart = format!("http://{}/cart", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, site).await.unwrap() });
    let k = testkit::kernel(vec![
        Box::new(FilesModule::default()),
        Box::new(BrowserModule),
        Box::new(fixture::Net),
    ])
    .await;
    let ws = testkit::first_workspace(&k);
    k.db()
        .write(|tx| chausar_net::seen::remember(tx, &ws, [cart.as_str()].into_iter(), k.now()).map(|_| ()))
        .unwrap();
    let (me, agent) = (testkit::owner(&k), testkit::agent(&k, "agent_a"));
    let id = agent.call("browser.open", json!({"url":cart})).await.unwrap()["id"].clone();
    let snap = agent.call("browser.snapshot", json!({"tab":id})).await.unwrap();
    let button = snap["snapshot"]["text"]
        .as_str()
        .unwrap()
        .lines()
        .find(|line| line.contains("button") && line.contains("Pay now"))
        .expect("checkout button");
    let reference = button.split_once("[e").unwrap().1.split(']').next().unwrap();
    let approval = agent
        .call("browser.click", json!({"tab":id,"ref":format!("e{reference}")}))
        .await
        .unwrap_err()
        .data
        .unwrap()["approval_id"]
        .clone();
    let reviewed = me.call("approvals.get", json!({"id":approval})).await.unwrap();
    me.call("approvals.answer", json!({"id":approval,"approve":true,"seen":reviewed["facts"]["bound"]}))
        .await
        .unwrap();

    let waiting = until(async || {
        let row = tab(&me, &id).await;
        (row["state"] == "asked").then_some(row)
    })
    .await;
    assert_eq!(waiting["checkout"]["merchant"], "Paper Garden", "{waiting}");
    assert_eq!(waiting["checkout"]["total"], json!({"minor":50000,"currency":"INR"}), "{waiting}");
    assert_eq!(waiting["checkout"]["changed"], false, "{waiting}");
    assert!(!waiting.to_string().contains("fixture-only-marker"));
    let ended = until(async || {
        let a = me.call("approvals.get", json!({"id":approval})).await.unwrap();
        (a["state"] != "approved").then_some(a)
    })
    .await;
    assert_eq!(ended["state"], "done", "{ended}");
    assert!(!ended.to_string().contains("Private fixture page"));
    assert!(me.call("browser.hand_back", json!({"tab":id,"clear_checkout":true})).await.is_err());

    for tool in [
        "browser.tab",
        "browser.snapshot",
        "browser.read",
        "browser.reader",
        "browser.screenshot",
        "browser.back",
    ] {
        assert!(agent.call(tool, json!({"tab":id})).await.is_err(), "{tool}");
    }
    assert!(agent.call("browser.tabs", json!({})).await.unwrap().as_array().unwrap().is_empty());
    assert!(agent.call("browser.type", json!({"tab":id,"text":"fictional","ref":"e1"})).await.is_err());

    let mut signals = k.signals();
    me.call("browser.take", json!({"tab":id})).await.unwrap();
    let document = until(async || {
        let reply = me.call("browser.watch", json!({"tab":id,"on":true})).await.unwrap();
        let doc = &reply["private_frame"]["document"];
        doc.is_string().then(|| doc.clone())
    })
    .await;
    assert!(
        !std::iter::from_fn(|| signals.try_recv().ok())
            .any(|s| s.kind == "frame" && id.as_str() == Some(s.channel.as_str()))
    );
    assert!(
        me.call("browser.foreground", json!({"tab":id,"document":document,"release":true})).await.is_err()
    );
    assert!(me.call("browser.screenshot", json!({"tab":id})).await.is_err());
    let events = json!([{"kind":"text","text":OWNER_TEXT}]);
    assert!(me.call("browser.input", json!({"tab":id,"events":events})).await.is_err());
    me.call("browser.input", json!({"tab":id,"document":document,"events":events})).await.unwrap();
    let changed = until(async || {
        let row = tab(&me, &id).await;
        (row["checkout"]["changed"] == true).then_some(row)
    })
    .await;
    assert_eq!(changed["state"], "person");
    assert_eq!(changed["checkout"]["total"], waiting["checkout"]["total"]);
    assert!(me.call("browser.hand_back", json!({"tab":id})).await.is_err());
    let handed_back = me.call("browser.hand_back", json!({"tab":id,"clear_checkout":true})).await.unwrap();
    assert_eq!(handed_back["state"], "agent", "{handed_back}");
    assert!(handed_back["checkout"].is_null());
    let new_page = agent.call("browser.snapshot", json!({"tab":id})).await.unwrap();
    assert_eq!(new_page["url"], "about:blank", "{new_page}");
    assert!(agent.call("browser.back", json!({"tab":id})).await.is_err());
    let history = me.call("browser.history", json!({"tab":id})).await.unwrap();
    let steps = me.call("browser.steps", json!({"tab":id})).await.unwrap();
    for out in [&new_page, &history, &steps, &changed] {
        assert!(!out.to_string().contains("fixture-only-marker"), "{out}");
        assert!(!out.to_string().contains(OWNER_TEXT), "{out}");
    }
    Hub::of(&k).unwrap().stop_all().await;
    k.shutdown().await;
}
