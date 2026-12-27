//! Finding 50: an approved order is placed once and Chausar says so. It said "nothing was done, ask
//! again" after the shop had the order, and a second yes ordered a second time.
//! A shop on this computer and a real Chrome with a throwaway profile; nothing leaves.
#[allow(dead_code)]
mod fixture;

use axum::Router;
use axum::response::Html;
use axum::routing::{get, post};
use chausar_browser::{BrowserModule, chrome, hub::Hub};
use chausar_files::FilesModule;
use chausar_kernel::testkit;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::time::Duration;

fn button(snapshot: &Value, name: &str) -> String {
    let text = snapshot["snapshot"]["text"].as_str().unwrap();
    let line = text.lines().find(|l| l.contains("button ") && l.contains(name)).expect("the button");
    line[line.find("[e").unwrap() + 1..].split(']').next().unwrap().into()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approved_order_is_placed_once_and_said_to_be_done() {
    if chrome::find().is_none() {
        eprintln!("skipped: no Chrome here");
        return;
    }
    let orders = Arc::new(AtomicUsize::new(0));
    let o = orders.clone();
    let app = Router::new()
        .route("/cart", get(|| async {
            Html("<!doctype html><title>Cart</title><h1>Cart</h1><p>1 chair, total Rs 500</p><form method=post action=/order><button>Place order</button></form>")
        }))
        .route("/order", post(move || {
            o.fetch_add(1, SeqCst);
            async { Html("<!doctype html><title>Thanks</title><h1>Ordered</h1>") }
        }));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cart = format!("http://127.0.0.1:{}/cart", l.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });

    let k = testkit::kernel(vec![
        Box::new(FilesModule::default()),
        Box::new(BrowserModule),
        Box::new(fixture::Net),
    ])
    .await;
    let (ws, now) = (testkit::first_workspace(&k), k.now());
    k.db()
        .write(|tx| chausar_net::seen::remember(tx, &ws, [cart.as_str()].into_iter(), now).map(|_| ()))
        .unwrap();
    let (me, bot) = (testkit::owner(&k), testkit::agent(&k, "agent_a"));
    let tab = bot.call("browser.open", json!({"url": cart})).await.unwrap()["id"].clone();
    let page = bot.call("browser.snapshot", json!({"tab": tab})).await.unwrap();
    let e = bot
        .call("browser.click", json!({"tab": tab, "ref": button(&page, "Place order")}))
        .await
        .unwrap_err();
    let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    assert_eq!(orders.load(SeqCst), 0, "nothing before the yes");
    let q = me.call("approvals.get", json!({"id": id})).await.unwrap();
    me.call("approvals.answer", json!({"id": id, "approve": true, "seen": q["facts"]["bound"]}))
        .await
        .unwrap();
    let mut done = Value::Null;
    for _ in 0..300 {
        done = me.call("approvals.get", json!({"id": id})).await.unwrap();
        if done["state"] != "approved" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Hub::of(&k).unwrap().stop_all().await;
    assert_eq!(orders.load(SeqCst), 1);
    assert_eq!(done["state"], "done", "{}", done["result"]);
    assert!(!done["result"].to_string().contains("nothing was done"));
    let receipts = me.call("receipts.list", json!({})).await.unwrap();
    assert_eq!(receipts[0]["state"], "confirmed", "{receipts}");
    k.shutdown().await;
}
