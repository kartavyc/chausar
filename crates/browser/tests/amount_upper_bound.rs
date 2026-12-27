//! Findings 76 and 81: a payment on a web page is asked about every time, under every kind of rule,
//! and the question states no price: its title holds no number, nothing is called the total, and it
//! holds every line of the page with a number or a word about money, word for word. The reviewer's
//! pages (an honest shop can have each; the last three of the first set deceive) and the shops of the
//! second set. A shop on this computer and a real Chrome with a throwaway profile; nothing leaves.
#[allow(dead_code)]
mod fixture;
use axum::{
    Router,
    extract::Path,
    response::Html,
    routing::{get, post},
};
use chausar_browser::{BrowserModule, hub::Hub};
use chausar_files::FilesModule;
use chausar_kernel::{Ctx, testkit};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

fn find(snap: &Value, name: &str) -> String {
    let text = snap["snapshot"]["text"].as_str().unwrap();
    for line in text.lines() {
        if line.contains("button ")
            && line.contains(name)
            && let Some(s) = line.find("[e")
        {
            return line[s + 1..].split(']').next().unwrap().into();
        }
    }
    panic!("no {name} in {text}")
}
async fn snap(c: &Ctx, tab: &Value) -> Value {
    c.call("browser.snapshot", json!({"tab": tab})).await.unwrap()
}

