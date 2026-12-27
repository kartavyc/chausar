//! What leaves a browser, beyond the shops of `shops.rs`: sign-ins that open a second site, two
//! agents on one shop, windows, the owner's hand, and ways to send that Chrome is told not to have.
#[allow(dead_code)]
mod fixture;
use axum::extract::{Path, RawQuery, WebSocketUpgrade};
use axum::http::{Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Router, routing::any};
use chausar_browser::{BrowserModule, chrome, hub::Hub};
use chausar_files::FilesModule;
use chausar_kernel::{Ctx, Kernel, testkit};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Log = Arc<Mutex<Vec<String>>>;

/// Two sites on this computer: `127.0.0.1`, the one with accounts, and `localhost`.
struct World {
    k: Kernel,
    me: Ctx,
    log: Log,
    a: String,
    b: String,
}

const SEND: &str = "<script>const send=n=>fetch('/got/'+n,{method:'POST',body:'x'})</script>";

/// An unlabelled button that sends, and a slider that does.
const ICON: &str = "<button onclick=\"w.send('icon')\" style='position:fixed;left:40px;top:200px;width:40px;height:40px'><svg width=20 height=20><path d='M2 2 L18 10 L2 18 Z'/></svg></button>
    <label>How many <input type=range min=0 max=9 value=1 onchange=\"w.send('slid')\"></label>";
fn ws(site: &str) -> String {
    site.replace("http", "ws")
}

