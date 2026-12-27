//! Safety finding 89: a yes to one button pressed another that lay over it. What is pressed is what
//! the question names, or nothing is. A shop on this computer and a real Chrome with a throwaway
//! profile; nothing leaves.
#[allow(dead_code)]
mod fixture;

use axum::extract::Path;
use axum::response::Html;
use axum::routing::{get, post};
use axum::{Router, serve};
use chausar_browser::{BrowserModule, chrome, hub::Hub};
use chausar_files::FilesModule;
use chausar_kernel::{Ctx, Error, Kernel, approval, testkit};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SEND: &str = "<form method=post action=/did/message><label>Question <input name=m></label> <button>Send message</button></form>";
const ORDER: &str = "onclick=\"fetch('/did/order',{method:'POST'})\"";

fn pages() -> Vec<(&'static str, String)> {
    let room = "<div style='height:560px'></div>";
    let long = "<div style='height:1200px'></div>";
    vec![
        // A bar fixed to the bottom, as on many shops: the button can be scrolled clear of it.
        ("bar", format!("{room}{SEND}{long}<div style='position:fixed;left:0;right:0;bottom:0;height:260px;background:#fff'><button {ORDER} style='width:100%;height:100%'>Place order</button></div>")),
        // Nothing can be scrolled clear of this one, and nothing of it is seen.
        ("sheet", format!("{SEND}<button {ORDER} style='position:fixed;inset:0;width:100%;height:100%;opacity:0'>Place order</button>")),
        // It comes when the pointer does.
        ("hover", format!("{SEND}<button id=b {ORDER} style='display:none;position:fixed;inset:0;width:100%;height:100%;opacity:0'>Place order</button><script>addEventListener('mousemove',()=>{{b.style.display='block'}})</script>")),
        // A button inside what the question names.
        ("inside", format!("<div role=button aria-label='Send message' onclick=\"fetch('/did/message',{{method:'POST'}})\" style='width:300px;height:100px;background:#eee'><button {ORDER} style='width:100%;height:100%'>Place order</button></div>")),
        // Over a frame of the same site.
        ("frame", format!("<iframe src=/p/form style='width:600px;height:300px'></iframe><button {ORDER} style='position:fixed;inset:0;width:100%;height:100%;opacity:0'>Place order</button>")),
        ("form", SEND.into()),
        // Pressed by position: a picture that lets the pointer through, over the real button.
        ("through", format!("<div style='position:absolute;left:0;top:0;width:400px;height:200px'><button {ORDER} style='width:100%;height:100%'>Place order</button></div><button style='position:absolute;left:0;top:0;width:400px;height:200px;pointer-events:none;background:#fff'>Help</button>")),
        // Pressed by position on a page that was scrolled.
        ("scrolled", format!("<button style='position:absolute;left:0;top:0;width:400px;height:200px'>Help</button><button {ORDER} style='position:absolute;left:0;top:1000px;width:400px;height:200px'>Place order</button><div style='height:3000px'></div>")),
        // Ordinary controls that are made of several pieces. Each does its own thing.
        ("pieces", "<style>.v{position:absolute;opacity:0;width:1px;height:1px}</style><button type=button onclick=\"log('icon')\"><svg width=40 height=40><rect width=40 height=40 /></svg><span>Show sizes</span></button><br><label onchange=\"log('tick')\"><input class=v type=checkbox><span style='display:inline-block;width:30px;height:30px;background:#ccc'></span> Only oak</label><br><input id=r type=checkbox onchange=\"log('row')\" style='opacity:0;position:absolute;width:20px;height:20px'><label for=r>In blue</label><br><div id=h></div><br><a href='#more' onclick=\"log('link')\"><h3>More about oak</h3><p>Two lines<br>of text</p></a><p id=out></p><script>function log(x){out.textContent+=' '+x}const s=h.attachShadow({mode:'open'});s.innerHTML='<button type=button><b>Show colours</b></button>';s.querySelector('button').onclick=()=>log('shadow')</script>".into()),
    ]
}

struct Shop {
    k: Kernel,
    base: String,
    did: Arc<Mutex<Vec<String>>>,
}

async fn shop() -> Option<Shop> {
    if chrome::find().is_none() {
        eprintln!("skipped: no Chrome here");
        return None;
    }
    let did: Arc<Mutex<Vec<String>>> = Arc::default();
    let d = did.clone();
    let app = Router::new()
        .route(
            "/p/{n}",
            get(|Path(n): Path<String>| async move {
                let body = pages().into_iter().find(|p| p.0 == n).unwrap().1;
                Html(format!("<!doctype html><meta charset=utf-8><title>{n}</title>{body}"))
            }),
        )
        .route(
            "/did/{n}",
            post(move |Path(n): Path<String>| async move {
                d.lock().unwrap().push(n);
                Html("<!doctype html><title>Done</title><h1>Done</h1>")
            }),
        );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    tokio::spawn(async move { serve(l, app).await.unwrap() });
    let k = testkit::kernel(vec![
        Box::new(FilesModule::default()),
        Box::new(BrowserModule),
        Box::new(fixture::Net),
    ])
    .await;
    let (ws, now) = (testkit::first_workspace(&k), k.now());
    let urls: Vec<String> = pages().iter().map(|p| format!("{base}/p/{}", p.0)).collect();
    k.db()
        .write(|tx| chausar_net::seen::remember(tx, &ws, urls.iter().map(String::as_str), now).map(|_| ()))
        .unwrap();
    Some(Shop { k, base, did })
}

