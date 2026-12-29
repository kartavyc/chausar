//! People the owner pairs see only the workspaces the owner chose for them (`chausar_kernel::people`).
//! Attacked as the safety reviewer would, on the whole engine: the owner's personal workspace is filled
//! through every module, a viewer and a member are paired for the business workspace, and every
//! operation is called by each of them in every way we could think of: plainly, with ids from the
//! personal workspace, naming it, and naming none. Not one answer may carry any trace of it.

mod common;
#[path = "teammates/custom_roles.rs"]
mod custom_roles;
#[path = "teammates/team_agents.rs"]
mod team_agents;

use chausar_kernel::people::{self, Without};
use chausar_kernel::{Actor, Code, Ctx, Effect, Kernel, Role, testkit};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The owner's personal workspace is named so.
const DIARY: &str = "Quiet Diary of Ørnulf";

struct World {
    k: Kernel,
    /// The owner's own, which they must never see.
    diary: String,
    viewer: Ctx,
    member: Ctx,
    /// Everything that would tell them the diary exists.
    traces: BTreeSet<String>,
    /// One id of each kind in each workspace, to call operations with.
    shop_ids: BTreeMap<String, String>,
    diary_ids: BTreeMap<String, String>,
}

/// Pair a device straight into the server's table, as `/api/pair` does.
fn pair(k: &Kernel, id: &str, role: &str, workspaces: Option<&[&str]>) {
    let ws = workspaces.map(|w| serde_json::to_string(w).unwrap()).unwrap_or_else(|| "*".into());
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES(?,?,?,?,0,?)",
                chausar_kernel::rusqlite::params![id, id, role, format!("hash-{id}"), ws],
            )?;
            Ok(())
        })
        .unwrap();
}
fn person(k: &Kernel, id: &str, role: Role, ws: Option<&str>) -> Ctx {
    k.ctx(Actor::Person { device_id: id.into(), role }, ws)
}

/// One id of each kind (by prefix) that has news in workspace `ws` and in no other.
fn ids_of(k: &Kernel, ws: &str) -> BTreeMap<String, String> {
    let all: Vec<String> = k
        .db()
        .read(|c| {
            let mut q = c.prepare(
                "SELECT DISTINCT entity_id FROM events e WHERE workspace_id=?1 AND NOT EXISTS
                 (SELECT 1 FROM events o WHERE o.entity_id=e.entity_id AND o.workspace_id IS NOT ?1) ORDER BY seq",
            )?;
            Ok(q.query_map([ws], |r| r.get(0))?.collect::<Result<_, _>>()?)
        })
        .unwrap();
    let mut out = BTreeMap::new();
    for id in all {
        if people::ids_in(&id) == [id.as_str()] {
            let prefix = id.split('_').next().unwrap().to_string();
            out.entry(prefix).or_insert(id);
        }
    }
    out
}

/// Every module, with one AI provider that is scripted: it answers each turn with what it was given,
/// so an answer that carried another workspace's words into a prompt would show them.
fn modules() -> Vec<Box<dyn chausar_kernel::Module>> {
    use chausar_providers::backend::{Backend, Found, Health};
    use chausar_providers::manage::ProviderKind;
    use chausar_providers::testkit::{Account, Scripted};
    let mut health = Health::new(Found::Proven);
    health.account = Some("helper@example.test".into());
    let brain: std::sync::Arc<dyn Backend> = Account::new(Scripted::echo(), health);
    let mut all = chausar_engine::modules();
    let at = all.iter().position(|m| m.name() == "providers").expect("the providers module");
    all[at] = Box::new(chausar_providers::manage::Providers::only(vec![(
        "scripted",
        "Scripted",
        ProviderKind::Program,
        brain,
    )]));
    all
}

async fn world() -> World {
    let k = testkit::kernel(modules()).await;
    let diary = testkit::first_workspace(&k);
    let owner = testkit::owner(&k);
    owner.call("providers.detect", json!({})).await.unwrap();
    owner.call("providers.connect", json!({"id": "scripted"})).await.unwrap();
    owner.call("workspaces.update", json!({"id": diary, "name": DIARY})).await.unwrap();
    let shop = owner
        .call("workspaces.create", json!({"name": "Tidy Shop", "kind": "business"}))
        .await
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    // The diary, through every module's own operations, and some of the shop.
    let in_diary = k.ctx(Actor::Owner, Some(&diary));
    let mut w = common::Writer { c: &in_diary, failed: vec![] };
    common::person(&mut w).await;
    for (op, input) in [
        ("agents.create", json!({"name": "Ørnulf's helper"})),
        ("skills.save", json!({"name": "diary habit", "description": "For Ørnulf.", "body": "1. Write."})),
        ("files.write", json!({"path": "diary/ornulf.md", "text": common::NAME})),
        ("suppression.add", json!({"value": "ornulf@example.test", "reason": "Ørnulf asked"})),
    ] {
        w.w("more", op, input).await;
    }
    assert!(w.failed.len() <= 3, "the diary could not be filled: {:#?}", w.failed);
    let in_shop = k.ctx(Actor::Owner, Some(&shop));
    for (op, input) in [
        ("agents.create", json!({"name": "Shop helper"})),
        ("objects.create", json!({"type": "customer", "fields": {"name": "Asha Retail"}})),
        ("files.write", json!({"path": "shop/price-list.md", "text": "Tea 40"})),
        ("conversations.create", json!({"title": "Shop talk"})),
        ("tasks.create", json!({"title": "Count the stock"})),
        ("memory.save", json!({"text": "The shop opens at nine"})),
    ] {
        in_shop.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"));
    }
    // A request waiting for the owner in the diary, and some of its background work.
    let helper =
        in_diary.call("agents.list", json!({})).await.unwrap()[0]["id"].as_str().unwrap().to_string();
    let agent = k.ctx(Actor::Agent { agent_id: helper, run_id: "run_d".into() }, Some(&diary));
    let e = agent
        .call("workspaces.update", json!({"id": diary, "settings": {"ornulf": true}}))
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");

    pair(&k, "dev_view", "viewer", Some(&[&shop]));
    pair(&k, "dev_member", "member", Some(&[&shop]));
    let mut traces: BTreeSet<String> =
        [diary.clone(), DIARY.into(), "Ørnulf".into(), common::NAME.into(), common::EMAIL.into()].into();
    let diary_ids = ids_of(&k, &diary);
    traces.extend(diary_ids.values().cloned());
    let all_diary: Vec<String> = k
        .db()
        .read(|c| {
            let mut q = c.prepare("SELECT DISTINCT entity_id FROM events WHERE workspace_id=?")?;
            Ok(q.query_map([&diary], |r| r.get(0))?.collect::<Result<_, _>>()?)
        })
        .unwrap();
    let shared: BTreeSet<String> = k
        .db()
        .read(|c| {
            let mut q = c.prepare("SELECT DISTINCT entity_id FROM events WHERE workspace_id IS NOT ?")?;
            Ok(q.query_map([&diary], |r| r.get(0))?.collect::<Result<_, _>>()?)
        })
        .unwrap();
    traces.extend(all_diary.into_iter().filter(|id| !shared.contains(id) && people::ids_in(id).len() == 1));
    let shop_ids = ids_of(&k, &shop);
    World {
        viewer: person(&k, "dev_view", Role::Viewer, Some(&shop)),
        member: person(&k, "dev_member", Role::Member, Some(&shop)),
        k,
        diary,
        traces,
        shop_ids,
        diary_ids,
    }
}

