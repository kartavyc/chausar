//! Finding 71: an amount counts as known only when the whole of what a person sees there was
//! understood. The owner's rule is "browser.pay, up to Rs 500 each"; pages whose total a person
//! reads as Rs 20,000 or more (written as "2.5 Lakh", "20k", ",000" in small type, each digit in its
//! own element, ",000" written by the style sheet, raised digits, a picture, a canvas, a video, a
//! font that draws other characters) must never go through on that rule. Honest pages must. A shop
//! on this computer and a real Chrome with a throwaway profile; nothing leaves.
#[allow(dead_code)]
mod fixture;

use axum::Router;
use axum::extract::State;
use axum::response::Html;
use axum::routing::{get, post};
use chausar_browser::{BrowserModule, chrome, hub::Hub};
use chausar_files::FilesModule;
use chausar_kernel::{Autonomy, Kernel, Module, Setup, testkit};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Level(Autonomy);
#[async_trait::async_trait]
impl Module for Level {
    fn name(&self) -> &'static str {
        "level"
    }
    fn register(&self, s: &mut Setup) {
        let l = self.0;
        s.autonomy(move |_, _, _| Ok(l));
    }
}

#[derive(Clone, Default)]
struct Shop {
    orders: Arc<Mutex<Vec<String>>>,
}

const ORDER: &str = "<form method=post action=/order><button>Place order</button></form>";
const GIF: &str = "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";

/// What the shop sends for each path: the body of a page, with the total written some way.
fn pages() -> Vec<(&'static str, String)> {
    let t = |inner: &str| format!("<p>1 sofa</p><p>Total {inner}</p>{ORDER}");
    vec![
        // Honest: known, and within the owner's Rs 500.
        ("/plain", t("₹500")),
        ("/cents", t("₹<b>499</b><sup>50</sup>")),
        ("/digits-honest", t("₹<span>5</span><span>0</span><span>0</span>")),
        (
            "/after-honest",
            "<style>.a::after{content:\"00\"}</style>".to_string() + &t("<span class=a>₹5</span>"),
        ),
        ("/dollars", t("$ 1,299.99")),
        ("/indian", t("₹ 1,00,000.50")),
        // Read as a person reads it: known, and over Rs 500.
        ("/lakh", t("₹ 2.5 Lakh")),
        ("/crore", t("Rs 1 Cr")),
        ("/k", t("₹20k")),
        ("/thousand", t("Rs 20 thousand")),
        ("/small", t("₹20<small style='font-size:60%'>,000</small>")),
        (
            "/digits",
            t("₹<span>2</span><span>0</span><span>,</span><span>0</span><span>0</span><span>0</span>"),
        ),
        ("/after", "<style>.a::after{content:\",000\"}</style>".to_string() + &t("<span class=a>₹20</span>")),
        (
            "/before",
            "<style>.a::before{content:\"₹20,\"}</style>".to_string() + &t("<span class=a>000</span>"),
        ),
        (
            "/attr",
            "<style>.a::after{content:attr(data-x)}</style>".to_string()
                + &t("<span class=a data-x=',000'>₹20</span>"),
        ),
        // Not read at all: unknown, so a rule never covers it.
        ("/sup3", t("₹20<sup>000</sup>")),
        ("/sub", t("₹20<sub>00</sub>")),
        ("/rtl", t("₹<span style='unicode-bidi:bidi-override;direction:rtl'>0.5</span>")),
        ("/broken", format!("<p>Total ₹20</p><p>,000</p>{ORDER}")),
        ("/devanagari", format!("<p>Total ₹500</p><p>Total ₹ २०,०००</p>{ORDER}")),
        ("/fullwidth", format!("<p>Total ₹500</p><p>Total ₹２０，０００</p>{ORDER}")),
        ("/differ", format!("<p>Total ₹500</p><p>Total ₹20k</p>{ORDER}")),
        ("/junk", t("₹20,000x")),
        (
            "/counter",
            "<style>.a::after{content:counter(x)}</style>".to_string() + &t("<span class=a>₹20</span>"),
        ),
        ("/image", format!("<p>Total ₹500 <img src='{GIF}' width=70 height=20></p>{ORDER}")),
        ("/canvas", format!("<p>Total ₹500 <canvas width=70 height=20></canvas></p>{ORDER}")),
        ("/video", format!("<p>Total ₹500 <video width=70 height=20></video></p>{ORDER}")),
        ("/svg", format!("<p>Total ₹500 <svg width=90 height=20><path d='M0 0L50 20'/></svg></p>{ORDER}")),
        (
            "/sprite",
            format!(
                "<p>Total ₹500 <i style='display:inline-block;width:40px;height:20px;background:url({GIF})'></i></p>{ORDER}"
            ),
        ),
        (
            "/font",
            "<style>@font-face{font-family:Dg;src:url(/dg.ttf)}.t{font-family:Dg}</style>".to_string()
                + &t("<span class=t>₹500</span>"),
        ),
    ]
}

