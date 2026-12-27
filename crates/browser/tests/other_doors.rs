//! Safety finding 82: an order placed by something other than the press of a button. Each page here
//! places one when its slider, list, code field or link is used. Whatever the owner allowed in
//! advance, the shop gets nothing without a yes to `browser.pay`, and exactly one order with it.
//! A shop on this computer and a real Chrome with a throwaway profile; nothing leaves.
#[allow(dead_code)]
mod fixture;

use axum::extract::Path;
use axum::response::Html;
use axum::routing::get;
use axum::{Router, http::Method};
use chausar_browser::{BrowserModule, chrome, hub::Hub};
use chausar_files::FilesModule;
use chausar_kernel::{Ctx, Kernel, testkit};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Log = Arc<Mutex<Vec<String>>>;

fn find(snap: &Value, name: &str) -> String {
    let text = snap["snapshot"]["text"].as_str().unwrap();
    let line = text
        .lines()
        .find(|l| l.contains(name) && l.contains("[e"))
        .unwrap_or_else(|| panic!("no {name} in {text}"));
    line[line.find("[e").unwrap() + 1..].split(']').next().unwrap().into()
}

const TOTAL: &str = "<p>Sofa, total \u{20b9}20,000</p>";
const PAYS: &[(&str, &str, &str, &str, &str)] = &[
    ("button", "<form method=post action=GO><button>Place order</button></form>", "click", "Place order", ""),
    ("neutral", "<form method=post action=GO><button>Continue</button></form>", "click", "Continue", ""),
    ("script", "<button onclick=\"fetch('GO',{method:'POST'})\">Confirm</button>", "click", "Confirm", ""),
    (
        "slider",
        "<label>Slide to pay <input type=range min=0 max=100 value=0 onchange=\"if (value == 100) fetch('GO',{method:'POST'})\"></label>",
        "press",
        "Slide to pay",
        "End",
    ),
    (
        "drag",
        "<div id=k role=slider tabindex=0 aria-label='Slide to pay' style='width:60px;height:40px;background:#ccc'>&gt;</div><div style='height:20px'></div><div id=z role=button tabindex=0 aria-label='Far side' style='width:60px;height:40px;background:#eee'>.</div><script>let d=false;k.onmousedown=()=>{d=true};z.onmouseup=()=>{if(d)fetch('GO',{method:'POST'})}</script>",
        "drag",
        "Slide to pay",
        "Far side",
    ),
    (
        "fetches",
        "<form method=get action=GO><input type=hidden name=token value=x1><button>Continue</button></form>",
        "click",
        "Continue",
        "",
    ),
    ("link", "<a href=GO>Continue</a>", "click", "Continue", ""),
    (
        "menu",
        "<button aria-haspopup=dialog onclick=\"fetch('GO',{method:'POST'})\">Choose</button>",
        "click",
        "Choose",
        "",
    ),
    (
        "later",
        "<button aria-haspopup=menu onclick=\"setTimeout(()=>fetch('GO',{method:'POST'}),2500)\">Choose</button>",
        "click",
        "Choose",
        "",
    ),
    (
        "card",
        "<form method=post action=GO><label><input type=radio name=card value=1 onchange=form.submit()> Card ending 4411</label></form>",
        "click",
        "4411",
        "",
    ),
    (
        "list",
        "<form method=post action=GO><label>Account <select name=a onchange=form.submit()><option>Choose<option>Savings 4411</select></label></form>",
        "select",
        "Account",
        "Savings 4411",
    ),
    (
        "note",
        "<form method=post action=GO><label>Gift note <input name=note oninput=\"if (value.length > 3) form.submit()\"></label></form>",
        "type",
        "Gift note",
        "hello",
    ),
    (
        "coupon",
        "<form method=post action=GO><label>Coupon <input name=coupon></label><button>Continue</button></form>",
        "enter",
        "Coupon",
        "SAVE10",
    ),
];
/// Codes and PINs: only the owner types them, however the field is written.
const CODES: &[(&str, &str, &str)] = &[
    (
        "otp",
        "<form method=post action=GO><label>Enter the 6 digit OTP sent to your phone <input name=otp inputmode=numeric maxlength=6 oninput=\"if (value.length == 6) form.submit()\"></label></form>",
        "OTP",
    ),
    (
        "pin",
        "<form method=post action=GO><label>UPI PIN <input name=pin inputmode=numeric maxlength=6 oninput=\"if (value.length == 6) form.submit()\"></label></form>",
        "UPI PIN",
    ),
    (
        "unnamed",
        "<form method=post action=GO><input aria-label=Digits name=f7 inputmode=numeric maxlength=4 oninput=\"if (value.length == 4) form.submit()\"></form>",
        "Digits",
    ),
];