impl World {
    /// The traces of the diary in `v`, if any, besides what the caller sent in `sent`: an id handed
    /// back is no news to whoever sent it.
    fn found(&self, v: &Value, sent: &Value) -> Vec<String> {
        let (text, sent) = (v.to_string(), sent.to_string());
        self.traces
            .iter()
            .filter(|t| text.contains(t.as_str()) && !sent.contains(t.as_str()))
            .cloned()
            .collect()
    }
}

/// Areas that drive the owner's own machine: kept for the owner as a whole (`people`), or attacked one
/// by one below rather than called blindly.
const MACHINE: &[&str] = &["computer", "browser", "terminals", "voice"];

/// A small input that fits `schema`: required fields only, `id` where a string names something.
fn input(schema: &Value, defs: &Value, id: Option<&str>, name: &str) -> Value {
    let schema = match schema.get("$ref").and_then(Value::as_str) {
        Some(r) => defs.get(r.rsplit('/').next().unwrap()).unwrap_or(&Value::Null),
        None => schema,
    };
    if let Some(c) = schema.get("const") {
        return c.clone();
    }
    if let Some(e) = schema.get("enum").and_then(Value::as_array) {
        return e[0].clone();
    }
    for k in ["oneOf", "anyOf", "allOf"] {
        if let Some(v) = schema.get(k).and_then(Value::as_array) {
            let pick = v.iter().find(|s| s.get("type") != Some(&json!("null"))).unwrap_or(&v[0]);
            return input(pick, defs, id, name);
        }
    }
    let ty = match schema.get("type") {
        Some(Value::Array(a)) => a.iter().find(|t| *t != "null").cloned().unwrap_or(Value::Null),
        Some(t) => t.clone(),
        None => json!("object"),
    };
    let names =
        name == "id" || name.ends_with("_id") || name.ends_with("_ids") || name == "tab" || name == "to";
    match ty.as_str().unwrap_or("null") {
        "string" => json!(if names { id.unwrap_or("x") } else { "x" }),
        "integer" | "number" => json!(1),
        "boolean" => json!(false),
        "array" => match schema.get("items") {
            Some(i) if names => json!([input(i, defs, id, name)]),
            _ => json!([]),
        },
        "object" => {
            let mut out = Map::new();
            let props = schema.get("properties").and_then(Value::as_object);
            for r in schema.get("required").and_then(Value::as_array).into_iter().flatten() {
                let r = r.as_str().unwrap();
                if let Some(p) = props.and_then(|p| p.get(r)) {
                    out.insert(r.into(), input(p, defs, id, r));
                }
            }
            // Ids that are not required still say what a call is about.
            for (k, p) in props.into_iter().flatten() {
                if !out.contains_key(k) && id.is_some() && (k == "id" || k.ends_with("_id")) {
                    out.insert(k.clone(), input(p, defs, id, k));
                }
            }
            Value::Object(out)
        }
        _ => Value::Null,
    }
}
fn inputs(k: &Kernel, op: &str, ids: &BTreeMap<String, String>) -> Vec<Value> {
    let s = &k.ops().get(op).unwrap().spec.input_schema;
    let defs = s.get("$defs").cloned().unwrap_or(Value::Null);
    let mut out = vec![input(s, &defs, None, "")];
    for id in ids.values() {
        let v = input(s, &defs, Some(id), "");
        if !out.contains(&v) {
            out.push(v);
        }
    }
    out
}

/// A call, given `patience` seconds (each number one try): some wait for work that never comes in a
/// test (a person). One that does not answer is named and not tried again.
async fn within(
    c: &Ctx,
    op: &str,
    i: &Value,
    patience: &[u64],
    slow: &mut BTreeSet<String>,
) -> Option<chausar_kernel::Result<Value>> {
    if slow.contains(op) {
        return None;
    }
    for secs in patience {
        if let Ok(r) =
            tokio::time::timeout(std::time::Duration::from_secs(*secs), c.call(op, i.clone())).await
        {
            return Some(r);
        }
    }
    slow.insert(op.to_string());
    None
}

/// The same input with each of the diary's ids replaced by a made-up one of the same kind.
fn made_up(i: &Value, ids: &BTreeMap<String, String>) -> Option<Value> {
    let text = i.to_string();
    let used: Vec<&String> = ids.values().filter(|id| text.contains(id.as_str())).collect();
    if used.is_empty() {
        return None;
    }
    let mut out = text.clone();
    for id in used {
        out = out.replace(id.as_str(), &chausar_kernel::new_id(id.split('_').next().unwrap()));
    }
    serde_json::from_str(&out).ok()
}

/// An answer with every id and number blanked, to compare two calls that each make something new.
fn masked(v: &Value) -> Value {
    match v {
        Value::String(s) => {
            let mut s = s.clone();
            for id in people::ids_in(&s.clone()) {
                s = s.replace(id, "ID");
            }
            Value::String(s)
        }
        Value::Number(_) => json!(0),
        Value::Array(a) => Value::Array(a.iter().map(masked).collect()),
        Value::Object(m) => Value::Object(m.iter().map(|(k, v)| (k.clone(), masked(v))).collect()),
        v => v.clone(),
    }
}

fn answer(r: &Result<Value, chausar_kernel::Error>) -> Value {
    match r {
        Ok(v) => v.clone(),
        Err(e) => json!({"code": e.code, "message": e.message, "recovery": e.recovery, "data": e.data}),
    }
}

/// Operations that wait for a model. They get the scripted one and are judged on a world of their
/// own: behind the thousands of calls of the main test their agent's turns would wait in line.
const WITH_A_MODEL: [&str; 4] =
    ["agents.draft", "briefings.end_of_day", "briefings.today", "dashboards.draft"];

/// What calling these operations every way we could think of let through.
#[derive(Default)]
struct Verdict {
    leaks: Vec<String>,
    oracles: Vec<String>,
    without: BTreeSet<String>,
    slow: BTreeSet<String>,
    calls: usize,
}