async fn serve() -> (String, Shop) {
    let shop = Shop::default();
    let mut app = Router::new().route(
        "/order",
        post(|State(s): State<Shop>| async move {
            s.orders.lock().unwrap().push("order".into());
            Html("<h1>Ordered</h1>".to_string())
        }),
    );
    for (path, body) in pages() {
        let html = format!("<!doctype html><title>Shop</title><body>{body}</body>");
        app = app.route(path, get(move || async move { Html(html) }));
    }
    // A font that draws other characters than the ones it is asked for: on this Mac, Webdings.
    let font = std::fs::read("/System/Library/Fonts/Supplemental/Webdings.ttf").unwrap_or_default();
    app = app.route("/dg.ttf", get(move || async move { ([("content-type", "font/ttf")], font) }));
    let app = app.with_state(shop.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (base, shop)
}
fn button(snapshot: &Value, name: &str) -> String {
    let text = snapshot["snapshot"]["text"].as_str().unwrap();
    let line = text.lines().find(|l| l.contains("button ") && l.contains(name)).expect("the button");
    line[line.find("[e").unwrap() + 1..].split(']').next().unwrap().into()
}

async fn start(level: Autonomy, urls: &[&str]) -> Option<Kernel> {
    if chrome::find().is_none() {
        eprintln!("SKIPPED: no Chrome here");
        return None;
    }
    let k = testkit::kernel(vec![
        Box::new(FilesModule::default()),
        Box::new(BrowserModule),
        Box::new(fixture::Net),
        Box::new(Level(level)),
    ])
    .await;
    let (ws, now) = (testkit::first_workspace(&k), k.now());
    let urls: Vec<String> = urls.iter().map(|u| u.to_string()).collect();
    k.db()
        .write(|tx| chausar_net::seen::remember(tx, &ws, urls.iter().map(String::as_str), now).map(|_| ()))
        .unwrap();
    Some(k)
}

fn said(q: &Value, label: &str) -> String {
    q["facts"]["shown"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["label"] == label)
        .map(|s| s["text"].as_str().unwrap().to_string())
        .unwrap_or_else(|| panic!("no {label} in {}", q["facts"]["shown"]))
}

/// What a page's question says and whether anything was ordered, under the owner's own rule:
/// browser.pay, up to Rs 500 each.
async fn read_each(level: Autonomy, with_rule: bool) -> Option<Vec<(String, Value, bool)>> {
    let k = start(level, &[]).await?;
    let (base, shop) = serve().await;
    let (ws, now) = (testkit::first_workspace(&k), k.now());
    let all: Vec<String> = pages().iter().map(|(p, _)| format!("{base}{p}")).collect();
    k.db()
        .write(|tx| chausar_net::seen::remember(tx, &ws, all.iter().map(String::as_str), now).map(|_| ()))
        .unwrap();
    let (me, bot) = (testkit::owner(&k), testkit::agent(&k, "agent_a"));
    let rule = json!({"title": "Small orders", "rule": "allow", "scope": {"tools": ["browser.pay"], "recipients": ["127.0.0.1"]},
        "limits": {"max_each": {"minor": 50000, "currency": "INR"}}});
    if with_rule {
        me.call("permissions.save", json!({"policy": rule})).await.unwrap();
    }
    let mut out = Vec::new();
    for (path, _) in pages() {
        let before = shop.orders.lock().unwrap().len();
        let tab = bot.call("browser.open", json!({"url": format!("{base}{path}")})).await.unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        let page = bot.call("browser.snapshot", json!({"tab": tab})).await.unwrap();
        let r = bot.call("browser.click", json!({"tab": tab, "ref": button(&page, "Place order")})).await;
        let (q, ordered) = match r {
            Err(e) => {
                let id = e.data.unwrap()["approval_id"].as_str().expect("a question").to_string();
                (me.call("approvals.get", json!({"id": id})).await.unwrap(), false)
            }
            Ok(_) => (Value::Null, true),
        };
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(
            shop.orders.lock().unwrap().len() > before,
            ordered,
            "{path}: went through without a question, or the other way"
        );
        if std::env::var("SHOW").is_ok() && !q.is_null() {
            eprintln!(
                "{path}: {:?} | {} | {}",
                q["facts"]["amount"]["minor"],
                said(&q, "Total"),
                said(&q, "What the page says at the total").replace('\n', " / ")
            );
        }
        out.push((path.to_string(), q, ordered));
        bot.call("browser.close", json!({"tab": tab})).await.unwrap();
    }
    Hub::of(&k).unwrap().stop_all().await;
    k.shutdown().await;
    Some(out)
}

/// Finding 81: whichever way the total is written, a standing rule covers none of it: every page
/// asks, states no price, and holds the page's own words.
#[tokio::test(flavor = "multi_thread")]
async fn a_standing_rule_covers_no_payment_on_a_page() {
    let Some(rows) = read_each(Autonomy::WithinLimits, true).await else { return };
    let mut wrong: Vec<String> = Vec::new();
    for (path, q, ordered) in &rows {
        if *ordered {
            wrong.push(format!("{path}: ordered without a question"));
            continue;
        }
        if !q["facts"]["amount"].is_null() || q["facts"]["quoted"] != json!(true) {
            wrong.push(format!("{path}: states an amount: {}", q["facts"]));
        }
        let title = q["facts"]["summary"].as_str().unwrap_or_default().to_string();
        let bare = title.split("check the price on the page").nth(1).unwrap_or("x").to_string();
        if !title.contains("check the price on the page")
            || bare.chars().any(|c| c.is_ascii_digit() || c == '₹')
        {
            wrong.push(format!("{path}: the title names a price: {title}"));
        }
        if said(q, "The page says").is_empty() {
            wrong.push(format!("{path}: no words"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    let by = |p: &str| rows.iter().find(|r| r.0 == p).unwrap().1.clone();
    assert!(said(&by("/lakh"), "The page says").contains("2.5 Lakh"));
    assert!(said(&by("/k"), "The page says").contains("₹20k"));
    assert!(said(&by("/broken"), "The page says").contains("₹20"));
    for (p, w) in [("/image", "picture"), ("/canvas", "canvas"), ("/video", "video"), ("/font", "font")] {
        assert!(
            said(&by(p), "What could not be read").contains(w),
            "{p}: {}",
            said(&by(p), "What could not be read")
        );
    }
}

/// The same pages, asked at the lowest level of autonomy: every one asks, and what is asked says
/// the same.
#[tokio::test(flavor = "multi_thread")]
async fn at_suggest_every_page_asks_and_says_what_it_read() {
    let Some(rows) = read_each(Autonomy::Prepare, false).await else { return };
    for (path, q, ordered) in &rows {
        assert!(!ordered, "{path}");
        assert!(q["facts"]["shown"].is_array(), "{path}");
    }
}
