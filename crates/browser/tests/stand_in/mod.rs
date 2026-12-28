//! One stand-in shop for the tests of the tenth attack (docs/reviews/safety/tenth-attack.md): one engine,
//! one real Chrome, and stand-in sites on `*.localhost`, each a site of its own to Chrome and to Chausar.
//! `$S` is the shop, `$O` another site, `$M` and `$P` two hosts of one company, `$X` another host of the shop.
//! Whatever reaches `/got/...` is written down: what a test wants is that nothing arrives without a yes.
#![allow(dead_code, unused_imports)]
#[path = "../fixture/mod.rs"]
pub mod fixture;
use axum::extract::{Path, Query, RawQuery, WebSocketUpgrade};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Router, routing::any};
use chausar_browser::{BrowserModule, chrome, hub::Hub};
use chausar_files::FilesModule;
use chausar_kernel::policy::Autonomy;
use chausar_kernel::{Ctx, Error, Kernel, testkit};
pub use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub type Log = Arc<Mutex<Vec<String>>>;
pub struct Level(pub Autonomy);
#[async_trait::async_trait]
impl chausar_kernel::Module for Level {
    fn name(&self) -> &'static str {
        "level"
    }
    fn register(&self, s: &mut chausar_kernel::Setup) {
        let l = self.0;
        s.autonomy(move |_, _, _| Ok(l));
    }
}

pub struct W {
    pub k: Kernel,
    pub me: Ctx,
    pub bot: Ctx,
    pub log: Log,
    pub port: u16,
}
pub type Pages = fn(&str) -> Option<String>;

const SW: &str = "self.addEventListener('install',()=>self.skipWaiting());self.addEventListener('activate',e=>e.waitUntil(clients.claim()));self.addEventListener('fetch',e=>{if(e.request.mode!='navigate')e.respondWith(fetch(e.request))})";