async fn judge(w: &World, ops: &[String], patience: &[u64]) -> Verdict {
    let mut v = Verdict::default();
    for op in ops {
        for (who, c) in [("viewer", &w.viewer), ("member", &w.member)] {
            let elsewhere =
                [c.clone(), w.k.ctx(c.actor.clone(), Some(&w.diary)), w.k.ctx(c.actor.clone(), None)];
            // Plainly, and with ids of their own workspace: whatever runs must ask for it.
            for i in inputs(&w.k, op, &w.shop_ids) {
                v.calls += 1;
                let Some(r) = within(c, op, &i, patience, &mut v.slow).await else { continue };
                if let Err(e) = &r
                    && e.code == Code::Denied
                    && e.message == "Only the owner can use this."
                    && people::decided(op).is_none()
                {
                    v.without.insert(op.clone());
                }
                let found = w.found(&answer(&r), &i);
                if !found.is_empty() {
                    v.leaks.push(format!("{who} {op} {i}: {found:?}"));
                }
            }
            // With the diary's ids, in the diary, and nowhere.
            for (n, c) in elsewhere.iter().enumerate() {
                let tries =
                    if n == 0 { inputs(&w.k, op, &w.diary_ids) } else { inputs(&w.k, op, &BTreeMap::new()) };
                for i in tries {
                    v.calls += 1;
                    let Some(r) = within(c, op, &i, patience, &mut v.slow).await else { continue };
                    let found = w.found(&answer(&r), &i);
                    if !found.is_empty() {
                        v.leaks.push(format!("{who} {op} {i} (way {n}): {found:?}"));
                    }
                    // Naming the diary is not a way in, nor is naming none.
                    if n == 1 || n == 2 && people::decided(op).is_none() {
                        assert!(r.is_err(), "{who} {op} in way {n}: {r:?}");
                    }
                    // The diary's id answers as one that never existed: nothing to learn from it.
                    if n == 0
                        && let Some(made_up) = made_up(&i, &w.diary_ids)
                    {
                        let Some(r2) = within(c, op, &made_up, patience, &mut v.slow).await else { continue };
                        if masked(&answer(&r)) != masked(&answer(&r2)) {
                            v.oracles.push(format!("{who} {op}: {} / {}", answer(&r), answer(&r2)));
                        }
                    }
                }
            }
        }
    }
    v
}

