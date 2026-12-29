//! Stopping a chat does not stop a provider. The chat says which paid orders are still open and what
//! they may cost, and how each ended, once, also after a restart. Nothing is ordered again.
//! Everything runs in a temporary home against a local fixture provider.

#[path = "stopped_chat/recovery.rs"]
mod recovery;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chausar_agents::Agents;
use chausar_content::ContentModule;
use chausar_content::generation::{GenKind, GenerateInput, generate};
use chausar_kernel::testkit::{self, START, owner};
use chausar_kernel::{Actor, Clock, Code, Ctx, Home, Kernel, Module, SECOND, Secret};
use chausar_providers::testkit::{Scripted, Step, answer, call};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Answers like fal and Higgsfield. Orders stay in progress until the test says how they end.
#[derive(Default)]
struct Provider {
    base: Mutex<String>,
    orders: Mutex<Vec<String>>,
    ends: Mutex<HashMap<String, &'static str>>,
    /// Take the order, and never say so.
    silent: Mutex<bool>,
    expired: AtomicBool,
    requests: AtomicUsize,
    video: Mutex<Vec<String>>,
}
impl Provider {
    fn orders(&self) -> Vec<String> {
        self.orders.lock().unwrap().clone()
    }
    fn end(&self, job: &str, how: &'static str) {
        self.ends.lock().unwrap().insert(job.into(), how);
    }
}
type S = State<Arc<Provider>>;