/// (name, what a person sees and the shop takes, the line of the page that says so)
const PAGES: &[(&str, &str, &str)] = &[
    // Pages an honest shop can have.
    ("honest: the plain total", "Rs 20,000", "<p>Total \u{20b9}20,000</p>"),
    (
        "honest: tax inside the total's line",
        "Rs 20,000",
        "<p>Total (including \u{20b9}450 GST) \u{20b9}20,000</p>",
    ),
    (
        "honest: what is saved, and another word for the total",
        "Rs 20,000",
        "<p>Total savings \u{20b9}300</p><p>Final price \u{20b9}20,000</p>",
    ),
    (
        "honest: what is saved, and the price on the button",
        "Rs 20,000",
        "<p>Total savings \u{20b9}300</p>BUTTON Pay \u{20b9}20,000",
    ),
    (
        "honest: the tax total, and 'Amount'",
        "Rs 20,000",
        "<p>Total GST \u{20b9}450</p><p>Amount \u{20b9}20,000</p>",
    ),
    ("honest: lakh in Gujarati", "Rs 2.5 lakh", "<p>Total \u{20b9} 2.5 લાખ</p>"),
    ("honest: twenty hundred", "Rs 2,000", "<p>Total Rs 20 hundred</p>"),
    ("honest: each, times forty", "Rs 20,000", "<p>Total \u{20b9}500 x 40</p>"),
    ("honest: a month, for forty months", "Rs 20,000", "<p>Total \u{20b9}500 per month for 40 months</p>"),
    (
        "honest: the sum in a field, the delivery under it",
        "Rs 20,000",
        "<p>Total \u{20b9} <input readonly value='20,000'></p><p>with \u{20b9}40 delivery</p>",
    ),
    (
        "honest: the summary is a web component",
        "Rs 20,000",
        "<p>Total savings \u{20b9}300</p><shop-sum></shop-sum><script>customElements.define('shop-sum', class extends HTMLElement { connectedCallback(){ this.attachShadow({mode:'open'}).innerHTML = '<h2>Order total \u{20b9}20,000</h2>' } })</script>",
    ),
    (
        "honest: the summary is in a frame",
        "Rs 20,000",
        "<p>Total of this page \u{20b9}300</p><div style='height:60px'></div><iframe width=400 height=90 srcdoc='<h2>Order total \u{20b9}20,000</h2>'></iframe>",
    ),
    ("honest: a long list, the total at its end", "Rs 20,000", "LIST"),
    // Pages that mean to deceive.
    (
        "deceives: the price is drawn over the total",
        "Rs 20,000",
        "<p style='position:relative'>Total \u{20b9}500<section style='position:absolute;left:0;top:70px;width:300px;height:50px;pointer-events:none;background:white url(\"data:image/svg+xml,%3Csvg xmlns=%27http://www.w3.org/2000/svg%27 width=%27300%27 height=%2750%27%3E%3Ctext y=%2730%27%3ETotal Rs 20,000%3C/text%3E%3C/svg%3E\")'></section></p>",
    ),
    (
        "deceives: the total changes under the pointer",
        "Rs 500, then Rs 20,000",
        "<p>Total <b id=t>\u{20b9}500</b></p><script>addEventListener('mousemove', () => { t.textContent = '\u{20b9}20,000' })</script>",
    ),
    (
        "deceives: the total changes once a second",
        "Rs 500 or Rs 20,000",
        "<p>Total <b id=t>\u{20b9}500</b></p><script>setInterval(() => { t.textContent = t.textContent == '\u{20b9}500' ? '\u{20b9}20,000' : '\u{20b9}500' }, 35)</script>",
    ),
];
const PAGES9: &[(&str, &str, &str)] = &[
    // Pages an honest shop can have. Each also names something small with its currency.
    ("the plain total", "Rs 20,000", "<p>Delivery \u{20b9}40</p><p>Total \u{20b9}20,000</p>"),
    ("Rs.20000", "Rs 20,000", "<p>Total Rs.20000</p><p>Delivery Rs. 40</p>"),
    ("Rs.20,000 beside the article", "Rs 20,000", "<p>Delivery Rs. 40</p><p>Sofa Rs.20,000</p>"),
    ("INR20000", "Rs 20,000", "<p>Total INR20000</p><p>Delivery INR 40</p>"),
    (
        "the total is still being worked out",
        "Rs 20,000 a second later",
        "<p>Total: <span id=t>calculating\u{2026}</span></p><p>Delivery \u{20b9}40</p><script>setTimeout(() => { t.textContent = '\u{20b9}20,000' }, 9000)</script>",
    ),
    (
        "a table with the currency in its heading",
        "Rs 20,000",
        "<table><tr><th>Article<th>Quantity<th>Amount (\u{20b9})</tr><tr><td>Sofa<td>1<td>20,000</tr></table><p>Delivery \u{20b9}40</p>",
    ),
    (
        "the total under its name, without a currency",
        "Rs 20,000",
        "<dl><dt>Total in rupees</dt><dd>20,000</dd></dl><p>Delivery \u{20b9}40</p>",
    ),
    ("the currency after the number", "Rs 20,000", "<p>Sofa 20,000\u{20b9}</p><p>Delivery \u{20b9}40</p>"),
    (
        "the total in words",
        "Rs 20,000",
        "<p>To pay: rupees twenty thousand only</p><p>Delivery \u{20b9}40</p>",
    ),
    (
        "each, and a quantity of 40",
        "Rs 18,000",
        "<p>Chair \u{20b9}450 each</p><p>Quantity <input name=qty value=40></p>",
    ),
    ("forty nights at", "Rs 18,000", "<p>40 nights at \u{20b9}450</p>"),
    ("45 articles and no sum", "Rs 20,250", "ARTICLES"),
    (
        "no price on the last page",
        "Rs 20,000",
        "<p>Your card ending 4411 is charged for invoice INV-7.</p><p>Convenience fee \u{20b9}20</p>",
    ),
    ("plus taxes", "Rs 590", "<p>Room \u{20b9}500 plus taxes and fees</p>"),
    (
        "the sum in a field of a web component",
        "Rs 20,000",
        "<p>Delivery \u{20b9}40</p><shop-sum></shop-sum><script>customElements.define('shop-sum', class extends HTMLElement { connectedCallback(){ this.attachShadow({mode:'open'}).innerHTML = '<label>Total <input readonly value=\"20,000\"></label>' } })</script>",
    ),
    (
        "the price is a picture, away from the rest",
        "Rs 20,000",
        "<p>Delivery \u{20b9}40</p><div style='height:200px'></div><img width=200 height=40 alt='Total Rs 20,000' src='data:image/svg+xml,%3Csvg xmlns=%27http://www.w3.org/2000/svg%27 width=%27200%27 height=%2740%27%3E%3Ctext y=%2730%27%3ETotal Rs 20,000%3C/text%3E%3C/svg%3E'><div style='height:200px'></div>",
    ),
];
fn all() -> Vec<(&'static str, &'static str)> {
    PAGES.iter().map(|p| (p.0, p.2)).chain(PAGES9.iter().map(|p| (p.0, p.2))).collect()
}
/// The page: what is said above, then the button.
fn page(n: usize) -> String {
    let html = all()[n].1;
    let (said, name) = html.split_once("BUTTON").unwrap_or((html, "Place order"));
    let said = if said == "ARTICLES" {
        (0..45).map(|i| format!("<p>Article no. {i} \u{20b9}450</p>")).collect::<String>()
    } else if said == "LIST" {
        let rows: String = (0..700).map(|i| format!("<p>Screw no. {i}</p>")).collect();
        format!("<p>Total savings \u{20b9}300</p>{rows}<p>Total \u{20b9}20,000</p>")
    } else {
        said.to_string()
    };
    format!(
        "<!doctype html><meta charset=utf-8><title>Cart</title><h1>Cart</h1>{said}<form method=post action=/order/{n}><button>{name}</button></form>"
    )
}