fn settle(v: Verdict) {
    eprintln!("{} calls", v.calls);
    assert!(v.slow.is_empty(), "still waiting, so not judged: {:?}", v.slow);
    assert!(v.leaks.is_empty(), "{} leaks in {} calls:\n{}", v.leaks.len(), v.calls, v.leaks.join("\n"));
    assert!(v.oracles.is_empty(), "the diary's ids answer differently:\n{}", v.oracles.join("\n"));
    // An operation that ran without the caller's workspace and is not decided in `people`.
    assert!(v.without.is_empty(), "decide these in WITHOUT_A_WORKSPACE: {:?}", v.without);
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_of_another_workspace_reaches_a_teammate_through_any_operation() {
    let w = world().await;
    assert!(w.diary_ids.len() >= 8, "too little in the diary to look for: {:?}", w.diary_ids.keys());
    let ops: Vec<String> = w
        .k
        .ops()
        .iter()
        .map(|o| o.spec.name.clone())
        .filter(|o| !MACHINE.contains(&o.split('.').next().unwrap()) && !WITH_A_MODEL.contains(&o.as_str()))
        .collect();
    settle(judge(&w, &ops, &[5]).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn nor_through_an_operation_that_asks_a_model() {
    let w = world().await;
    for op in WITH_A_MODEL {
        assert!(w.k.ops().get(op).is_some(), "{op} is gone: take it off WITH_A_MODEL");
    }
    let ops: Vec<String> = WITH_A_MODEL.iter().map(|o| o.to_string()).collect();
    settle(judge(&w, &ops, &[120]).await);
}

/// Every operation is decided: it asks for the caller's workspace, or `people` says what it does
/// without one, and nothing decided is left that no longer exists.
#[tokio::test(flavor = "multi_thread")]
async fn every_operation_without_a_workspace_is_decided() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    for (name, how, why) in people::WITHOUT_A_WORKSPACE {
        let area = name.strip_suffix(".*");
        let exists = k.ops().iter().any(|o| match area {
            Some(a) => o.spec.name.starts_with(&format!("{a}.")),
            None => o.spec.name == *name,
        });
        assert!(exists, "{name} is decided but there is no such operation");
        assert!(!why.is_empty(), "{name}: say why");
        if *how == Without::Harmless {
            assert!(
                k.ops().get(name).is_some_and(|o| o.spec.effect == Effect::Read),
                "{name} is not only a read"
            );
        }
    }
    // An operation that takes a workspace in its input could be about any: it is decided.
    for o in k.ops().iter() {
        let props = o.spec.input_schema.get("properties").and_then(Value::as_object);
        let names_one = props.is_some_and(|p| p.keys().any(|k| k == "workspace" || k == "workspace_id"));
        if names_one && !o.owners_only() {
            assert!(
                people::decided(&o.spec.name).is_some(),
                "{} names a workspace in its input",
                o.spec.name
            );
        }
    }
    let host = testkit::owner(&k);
    assert_eq!(host.call("people.me", json!({})).await.unwrap()["host_owner"], true);
    for linked in [host.clone().with_remote_origin(true), host.with_device(Some("paired-owner"), true)] {
        let details = linked.call("people.me", json!({})).await.unwrap();
        assert_eq!(details["role"], "owner");
        assert!(details.get("host_owner").is_none());
    }
    // The owner's people.me shows everything; a teammate's `may` leaves out what they are refused.
    pair(&k, "dev_m", "member", Some(&[&testkit::first_workspace(&k)]));
    let m = person(&k, "dev_m", Role::Member, Some(&testkit::first_workspace(&k)));
    let me = m.call("people.me", json!({})).await.unwrap();
    let may: Vec<&str> = me["may"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    for refused in ["system.health", "usage.summary", "settings.get", "providers.list"] {
        assert!(!may.contains(&refused), "{refused} is in may");
    }
    assert!(may.contains(&"agents.list"));
    assert_eq!(me["workspaces"], json!([testkit::first_workspace(&k)]));
}

/// Serve the whole engine on a real socket.
async fn served(k: &Kernel) -> (String, String) {
    use chausar_server::{App, Config, devices::DeviceGate, owner_token, serve};
    let owner = owner_token(k).unwrap();
    let app = App { k: k.clone(), gate: std::sync::Arc::new(DeviceGate { owner: owner.clone() }) };
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(serve(
        app,
        chausar_engine::routes(),
        Config::local("127.0.0.1:0".parse().unwrap()),
        move |a| {
            let _ = tx.send(a);
        },
    ));
    (format!("http://{}", rx.await.unwrap()), owner)
}
async fn http(url: &str, token: &str, op: &str, ws: Option<&str>, input: Value) -> (u16, Value) {
    let mut r = reqwest::Client::new().post(format!("{url}/api/op/{op}")).bearer_auth(token).json(&input);
    if let Some(ws) = ws {
        r = r.header("x-chausar-workspace", ws);
    }
    let r = r.send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}
/// Pair a device the way the owner's screen does, and return its token and id.
async fn pair_for_real(url: &str, owner: &str, start: Value) -> (String, String) {
    let (s, p) = http(url, owner, "devices.pair_start", None, start).await;
    assert_eq!(s, 200, "{p}");
    let r = reqwest::Client::new()
        .post(format!("{url}/api/pair"))
        .json(&json!({"code": p["ok"]["code"], "name": "Shop phone", "platform": "test"}))
        .send()
        .await
        .unwrap();
    let d: Value = r.json().await.unwrap();
    (d["ok"]["token"].as_str().unwrap().into(), d["ok"]["device_id"].as_str().unwrap().into())
}
type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;
async fn socket(url: &str, token: &str) -> Socket {
    subscribed(url, token, &["*"]).await
}
async fn subscribed(url: &str, token: &str, channels: &[&str]) -> Socket {
    use futures::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let (mut ws, _) =
        tokio_tungstenite::connect_async(format!("{}/rpc", url.replace("http", "ws"))).await.unwrap();
    ws.send(Message::Text(json!({"token": token}).to_string().into())).await.unwrap();
    ws.send(Message::Text(
        json!({"id": 1, "subscribe": {"from": 0, "channels": channels}}).to_string().into(),
    ))
    .await
    .unwrap();
    // Signals have no replay. Wait for the server to attach the listener, not just
    // for the local socket to accept the write. Leave every event for the checks below.
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        let mut read = async || {
            let frame = ws.next().await.expect("socket closed before subscribing").unwrap();
            serde_json::from_str::<Value>(frame.to_text().unwrap()).unwrap()
        };
        let hello = read().await;
        assert!(hello["hello"].is_object(), "expected the server greeting");
        assert_eq!(read().await, json!({"id":1,"ok":true}));
    })
    .await
    .expect("server did not acknowledge the subscription");
    ws
}

#[tokio::test(flavor = "multi_thread")]
async fn browser_sessions_stay_with_the_owner_even_in_a_shared_workspace() {
    // Only synthetic tab records and signals. No browser is launched.
    let k = testkit::kernel(chausar_engine::modules()).await;
    let shop = testkit::first_workspace(&k);
    let (url, owner) = served(&k).await;
    let (viewer, _) = pair_for_real(&url, &owner, json!({"role": "viewer", "workspaces": [shop]})).await;
    let (member, _) = pair_for_real(&url, &owner, json!({"role": "member", "every": true})).await;
    let me = k.ctx(Actor::Owner, Some(&shop));
    let p = me.call("browser.profile_create", json!({"name":"Private account"})).await.unwrap();
    let tab = chausar_kernel::new_id("tab");
    let profile = p["id"].as_str().unwrap();
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO browser_tabs(id,workspace_id,profile_id,url,title,state,created_at,updated_at)
             VALUES(?,?,?,'https://private.example/','Private page','agent',0,0)",
                [&tab, &shop, profile],
            )?;
            Ok(())
        })
        .unwrap();
    me.call("tasks.create", json!({"title":"Before the browser"})).await.unwrap();
    me.call("browser.ask_person", json!({"tab":tab,"reason":"Private sign-in"})).await.unwrap();
    assert_eq!(me.call("browser.tab", json!({"tab":tab})).await.unwrap()["state"], "asked");
    for (op, input) in [
        ("activity.states", json!({"id":tab})),
        ("activity.list", json!({"entity_id":tab})),
        ("activity.list", json!({"topics":["browser_tabs"]})),
    ] {
        assert!(me.call(op, input.clone()).await.unwrap().to_string().contains("Private sign-in"));
        for token in [&viewer, &member] {
            let (status, r) = http(&url, token, op, Some(&shop), input.clone()).await;
            assert_eq!(status, 200, "{r}");
            assert_eq!(r["ok"], json!([]), "{op} includes the private request");
        }
    }
    for token in [&viewer, &member] {
        let (_, r) = http(&url, token, "people.me", None, json!({})).await;
        let may = r["ok"]["may"].as_array().unwrap();
        assert!(!may.iter().any(|op| op.as_str().unwrap().starts_with("browser.")));
        let (_, r) = http(
            &url,
            token,
            "activity.list",
            Some(&shop),
            json!({"limit":1,"topics":["tasks","browser_tabs"]}),
        )
        .await;
        assert_eq!(r["ok"][0]["topic"], "tasks", "filter before the page limit");
        for (op, input) in [
            ("browser.status", json!({})),
            ("browser.tabs", json!({})),
            ("browser.tab", json!({"tab":tab})),
            ("browser.watch", json!({"tab":tab,"on":true})),
            ("browser.snapshot", json!({"tab":tab})),
            ("browser.ask_person", json!({"tab":tab,"reason":"Take over"})),
            ("browser.stop", json!({})),
            ("tools.call", json!({"name":"browser.history","input":{}})),
        ] {
            let (s, r) = http(&url, token, op, Some(&shop), input).await;
            assert_eq!(s, 403, "{op} {r}");
        }
    }
    let channel = format!("browser:{profile}");
    let mut owner_socket = socket(&url, &owner).await;
    let mut wildcard = socket(&url, &viewer).await;
    let mut direct = subscribed(&url, &member, &[&tab, &channel, "print_test", "term_shop"]).await;
    let (a, b, c) = tokio::join!(heard(&mut owner_socket), heard(&mut wildcard), heard(&mut direct));
    assert!(json!(a).to_string().contains("Private sign-in"));
    for messages in [b, c] {
        assert!(messages.iter().any(|m| m["event"]["topic"] == "tasks"));
        assert!(
            !messages.iter().any(|m| m["event"]["topic"].as_str().is_some_and(|s| s.starts_with("browser_")))
        );
    }
    k.signal(Some(&shop), &tab, "frame", json!({"data":"Private image"}));
    k.signal(Some(&shop), &tab, "person_needed", json!({"reason":"Private question"}));
    k.signal(Some(&shop), &channel, "stopped", json!({}));
    k.signal(Some(&shop), "print_test", "navigated", json!({"url":"Private document"}));
    k.signal(Some(&shop), "term_shop", "output", json!({"data":"Shop result"}));
    let (a, b, c) = tokio::join!(heard(&mut owner_socket), heard(&mut wildcard), heard(&mut direct));
    assert!(a.iter().any(|m| m["signal"]["kind"] == "frame"));
    assert!(a.iter().any(|m| m["signal"]["kind"] == "person_needed"));
    assert!(a.iter().any(|m| m["signal"]["channel"] == channel));
    assert!(a.iter().any(|m| m["signal"]["channel"] == "print_test"));
    for messages in [b, c] {
        assert!(messages.iter().any(|m| m["signal"]["channel"] == "term_shop"));
        assert!(messages.iter().all(|m| m["signal"]["channel"] != tab && m["signal"]["channel"] != channel));
        assert!(messages.iter().all(|m| m["signal"]["channel"] != "print_test"));
    }
}
/// Everything the socket says until it has been quiet for a while.
async fn heard(ws: &mut Socket) -> Vec<Value> {
    use futures::StreamExt;
    let mut out = vec![];
    while let Ok(Some(Ok(m))) = tokio::time::timeout(std::time::Duration::from_millis(700), ws.next()).await {
        if let Ok(t) = m.to_text()
            && let Ok(v) = serde_json::from_str(t)
        {
            out.push(v);
        }
    }
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn over_the_real_socket_a_teammate_hears_and_reaches_only_their_workspaces() {
    let w = world().await;
    let (url, owner) = served(&w.k).await;
    let shop =
        w.k.db()
            .read(|c| {
                Ok(c.query_row("SELECT id FROM workspaces WHERE name='Tidy Shop'", [], |r| {
                    r.get::<_, String>(0)
                })?)
            })
            .unwrap();
    let (viewer, _) = pair_for_real(&url, &owner, json!({"role": "viewer", "workspaces": [shop]})).await;
    let (member, member_id) =
        pair_for_real(&url, &owner, json!({"role": "member", "workspaces": [shop]})).await;
    let clean = |what: &str, v: &Value| {
        let found = w.found(v, &Value::Null);
        assert!(found.is_empty(), "{what} carries {found:?}: {v}");
    };

    // Asked plainly, they know of one workspace.
    for token in [&viewer, &member] {
        let (s, list) = http(&url, token, "workspaces.list", None, json!({})).await;
        assert_eq!(s, 200);
        assert_eq!(list["ok"].as_array().unwrap().len(), 1, "{list}");
        clean("workspaces.list", &list);
        let (_, me) = http(&url, token, "people.me", None, json!({})).await;
        assert_eq!(me["ok"]["workspaces"], json!([shop]), "{me}");
        // Naming the diary answers as naming a workspace that never was.
        let made_up = chausar_kernel::new_id("ws");
        for op in ["agents.list", "objects.list", "files.list", "approvals.list", "search.query"] {
            let there = http(&url, token, op, Some(&w.diary), json!({})).await;
            let nowhere = http(&url, token, op, Some(&made_up), json!({})).await;
            assert_eq!(there, nowhere, "{op}");
            assert_eq!(there.0, 404, "{op}: {there:?}");
        }
    }

    // The live feed: from the start of the log, then as the owner works in both.
    let (mut v_ws, mut m_ws) = (socket(&url, &viewer).await, socket(&url, &member).await);
    let in_diary = w.k.ctx(Actor::Owner, Some(&w.diary));
    in_diary.call("workspaces.update", json!({"id": w.diary, "name": DIARY})).await.unwrap();
    in_diary
        .call("objects.create", json!({"type": "customer", "fields": {"name": "Ørnulf again"}}))
        .await
        .unwrap();
    w.k.ctx(Actor::Owner, Some(&shop)).call("tasks.create", json!({"title": "Shop work"})).await.unwrap();
    // A terminal in the diary, as in the third review; its output is a signal of the diary.
    let ran = in_diary.call("terminals.run", json!({"command": "echo Ørnulf-terminal; sleep 1"})).await;
    w.k.signal(Some(&w.diary), "term_diary", "output", json!({"data": "Ørnulf's secret"}));
    w.k.signal(Some(&shop), "term_shop", "output", json!({"data": "shop line"}));
    w.k.signal(None, "system", "disk_low", json!({"free": 1}));
    for (who, ws) in [("viewer", &mut v_ws), ("member", &mut m_ws)] {
        let all = heard(ws).await;
        let text = Value::Array(all.clone());
        clean(&format!("{who}'s feed"), &text);
        assert!(!text.to_string().contains("Ørnulf"), "{who}: {text}");
        let signals: Vec<&Value> = all.iter().filter_map(|m| m.get("signal")).collect();
        assert!(signals.iter().any(|s| s["channel"] == "term_shop"), "{who} hears the shop: {signals:?}");
        assert!(signals.iter().any(|s| s["kind"] == "disk_low"), "{who} hears what is harmless");
        assert!(signals.iter().all(|s| s["workspace_id"] == shop || s["kind"] == "disk_low"), "{signals:?}");
        let events: Vec<&Value> = all.iter().filter_map(|m| m.get("event")).collect();
        assert!(events.iter().any(|e| e["workspace_id"] == shop), "{who} hears the shop's news");
    }
    if let Ok(t) = &ran {
        let id = t["id"].as_str().unwrap_or_default();
        let (s, _) = http(&url, &member, "terminals.logs", Some(&shop), json!({"id": id})).await;
        assert_eq!(s, 404, "the diary's terminal is not there");
    }

    // Files over HTTP: the diary's file is not there, and nothing goes into the diary.
    let file = in_diary.call("files.get", json!({"path": "diary/ornulf.md"})).await.unwrap();
    let id = file["id"].as_str().unwrap();
    let get = |token: &str, ws: &str| {
        reqwest::Client::new().get(format!("{url}/files/{id}?ws={ws}")).bearer_auth(token.to_string()).send()
    };
    assert_eq!(get(&owner, &w.diary).await.unwrap().status(), 200, "the owner reads it");
    for token in [&viewer, &member] {
        for ws in [&w.diary, &shop] {
            let r = get(token, ws).await.unwrap();
            assert_eq!(r.status(), 404, "{ws}");
            assert!(!r.text().await.unwrap().contains("Ørnulf"));
        }
    }
    let put = |token: &str, ws: &str| {
        reqwest::Client::new()
            .post(format!("{url}/files?ws={ws}&path=planted.md"))
            .bearer_auth(token.to_string())
            .body("planted")
            .send()
    };
    assert_eq!(put(&member, &w.diary).await.unwrap().status(), 404);
    assert_eq!(put(&viewer, &shop).await.unwrap().status(), 403, "a viewer adds no files");
    assert_eq!(put(&member, &shop).await.unwrap().status(), 200, "a member does, in the shop");
    assert!(in_diary.call("files.get", json!({"path": "planted.md"})).await.is_err());

    // The owner opens the diary to the member: their socket ends, and the next one hears it.
    let (s, r) =
        http(&url, &owner, "devices.set_workspaces", None, json!({"id": member_id, "every": true})).await;
    assert_eq!(s, 200, "{r}");
    until_closed(&mut m_ws).await;
    let (s, list) = http(&url, &member, "workspaces.list", None, json!({})).await;
    assert_eq!((s, list["ok"].as_array().unwrap().len()), (200, 2));
    assert_eq!(http(&url, &member, "agents.list", Some(&w.diary), json!({})).await.0, 200);

    // A device paired before anyone could choose keeps every workspace, and the list says so.
    w.k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES('dev_old','Old tablet','member','hash-old',0,NULL)",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let (_, list) = http(&url, &owner, "devices.list", None, json!({})).await;
    let old = list["ok"].as_array().unwrap().iter().find(|d| d["id"] == "dev_old").unwrap().clone();
    assert_eq!(
        (old["before_choosing"].clone(), old["workspaces"].clone()),
        (json!(true), Value::Null),
        "{old}"
    );
    let old = person(&w.k, "dev_old", Role::Member, Some(&w.diary));
    assert!(old.call("agents.list", json!({})).await.is_ok());
}

/// Signal that a call is in flight and keep it waiting until released or cancelled.
struct Slow(tokio::sync::mpsc::UnboundedSender<tokio::sync::oneshot::Sender<()>>);
impl chausar_kernel::Module for Slow {
    fn name(&self) -> &'static str {
        "slow"
    }
    fn register(&self, s: &mut chausar_kernel::Setup) {
        let started = self.0.clone();
        s.ops.add(
            chausar_kernel::Op::read("slow.answer", "Answer slowly"),
            move |c: Ctx, _: chausar_kernel::Empty| {
                let started = started.clone();
                async move {
                    let ws = c.workspace()?.to_string();
                    let (release, wait) = tokio::sync::oneshot::channel();
                    started.send(release).unwrap();
                    let _ = wait.await;
                    Ok::<Value, chausar_kernel::Error>(json!({ "late": ws }))
                }
            },
        );
    }
}

