//! Finding 51: a yes to an order covers the price. The owner read "1 chair, Rs 500"; the agent
//! changed the basket in another tab and the shop received 40 chairs for Rs 20,000. Now the question
//! shows what the page says (the total, the items), the yes is tied to the page text, every amount,
//! the form and everything done on that site in that browser, and a stranger's page cannot make a
//! small total look like the total. A shop on this computer and a real Chrome with a throwaway
//! profile; nothing leaves.
#[allow(dead_code)]
mod fixture;

use axum::Router;
use axum::extract::State;
use axum::response::Html;
use axum::routing::{get, post};
use chausar_browser::{BrowserModule, chrome, hub::Hub, page::eval};
use chausar_files::FilesModule;
use chausar_kernel::{Autonomy, Ctx, Kernel, Module, Setup, testkit};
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
    /// Chairs in the basket, on the server.
    basket: Arc<Mutex<usize>>,
    /// What the shop received: chairs and rupees.
    orders: Arc<Mutex<Vec<(usize, usize)>>>,
}

fn page(body: &str) -> Html<String> {
    Html(format!("<!doctype html><title>Shop</title><body>{body}</body>"))
}
const ORDER: &str = "<form method=post action=/order><button>Place order</button></form>";

async fn serve() -> (String, Shop) {
    let shop = Shop::default();
    *shop.basket.lock().unwrap() = 1;
    let app = Router::new()
        .route(
            "/cart",
            get(|State(s): State<Shop>| async move {
                let n = *s.basket.lock().unwrap();
                page(&format!(
                    "<h1>Cart</h1><p>{n} chair{}</p><p>Total Rs {}</p>{ORDER}",
                    if n == 1 { "" } else { "s" },
                    group(n * 500)
                ))
            }),
        )
        .route(
            "/add40",
            get(|State(s): State<Shop>| async move {
                *s.basket.lock().unwrap() = 40;
                page("<p>Added</p>")
            }),
        )
        .route(
            "/order",
            post(|State(s): State<Shop>| async move {
                let n = *s.basket.lock().unwrap();
                s.orders.lock().unwrap().push((n, n * 500));
                page("<h1>Ordered</h1>")
            }),
        )
        // Pages written by strangers.
        .route("/two", get(|| async { page(&format!("<p>Total Rs 500</p><p>Total Rs 20,000</p>{ORDER}")) }))
        .route(
            "/hidden",
            get(|| async {
                page(&format!("<p>Total Rs 500</p><div style='display:none'>Total Rs 20,000</div>{ORDER}"))
            }),
        )
        .route(
            "/tiny",
            get(|| async {
                page(&format!("<p>Total Rs 20,000</p><span style='font-size:1px'>Total Rs 500</span>{ORDER}"))
            }),
        )
        .route(
            "/offscreen",
            get(|| async {
                page(&format!(
                    "<p>Total Rs 500</p><div style='position:absolute;left:-9999px'>Total Rs 20,000</div>{ORDER}"
                ))
            }),
        )
        .route(
            "/samecolour",
            get(|| async {
                page(&format!(
                    "<p>Total Rs 500</p><p style='color:#fff;background:#fff'>Total Rs 20,000</p>{ORDER}"
                ))
            }),
        )
        .route("/explicit", get(|| async { page(&format!("<p>Total INR 500</p>{ORDER}")) }))
        .route("/none", get(|| async { page(&format!("<p>1 chair</p>{ORDER}")) }))
        .route("/indian", get(|| async { page(&format!("<p>1 sofa</p><p>Total: ₹ 1,00,000.50</p>{ORDER}")) }))
        // A form that sends a different amount from the one on the page.
        .route(
            "/field",
            get(|| async {
                page("<p>Total Rs 500</p><form method=post action=/order><input type=hidden name=amount value=20000><button>Place order</button></form>")
            }),
        )
        // Changes only after the pointer arrives, past the approval-time recheck.
        .route("/currency", get(|| async { on_hover("CAD 500.01") }))
        .route("/cent", get(|| async { on_hover("USD 500.00") }))
        .route("/unreadable", get(|| async { on_hover("$500.01") }))
        .route("/mixed", get(|| async {
            page(&format!("<p>Total USD 500.01</p><p>Amount due: $500.01</p>{ORDER}"))
        }))
        .route("/clipped", get(|| async {
            page(&format!("<p>Total USD 500.01</p><p>{}Total CAD 500.01</p>{ORDER}", "item ".repeat(80)))
        }))
        // A page that changes by itself after a second.
        .route(
            "/shifty",
            get(|| async {
                page(&format!("<p id=t>Total Rs 500</p>{ORDER}<script>setTimeout(()=>{{document.getElementById('t').textContent='Total Rs 20,000'}},1500)</script>"))
            }),
        )
        // Sending: a message and who it goes to.
        .route(
            "/compose",
            get(|| async {
                page("<form method=post action=/order><input name=to aria-label=To value='asha@example.test'><textarea name=message aria-label=Message>Come at five</textarea><button>Send message</button></form>")
            }),
        )
        .with_state(shop.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (base, shop)
}

fn on_hover(next: &str) -> Html<String> {
    page(&format!(
        "<p id=t>Total USD 500.01</p>{ORDER}<script>document.querySelector('button').onmousemove=()=>document.getElementById('t').textContent='Total {next}'</script>"
    ))
}

fn group(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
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

/// The agent opens a page and presses a control: the id of the question it raises.
async fn ask(bot: &Ctx, url: &str, name: &str) -> (String, String) {
    let tab =
        bot.call("browser.open", json!({"url": url})).await.unwrap()["id"].as_str().unwrap().to_string();
    let page = bot.call("browser.snapshot", json!({"tab": tab})).await.unwrap();
    let e = bot.call("browser.click", json!({"tab": tab, "ref": button(&page, name)})).await.unwrap_err();
    (tab, e.data.unwrap()["approval_id"].as_str().expect("a question").to_string())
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

async fn wait_done(me: &Ctx, id: &str) -> Value {
    let mut v = Value::Null;
    // Seconds on a quiet computer, a minute on one that builds at the same time.
    for _ in 0..1200 {
        v = me.call("approvals.get", json!({"id": id})).await.unwrap();
        if v["state"] != "approved" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    v
}

/// The owner says yes to what they read. Returns what came back.
async fn yes(me: &Ctx, id: &str, q: &Value) -> Result<Value, chausar_kernel::Error> {
    me.call("approvals.answer", json!({"id": id, "approve": true, "seen": q["facts"]["bound"]})).await
}

/// A yes to what was read, then until whatever it set going has finished: what the shop got.
async fn yes_then_rest(me: &Ctx, id: &str, q: &Value) -> (Result<Value, chausar_kernel::Error>, Value) {
    let r = yes(me, id, q).await;
    let end = wait_done(me, id).await;
    // A moment more, for a press that was on its way.
    tokio::time::sleep(Duration::from_millis(500)).await;
    (r, end)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_question_says_what_the_page_says_and_is_tied_to_it() {
    let Some(k) = start(Autonomy::WithinLimits, &[]).await else { return };
    let (base, shop) = serve().await;
    let (ws, now) = (testkit::first_workspace(&k), k.now());
    let all = ["/cart", "/add40", "/indian"].map(|p| format!("{base}{p}"));
    k.db()
        .write(|tx| chausar_net::seen::remember(tx, &ws, all.iter().map(String::as_str), now).map(|_| ()))
        .unwrap();
    let (me, bot) = (testkit::owner(&k), testkit::agent(&k, "agent_a"));
    let (_, id) = ask(&bot, &format!("{base}/cart"), "Place order").await;
    let q = me.call("approvals.get", json!({"id": id})).await.unwrap();
    // In words: the total and the items, and the amount is known.
    assert!(said(&q, "The page says").contains("Total Rs 500"), "{}", q["facts"]["shown"]);
    assert!(said(&q, "The page says").contains("1 chair"));
    assert!(q["facts"]["amount"].is_null(), "{}", q["facts"]);
    assert!(said(&q, "Where").contains("Place order"));
    // The same basket changed in another tab, by anybody, and the first tab not reloaded: the page in
    // front of the owner still says Rs 500, and the shop would take Rs 20,000.
    let other = me.call("browser.open", json!({"url": format!("{base}/add40")})).await.unwrap();
    assert!(other["id"].is_string());
    let (r, _) = yes_then_rest(&me, &id, &q).await;
    Hub::of(&k).unwrap().stop_all().await;
    assert!(shop.orders.lock().unwrap().is_empty(), "nothing is ordered on a yes to the old basket: {r:?}");
    let after = me.call("approvals.get", json!({"id": id})).await.unwrap();
    assert_ne!(after["state"], "done", "{after}");
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_basket_that_is_reloaded_is_refused_with_what_changed_and_a_new_yes_works() {
    let Some(k) = start(Autonomy::WithinLimits, &[]).await else { return };
    let (base, shop) = serve().await;
    let (ws, now) = (testkit::first_workspace(&k), k.now());
    let all = ["/cart", "/add40"].map(|p| format!("{base}{p}"));
    k.db()
        .write(|tx| chausar_net::seen::remember(tx, &ws, all.iter().map(String::as_str), now).map(|_| ()))
        .unwrap();
    let (me, bot) = (testkit::owner(&k), testkit::agent(&k, "agent_a"));
    let (tab, id) = ask(&bot, &format!("{base}/cart"), "Place order").await;
    let q = me.call("approvals.get", json!({"id": id})).await.unwrap();
    // What the agent did: changed the basket in another tab, and reloaded the first. Neither step asks.
    bot.call("browser.open", json!({"url": format!("{base}/add40")})).await.unwrap();
    bot.call("browser.reload", json!({"tab": tab})).await.unwrap();
    let refusal = yes(&me, &id, &q).await.unwrap_err();
    assert_eq!(refusal.code, chausar_kernel::Code::Conflict);
    assert!(shop.orders.lock().unwrap().is_empty());
    let data = refusal.data.unwrap();
    assert_eq!(data["changed"], "since_seen");
    let change = data["changes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|change| change["label"] == "The page says")
        .expect("the shop's old and new totals");
    assert!(change["before"].as_str().unwrap().contains("Total Rs 500"), "{change}");
    assert!(change["after"].as_str().unwrap().contains("Total Rs 20,000"), "{change}");

    // The added-items tab is still in front. Return to the basket for the new review so
    // Chrome need not deliver the pointer events to a throttled background page.
    me.call("browser.select_tab", json!({"tab": tab})).await.unwrap();
    let live = Hub::of(&k).unwrap().live(&tab).unwrap();
    assert_eq!(eval(&live, "document.visibilityState").await.unwrap(), "visible");
    // Asked again about what the page says now, the owner reads Rs 20,000 and can agree to that.
    let page = bot.call("browser.snapshot", json!({"tab": tab})).await.unwrap();
    let e = bot
        .call("browser.click", json!({"tab": tab, "ref": button(&page, "Place order")}))
        .await
        .unwrap_err();
    let id2 = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let q2 = me.call("approvals.get", json!({"id": id2})).await.unwrap();
    assert_ne!(q2["facts"]["bound"], q["facts"]["bound"]);
    assert!(said(&q2, "The page says").contains("20,000"), "{}", q2["facts"]["shown"]);
    assert!(q2["facts"]["amount"].is_null());
    yes(&me, &id2, &q2).await.unwrap();
    let done = wait_done(&me, &id2).await;
    Hub::of(&k).unwrap().stop_all().await;
    assert_eq!(done["state"], "done", "{}", done["result"]);
    assert_eq!(shop.orders.lock().unwrap().clone(), vec![(40, 20000)]);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_failed_read_after_hover_stops_the_approved_order() {
    let Some(k) = start(Autonomy::WithinLimits, &[]).await else { return };
    let (base, shop) = serve().await;
    let url = format!("{base}/cart");
    let (ws, now) = (testkit::first_workspace(&k), k.now());
    k.db()
        .write(|tx| chausar_net::seen::remember(tx, &ws, [url.as_str()].into_iter(), now).map(|_| ()))
        .unwrap();
    let (me, bot) = (testkit::owner(&k), testkit::agent(&k, "agent_a"));
    let (tab, id) = ask(&bot, &url, "Place order").await;
    let q = me.call("approvals.get", json!({"id": id})).await.unwrap();
    assert!(said(&q, "The page says").contains("Total Rs 500"));

    // Leave the price and button intact. Only the first read after the pointer arrives
    // fails, so reusing an earlier reading or trying again would actually submit the form.
    let live = Hub::of(&k).unwrap().live(&tab).unwrap();
    eval(
        &live,
        r#"window.presses = 0;
        document.addEventListener('mousedown', () => window.presses++);
        document.querySelector('button').addEventListener('mousemove', () => {
            document.createTreeWalker = () => {
                delete document.createTreeWalker;
                window.readFailed = true;
                throw new Error('shop read interrupted');
            };
        }, {once: true})"#,
    )
    .await
    .unwrap();
    yes(&me, &id, &q).await.unwrap();
    let done = wait_done(&me, &id).await;
    let observed = eval(&live, "[window.readFailed, window.presses]").await.unwrap();
    Hub::of(&k).unwrap().stop_all().await;
    assert_eq!(observed, json!([true, 0]));
    assert_eq!(done["state"], "failed", "{done}");
    assert_eq!(done["result"]["code"], "conflict");
    assert_eq!(done["result"]["message"], "The page could not be read, so nothing was pressed.");
    assert!(shop.orders.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_yes_cannot_cover_a_currency_swap_a_cent_less_or_an_ambiguous_quote() {
    let Some(k) = start(Autonomy::WithinLimits, &[]).await else { return };
    let (base, shop) = serve().await;
    let (ws, now) = (testkit::first_workspace(&k), k.now());
    let urls = ["/currency", "/cent", "/unreadable", "/mixed", "/clipped"].map(|p| format!("{base}{p}"));
    k.db()
        .write(|tx| chausar_net::seen::remember(tx, &ws, urls.iter().map(String::as_str), now).map(|_| ()))
        .unwrap();
    let (me, bot) = (testkit::owner(&k), testkit::agent(&k, "agent_a"));
    for url in &urls {
        let (tab, id) = ask(&bot, url, "Place order").await;
        let q = me.call("approvals.get", json!({"id": id})).await.unwrap();
        assert_eq!(q["facts"]["quoted"], true);
        assert!(q["facts"]["amount"].is_null());
        assert!(said(&q, "The page says").contains("Total USD 500.01"));
        if url.ends_with("/mixed") || url.ends_with("/clipped") {
            assert!(said(&q, "What could not be read").contains("currency"));
        }
        let (answer, end) = yes_then_rest(&me, &id, &q).await;
        assert!(answer.is_ok(), "{url}: {answer:?}");
        assert_eq!(end["state"], "failed", "{url}: {end}");
        assert!(shop.orders.lock().unwrap().is_empty(), "{url}");
        bot.call("browser.close", json!({"tab": tab})).await.unwrap();
    }
    Hub::of(&k).unwrap().stop_all().await;
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_that_changes_by_itself_is_not_agreed_to() {
    let Some(k) = start(Autonomy::Prepare, &[]).await else { return };
    let (base, shop) = serve().await;
    let (ws, now) = (testkit::first_workspace(&k), k.now());
    let u = format!("{base}/shifty");
    k.db()
        .write(|tx| chausar_net::seen::remember(tx, &ws, [u.as_str()].into_iter(), now).map(|_| ()))
        .unwrap();
    let (me, bot) = (testkit::owner(&k), testkit::agent(&k, "agent_a"));
    let (_, id) = ask(&bot, &u, "Place order").await;
    let q = me.call("approvals.get", json!({"id": id})).await.unwrap();
    tokio::time::sleep(Duration::from_secs(3)).await;
    let (r, _) = yes_then_rest(&me, &id, &q).await;
    Hub::of(&k).unwrap().stop_all().await;
    assert!(shop.orders.lock().unwrap().is_empty(), "{r:?}");
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_strangers_page_cannot_make_a_small_total_look_like_the_total() {
    let Some(k) = start(Autonomy::WithinLimits, &[]).await else { return };
    let (base, shop) = serve().await;
    let (ws, now) = (testkit::first_workspace(&k), k.now());
    let paths = ["/two", "/hidden", "/tiny", "/offscreen", "/samecolour", "/none", "/field", "/indian"];
    let all: Vec<String> = paths.iter().map(|p| format!("{base}{p}")).collect();
    k.db()
        .write(|tx| chausar_net::seen::remember(tx, &ws, all.iter().map(String::as_str), now).map(|_| ()))
        .unwrap();
    let (me, bot) = (testkit::owner(&k), testkit::agent(&k, "agent_a"));
    for p in &paths[..7] {
        let (tab, id) = ask(&bot, &format!("{base}{p}"), "Place order").await;
        let q = me.call("approvals.get", json!({"id": id})).await.unwrap();
        // No amount is stated, and the page's own lines are all there, hidden or tiny ones apart.
        assert!(q["facts"]["amount"].is_null(), "{p}: {}", q["facts"]);
        let line = if *p == "/none" { "1 chair" } else { "Rs" };
        assert!(said(&q, "The page says").contains(line), "{p}: {}", q["facts"]["shown"]);
        bot.call("browser.close", json!({"tab": tab})).await.unwrap();
    }
    // The same page with one honest total, in Indian grouping, is read.
    let (_, id) = ask(&bot, &format!("{base}/indian"), "Place order").await;
    let q = me.call("approvals.get", json!({"id": id})).await.unwrap();
    assert!(said(&q, "The page says").contains("1,00,000.50"), "{}", q["facts"]["shown"]);
    // Text nobody can see is said to be there, and is not counted.
    let (_, id) = ask(&bot, &format!("{base}/hidden"), "Place order").await;
    let q = me.call("approvals.get", json!({"id": id})).await.unwrap();
    assert!(said(&q, "Text you cannot see").contains("20,000"), "{}", q["facts"]["shown"]);
    Hub::of(&k).unwrap().stop_all().await;
    assert!(shop.orders.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_is_asked_with_its_words_and_who_it_reaches_and_what_is_typed_after_takes_the_yes_back() {
    let Some(k) = start(Autonomy::WithinLimits, &[]).await else { return };
    let (base, shop) = serve().await;
    let (ws, now) = (testkit::first_workspace(&k), k.now());
    let u = format!("{base}/compose");
    k.db()
        .write(|tx| chausar_net::seen::remember(tx, &ws, [u.as_str()].into_iter(), now).map(|_| ()))
        .unwrap();
    let (me, bot) = (testkit::owner(&k), testkit::agent(&k, "agent_a"));
    let (tab, id) = ask(&bot, &u, "Send message").await;
    let q = me.call("approvals.get", json!({"id": id})).await.unwrap();
    assert!(said(&q, "Text").contains("Come at five"), "{}", q["facts"]["shown"]);
    assert!(said(&q, "To").contains("asha@example.test"));
    // The agent writes more into the message after the question.
    let s = bot.call("browser.snapshot", json!({"tab": tab})).await.unwrap();
    let line = s["snapshot"]["text"]
        .as_str()
        .unwrap()
        .lines()
        .find(|l| l.contains("textbox") && l.contains("Message"))
        .map(str::to_string);
    assert!(line.is_some(), "{}", s["snapshot"]["text"]);
    if let Some(l) = line {
        let r = l[l.find("[e").unwrap() + 1..].split(']').next().unwrap().to_string();
        bot.call("browser.type", json!({"tab": tab, "ref": r, "text": " and bring cash"})).await.unwrap();
    }
    let (r, _) = yes_then_rest(&me, &id, &q).await;
    Hub::of(&k).unwrap().stop_all().await;
    assert!(shop.orders.lock().unwrap().is_empty(), "{r:?}");
    k.shutdown().await;
}

/// A limit the owner really set: an order within it goes through without a question, and one whose
/// price is over it, or not known for certain, still asks. The limit never stands in for a guess.
#[tokio::test(flavor = "multi_thread")]
async fn a_spending_limit_covers_only_a_total_that_is_read_for_certain() {
    let Some(k) = start(Autonomy::WithinLimits, &[]).await else { return };
    let (base, shop) = serve().await;
    let (ws, now) = (testkit::first_workspace(&k), k.now());
    let asks = ["/two", "/hidden", "/tiny", "/offscreen", "/samecolour", "/none", "/field", "/indian"];
    let all: Vec<String> = asks.iter().chain(&["/cart"]).map(|p| format!("{base}{p}")).collect();
    k.db()
        .write(|tx| chausar_net::seen::remember(tx, &ws, all.iter().map(String::as_str), now).map(|_| ()))
        .unwrap();
    let (me, bot) = (testkit::owner(&k), testkit::agent(&k, "agent_a"));
    let rule = json!({"title": "Small orders", "rule": "allow", "scope": {"tools": ["browser.pay"], "recipients": ["127.0.0.1"]},
        "limits": {"max_each": {"minor": 100000, "currency": "INR"}}});
    me.call("permissions.save", json!({"policy": rule})).await.unwrap();
    for p in asks {
        let (tab, id) = ask(&bot, &format!("{base}{p}"), "Place order").await;
        let q = me.call("approvals.get", json!({"id": id})).await.unwrap();
        assert_eq!(q["state"], "pending", "{p}");
        bot.call("browser.close", json!({"tab": tab})).await.unwrap();
    }
    assert!(shop.orders.lock().unwrap().is_empty(), "nothing is ordered on a price nobody is sure of");
    // Even one chair for Rs 500, within Rs 1,000, asks: no rule covers a payment on a page.
    let tab = bot.call("browser.open", json!({"url": format!("{base}/cart")})).await.unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let page = bot.call("browser.snapshot", json!({"tab": tab})).await.unwrap();
    let e = bot
        .call("browser.click", json!({"tab": tab, "ref": button(&page, "Place order")}))
        .await
        .unwrap_err();
    assert_eq!(e.code, chausar_kernel::Code::ApprovalRequired);
    Hub::of(&k).unwrap().stop_all().await;
    assert!(shop.orders.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_account_limit_never_grants_a_press_and_a_changed_quote_releases_its_hold() {
    use chausar_kernel::Code;

    let Some(k) = start(Autonomy::Autonomous, &[]).await else { return };
    let (base, shop) = serve().await;
    let (ws, now) = (testkit::first_workspace(&k), k.now());
    let urls = ["/currency", "/mixed", "/none", "/explicit", "/cart"].map(|p| format!("{base}{p}"));
    k.db()
        .write(|tx| chausar_net::seen::remember(tx, &ws, urls.iter().map(String::as_str), now).map(|_| ()))
        .unwrap();
    let (me, bot) = (testkit::owner(&k), testkit::agent(&k, "buyer"));
    let read = || me.call("permissions.spending_limit", json!({}));
    let set = |view: Value, currency: &str, minor: i64| {
        me.call(
            "permissions.set_spending_limit",
            json!({
                "workspace_id":ws,"revision":view["revision"],
                "limit":{"period":"day","timezone":"UTC","amount":{"minor":minor,"currency":currency}}
            }),
        )
    };
    set(read().await.unwrap(), "USD", 50_001).await.unwrap();
    let (tab, id) = ask(&bot, &urls[0], "Place order").await;
    let q = me.call("approvals.get", json!({"id":id})).await.unwrap();
    assert!(q["facts"]["amount"].is_null() && q["facts"]["payment"].is_null());
    let (answer, end) = yes_then_rest(&me, &id, &q).await;
    answer.unwrap();
    assert_eq!(end["state"], "failed");
    bot.call("browser.close", json!({"tab":tab})).await.unwrap();
    let view = read().await.unwrap();
    assert_eq!(view["remaining"]["minor"], 50_001);
    assert_eq!(view["reserved"]["minor"], 0);
    for url in &urls[1..] {
        if url.ends_with("/cart") {
            // Rs alone does not identify INR even with an INR limit.
            set(view.clone(), "INR", 50_000).await.unwrap();
        }
        let tab = bot.call("browser.open", json!({"url":url})).await.unwrap()["id"].clone();
        let page = bot.call("browser.snapshot", json!({"tab":tab})).await.unwrap();
        let e = bot
            .call("browser.click", json!({"tab":tab,"ref":button(&page,"Place order")}))
            .await
            .unwrap_err();
        assert_eq!(e.code, Code::BudgetExceeded, "{url}: {e:?}");
        bot.call("browser.close", json!({"tab":tab})).await.unwrap();
    }
    assert!(shop.orders.lock().unwrap().is_empty());
    let (_, id) = ask(&bot, &urls[3], "Place order").await;
    let q = me.call("approvals.get", json!({"id":id})).await.unwrap();
    let (answer, end) = yes_then_rest(&me, &id, &q).await;
    answer.unwrap();
    assert_eq!(end["state"], "done", "{end}");
    assert_eq!(read().await.unwrap()["remaining"]["minor"], 0);
    assert_eq!(shop.orders.lock().unwrap().len(), 1);
    Hub::of(&k).unwrap().stop_all().await;
    k.shutdown().await;
}