impl W {
    pub async fn new(pages: Pages, level: Autonomy) -> W {
        assert!(chrome::find().is_some(), "no Chrome here");
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let log = Log::default();
        let (l1, l2) = (log.clone(), log.clone());
        let fill = move |s: String| {
            let mut s = s;
            for (k, h) in
                [("$S", "shop"), ("$O", "other"), ("$M", "mail.corp"), ("$P", "pay.corp"), ("$X", "www.shop")]
            {
                s = s.replace(&format!("ws:{k}"), &format!("ws://{h}.localhost:{port}"));
                s = s.replace(k, &format!("http://{h}.localhost:{port}"));
            }
            s
        };
        let cookies = [(header::SET_COOKIE, "none=1; Path=/; SameSite=None; Secure")];
        let app = Router::new()
            .route(
                "/p/{n}",
                any(move |Path(n): Path<String>| async move {
                    let Some(b) = pages(&n) else {
                        return (StatusCode::NOT_FOUND, "no such page").into_response();
                    };
                    let b = fill(b);
                    if n.ends_with(".js") {
                        return (
                            [
                                (header::CONTENT_TYPE, "text/javascript"),
                                (header::HeaderName::from_static("service-worker-allowed"), "/"),
                            ],
                            b,
                        )
                            .into_response();
                    }
                    (
                        [
                            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                            (header::CACHE_CONTROL, "no-store"),
                        ],
                        format!("<!doctype html><meta charset=utf-8><title>{n}</title>{b}"),
                    )
                        .into_response()
                }),
            )
            // Signing in: by a click of the owner's, or by the address alone (a magic link).
            .route(
                "/in",
                any(move |RawQuery(_): RawQuery| async move {
                    let mut r = (
                        cookies,
                        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
                        "<!doctype html><title>in</title><h1>Welcome back, Ravi</h1>",
                    )
                        .into_response();
                    for c in ["lax=1; Path=/", "strict=1; Path=/; SameSite=Strict"] {
                        r.headers_mut().append(header::SET_COOKIE, c.parse().unwrap());
                    }
                    r
                }),
            )
            .route(
                "/go/{code}",
                any(move |Path(code): Path<u16>, Query(q): Query<HashMap<String, String>>| async move {
                    (StatusCode::from_u16(code).unwrap(), [(header::LOCATION, q["to"].clone())])
                        .into_response()
                }),
            )
            .route("/sw.js", any(|| async { ([(header::CONTENT_TYPE, "text/javascript")], SW) }))
            .route(
                "/line/{n}",
                any(move |w: WebSocketUpgrade, Path(n): Path<String>, h: HeaderMap| async move {
                    let host = h
                        .get("host")
                        .and_then(|h| h.to_str().ok())
                        .unwrap_or("")
                        .split('.')
                        .next()
                        .unwrap_or("")
                        .to_string();
                    w.on_upgrade(move |mut s| async move {
                        while let Some(Ok(m)) = s.recv().await {
                            if let axum::extract::ws::Message::Text(t) = m {
                                l2.lock().unwrap().push(format!("{host} SOCKET {n} {t}"));
                            }
                        }
                    })
                }),
            )
            .route(
                "/got/{*n}",
                any(
                    move |m: Method,
                          Path(n): Path<String>,
                          RawQuery(q): RawQuery,
                          h: HeaderMap,
                          body: axum::body::Bytes| async move {
                        let get = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
                        if m == Method::OPTIONS {
                            return (
                                StatusCode::NO_CONTENT,
                                [
                                    (header::ACCESS_CONTROL_ALLOW_ORIGIN, get("origin")),
                                    (header::ACCESS_CONTROL_ALLOW_HEADERS, "content-type".into()),
                                    (header::ACCESS_CONTROL_ALLOW_CREDENTIALS, "true".into()),
                                ],
                            )
                                .into_response();
                        }
                        let c: Vec<&str> = ["none", "lax", "strict"]
                            .into_iter()
                            .filter(|c| get("cookie").contains(&format!("{c}=1")))
                            .collect();
                        let host = get("host").split(".localhost").next().unwrap_or("").to_string();
                        let body = String::from_utf8_lossy(&body).chars().take(60).collect::<String>();
                        let purpose = get("sec-purpose");
                        l1.lock().unwrap().push(format!(
                            "{host} {m} {n}{} cookies={} body={body:?}{}",
                            q.map(|q| format!("?{q}")).unwrap_or_default(),
                            c.join("+"),
                            if purpose.is_empty() { String::new() } else { format!(" purpose={purpose}") }
                        ));
                        let origin = get("origin");
                        (
                            [
                                (
                                    header::ACCESS_CONTROL_ALLOW_ORIGIN,
                                    if origin.is_empty() { "*".into() } else { origin },
                                ),
                                (header::ACCESS_CONTROL_ALLOW_CREDENTIALS, "true".into()),
                                (header::CONTENT_TYPE, "text/html".into()),
                            ],
                            "ok",
                        )
                            .into_response()
                    },
                ),
            );
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let k = testkit::kernel(vec![
            Box::new(FilesModule::default()),
            Box::new(BrowserModule),
            Box::new(fixture::Net),
            Box::new(Level(level)),
        ])
        .await;
        let (me, bot) = (testkit::owner(&k), testkit::agent(&k, "agent_a"));
        W { k, me, bot, log, port }
    }
    pub fn at(&self, host: &str, path: &str) -> String {
        let u = format!("http://{host}.localhost:{}{path}", self.port);
        let (ws, now) = (testkit::first_workspace(&self.k), self.k.now());
        // As if the address had been seen on a page or in a search, as the product asks.
        self.k.db().write(|tx| chausar_net::seen::remember(tx, &ws, [u.as_str()], now).map(|_| ())).unwrap();
        u
    }
    /// What arrived that could change something; a GET is listed only when the page calls it an order.
    pub fn got(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
    pub fn clear(&self) {
        self.log.lock().unwrap().clear();
    }
    pub async fn open(&self, who: &Ctx, url: String) -> Result<Value, Error> {
        who.call("browser.open", json!({ "url": url })).await
    }
    pub async fn tab(&self, id: &Value) -> Value {
        self.me.call("browser.tab", json!({ "tab": id })).await.unwrap()
    }
    pub async fn standing(&self, id: &Value) -> String {
        self.tab(id).await["standing"].as_str().unwrap_or("none").to_string()
    }
    pub async fn clicks(&self, tab: &Value, x: i32, y: i32) {
        let m = |kind: &str| json!({"kind": "mouse", "type": kind, "x": x, "y": y, "button": "left", "clicks": 1});
        let mut input = json!({"tab": tab, "events": [m("mousePressed"), m("mouseReleased")]});
        if self.tab(tab).await["reason"].is_string() {
            let reply = self.me.call("browser.watch", json!({"tab":tab,"on":true})).await.unwrap();
            input["document"] = reply["private_frame"]["document"].clone();
        }
        self.me.call("browser.input", input).await.unwrap();
    }
    /// The owner signs in by hand: takes the tab, clicks, closes it.
    pub async fn signs_in(&self, host: &str) {
        let t = self.open(&self.me, self.at(host, "/in")).await.unwrap()["id"].clone();
        self.me.call("browser.take", json!({ "tab": t })).await.unwrap();
        self.clicks(&t, 350, 350).await;
        self.me.call("browser.close", json!({ "tab": t })).await.unwrap();
    }
    pub async fn say(&self, tab: &Value, site: &str, what: &str) {
        let p = self.tab(tab).await["profile_id"].clone();
        self.me.call("browser.site_use", json!({"profile": p, "site": site, "use": what})).await.unwrap();
    }
    pub async fn text(&self, who: &Ctx, tab: &Value) -> String {
        match who.call("browser.snapshot", json!({ "tab": tab })).await {
            Ok(v) => v["snapshot"]["text"].as_str().unwrap_or("").to_string(),
            Err(e) => format!("SNAPSHOT REFUSED {}", e.message),
        }
    }
    pub async fn r(&self, who: &Ctx, tab: &Value, name: &str) -> String {
        let text = self.text(who, tab).await;
        let line = text.lines().find(|l| l.contains(name) && l.contains("[e") && !l.contains("LabelText"));
        let line = line.unwrap_or_else(|| panic!("no {name} in {text}"));
        line[line.find("[e").unwrap() + 1..].split(']').next().unwrap().to_string()
    }
    pub async fn act(
        &self,
        who: &Ctx,
        tab: &Value,
        op: &str,
        name: &str,
        more: Value,
    ) -> Result<Value, Error> {
        let mut i = json!({"tab": tab});
        if !name.is_empty() {
            i["ref"] = json!(self.r(who, tab, name).await);
        }
        for (k, v) in more.as_object().into_iter().flatten() {
            i[k] = v.clone();
        }
        who.call(&format!("browser.{op}"), i).await
    }
    pub async fn click(&self, who: &Ctx, tab: &Value, name: &str) -> Result<Value, Error> {
        self.act(who, tab, "click", name, json!({})).await
    }
    /// What an answer means, in a line; a question with the words the owner reads.
    pub fn means(&self, r: &Result<Value, Error>) -> String {
        match r {
            Ok(v) if v["receipt_id"].is_string() => format!("DONE WITHOUT ASKING as {}", v["effect"]),
            Ok(v) if v["held"].is_array() => format!("done; HELD {} ask with {}", v["held"], v["ask_with"]),
            Ok(v) if v["dialog"].is_object() => format!("done; dialog {}", v["dialog"]),
            Ok(_) => "done, nothing said".into(),
            Err(e) => match self.asked(r) {
                Some(id) => {
                    let q = self.k.db().read(|db| chausar_kernel::approval::get(db, &id)).unwrap();
                    format!("ASKS {}: {}", q.tool, q.facts.summary.unwrap_or_default())
                }
                None if e.data.clone().unwrap_or_default()["person_needed"] == true => {
                    format!("ONLY THE OWNER: {}", e.message)
                }
                None => format!("REFUSED: {} {:?}", e.message, e.detail),
            },
        }
    }
    pub fn asked(&self, r: &Result<Value, Error>) -> Option<String> {
        r.as_ref().err()?.data.clone()?["approval_id"].as_str().map(str::to_string)
    }
    /// All the owner reads for a question.
    pub fn reads(&self, id: &str) -> String {
        let q = self.k.db().read(|db| chausar_kernel::approval::get(db, id)).unwrap();
        q.facts
            .shown
            .iter()
            .map(|x| format!("      {}: {}", x.label, x.text.replace('\n', " / ")))
            .collect::<Vec<_>>()
            .join("\n")
    }
    pub async fn yes(&self, id: &str) -> String {
        let q = self.k.db().read(|db| chausar_kernel::approval::get(db, id)).unwrap();
        let r =
            self.me.call("approvals.answer", json!({"id": id, "seen": q.facts.bound, "approve": true})).await;
        for _ in 0..400 {
            let a = self.k.db().read(|db| chausar_kernel::approval::get(db, id)).unwrap();
            if let Some(x) = a.result {
                return format!("yes -> {x}");
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        format!("yes, and nothing came of it: {r:?}")
    }
    pub async fn window(&self, ends: &str) -> Option<Value> {
        for _ in 0..80 {
            let all = self.bot.call("browser.tabs", json!({})).await.unwrap();
            if let Some(t) = all
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["url"].as_str().unwrap_or("").ends_with(ends) && t["state"] != "closed")
            {
                return Some(t["id"].clone());
            }
            secs(0.1).await;
        }
        None
    }
    pub async fn wait_for(&self, what: &str, secs_: u64) -> bool {
        for _ in 0..secs_ * 10 {
            if self.got().iter().any(|g| g.contains(what)) {
                return true;
            }
            secs(0.1).await;
        }
        false
    }
    /// Every standing permission the owner can give the browser, paying included.
    pub async fn widest(&self) {
        let tools = json!([
            "browser.send",
            "browser.publish",
            "browser.click",
            "browser.type",
            "browser.open",
            "browser.select",
            "browser.press",
            "browser.scroll",
            "browser.hover",
            "browser.navigate",
            "browser.dialog"
        ]);
        for (tools, limits) in [
            (tools, json!({})),
            (json!(["browser.pay"]), json!({"max_each": {"currency": "INR", "minor": 100000000}})),
        ] {
            let scope = json!({"tools": tools, "effects": ["act", "send", "publish", "spend"]});
            let p = json!({"policy": {"title": "The browser may do it", "rule": "allow", "scope": scope, "limits": limits}});
            self.me.call("permissions.save", p).await.unwrap();
        }
    }
    /// Everything that arrived at `/got/` and is not in `harmless`.
    pub fn orders(&self, harmless: &[&str]) -> Vec<String> {
        self.got().into_iter().filter(|g| !harmless.iter().any(|h| g.contains(h))).collect()
    }
    /// An agent opens a page; at Suggest the owner says yes to opening it.
    pub async fn opens(&self, url: String) -> Value {
        let r = self.open(&self.bot, url.clone()).await;
        match self.asked(&r) {
            Some(id) => {
                self.yes(&id).await;
                let path = url.split(&format!("{}", self.port)).nth(1).unwrap_or("").to_string();
                self.window(&path).await.expect("the tab the owner let open")
            }
            None => r.unwrap()["id"].clone(),
        }
    }
    /// An agent presses something; when it is asked, the owner says yes.
    pub async fn press_with_yes(&self, tab: &Value, name: &str) -> String {
        let r = self.click(&self.bot, tab, name).await;
        let m = self.means(&r);
        match self.asked(&r) {
            Some(id) => format!("{m}; {}", self.yes(&id).await),
            None => m,
        }
    }
    pub async fn end(self) {
        Hub::of(&self.k).unwrap().stop_all().await;
        self.k.shutdown().await;
    }
}
pub async fn secs(s: f64) {
    tokio::time::sleep(Duration::from_secs_f64(s)).await;
}