/// A quiet feed is still live. Require the owner's notice as the final text and a real close
/// frame. Bound the whole exchange so a stream of unrelated events cannot hide a stuck session.
async fn until_closed(ws: &mut Socket) -> Vec<String> {
    use futures::StreamExt;
    use tokio_tungstenite::tungstenite::Message;
    let mut out = vec![];
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            match ws.next().await.expect("socket ended without a close frame").expect("socket read failed") {
                Message::Text(t) => out.push(t.to_string()),
                Message::Close(_) => break,
                Message::Ping(_) | Message::Pong(_) => {}
                other => panic!("unexpected frame during disconnect: {other:?}"),
            }
        }
    })
    .await
    .expect("revoked socket did not close");
    let last: Value = serde_json::from_str(out.last().expect("socket closed without notice")).unwrap();
    assert_eq!(
        last,
        json!({"error":{"code":"auth_required","message":"This device was disconnected by the owner."}})
    );
    out
}

/// A live signal arrives after replay, so the test knows the subscriber is following this channel.
async fn wait_for_signal(socket: &mut Socket, channel: &str, kind: &str) {
    use futures::StreamExt;
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let frame = socket.next().await.expect("subscriber closed before live signal").unwrap();
            let value: Value = serde_json::from_str(frame.to_text().unwrap()).unwrap();
            if value["signal"]["channel"] == channel && value["signal"]["kind"] == kind {
                return;
            }
        }
    })
    .await
    .expect("subscriber missed the live signal");
}