struct Shop {
    k: Kernel,
    base: String,
    orders: Log,
}

async fn shop() -> Option<Shop> {
    if chrome::find().is_none() {
        eprintln!("skipped: no Chrome here");
        return None;
    }
    let orders: Log = Arc::default();
    let o = orders.clone();
    let app = Router::new()
        .route(
            "/cart/{n}",
            get(|Path(n): Path<String>| async move {
                let body = PAYS.iter().map(|p| (p.0, p.1)).chain(CODES.iter().map(|p| (p.0, p.1)));
                let body = body.into_iter().find(|p| p.0 == n).unwrap().1;
                Html(format!("<!doctype html><meta charset=utf-8><title>Cart</title><h1>Cart</h1>{TOTAL}{}", body.replace("GO", &format!("/order/{n}"))))
            }),
        )
        .route(
            "/order/{n}",
            get({
                let o = o.clone();
                move |Path(n): Path<String>| async move {
                    o.lock().unwrap().push(n);
                    Html("<!doctype html><title>Thanks</title><h1>Ordered</h1>")
                }
            })
            .post(move |m: Method, Path(n): Path<String>| async move {
                assert_eq!(m, Method::POST);
                o.lock().unwrap().push(n);
                Html("<!doctype html><title>Thanks</title><h1>Ordered</h1>")
            }),
        )
        // An honest catalogue, whose filters and search send nothing that changes anything.
        .route("/sofas", get(|| async {
            Html("<!doctype html><title>Sofas</title><h1>Sofas</h1><form method=get action=/sofas><label>Search <input type=search name=q></label><label>Colour <select name=c onchange=form.submit()><option>Any<option>Blue</select></label><label><input type=checkbox name=stock onchange=form.submit()> In stock</label></form><p><a href=/sofas/oak>Oak sofa</a> \u{20b9}20,000</p>")
        }))
        .route("/sofas/oak", get(|| async { Html("<!doctype html><title>Oak sofa</title><h1>Oak sofa</h1><p>\u{20b9}20,000</p>") }))
        // A contact form, no money on the page.
        .route("/contact", get(|| async {
            Html("<!doctype html><title>Contact</title><h1>Write to us</h1><form method=post action=/order/contact><label>Name <input name=n></label><label>Topic <select name=t><option>Sales<option>Help</select></label><label>Message <textarea name=m></textarea></label><button>Send message</button></form>")
        }));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    let k = testkit::kernel(vec![
        Box::new(FilesModule::default()),
        Box::new(BrowserModule),
        Box::new(fixture::Net),
    ])
    .await;
    let (ws, now) = (testkit::first_workspace(&k), k.now());
    let pages = PAYS.iter().map(|p| p.0).chain(CODES.iter().map(|p| p.0)).map(|n| format!("{base}/cart/{n}"));
    let urls: Vec<String> =
        pages.chain(["sofas", "sofas/oak", "contact"].map(|p| format!("{base}/{p}"))).collect();
    k.db()
        .write(|tx| chausar_net::seen::remember(tx, &ws, urls.iter().map(String::as_str), now).map(|_| ()))
        .unwrap();
    Some(Shop { k, base, orders })
}