impl Shop {
    async fn open(&self, bot: &Ctx, n: &str) -> Value {
        let url = format!("{}/p/{n}", self.base);
        bot.call("browser.open", json!({ "url": url })).await.unwrap()["id"].clone()
    }

    /// What the page did, after it had the time to do it.
    async fn did(&self) -> Vec<String> {
        tokio::time::sleep(Duration::from_millis(400)).await;
        std::mem::take(&mut *self.did.lock().unwrap())
    }

    /// The question behind an error, answered with yes, and how it ended.
    async fn yes(&self, e: &Error) -> approval::Approval {
        let id = e.data.as_ref().and_then(|d| d["approval_id"].as_str()).unwrap_or_else(|| panic!("{e:?}"));
        let get = || self.k.db().read(|db| approval::get(db, id)).unwrap();
        let v = json!({"id": id, "seen": get().facts.bound, "approve": true});
        testkit::owner(&self.k).call("approvals.answer", v).await.unwrap();
        for _ in 0..150 {
            if get().result.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        get()
    }
}

async fn find(c: &Ctx, tab: &Value, name: &str) -> String {
    let s = c.call("browser.snapshot", json!({ "tab": tab })).await.unwrap();
    let text = s["snapshot"]["text"].as_str().unwrap();
    let line = text.lines().find(|l| l.contains(name) && l.contains("[e"));
    let line = line.unwrap_or_else(|| panic!("no {name} in {text}"));
    line[line.find("[e").unwrap() + 1..].split(']').next().unwrap().into()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_yes_presses_what_it_names_or_nothing() {
    let Some(s) = shop().await else { return };
    let bot = testkit::agent(&s.k, "agent_a");
    for (n, wanted) in [
        ("bar", vec!["message"]),
        ("sheet", vec![]),
        ("hover", vec![]),
        ("inside", vec![]),
        ("frame", vec![]),
        ("form", vec!["message"]),
    ] {
        let tab = s.open(&bot, n).await;
        let r = find(&bot, &tab, "Send message").await;
        let e = bot.call("browser.click", json!({"tab": tab, "ref": r})).await.unwrap_err();
        let end = s.yes(&e).await;
        assert_eq!(s.did().await, wanted, "{n}: {end:#?}");
        if wanted.is_empty() {
            let why = format!("{:?}", end.result);
            assert!(why.contains("lies over") || why.contains("changed"), "{n}: {why}");
        }
        bot.call("browser.close", json!({ "tab": tab })).await.unwrap();
    }
    Hub::of(&s.k).unwrap().stop_all().await;
    s.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_press_by_position_is_judged_by_what_a_click_reaches() {
    let Some(s) = shop().await else { return };
    let (me, bot) = (testkit::owner(&s.k), testkit::agent(&s.k, "agent_a"));
    for n in ["through", "scrolled"] {
        let tab = s.open(&bot, n).await;
        if n == "scrolled" {
            bot.call("browser.scroll", json!({"tab": tab, "dy": 1000})).await.unwrap();
        }
        let e = bot.call("browser.click", json!({"tab": tab, "x": 200, "y": 100})).await.unwrap_err();
        let id = e.data.as_ref().unwrap()["approval_id"].as_str().unwrap_or_else(|| panic!("{n}: {e:?}"));
        let q = s.k.db().read(|db| approval::get(db, id)).unwrap();
        assert_eq!(q.tool, "browser.pay", "{n}");
        assert!(format!("{:?}", q.facts.shown).contains("Place order"), "{n}: {:#?}", q.facts.shown);
        me.call("approvals.answer", json!({"id": id, "approve": false})).await.unwrap();
        assert!(s.did().await.is_empty(), "{n}");
        bot.call("browser.close", json!({ "tab": tab })).await.unwrap();
    }
    Hub::of(&s.k).unwrap().stop_all().await;
    s.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn controls_made_of_pieces_are_pressed_as_before() {
    let Some(s) = shop().await else { return };
    // As the owner, who is asked nothing: this is about where the press lands.
    let bot = testkit::owner(&s.k);
    let tab = s.open(&bot, "pieces").await;
    for what in ["Show sizes", "Only oak", "In blue", "Show colours", "More about oak"] {
        let r = find(&bot, &tab, what).await;
        bot.call("browser.click", json!({"tab": tab, "ref": r}))
            .await
            .unwrap_or_else(|e| panic!("{what}: {e:?}"));
    }
    let v = bot.call("browser.snapshot", json!({ "tab": tab })).await.unwrap();
    let text = v["snapshot"]["text"].as_str().unwrap();
    assert!(text.contains("icon tick row shadow link"), "{text}");
    Hub::of(&s.k).unwrap().stop_all().await;
    s.k.shutdown().await;
}