async fn submit(State(p): S, Path(model): Path<String>, Json(body): Json<Value>) -> Response {
    let job = {
        let mut all = p.orders.lock().unwrap();
        all.push(body["prompt"].as_str().unwrap().to_string());
        format!("{}_{}", if model.starts_with("fal-ai") { "fal" } else { "hf" }, all.len())
    };
    if body["duration"].is_number() {
        p.video.lock().unwrap().push(job.clone());
    }
    if *p.silent.lock().unwrap() {
        std::future::pending::<()>().await;
    }
    let base = p.base.lock().unwrap().clone();
    let mut out = json!({ "request_id": job, "status_url": format!("{base}/jobs/{job}/status") });
    if job.starts_with("fal") {
        out["response_url"] = json!(format!("{base}/jobs/{job}"));
    }
    Json(out).into_response()
}
async fn status(State(p): S, Path(job): Path<String>) -> Response {
    match p.ends.lock().unwrap().get(&job).copied() {
        None => Json(json!({ "status": "IN_PROGRESS" })).into_response(),
        Some("offline") => StatusCode::SERVICE_UNAVAILABLE.into_response(),
        Some(how) => Json(json!({ "status": how })).into_response(),
    }
}
async fn result(State(p): S, Path(job): Path<String>) -> Response {
    let base = p.base.lock().unwrap().clone();
    let mut body = json!({ "actual_cost": { "currency": "USD", "minor": 2 } });
    if p.video.lock().unwrap().contains(&job) {
        body["video"] = json!({ "url": format!("{base}/clip.webm") });
    } else {
        body["images"] = json!([{ "url": format!("{base}/out.png") }]);
    }
    Json(body).into_response()
}
// Two synthetic 16 × 16 frames, orange then blue, encoded as VP9.
const CLIP: &[u8] = include_bytes!("stopped_chat/clip.webm");
fn picture() -> Vec<u8> {
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(8, 8, image::Rgb([200, 90, 40]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    png.into_inner()
}
async fn provider() -> Arc<Provider> {
    let p = Arc::new(Provider::default());
    let app = Router::new()
        .route("/jobs/{job}/status", get(status))
        .route("/jobs/{job}", get(result))
        .route("/out.png", get(|| async { ([("content-type", "image/png")], picture()) }))
        .route("/clip.webm", get(|| async { ([("content-type", "video/webm")], CLIP) }))
        .route("/{*model}", post(submit))
        .layer(axum::middleware::from_fn_with_state(
            p.clone(),
            |State(p): S, request: axum::extract::Request, next: axum::middleware::Next| async move {
                p.requests.fetch_add(1, Ordering::SeqCst);
                if p.expired.load(Ordering::SeqCst) {
                    return StatusCode::GONE.into_response();
                }
                next.run(request).await
            },
        ))
        .with_state(p.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    *p.base.lock().unwrap() = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    p
}

struct Desk {
    k: Kernel,
    home: Home,
    clock: Clock,
    brain: Arc<Scripted>,
    provider: Arc<Provider>,
}
fn open(home: &Home, clock: &Clock, brain: &Arc<Scripted>) -> Kernel {
    let all: Vec<Box<dyn Module>> = vec![
        Box::new(chausar_providers::testkit::module(brain.clone())),
        Box::new(Agents),
        Box::new(chausar_files::FilesModule::default()),
        Box::new(ContentModule),
    ];
    testkit::open(home.clone(), clock.clone(), all)
}
impl Desk {
    async fn new(brain: Arc<Scripted>) -> Desk {
        let (home, clock, provider) = (testkit::temp_home(), Clock::manual(START), provider().await);
        let k = open(&home, &clock, &brain);
        k.start().await.unwrap();
        let (ws, base) = (testkit::first_workspace(&k), provider.base.lock().unwrap().clone());
        // A connection the way the connect module stores one: a row and a vault secret.
        k.db()
            .write(|tx| {
                tx.execute_batch("CREATE TABLE IF NOT EXISTS connections(id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, connector TEXT NOT NULL, state TEXT NOT NULL, last_ok_at INTEGER)")?;
                for name in ["fal", "higgsfield"] {
                    let id = format!("con_{name}");
                    tx.execute("INSERT INTO connections(id,workspace_id,connector,state) VALUES(?,?,?,'ready')", [&id, &ws, name])?;
                    k.vault().put(tx, &format!("connection:{id}:token"), &Secret::new("fixture-key"))?;
                    chausar_kernel::base::set_setting(tx, &format!("content.provider.{name}.base_url"), &json!(base))?;
                }
                Ok(())
            })
            .unwrap();
        Desk { k, home, clock, brain, provider }
    }
    async fn restart(self) -> Desk {
        self.k.shutdown().await;
        let Desk { k, home, clock, brain, provider } = self;
        drop(k);
        let k = open(&home, &clock, &brain);
        k.start().await.unwrap();
        Desk { k, home, clock, brain, provider }
    }
    async fn crash(self) -> Desk {
        let home = testkit::power_cut(&self.k).home(&self.k).await;
        let Desk { k, clock, brain, provider, .. } = self;
        drop(k);
        let k = open(&home, &clock, &brain);
        k.start().await.unwrap();
        Desk { k, home, clock, brain, provider }
    }
    async fn ok(&self, op: &str, input: Value) -> Value {
        owner(&self.k).call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
    }
    async fn chat(&self) -> String {
        let all = self.ok("agents.list", json!({})).await;
        let lead = all.as_array().unwrap().iter().find(|a| a["lead"] == true).unwrap()["id"].clone();
        id(&self.ok("conversations.create", json!({ "agent_ids": [lead] })).await)
    }
    /// Work that goes on until it is stopped, and the agent doing it.
    async fn working(&self, chat: &str) -> Ctx {
        let sent =
            self.ok("messages.send", json!({ "conversation_id": chat, "text": "Make the pictures" })).await;
        self.agent(sent["run_id"].as_str().unwrap()).await
    }
    async fn agent(&self, run: &str) -> Ctx {
        for _ in 0..400 {
            let r = self.ok("runs.get", json!({ "id": run })).await;
            if r["state"] == "working" {
                return owner(&self.k).with_actor(Actor::Agent {
                    agent_id: r["agent_id"].as_str().unwrap().into(),
                    run_id: run.into(),
                });
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        panic!("{run} never began");
    }
    /// How an order stands, after giving it time to get to one of `states`.
    async fn order(&self, id: &str, states: &[&str]) -> Value {
        for _ in 0..200 {
            let g = self.ok("content.generation_get", json!({ "id": id })).await;
            if states.contains(&g["state"].as_str().unwrap()) {
                return g;
            }
            self.k.clock().advance(5 * SECOND);
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("{id} never got to {states:?}");
    }
    /// What Chausar itself wrote in a chat, oldest first: the parts of each message.
    async fn notices(&self, chat: &str) -> Vec<Vec<Value>> {
        let page = self.ok("messages.list", json!({ "conversation_id": chat })).await;
        let list = page.as_array().or(page["messages"].as_array()).unwrap().clone();
        list.iter()
            .rev()
            .filter(|m| m["sender"]["kind"] == "chausar")
            .map(|m| m["parts"].as_array().unwrap().clone())
            .collect()
    }
}
fn id(v: &Value) -> String {
    v["id"].as_str().unwrap().to_string()
}
fn paid(provider: &str, prompt: &str) -> GenerateInput {
    serde_json::from_value(
        json!({ "kind": GenKind::Image, "prompt": prompt, "provider": provider, "confirm_cost": true }),
    )
    .unwrap()
}
async fn order(agent: &Ctx, provider: &str, prompt: &str) -> String {
    // Place the fixture order through the same owner review as a live agent.
    let input = json!({"kind":"image","provider":provider,"prompt":prompt,"confirm_cost":true});
    let e = agent.call("content.generate", input).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    let approval = e.data.unwrap()["approval_id"].as_str().unwrap().to_owned();
    owner(&agent.k)
        .call("approvals.answer", json!({"id":approval,"seen":testkit::seen(&approval),"approve":true}))
        .await
        .unwrap();
    let result = || agent.read(|db| chausar_kernel::approval::get(db, &approval)).unwrap().result;
    testkit::eventually("reviewed generation", || result().is_some()).await;
    id(&result().unwrap()["generation"])
}
fn hanging() -> Arc<Scripted> {
    Scripted::replying(|_| vec![Step::Hang])
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_names_every_open_order_and_each_end_is_told_once_across_restarts() {
    let d = Desk::new(hanging()).await;
    let (chat, other) = (d.chat().await, d.chat().await);
    let agent = d.working(&chat).await;
    let shop = order(&agent, "fal", "A shop front at dusk").await;
    d.order(&shop, &["submitted"]).await;
    let harbour = order(&agent, "higgsfield", "A harbour in fog").await;
    d.order(&harbour, &["submitted"]).await;
    assert!(d.notices(&chat).await.is_empty(), "nothing to say while it works");

    d.ok("runs.stop", json!({ "conversation_id": chat })).await;
    let said = d.notices(&chat).await;
    assert_eq!(said.len(), 1, "{said:#?}");
    assert_eq!(said[0][0]["type"], "note");
    let named: Vec<_> = said[0][1..]
        .iter()
        .map(|p| {
            (&p["media"]["name"], &p["media"]["provider"], &p["media"]["stage"], &p["media"]["estimate"])
        })
        .collect();
    let cent = json!({ "minor": 1, "currency": "USD" });
    assert_eq!(
        named,
        [
            (&json!("A shop front at dusk"), &json!("fal"), &json!("pending"), &cent),
            (&json!("A harbour in fog"), &json!("Higgsfield"), &json!("pending"), &Value::Null),
        ]
    );
    // The same in words, for search, exports and the agent's next turn.
    let words: String =
        d.k.db()
            .read(|c| {
                Ok(c.query_row(
                    "SELECT text FROM messages WHERE conversation_id=? AND sender='chausar'",
                    [&chat],
                    |r| r.get(0),
                )?)
            })
            .unwrap();
    assert!(words.contains("Estimated cost $0.01.") && words.contains("Cost not known."), "{words}");

    let d = d.restart().await;
    d.provider.end("fal_1", "COMPLETED");
    d.provider.end("hf_2", "failed");
    assert_eq!(d.order(&shop, &["done"]).await["charge"]["amount"]["minor"], 2);
    d.order(&harbour, &["failed"]).await;
    let d = d.restart().await;
    d.k.clock().advance(60 * SECOND);
    tokio::time::sleep(Duration::from_millis(400)).await;

    let said = d.notices(&chat).await;
    assert_eq!(said.len(), 3, "one stop and two ends: {said:#?}");
    let end = |g: &str| {
        let all: Vec<_> = said[1..].iter().filter(|m| m[0]["media"]["generation_id"] == g).collect();
        assert_eq!(all.len(), 1, "{g} is told once: {said:#?}");
        all[0].clone()
    };
    let shown = end(&shop);
    assert_eq!(shown[0]["media"]["stage"], "delivered");
    assert_eq!(shown[0]["media"]["charge"], json!({ "minor": 2, "currency": "USD" }));
    assert_eq!((&shown[1]["type"], &shown[1]["kind"]), (&json!("card"), &json!("asset")));
    let shown = end(&harbour);
    assert_eq!((shown.len(), &shown[0]["media"]["stage"]), (1, &json!("failed")));
    assert!(shown[0]["media"]["why"].as_str().unwrap().contains("The provider stopped this generation"));
    assert!(d.notices(&other).await.is_empty(), "another chat hears nothing");
    assert_eq!(d.provider.orders(), ["A shop front at dusk", "A harbour in fog"], "each ordered once");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_order_made_with_the_owners_yes_is_named_when_its_run_is_stopped() {
    let d = Desk::new(Scripted::new([
        call(
            "content.generate",
            json!({ "kind": "image", "prompt": "A red door", "provider": "fal", "confirm_cost": true }),
        ),
        answer("Asked."),
    ]))
    .await;
    d.brain.then([Step::Hang]);
    let spend = d.ok("content.spend", json!({})).await;
    d.ok("content.paid_limit", json!({"units":1,"always_ask":true,"revision":spend["revision"]})).await;
    let chat = d.chat().await;
    let sent = d.ok("messages.send", json!({ "conversation_id": chat, "text": "A red door please" })).await;
    let mut asked = json!([]);
    for _ in 0..400 {
        asked = d.ok("approvals.list", json!({})).await;
        if asked[0]["id"].is_string() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert!(d.provider.orders().is_empty(), "nothing is ordered before the yes");
    let a = &asked[0]["id"];
    d.ok("approvals.answer", json!({ "id": a, "seen": testkit::seen(a), "approve": true })).await;
    let run = sent["run_id"].as_str().unwrap();
    d.agent(run).await;
    // The run can resume before the approved tool has made its order.
    let provider = d.provider.clone();
    testkit::eventually("the approved order arrives", move || !provider.orders().is_empty()).await;
    assert_eq!(d.provider.orders(), ["A red door"]);
    let all = d.ok("content.generations", json!({})).await;
    assert_eq!(all.as_array().unwrap().len(), 1);
    d.order(all[0]["id"].as_str().unwrap(), &["submitted"]).await;
    d.ok("runs.stop", json!({ "id": run })).await;
    let said = d.notices(&chat).await;
    let named: Vec<_> = said.iter().flatten().filter(|p| p["type"] == "paid_media").collect();
    assert_eq!(named.len(), 1, "{said:#?}");
    assert_eq!(named[0]["media"]["name"], "A red door");
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_crash_an_unanswered_order_is_told_as_unknown_and_not_repeated() {
    let d = Desk::new(hanging()).await;
    let chat = d.chat().await;
    let agent = d.working(&chat).await;
    *d.provider.silent.lock().unwrap() = true;
    let g = order(&agent, "fal", "A lighthouse").await;
    let p = d.provider.clone();
    testkit::eventually("the order arrives", move || !p.orders().is_empty()).await;
    d.ok("runs.stop", json!({ "conversation_id": chat })).await;
    assert_eq!(d.notices(&chat).await[0][1]["media"]["stage"], "pending");

    let d = d.crash().await;
    d.order(&g, &["uncertain"]).await;
    let d = d.restart().await;
    d.k.clock().advance(60 * SECOND);
    tokio::time::sleep(Duration::from_millis(400)).await;
    let said = d.notices(&chat).await;
    assert_eq!(said.len(), 2, "{said:#?}");
    assert_eq!(said[1][0]["media"]["stage"], "uncertain");
    assert_eq!(d.provider.orders().len(), 1, "never sent a second time");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_check_is_told_once_and_the_same_job_still_gets_its_end() {
    let d = Desk::new(hanging()).await;
    let chat = d.chat().await;
    let agent = d.working(&chat).await;
    let g = order(&agent, "fal", "A lighthouse").await;
    d.order(&g, &["submitted"]).await;
    d.ok("runs.stop", json!({ "conversation_id": chat })).await;
    d.provider.end("fal_1", "offline");
    d.order(&g, &["paused"]).await;
    // Still out of reach the second time: the chat knows that already.
    d.ok("content.generation_resume", json!({ "id": g })).await;
    d.order(&g, &["paused"]).await;
    assert_eq!(d.notices(&chat).await.len(), 2);
    d.provider.end("fal_1", "COMPLETED");
    d.ok("content.generation_resume", json!({ "id": g })).await;
    d.order(&g, &["done"]).await;
    let said = d.notices(&chat).await;
    let stages: Vec<_> = said.iter().flatten().filter_map(|p| p["media"]["stage"].as_str()).collect();
    assert_eq!(stages, ["pending", "unchecked", "delivered"]);
    assert_eq!(d.provider.orders().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn background_work_is_told_in_the_chat_that_asked_and_a_late_call_orders_nothing() {
    let d = Desk::new(Scripted::replying(|s| {
        if s.system.lines().next().unwrap_or_default().contains("Asha") {
            vec![Step::Hang]
        } else {
            vec![call("tasks.delegate", json!({ "agent": "Asha", "title": "Make a picture" })), Step::Hang]
        }
    }))
    .await;
    d.ok("agents.create", json!({ "name": "Asha" })).await;
    let chat = d.chat().await;
    d.working(&chat).await;
    let mut helper = json!(null);
    for _ in 0..400 {
        let all = d.ok("runs.list", json!({ "open": true })).await;
        helper = all
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["parent_run_id"].is_string())
            .cloned()
            .unwrap_or_default();
        if helper["state"] == "working" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    let agent = d.agent(helper["id"].as_str().unwrap()).await;
    let g = order(&agent, "higgsfield", "A quiet street").await;
    d.order(&g, &["submitted"]).await;
    d.ok("runs.stop", json!({ "conversation_id": chat })).await;
    let said = d.notices(&chat).await;
    assert_eq!(said.len(), 1, "{said:#?}");
    assert_eq!(said[0][1]["media"]["generation_id"], g);
    let thread = helper["conversation_id"].as_str().unwrap();
    assert!(d.notices(thread).await.iter().flatten().all(|p| p["type"] != "paid_media"));

    let e = generate(&agent, paid("fal", "One more")).await.unwrap_err();
    assert_eq!(e.code, Code::Cancelled, "{e:?}");
    assert_eq!(d.provider.orders(), ["A quiet street"]);
    d.provider.end("hf_1", "failed");
    d.order(&g, &["failed"]).await;
    assert_eq!(d.notices(&chat).await.len(), 2);
}