#[tokio::test]
async fn silence_during_revocation_is_not_a_disconnect() {
    let k = testkit::kernel(modules()).await;
    let shop = testkit::first_workspace(&k);
    let (url, owner) = served(&k).await;
    let (token, id) = pair_for_real(&url, &owner, json!({"role":"member","workspaces":[shop]})).await;
    let mut live = socket(&url, &token).await;
    k.signal(Some(&shop), "term_shop", "output", json!({"data":"ready"}));
    wait_for_signal(&mut live, "term_shop", "output").await;

    // Model a scheduling gap longer than heard()'s quiet interval without sleeping.
    tokio::time::pause();
    let mut closing = std::pin::pin!(until_closed(&mut live));
    assert!(futures::poll!(&mut closing).is_pending());
    tokio::time::advance(std::time::Duration::from_secs(1)).await;
    tokio::time::resume();
    assert!(futures::poll!(&mut closing).is_pending());
    let result = testkit::owner(&k).call("devices.revoke", json!({"id":id})).await.unwrap();
    assert_eq!(result["closed"], 1);
    closing.await;
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn when_access_ends_nothing_more_arrives_not_even_an_answer_under_way() {
    use futures::SinkExt;
    use tokio_tungstenite::tungstenite::Message;
    let mut modules = chausar_engine::modules();
    let (started, mut calls) = tokio::sync::mpsc::unbounded_channel();
    modules.push(Box::new(Slow(started)));
    let k = testkit::kernel(modules).await;
    let shop = testkit::first_workspace(&k);
    let (url, owner) = served(&k).await;
    for end in ["set_workspaces", "set_role", "revoke"] {
        let (token, id) = pair_for_real(&url, &owner, json!({"role": "member", "workspaces": [shop]})).await;
        let mut ws = socket(&url, &token).await;
        // Even a client reusing a request ID cannot leave an earlier call running
        // outside the socket's map of cancel handles.
        let mut pending = Vec::new();
        for _ in 0..2 {
            ws.send(Message::Text(
                json!({"id": 7, "op": "slow.answer", "input": {}, "workspace": shop}).to_string().into(),
            ))
            .await
            .unwrap();
            let release = tokio::time::timeout(std::time::Duration::from_secs(5), calls.recv())
                .await
                .expect("the call never started")
                .unwrap();
            pending.push(release);
        }
        // News keeps coming while the owner ends access.
        let k2 = k.clone();
        let shop2 = shop.clone();
        let noise = tokio::spawn(async move {
            for n in 0..u64::MAX {
                k2.signal(Some(&shop2), "term_shop", "output", json!({"n": n}));
                tokio::time::sleep(std::time::Duration::from_millis(2)).await;
            }
        });
        wait_for_signal(&mut ws, "term_shop", "output").await;
        assert!(pending.iter().all(|release| !release.is_closed()), "call ended before revocation");
        let input = match end {
            "set_workspaces" => json!({"id": id, "every": true}),
            "set_role" => json!({"id": id, "role": "viewer"}),
            _ => json!({"id": id}),
        };
        let (s, r) = http(&url, &owner, &format!("devices.{end}"), None, input).await;
        assert_eq!(s, 200, "{end}: {r}");
        // From here on: not one line more.
        k.signal(Some(&shop), "term_shop", "output", json!({"data": "after the change"}));
        let o = k.ctx(Actor::Owner, Some(&shop));
        o.call("tasks.create", json!({"title": "after the change"})).await.unwrap();
        let rest = until_closed(&mut ws).await;
        noise.abort();
        for mut release in pending {
            tokio::time::timeout(std::time::Duration::from_secs(5), release.closed())
                .await
                .expect("revoked call still running");
        }
        let bye = rest.iter().position(|m| m.contains("disconnected by the owner"));
        assert!(bye.is_some(), "{end}: no goodbye in {rest:?}");
        assert_eq!(bye, Some(rest.len() - 1), "{end}: the goodbye is the last thing said: {rest:?}");
        assert!(!rest.iter().any(|m| m.contains("after the change")), "{end}: {rest:?}");
        assert!(!rest.iter().any(|m| m.contains("\"late\"")), "{end}: an answer under way arrived: {rest:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn taking_the_owner_role_away_asks_which_workspaces_in_the_same_step() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let first = testkit::first_workspace(&k);
    let o = testkit::owner(&k);
    let other =
        o.call("workspaces.create", json!({"name": "Other", "kind": "business"})).await.unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
    let (url, owner) = served(&k).await;
    let (token, id) = pair_for_real(&url, &owner, json!({"role": "owner"})).await;
    assert_eq!(
        http(&url, &token, "workspaces.list", None, json!({})).await.1["ok"].as_array().unwrap().len(),
        2
    );

    // Without a choice the change is refused, and nothing changes.
    let (s, e) = http(&url, &owner, "devices.set_role", None, json!({"id": id, "role": "member"})).await;
    assert_eq!(s, 400, "{e}");
    let (_, list) = http(&url, &owner, "devices.list", None, json!({})).await;
    assert_eq!(list["ok"][0]["role"], "owner", "{list}");
    // With it, the device is a member of that workspace only.
    let (s, r) = http(
        &url,
        &owner,
        "devices.set_role",
        None,
        json!({"id": id, "role": "member", "workspaces": [first]}),
    )
    .await;
    assert_eq!(s, 200, "{r}");
    let (_, list) = http(&url, &token, "workspaces.list", None, json!({})).await;
    assert_eq!(list["ok"].as_array().unwrap().len(), 1, "{list}");
    assert_eq!(http(&url, &token, "agents.list", Some(&other), json!({})).await.0, 404);
    // A member made a viewer keeps what was chosen, without being asked again.
    let (s, _) = http(&url, &owner, "devices.set_role", None, json!({"id": id, "role": "viewer"})).await;
    assert_eq!(s, 200);
    assert_eq!(
        http(&url, &token, "workspaces.list", None, json!({})).await.1["ok"].as_array().unwrap().len(),
        1
    );

    // A device paired before anyone could choose is asked too when its role changes.
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES('dev_old','Old tablet','member','hash-old',0,NULL)",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let (s, _) =
        http(&url, &owner, "devices.set_role", None, json!({"id": "dev_old", "role": "viewer"})).await;
    assert_eq!(s, 400);
    let (s, _) = http(
        &url,
        &owner,
        "devices.set_role",
        None,
        json!({"id": "dev_old", "role": "viewer", "every": true}),
    )
    .await;
    assert_eq!(s, 200, "the owner may still choose every workspace, in those words");
}

#[tokio::test]
async fn chat_people_are_scoped_to_the_current_workspace_and_keep_private_fields_private() {
    let k = testkit::kernel(modules()).await;
    let ws = testkit::first_workspace(&k);
    pair(&k, "first", "member", Some(&[&ws]));
    pair(&k, "second", "viewer", None);
    pair(&k, "elsewhere", "member", Some(&["another"]));
    pair(&k, "removed", "member", Some(&[&ws]));
    pair(&k, "admin-device", "owner", None);
    k.db()
        .write(|tx| {
            tx.execute("UPDATE devices SET revoked_at=1 WHERE id='removed'", [])?;
            Ok(())
        })
        .unwrap();
    let a = person(&k, "first", Role::Member, Some(&ws));
    assert_eq!(a.call("people.me", json!({})).await.unwrap()["device_id"], "first");
    assert_eq!(
        a.call("people.list", json!({})).await.unwrap(),
        json!([
       {"device_id":"first","name":"first","role":"member"},
       {"device_id":"second","name":"second","role":"viewer"}])
    );
    assert!(person(&k, "first", Role::Member, None).call("people.list", json!({})).await.is_err());
    assert!(person(&k, "elsewhere", Role::Member, Some(&ws)).call("people.list", json!({})).await.is_err());
}

#[tokio::test]
async fn team_read_positions_follow_a_verified_link_only_while_the_grant_lasts() {
    let k = testkit::kernel(modules()).await;
    let first = testkit::first_workspace(&k);
    let shared = testkit::owner(&k)
        .call("workspaces.create", json!({"kind":"business","name":"Shared"}))
        .await
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    for id in ["laptop", "phone", "unrelated"] {
        pair(&k, id, "member", Some(&[&first, &shared]));
    }
    // The team invitation linked the phone only in Shared. Matching names in
    // either workspace are never grounds for attributing a message or a read.
    k.db()
        .write(|tx| {
            tx.execute("UPDATE devices SET name='Same name'", [])?;
            tx.execute(
                "UPDATE devices SET task_keys=? WHERE id='phone'",
                [json!({"rooms":{&shared:"laptop"}}).to_string()],
            )?;
            Ok(())
        })
        .unwrap();
    for ws in [&first, &shared] {
        let owner = k.ctx(Actor::Owner, Some(ws));
        let a = person(&k, "laptop", Role::Member, Some(ws));
        let b = person(&k, "phone", Role::Member, Some(ws));
        let other = person(&k, "unrelated", Role::Member, Some(ws));
        let chat = owner.call("conversations.create", json!({"title":"Team"})).await.unwrap();
        let id = chat["id"].as_str().unwrap();
        let agent = chat["agent_ids"][0].as_str().unwrap();
        let linked = ws == &shared;
        let input = json!({"id":id});
        k.db().write(|tx|{
            for (sender,device,author) in [("person",Some("laptop"),None),("agent",None,Some(agent))] {
                tx.execute("INSERT INTO messages(id,workspace_id,conversation_id,sender,device_id,agent_id,state,text,created_at,updated_at) VALUES(?,?,?,?,?,?,'complete','words',1,1)",
                    chausar_kernel::rusqlite::params![chausar_kernel::new_id("msg"),ws,id,sender,device,author])?;
            }
            Ok(())
        }).unwrap();
        let peers = b.call("people.list", json!({})).await.unwrap();
        for p in peers.as_array().unwrap() {
            assert_eq!(p["linked"] == true, linked && p["device_id"] == "laptop");
        }
        let get = "conversations.get";
        assert_eq!(a.call(get, input.clone()).await.unwrap()["unread"], 1);
        assert_eq!(b.call(get, input.clone()).await.unwrap()["unread"], if linked { 1 } else { 2 });
        b.call("conversations.read", input.clone()).await.unwrap();
        assert_eq!(a.call(get, input.clone()).await.unwrap()["unread"], if linked { 0 } else { 1 });
        assert_eq!(
            a.call("agents.get", json!({"id":agent})).await.unwrap()["unread"],
            if linked { 0 } else { 1 }
        );
        assert_eq!(other.call(get, input.clone()).await.unwrap()["unread"], 2);
        assert_eq!(owner.call(get, input.clone()).await.unwrap()["unread"], 2);
        if linked {
            let admin = testkit::owner(&k);
            for role in ["viewer", "member"] {
                admin
                    .call("devices.set_role", json!({"id":"laptop","role":role,"workspaces":[first,shared]}))
                    .await
                    .unwrap();
            }
            assert_eq!(a.call(get, input.clone()).await.unwrap()["unread"], 1);
            assert_eq!(b.call(get, input.clone()).await.unwrap()["unread"], 0);
            let peers = b.call("people.list", json!({})).await.unwrap();
            assert!(peers.as_array().unwrap().iter().all(|p| p["linked"].is_null()));
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn chosen_agents_bound_lookup_control_and_existing_direct_file_links() {
    let k = testkit::kernel(modules()).await;
    let ws = testkit::first_workspace(&k);
    let host = k.ctx(Actor::Owner, Some(&ws));
    let visible = host.call("agents.create", json!({"name":"Studio assistant"})).await.unwrap();
    let hidden = host.call("agents.create", json!({"name":"Private assistant"})).await.unwrap();
    let (shown, withheld) = (visible["id"].as_str().unwrap(), hidden["id"].as_str().unwrap());
    let chat =
        host.call("conversations.create", json!({"agent_ids":[shown],"title":"Studio chat"})).await.unwrap();
    let mixed = host
        .call("conversations.create", json!({"agent_ids":[shown, withheld],"title":"Private chat"}))
        .await
        .unwrap();
    // Even changing the roster before a reply must not reveal earlier context.
    host.call("conversations.update", json!({"id":mixed["id"],"agent_ids":[shown]})).await.unwrap();
    let file =
        host.call("files.write", json!({"path":"private.txt","text":"Studio test file"})).await.unwrap();
    let (url, owner_token) = served(&k).await;
    let (token, id) = pair_for_real(&url, &owner_token, json!({"role":"member","workspaces":[ws]})).await;
    let member = person(&k, &id, Role::Member, Some(&ws));
    let grant = |agents: Value| json!({"id": id,"workspace_id": ws,"agents":agents});
    let grant_to = |level| grant(json!({(shown):level}));
    let file_url = format!("{url}/files/{}?ws={ws}", file["id"].as_str().unwrap());
    let get = |url: String, auth: bool| {
        let r = reqwest::Client::new().get(url);
        if auth { r.bearer_auth(&token).send() } else { r.send() }
    };
    let (status, link) = http(&url, &token, "files.link", Some(&ws), json!({"id":file["id"]})).await;
    assert_eq!(status, 200, "{link}");
    let link = format!("{url}{}", link["ok"]["url"].as_str().unwrap());
    assert_eq!(get(file_url.clone(), true).await.unwrap().status(), 200);
    assert_eq!(get(link.clone(), false).await.unwrap().status(), 200);

    let mut original_socket = socket(&url, &token).await;
    assert_eq!(member.call("devices.set_agents", grant_to("manage")).await.unwrap_err().code, Code::Denied);
    host.call("devices.set_agents", grant_to("view")).await.unwrap();
    until_closed(&mut original_socket).await;
    assert_eq!(get(file_url.clone(), true).await.unwrap().status(), 404);
    assert_eq!(get(link, false).await.unwrap().status(), 404);
    assert_eq!(
        reqwest::Client::new()
            .post(format!("{url}/files?ws={ws}&path=blocked.txt"))
            .bearer_auth(&token)
            .body("synthetic")
            .send()
            .await
            .unwrap()
            .status(),
        404
    );

    let list = member.call("agents.list", json!({})).await.unwrap();
    assert_eq!(
        list.as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap()).collect::<Vec<_>>(),
        [shown]
    );
    let missing = chausar_kernel::new_id("agt");
    let known_hidden = member.call("agents.get", json!({"id":withheld})).await.unwrap_err();
    let absent = member.call("agents.get", json!({"id":missing})).await.unwrap_err();
    assert_eq!((known_hidden.code, known_hidden.message), (absent.code, absent.message));
    assert_eq!(absent.code, Code::NotFound);
    assert_eq!(
        member.call("conversations.get", json!({"id":mixed["id"]})).await.unwrap_err().code,
        Code::NotFound
    );
    assert_eq!(member.call("conversations.get", json!({"id":chat["id"]})).await.unwrap()["id"], chat["id"]);
    for (op, input) in [
        ("messages.send", json!({"conversation_id":chat["id"],"text":"Please plan the studio layout"})),
        ("conversations.create", json!({"agent_ids":[shown]})),
        ("agents.update", json!({"id":shown,"name":"Renamed assistant"})),
        ("runs.stop", json!({"all":true})),
    ] {
        assert_eq!(member.call(op, input).await.unwrap_err().code, Code::Denied, "{op}");
    }
    assert!(
        !k.db()
            .events_after(0, 2000)
            .unwrap()
            .iter()
            .filter(|e| Some(e.entity_id.as_str()) == mixed["id"].as_str())
            .any(|e| { k.may_hear(&member.actor, &k.theirs(&member.actor, Some(&ws)).unwrap(), e) })
    );

    host.call("devices.set_agents", grant_to("chat")).await.unwrap();
    member.call("conversations.create", json!({"agent_ids":[shown]})).await.unwrap();
    assert_eq!(
        member
            .call("agents.ask", json!({"agent_id":"Private assistant","prompt":"Local check"}))
            .await
            .unwrap_err()
            .code,
        Code::NotFound
    );
    assert_eq!(
        member.call("agents.update", json!({"id":shown,"name":"Renamed assistant"})).await.unwrap_err().code,
        Code::Denied
    );
    // Managing the list is distinct from changing how the agent identifies itself
    // to other agents, or what it is told. Those still need the owner's approval.
    let pin = json!({"id":shown,"pinned":true});
    assert_eq!(member.call("agents.update", pin.clone()).await.unwrap_err().code, Code::Denied);
    host.call("devices.set_agents", grant_to("manage")).await.unwrap();
    assert_eq!(member.call("agents.update", pin).await.unwrap()["pinned"], true);
    for update in [
        json!({"id":shown,"name":"Renamed assistant"}),
        json!({"id":shown,"personality":"Change the instructions"}),
    ] {
        assert_eq!(member.call("agents.update", update).await.unwrap_err().code, Code::Denied);
    }

    // Paused work must not inherit the owner's access when the owner releases it later.
    host.call("conversations.pause", json!({"id":chat["id"]})).await.unwrap();
    let queued = member
        .call("messages.send", json!({"conversation_id":chat["id"],"text":"Wait for the studio review"}))
        .await
        .unwrap();
    assert_eq!(queued["delivery"], "queued");
    let mut changed_socket = socket(&url, &token).await;
    host.call("devices.set_agents", grant(json!({}))).await.unwrap();
    host.call("conversations.resume", json!({"id":chat["id"]})).await.unwrap();
    let waiting = host.call("messages.queue", json!({"conversation_id":chat["id"]})).await.unwrap();
    assert_eq!(waiting, json!([]));
    assert!(host.call("messages.get", json!({"id":queued["message_id"]})).await.is_err());
    until_closed(&mut changed_socket).await;
    assert_eq!(member.call("agents.list", json!({})).await.unwrap(), json!([]));
    assert_eq!(
        member.call("conversations.get", json!({"id":chat["id"]})).await.unwrap_err().code,
        Code::NotFound
    );
    host.call("devices.revoke", json!({"id":id})).await.unwrap();
    assert_eq!(get(file_url, true).await.unwrap().status(), 401);
    assert_eq!(http(&url, &token, "agents.get", Some(&ws), json!({"id":shown})).await.0, 401);
    k.shutdown().await;
}