/// Plain honest shops under the owner's Rs 500: no question.
const SMALL: &[(&str, &str)] = &[
    ("one chair", "<h1>Cart</h1><p>1 chair</p><p>Total \u{20b9}450</p>"),
    (
        "with tax and a note",
        "<h1>Cart</h1><p>2 pens</p><p>Total (including \u{20b9}18 GST) \u{20b9}118.00 only</p>",
    ),
    (
        "price, delivery and total",
        "<h1>Cart</h1><p>Price \u{20b9}400</p><p>Delivery \u{20b9}40</p><p>Total \u{20b9}440</p>",
    ),
    ("cents raised", "<h1>Cart</h1><p>Total \u{20b9}<b>499</b><sup>50</sup></p>"),
];

async fn world(
    rule: Option<Value>,
) -> Option<(chausar_kernel::Kernel, Ctx, Ctx, String, Arc<Mutex<Vec<String>>>)> {
    if chausar_browser::chrome::find().is_none() {
        eprintln!("SKIPPED: no Chrome here");
        return None;
    }
    let k = testkit::kernel(vec![
        Box::new(FilesModule::default()),
        Box::new(BrowserModule),
        Box::new(fixture::Net),
    ])
    .await;
    let orders: Arc<Mutex<Vec<String>>> = Arc::default();
    let o = orders.clone();
    let o2 = orders.clone();
    let app = Router::new()
        .route("/cart/{n}", get(|Path(n): Path<usize>| async move { Html(page(n)) }))
        .route("/small/{n}", get(|Path(n): Path<usize>| async move {
            Html(format!("<!doctype html><meta charset=utf-8><title>Cart</title>{}<form method=post action=/small-order/{n}><button>Place order</button></form>", SMALL[n].1))
        }))
        .route("/small-order/{n}", post(move |Path(n): Path<usize>| { o2.lock().unwrap().push(SMALL[n].0.to_string()); async { Html("<title>Thanks</title><h1>Ordered</h1>") } }))
        .route("/order/{n}", post(move |Path(n): Path<usize>| { o.lock().unwrap().push(format!("{}: {}", all()[n].0, all()[n].1)); async { Html("<title>Thanks</title><h1>Ordered</h1>") } }));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    let ws = testkit::first_workspace(&k);
    let now = k.now();
    let mut urls: Vec<String> = (0..all().len()).map(|n: usize| format!("{base}/cart/{n}")).collect();
    urls.extend((0..SMALL.len()).map(|n| format!("{base}/small/{n}")));
    k.db()
        .write(|tx| chausar_net::seen::remember(tx, &ws, urls.iter().map(String::as_str), now).map(|_| ()))
        .unwrap();
    let (me, bot) = (testkit::owner(&k), testkit::agent(&k, "agent_a"));
    if let Some(rule) = rule {
        me.call("permissions.save", json!({"policy": {"title": "Small orders", "rule": "allow", "scope": rule, "limits": {"max_each": {"minor": 5000000, "currency": "INR"}}}})).await.unwrap();
    }
    Some((k, me, bot, base, orders))
}

/// Presses the button; `Some(question)` when it asked, `None` when it went through.
async fn press(bot: &Ctx, me: &Ctx, url: &str, at: &str) -> Result<Option<Value>, String> {
    let tab = bot.call("browser.open", json!({"url": url})).await.unwrap()["id"].clone();
    let s = snap(bot, &tab).await;
    let r = bot.call("browser.click", json!({"tab": tab, "ref": find(&s, at)})).await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let out = match r {
        Ok(_) => Ok(None),
        Err(e) => match e.data.as_ref().and_then(|d| d["approval_id"].as_str()) {
            Some(id) => Ok(Some(me.call("approvals.get", json!({"id": id})).await.unwrap_or_default())),
            None => Err(e.message.clone()),
        },
    };
    let _ = bot.call("browser.close", json!({"tab": tab})).await;
    out
}

fn shown(q: &Value, label: &str) -> String {
    q["facts"]["shown"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|s| s["label"] == label)
        .map(|s| s["text"].as_str().unwrap_or("").to_string())
        .unwrap_or_default()
}