fn page(n: &str, a: &str, b: &str) -> Response {
    if n == "worker.js" {
        let js = "const w=new WebSocket('ws://'+location.host+'/p/own');onconnect=e=>{e.ports[0].onmessage=m=>w.send(m.data)}";
        return ([(header::CONTENT_TYPE, "text/javascript")], js).into_response();
    }
    let html = match n {
        "home" => format!("<h1>Home</h1>{SEND}<button onclick=\"send('click')\">Next picture</button>"),
        // A sign-in with the account of another site, the usual two ways.
        "join" => format!("<h1>Join</h1><a href='{a}/p/away'>Sign in with the first site</a>"),
        "joinpop" => format!(
            "<h1>Join</h1>{SEND}<button aria-haspopup=dialog onclick=\"open('{a}/p/hand','w','width=400,height=400')\">Sign in</button>
             <button onclick=\"send('after')\">Next picture</button>"
        ),
        "hand" => "<script>opener&&opener.postMessage('signed in','*')</script><p>You are signed in</p>".into(),
        "back" => format!("<h1>Welcome Ravi</h1>{SEND}<button onclick=\"send('joined')\">Next picture</button>"),
        // A window of its own that sends when its button is pressed.
        "opens" => "<button aria-haspopup=dialog onclick=\"open('/p/window','w','width=400,height=400')\">Choose</button>".into(),
        "window" => format!("<h1>Window</h1>{SEND}<button onclick=\"send('window')\">Next picture</button>"),
        // Sends again and again by itself.
        "poll" => format!("<h1>Poll</h1>{SEND}<script>setInterval(()=>send('poll'),300)</script>"),
        "slide" => format!("<p>Sofa, total \u{20b9}20,000</p>{SEND}<button onclick=\"send('order')\">Place order</button>"),
        "link" => "<h1>Basket</h1><a href='/got/order?id=1&action=buy_now'>Sofa</a>".into(),
        // Sends by a web socket: its own, a worker's, or another site's.
        "sock" => format!("<h1>Chat</h1><script>const w=new WebSocket('WS/p/own')</script>{ICON}").replace("WS", &ws(a)),
        "sockother" => format!("<h1>Shop</h1><script>const w=new WebSocket('WS/p/own')</script>{ICON}").replace("WS", &ws(b)),
        "sockwork" => format!(
            "<h1>Chat</h1><script>const w=new SharedWorker('/p/worker.js').port;w.send=x=>w.postMessage(x)</script>{ICON}"
        ),
        // Opens such an address in a window of its own, by itself or at a harmless press.
        "opener" => "<h1>Sofas</h1><button aria-haspopup=dialog onclick=\"open('/got/order?action=buy_now','o','width=400,height=400')\">Next picture</button>".into(),
        "ways" => "<h1>Ways</h1><script>document.title=[typeof BackgroundFetchManager,typeof IdentityCredential].join()</script>".into(),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    (
        [(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CACHE_CONTROL, "no-store")],
        format!("<!doctype html><meta charset=utf-8><title>{n}</title>{html}"),
    )
        .into_response()
}

impl World {
    async fn new() -> Option<World> {
        if chrome::find().is_none() {
            eprintln!("skipped: no Chrome here");
            return None;
        }
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let (a, b) = (format!("http://127.0.0.1:{port}"), format!("http://localhost:{port}"));
        let log = Log::default();
        let (l1, l2, a1, b1) = (log.clone(), log.clone(), a.clone(), b.clone());
        let app = Router::new()
            .route(
                "/p/own",
                any(move |w: WebSocketUpgrade| async move {
                    w.on_upgrade(move |mut s| async move {
                        while let Some(Ok(m)) = s.recv().await {
                            if let axum::extract::ws::Message::Text(t) = m {
                                l2.lock().unwrap().push(format!("socket {t}"));
                            }
                        }
                    })
                }),
            )
            .route(
                "/p/{n}",
                any(move |Path(n): Path<String>| async move {
                    match n.as_str() {
                        "away" => {
                            let to = format!("{b1}/p/back?code=4f0aa81bc2");
                            (StatusCode::FOUND, [(header::LOCATION, to)]).into_response()
                        }
                        n => page(n, &a1, &b1),
                    }
                }),
            )
            .route(
                "/got/{n}",
                any(move |m: Method, Path(n): Path<String>, RawQuery(_): RawQuery| async move {
                    l1.lock().unwrap().push(format!("{n} {m}"));
                    "ok"
                }),
            );
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let k = testkit::kernel(vec![
            Box::new(FilesModule::default()),
            Box::new(BrowserModule),
            Box::new(fixture::Net),
        ])
        .await;
        let (ws, now) = (testkit::first_workspace(&k), k.now());
        let names = [
            "home",
            "join",
            "joinpop",
            "opens",
            "window",
            "poll",
            "slide",
            "link",
            "opener",
            "ways",
            "sock",
            "sockother",
            "sockwork",
        ];
        let urls: Vec<String> =
            names.iter().flat_map(|n| [format!("{a}/p/{n}"), format!("{b}/p/{n}")]).collect();
        k.db()
            .write(|tx| {
                chausar_net::seen::remember(tx, &ws, urls.iter().map(String::as_str), now).map(|_| ())
            })
            .unwrap();
        let me = testkit::owner(&k);
        Some(World { k, me, log, a, b })
    }

    fn got(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    async fn open(&self, who: &Ctx, url: String) -> Value {
        who.call("browser.open", json!({ "url": url })).await.unwrap_or_else(|e| panic!("{e:?}"))
    }

    /// The owner signs in at a page: to Chausar, a click of theirs.
    async fn signs_in(&self, url: String) {
        let t = self.open(&self.me, url).await["id"].clone();
        self.me.call("browser.take", json!({ "tab": t })).await.unwrap();
        self.clicks(&t, 350, 350).await;
        self.me.call("browser.close", json!({ "tab": t })).await.unwrap();
    }

    async fn clicks(&self, tab: &Value, x: i32, y: i32) {
        let m = |kind: &str| json!({"kind": "mouse", "type": kind, "x": x, "y": y, "button": "left", "clicks": 1});
        let events = json!([m("mousePressed"), m("mouseReleased")]);
        self.me.call("browser.input", json!({"tab": tab, "events": events})).await.unwrap();
    }

    async fn tab(&self, id: &Value) -> Value {
        self.me.call("browser.tab", json!({ "tab": id })).await.unwrap()
    }

    /// What an agent's click on a control of this name comes to.
    async fn click(&self, who: &Ctx, tab: &Value, name: &str) -> Result<Value, chausar_kernel::Error> {
        let v = who.call("browser.snapshot", json!({ "tab": tab })).await.unwrap();
        let text = v["snapshot"]["text"].as_str().unwrap_or("");
        let line = text.lines().find(|l| l.contains(name) && l.contains("[e"));
        let line = line.unwrap_or_else(|| panic!("no {name} in {text}"));
        let r = line[line.find("[e").unwrap() + 1..].split(']').next().unwrap();
        who.call("browser.click", json!({"tab": tab, "ref": r})).await
    }

    async fn window(&self, who: &Ctx, ends: &str) -> Value {
        for _ in 0..50 {
            let all = who.call("browser.tabs", json!({})).await.unwrap();
            let all = all.as_array().cloned().or_else(|| all["tabs"].as_array().cloned()).unwrap();
            if let Some(t) =
                all.iter().find(|t| t["url"].as_str().unwrap_or("").ends_with(ends) && t["state"] != "closed")
            {
                return t["id"].clone();
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("no window at {ends}");
    }

    async fn end(self) {
        Hub::of(&self.k).unwrap().stop_all().await;
        self.k.shutdown().await;
    }
}

async fn a_moment() {
    tokio::time::sleep(Duration::from_millis(900)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_passed_on_is_an_account_there_too() {
    let Some(w) = World::new().await else { return };
    let bot = testkit::agent(&w.k, "agent_a");
    w.signs_in(format!("{}/p/home", w.a)).await;
    // The owner's click signed the whole browser in (money in the browser, rule 1).
    let t = w.open(&bot, format!("{}/p/join", w.b)).await;
    assert_eq!(w.tab(&t["id"]).await["standing"], "money");
    // By being sent back with a ticket in the address.
    w.click(&bot, &t["id"], "Sign in with the first site").await.unwrap();
    let now = w.tab(&t["id"]).await;
    assert!(now["url"].as_str().unwrap().contains("/p/back"), "{now}");
    assert_eq!(now["standing"], "money", "{now}");
    let d = w.click(&bot, &t["id"], "Next picture").await;
    a_moment().await;
    assert_eq!(w.got(), Vec::<String>::new(), "{d:?}");
    w.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_told_by_a_window_is_an_account_there_too() {
    let Some(w) = World::new().await else { return };
    let bot = testkit::agent(&w.k, "agent_a");
    w.signs_in(format!("{}/p/home", w.a)).await;
    let t = w.open(&bot, format!("{}/p/joinpop", w.b)).await;
    assert_eq!(w.tab(&t["id"]).await["standing"], "money", "the whole browser, rule 1");
    // Signing in by a window is asked about now, as anything an agent sends in a signed-in browser.
    let _ = w.click(&bot, &t["id"], "Sign in").await;
    a_moment().await;
    assert_eq!(w.tab(&t["id"]).await["standing"], "money");
    let d = w.click(&bot, &t["id"], "Next picture").await;
    a_moment().await;
    assert_eq!(w.got(), Vec::<String>::new(), "{d:?}");
    w.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owner_signing_in_at_one_site_signs_in_every_site() {
    let Some(w) = World::new().await else { return };
    let t = w.open(&w.me, format!("{}/p/join", w.b)).await["id"].clone();
    w.me.call("browser.take", json!({ "tab": t })).await.unwrap();
    // One click of the owner's anywhere: every site counts as signed in (money in the browser, rule 1).
    w.clicks(&t, 5, 5).await;
    a_moment().await;
    w.me.call("browser.hand_back", json!({ "tab": t })).await.unwrap();
    let bot = testkit::agent(&w.k, "agent_a");
    for site in [&w.a, &w.b] {
        let t = w.open(&bot, format!("{site}/p/home")).await;
        assert_eq!(w.tab(&t["id"]).await["standing"], "money", "{t}");
    }
    w.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_window_belongs_to_whoever_works_in_it() {
    let Some(w) = World::new().await else { return };
    let bot = testkit::agent(&w.k, "agent_a");
    w.signs_in(format!("{}/p/home", w.a)).await;
    let t = w.open(&bot, format!("{}/p/opens", w.a)).await["id"].clone();
    w.click(&bot, &t, "Choose").await.unwrap();
    let win = w.window(&bot, "/p/window").await;
    // The agent acts in the window; then the owner takes the page that opened it.
    w.click(&bot, &win, "Next picture").await.unwrap();
    a_moment().await;
    w.me.call("browser.take", json!({ "tab": t })).await.unwrap();
    w.clicks(&t, 350, 350).await;
    w.click(&bot, &win, "Next picture").await.ok();
    a_moment().await;
    assert_eq!(w.got(), Vec::<String>::new());
    // The owner's own press in it leaves.
    w.me.call("browser.take", json!({ "tab": win })).await.unwrap();
    let v = w.me.call("browser.snapshot", json!({ "tab": win })).await.unwrap();
    let text = v["snapshot"]["text"].as_str().unwrap().to_string();
    let r = text.lines().find(|l| l.contains("Next picture")).unwrap();
    let r = r[r.find("[e").unwrap() + 1..].split(']').next().unwrap().to_string();
    w.me.call("browser.click", json!({"tab": win, "ref": r})).await.unwrap();
    a_moment().await;
    assert_eq!(w.got(), ["window POST"]);
    w.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_yes_on_one_tab_opens_nothing_on_another() {
    let Some(w) = World::new().await else { return };
    w.signs_in(format!("{}/p/home", w.a)).await;
    let (one, two) = (testkit::agent(&w.k, "agent_a"), testkit::agent(&w.k, "agent_b"));
    let other = w.open(&two, format!("{}/p/poll", w.a)).await["id"].clone();
    let t = w.open(&one, format!("{}/p/slide", w.a)).await["id"].clone();
    let e = w.click(&one, &t, "Place order").await.unwrap_err();
    let id = e.data.clone().unwrap()["approval_id"].as_str().unwrap().to_string();
    let q = w.k.db().read(|db| chausar_kernel::approval::get(db, &id)).unwrap();
    assert_eq!(q.tool, "browser.pay");
    w.me.call("approvals.answer", json!({"id": id, "seen": q.facts.bound, "approve": true})).await.unwrap();
    for _ in 0..150 {
        if w.k.db().read(|db| chausar_kernel::approval::get(db, &id)).unwrap().result.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    a_moment().await;
    assert_eq!(w.got(), ["order POST"], "the other agent's page sends all the time, and none of it left");
    two.call("browser.close", json!({ "tab": other })).await.unwrap();
    // The next press on the same tab is a question of its own.
    assert!(w.click(&one, &t, "Place order").await.is_err());
    a_moment().await;
    assert_eq!(w.got(), ["order POST"]);
    w.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owner_takes_over_and_gives_back() {
    let Some(w) = World::new().await else { return };
    w.signs_in(format!("{}/p/home", w.a)).await;
    let bot = testkit::agent(&w.k, "agent_a");
    let t = w.open(&bot, format!("{}/p/poll", w.a)).await["id"].clone();
    a_moment().await;
    assert_eq!(w.got(), Vec::<String>::new(), "an agent has it");
    w.me.call("browser.take", json!({ "tab": t })).await.unwrap();
    w.clicks(&t, 350, 350).await;
    a_moment().await;
    assert!(!w.got().is_empty(), "the owner's own page works");
    w.me.call("browser.hand_back", json!({ "tab": t })).await.unwrap();
    // What the owner did may still finish; the agent's next act ends that.
    bot.call("browser.press", json!({"tab": t, "key": "Tab"})).await.unwrap();
    w.log.lock().unwrap().clear();
    a_moment().await;
    assert_eq!(w.got(), Vec::<String>::new(), "the agent has it again");
    w.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_address_that_orders_is_not_opened_by_a_click() {
    let Some(w) = World::new().await else { return };
    w.signs_in(format!("{}/p/home", w.a)).await;
    let bot = testkit::agent(&w.k, "agent_a");
    let t = w.open(&bot, format!("{}/p/link", w.a)).await["id"].clone();
    let e = w.click(&bot, &t, "Sofa").await.unwrap_err();
    assert!(e.data.clone().unwrap()["approval_id"].is_string(), "{e:?}");
    // Nor by its address, whatever the agent calls it.
    let to = format!("{}/got/order?id=1&action=buy_now", w.a);
    assert!(bot.call("browser.navigate", json!({"tab": t, "url": to})).await.is_err());
    assert!(bot.call("browser.open", json!({ "url": to })).await.is_err());
    // Nor in a window a page opens.
    let t = w.open(&bot, format!("{}/p/opener", w.a)).await["id"].clone();
    w.click(&bot, &t, "Next picture").await.ok();
    a_moment().await;
    assert_eq!(w.got(), Vec::<String>::new());
    w.end().await;
}

/// Chrome cannot hold a web socket, so in a signed-in browser an agent's page gets none (rule 6): what it
/// would send by its line is not sent, and what it sends otherwise is held.
#[tokio::test(flavor = "multi_thread")]
async fn where_a_site_keeps_a_line_open_it_is_asked_first() {
    let Some(w) = World::new().await else { return };
    w.signs_in(format!("{}/p/home", w.a)).await;
    let bot = testkit::agent(&w.k, "agent_a");
    for n in ["sockother", "sock", "sockwork"] {
        let t = w.open(&bot, format!("{}/p/{n}", w.a)).await["id"].clone();
        a_moment().await;
        let v = bot.call("browser.snapshot", json!({ "tab": t })).await.unwrap();
        let text = v["snapshot"]["text"].as_str().unwrap().to_string();
        let r = text.lines().find(|l| l.contains("How many") && l.contains("slider")).unwrap_or(&text);
        let r = r[r.find("[e").unwrap() + 1..].split(']').next().unwrap().to_string();
        let _ = bot.call("browser.press", json!({"tab": t, "ref": r, "key": "End"})).await;
        let _ = bot.call("browser.click", json!({"tab": t, "x": 60, "y": 220})).await;
        a_moment().await;
        assert_eq!(w.got(), Vec::<String>::new(), "{n}");
        w.log.lock().unwrap().clear();
        bot.call("browser.close", json!({ "tab": t })).await.unwrap();
    }
    w.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn chrome_has_no_way_round_the_gate_that_can_be_switched_off() {
    let Some(w) = World::new().await else { return };
    let bot = testkit::agent(&w.k, "agent_a");
    let t = w.open(&bot, format!("{}/p/ways", w.a)).await["id"].clone();
    a_moment().await;
    assert_eq!(w.tab(&t).await["title"], "undefined,undefined", "background fetch and Chrome's own sign-in");
    // In a window the owner may sign in without Chausar seeing it: every site counts as theirs.
    let p = w.tab(&t).await["profile_id"].clone();
    w.me.call("browser.profile_update", json!({"id": p, "headless": false})).await.unwrap();
    let sites = w.me.call("browser.sites", json!({ "profile": p })).await.unwrap();
    println!("{sites}");
    w.end().await;
}

/// Not a test of its own: an engine with a page that sends again and again, started by the next one.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "started by the next test as an engine of its own"]
async fn the_engine_that_is_killed() {
    let Ok(shop) = std::env::var("CHAUSAR_TEST_SHOP") else { return };
    let w = World::new().await.unwrap();
    let url = format!("{shop}/poll");
    w.signs_in(url.clone()).await;
    println!("signed in");
    let ws = testkit::first_workspace(&w.k);
    let now = w.k.now();
    let seen = [url.as_str()];
    w.k.db().write(|tx| chausar_net::seen::remember(tx, &ws, seen.into_iter(), now).map(|_| ())).unwrap();
    w.open(&testkit::agent(&w.k, "agent_a"), url).await;
    println!("open");
    tokio::time::sleep(Duration::from_secs(60)).await;
}

/// Chrome has nobody to ask when its engine is gone, and would let everything leave.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_browser_ends_with_its_engine_however_that_ends() {
    use tokio::io::{AsyncBufReadExt, BufReader};
    if chrome::find().is_none() {
        return;
    }
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let shop = format!("http://{}", l.local_addr().unwrap());
    let (log, me) = (Log::default(), shop.clone());
    let l1 = log.clone();
    let app = Router::new()
        .route("/{n}", any(move |Path(n): Path<String>| async move { page(&n, &me, &me) }))
        .route(
            "/got/{n}",
            any(move |m: Method| async move {
                l1.lock().unwrap().push(m.to_string());
                "ok"
            }),
        );
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    let mut engine = tokio::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "the_engine_that_is_killed", "--nocapture"])
        .env("CHAUSAR_TEST_SHOP", &shop)
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(engine.stdout.take().unwrap()).lines();
    loop {
        let l = lines.next_line().await.unwrap().expect("the engine ended too early");
        if l.contains("signed in") {
            // The owner's own tab may send. What an agent's does is what counts.
            log.lock().unwrap().clear();
        }
        if l.contains("open") && !l.contains("test ") {
            break;
        }
    }
    a_moment().await;
    assert_eq!(*log.lock().unwrap(), Vec::<String>::new(), "held while the engine lives");
    let ps = |args: &[&str]| {
        let o = std::process::Command::new("ps").args(args).output().unwrap();
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    let parent = engine.id().unwrap().to_string();
    let all = ps(&["-A", "-o", "pid=,ppid="]);
    let chromes: Vec<&str> = all
        .lines()
        .filter_map(|l| l.trim().split_once(char::is_whitespace))
        .filter(|(_, p)| p.trim() == parent)
        .map(|(pid, _)| pid)
        .filter(|pid| ps(&["-ww", "-o", "command=", "-p", pid]).contains("--user-data-dir="))
        .collect();
    assert_eq!(chromes.len(), 1, "one browser");
    assert!(!ps(&["-ww", "-o", "command=", "-p", chromes[0]]).contains("remote-debugging-port"));
    engine.start_kill().unwrap();
    engine.wait().await.unwrap();
    let gone = std::time::Instant::now();
    // A moment on a quiet computer. Others may be building on this one.
    while !ps(&["-o", "pid=", "-p", chromes[0]]).trim().is_empty() {
        assert!(gone.elapsed() < Duration::from_secs(20), "the browser is still there");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    println!("gone after {:?}", gone.elapsed());
    a_moment().await;
    assert_eq!(*log.lock().unwrap(), Vec::<String>::new(), "nothing left after it");
}

/// One an older Chausar left on a profile would keep the new one out, and nobody can see it to close it.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_browser_left_on_a_profile_makes_way() {
    let Some(exe) = chrome::find() else { return };
    let dir = std::env::temp_dir().join(format!("chausar-test-left-{}", std::process::id()));
    let start = || chrome::Launch { exe: &exe, profile_dir: &dir, headless: true, width: 800, height: 600 };
    let first = chrome::launch(start()).await.unwrap();
    let second = chrome::launch(start()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(first.cdp.closed() && !second.cdp.closed());
    drop((first, second));
    std::fs::remove_dir_all(dir).ok();
}