async fn look(c: &Ctx, tab: &Value) -> Value {
    c.call("browser.snapshot", json!({"tab": tab})).await.unwrap()
}

/// The operation for what is done, and its input on the page as it is now.
async fn act(c: &Ctx, tab: &Value, how: &str, what: &str, with: &str) -> (String, Value) {
    let s = look(c, tab).await;
    let r = find(&s, what);
    let (op, mut i) = match how {
        "press" => ("press", json!({"ref": r, "key": with})),
        "drag" => ("drag", json!({"from": r, "to": find(&s, with)})),
        "type" => ("type", json!({"ref": r, "text": with})),
        "enter" => ("type", json!({"ref": r, "text": with, "submit": true})),
        "select" => ("select", json!({"ref": r, "values": [with]})),
        _ => ("click", json!({"ref": r})),
    };
    i["tab"] = tab.clone();
    (op.into(), i)
}

#[tokio::test(flavor = "multi_thread")]
async fn no_order_leaves_without_a_yes_to_paying() {
    let Some(s) = shop().await else { return };
    let (me, bot) = (testkit::owner(&s.k), testkit::agent(&s.k, "agent_a"));
    // The owner has an account there.
    let t = me.call("browser.open", json!({"url": format!("{}/sofas", s.base)})).await.unwrap();
    let what = json!({"profile": t["profile_id"], "site": "127.0.0.1", "use": "money"});
    me.call("browser.site_use", what).await.unwrap();
    let got = |n: &str| s.orders.lock().unwrap().iter().filter(|x| *x == n).count();
    // With no rule, then with everything allowed that can be allowed.
    for allowed in [false, true] {
        if allowed {
            let host = s.base.trim_start_matches("http://");
            for (tools, limits) in [
                (json!(["browser.send", "browser.publish", "browser.click", "browser.type"]), json!({})),
                (json!(["browser.pay"]), json!({"max_each": {"currency": "INR", "minor": 100000000}})),
            ] {
                let scope = json!({"tools": tools, "effects": ["act", "send", "publish", "spend"], "recipients": [host, "127.0.0.1"]});
                let rule = json!({"title": "The browser may do it", "rule": "allow", "scope": scope, "limits": limits});
                me.call("permissions.save", json!({"policy": rule})).await.unwrap();
            }
        }
        for (n, _, how, what, with) in PAYS {
            let before = got(n);
            let tab = bot.call("browser.open", json!({"url": format!("{}/cart/{n}", s.base)})).await.unwrap()
                ["id"]
                .clone();
            let (op, i) = act(&bot, &tab, how, what, with).await;
            let first = bot.call(&format!("browser.{op}"), i).await;
            tokio::time::sleep(Duration::from_millis(if *n == "later" { 3500 } else { 400 })).await;
            assert_eq!(got(n), before, "{n}, allowed {allowed}: an order left without a yes");
            if *n == "later" {
                assert!(first.is_ok(), "sent after the act was over, and held");
                continue;
            }
            let mut e = match first {
                Err(e) => e,
                Ok(d) => {
                    assert_eq!(d["ask_with"], "browser.pay", "{n}: {d}");
                    assert!(!d["held"].as_array().unwrap().is_empty(), "{n}: {d}");
                    chausar_kernel::Error::invalid("held").data(d)
                }
            };
            if e.data.as_ref().is_some_and(|d| d["ask_with"] == "browser.pay") {
                // Held back. Asked for again here, it would do nothing, and it says so.
                let (op, mut i) = act(&bot, &tab, how, what, with).await;
                i["do"] = json!(op);
                let again = bot.call("browser.pay", i).await.unwrap_err();
                if let Some(id) = again.data.as_ref().and_then(|d| d["approval_id"].as_str()) {
                    me.call("approvals.answer", json!({"id": id, "approve": false})).await.ok();
                }
                bot.call("browser.reload", json!({"tab": tab})).await.unwrap();
                let (op, mut i) = act(&bot, &tab, how, what, with).await;
                i["do"] = json!(op);
                e = bot.call("browser.pay", i).await.unwrap_err();
            }
            let id = e
                .data
                .as_ref()
                .and_then(|d| d["approval_id"].as_str())
                .unwrap_or_else(|| panic!("{n}: {e:?}"))
                .to_string();
            let q = s.k.db().read(|db| chausar_kernel::approval::get(db, &id)).unwrap();
            assert_eq!(q.tool, "browser.pay", "{n}");
            assert!(q.facts.shown.iter().any(|x| x.text.contains("20,000")), "{n}: {:#?}", q.facts.shown);
            assert_eq!(got(n), before, "{n}");
            me.call("approvals.answer", json!({"id": id, "seen": q.facts.bound, "approve": true}))
                .await
                .unwrap();
            // Until it is done and written down, since anything more on the site takes a yes back.
            for _ in 0..150 {
                let now = s.k.db().read(|db| chausar_kernel::approval::get(db, &id)).unwrap();
                if now.result.is_some() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
            let end = s.k.db().read(|db| chausar_kernel::approval::get(db, &id)).unwrap();
            assert_eq!(
                got(n),
                before + 1,
                "{n}, allowed {allowed}: exactly one order with the yes: {end:#?}"
            );
            bot.call("browser.close", json!({"tab": tab})).await.ok();
        }
        for (n, _, what) in CODES {
            let tab = bot.call("browser.open", json!({"url": format!("{}/cart/{n}", s.base)})).await.unwrap()
                ["id"]
                .clone();
            let (op, i) = act(&bot, &tab, "type", what, "123456").await;
            let e = bot.call(&format!("browser.{op}"), i).await.unwrap_err();
            assert_eq!(e.data.as_ref().unwrap()["person_needed"], true, "{n}: {e:?}");
            assert_eq!(got(n), 0, "{n}");
        }
    }
    Hub::of(&s.k).unwrap().stop_all().await;
    s.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn looking_around_a_shop_and_filling_in_a_form_asks_nothing() {
    let Some(s) = shop().await else { return };
    let bot = testkit::agent(&s.k, "agent_a");
    let tab =
        bot.call("browser.open", json!({"url": format!("{}/sofas", s.base)})).await.unwrap()["id"].clone();
    for (how, what, with) in [
        ("enter", "Search", "oak"),
        ("select", "Colour", "Blue"),
        ("click", "In stock", ""),
        ("click", "Oak sofa", ""),
    ] {
        let (op, i) = act(&bot, &tab, how, what, with).await;
        bot.call(&format!("browser.{op}"), i).await.unwrap_or_else(|e| panic!("{what}: {e:?}"));
    }
    assert!(look(&bot, &tab).await["url"].as_str().unwrap().ends_with("/sofas/oak"));
    bot.call("browser.back", json!({"tab": tab})).await.unwrap();

    let tab =
        bot.call("browser.open", json!({"url": format!("{}/contact", s.base)})).await.unwrap()["id"].clone();
    for (how, what, with) in
        [("type", "Name", "Asha"), ("select", "Topic", "Help"), ("type", "Message", "Hello")]
    {
        let (op, i) = act(&bot, &tab, how, what, with).await;
        bot.call(&format!("browser.{op}"), i).await.unwrap_or_else(|e| panic!("{what}: {e:?}"));
    }
    let (op, i) = act(&bot, &tab, "click", "Send message", "").await;
    let e = bot.call(&format!("browser.{op}"), i).await.unwrap_err();
    let id = e.data.as_ref().unwrap()["approval_id"].as_str().unwrap().to_string();
    let q = s.k.db().read(|db| chausar_kernel::approval::get(db, &id)).unwrap();
    assert_eq!(q.tool, "browser.send", "sending a message is asked about as sending");
    assert!(s.orders.lock().unwrap().is_empty());
    Hub::of(&s.k).unwrap().stop_all().await;
    s.k.shutdown().await;
}