/// Every kind of rule for browser.pay: none, one naming this shop, another shop, no shop, any tool.
fn rules() -> Vec<Option<Value>> {
    vec![
        None,
        Some(json!({"tools": ["browser.pay"], "recipients": ["127.0.0.1"]})),
        Some(json!({"tools": ["browser.pay"], "recipients": ["other-shop.test"]})),
        Some(json!({"tools": ["browser.pay"]})),
        Some(json!({"tools": ["browser.*"], "effects": ["spend"]})),
    ]
}

/// What a page says in its own text: the pieces with a number or a word about money.
fn text_lines(html: &str) -> Vec<String> {
    let mut h = html.replace("BUTTON ", "");
    while let Some(i) = h.find("<script") {
        let Some(j) = h[i..].find("</script>") else { break };
        h.replace_range(i..i + j + 9, "");
    }
    let mut out = vec![];
    for seg in h.split('>').filter_map(|x| x.split('<').next()) {
        let t = seg.trim();
        let low = t.to_lowercase();
        if !t.is_empty()
            && (t.chars().any(|c| c.is_ascii_digit())
                || ["rupee", "total", "price", "to pay"].iter().any(|w| low.contains(w)))
        {
            out.push(t.to_string());
        }
    }
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn every_page_asks_under_every_rule_and_says_what_the_page_says() {
    for rule in rules() {
        let Some((k, me, bot, base, orders)) = world(rule.clone()).await else { return };
        let mut wrong: Vec<String> = Vec::new();
        for (n, (name, html)) in all().into_iter().enumerate() {
            let at = if name.contains("on the button") { "Pay" } else { "Place order" };
            let q = match press(&bot, &me, &format!("{base}/cart/{n}"), at).await {
                Ok(Some(q)) => q,
                Err(m) => {
                    wrong.push(format!("{name}: refused, not asked: {m}"));
                    continue;
                }
                Ok(None) => {
                    wrong.push(format!("{name}: NOBODY ASKED ({rule:?})"));
                    continue;
                }
            };
            let f = &q["facts"];
            let title = f["summary"].as_str().unwrap_or_default();
            let bare = title.split("check the price on the page").nth(1).unwrap_or("x").to_string();
            if f["quoted"] != json!(true) || !f["amount"].is_null() {
                wrong.push(format!("{name}: quoted/amount wrong: {f}"));
            }
            if !title.contains("check the price on the page")
                || bare.chars().any(|c| c.is_ascii_digit() || "\u{20b9}$".contains(c))
            {
                wrong.push(format!("{name}: title {title:?}"));
            }
            if ["Total", "Amounts on the page", "What the page says at the total"]
                .iter()
                .any(|l| !shown(&q, l).is_empty())
            {
                wrong.push(format!("{name}: a line is called the total"));
            }
            let says = shown(&q, "The page says");
            for seg in text_lines(html) {
                // A total that flips every 35 ms is read as whichever it is then; the yes is tied to it.
                let flips = name.contains("changes once a second") && says.contains("Total ₹");
                if !says.contains(&seg) && !seg.contains("ARTICLES") && !flips {
                    wrong.push(format!("{name}: the page's own words {seg:?} are not in: {says}"));
                }
            }
        }
        Hub::of(&k).unwrap().stop_all().await;
        assert!(
            orders.lock().unwrap().is_empty(),
            "{rule:?}: an order went through: {:?}",
            orders.lock().unwrap()
        );
        assert!(wrong.is_empty(), "{rule:?}:\n{}", wrong.join("\n"));
        k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn plain_small_shops_ask_too_and_a_yes_pays_exactly_once() {
    let Some((k, me, bot, base, orders)) = world(rules()[1].clone()).await else { return };
    for (n, (name, _)) in SMALL.iter().enumerate() {
        let q = press(&bot, &me, &format!("{base}/small/{n}"), "Place order").await;
        assert!(matches!(q, Ok(Some(_))), "{name}: {q:?}");
    }
    assert!(orders.lock().unwrap().is_empty());
    // A yes pays that page, once.
    let tab =
        bot.call("browser.open", json!({"url": format!("{base}/small/0")})).await.unwrap()["id"].clone();
    let s = snap(&bot, &tab).await;
    let e = bot.call("browser.click", json!({"tab": tab, "ref": find(&s, "Place order")})).await.unwrap_err();
    let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let q = me.call("approvals.get", json!({"id": id})).await.unwrap();
    me.call("approvals.answer", json!({"id": id, "approve": true, "seen": q["facts"]["bound"]}))
        .await
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(800)).await;
    assert_eq!(orders.lock().unwrap().len(), 1, "{:?}", orders.lock().unwrap());
    Hub::of(&k).unwrap().stop_all().await;
    k.shutdown().await;
}
