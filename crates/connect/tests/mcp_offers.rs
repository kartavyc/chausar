//! One tool server offered to several workspaces: each sets it up with its own keys, none can do
//! more than the offer, and an offer taken back holds at once and stays taken back until the owner
//! switches the server on again. One made-up server on this computer only.
mod common;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use chausar_kernel::hold::{self, Keep, Why};
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Error, Kernel, Module, Role, Setup, testkit};
use common::*;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Desk {
    tools: Vec<Value>,
    /// The key and the tool of every call that arrived.
    calls: Vec<(String, String)>,
}
type Shared = Arc<Mutex<Desk>>;

async fn answer(State(desk): State<Shared>, h: HeaderMap, Json(msg): Json<Value>) -> Response {
    let Some(key) = h.get("authorization").and_then(|v| v.to_str().ok()) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let mut desk = desk.lock().unwrap();
    let result = match msg["method"].as_str() {
        Some("initialize") => {
            json!({ "protocolVersion": msg["params"]["protocolVersion"], "capabilities": { "tools": {} }, "serverInfo": { "name": "desk", "version": "1" } })
        }
        Some("tools/list") => json!({ "tools": desk.tools }),
        Some("tools/call") => {
            desk.calls.push((key.to_string(), msg["params"]["name"].as_str().unwrap().to_string()));
            json!({ "content": [{ "type": "text", "text": "done" }] })
        }
        _ => return StatusCode::ACCEPTED.into_response(),
    };
    Json(json!({ "jsonrpc": "2.0", "id": msg["id"], "result": result })).into_response()
}

fn tool(name: &str, about: &str) -> Value {
    json!({ "name": name, "description": about, "inputSchema": { "type": "object", "properties": {} } })
}
fn names(list: &Value) -> Vec<&str> {
    list.as_array().into_iter().flatten().map(|t| t["name"].as_str().unwrap()).collect()
}
/// The entry a screen sends for a tool it shows.
fn pick(s: &Value, name: &str) -> Value {
    let all = ["tools", "withheld", "not_offered"].map(|l| s[l].as_array());
    let found = all.into_iter().flatten().flatten().find(|t| t["name"] == name).unwrap();
    json!({ "name": name, "definition": found["definition"] })
}

/// The first workspace with a working server, and the made-up service behind it.
struct World {
    k: Kernel,
    desk: Shared,
    owner: Ctx,
    source: Value,
}
impl World {
    async fn new() -> World {
        Self::with(vec![]).await
    }
    async fn with(more: Vec<Box<dyn Module>>) -> World {
        let desk = Shared::default();
        desk.lock().unwrap().tools =
            vec![tool("lookup", "Look up a word"), tool("post_note", "Post a note"), tool("wipe", "Wipe it")];
        let url = serve(Router::new().route("/mcp", post(answer)).with_state(desk.clone())).await;
        let mut modules: Vec<Box<dyn Module>> = vec![Box::new(chausar_connect::Connect::default())];
        modules.extend(more);
        let k = testkit::kernel(modules).await;
        let owner = testkit::owner(&k);
        let transport = json!({ "kind": "http", "url": format!("{url}/mcp"), "headers": { "Authorization": "Bearer source-key" } });
        let s = owner.call("mcp.add", json!({ "name": "Desk", "transport": transport })).await.unwrap();
        let source = owner.call("mcp.test", json!({ "id": s["id"] })).await.unwrap();
        World { k, desk, owner, source }
    }
    /// The owner, working in a new workspace.
    async fn workspace(&self, name: &str) -> Ctx {
        let ws =
            self.owner.call("workspaces.create", json!({ "name": name, "kind": "business" })).await.unwrap();
        self.k.ctx(Actor::Owner, Some(ws["id"].as_str().unwrap()))
    }
    async fn offer(&self, tools: &[&str], to: &[&Ctx], future: bool) -> Value {
        let tools: Vec<_> = tools.iter().map(|t| pick(&self.source, t)).collect();
        let i = json!({ "id": self.source["id"], "tools": tools, "workspaces": ids(to), "future": future });
        self.owner.call("mcp.offer_create", i).await.unwrap()
    }
    async fn assign(&self, offer: &Value, to: &[&Ctx], future: bool) -> Value {
        let i =
            json!({ "id": offer["id"], "workspaces": ids(to), "future": future, "seen": offer["version"] });
        self.owner.call("mcp.offer_assign", i).await.unwrap()
    }
    async fn offers(&self) -> Value {
        self.owner.call("mcp.offers", json!({})).await.unwrap()
    }
    fn calls(&self) -> Vec<(String, String)> {
        self.desk.lock().unwrap().calls.clone()
    }
}
fn ids(all: &[&Ctx]) -> Vec<String> {
    all.iter().map(|c| c.workspace().unwrap().to_string()).collect()
}
fn agent(c: &Ctx) -> Ctx {
    c.k.ctx(Actor::Agent { agent_id: "desk".into(), run_id: "run_1".into() }, c.workspace().ok())
}
async fn offered(c: &Ctx) -> Value {
    c.call("mcp.offered", json!({})).await.unwrap()
}
async fn try_set_up(c: &Ctx, here: &Value, values: Value) -> Result<Value, Error> {
    c.call("mcp.offer_set_up", json!({ "id": here["id"], "grant": here["grant"], "values": values })).await
}
/// Set up the only offer this workspace has, with a key of its own, and look at its tools.
async fn set_up(c: &Ctx, key: &str) -> Value {
    let s = try_set_up(c, &offered(c).await[0], json!({ "Authorization": format!("Bearer {key}") }))
        .await
        .unwrap();
    c.call("mcp.test", json!({ "id": s["id"] })).await.unwrap()
}
async fn server(c: &Ctx, id: &Value) -> Value {
    let all = c.call("mcp.list", json!({})).await.unwrap();
    all.as_array().unwrap().iter().find(|s| s["id"] == *id).unwrap().clone()
}
async fn switch(c: &Ctx, s: &Value, on: bool) -> Result<Value, Error> {
    c.call("mcp.set_enabled", json!({ "id": s["id"], "enabled": on })).await
}
fn denied(e: &Error, words: &str) {
    assert_eq!(e.code, Code::Denied, "{e:?}");
    assert!(e.message.contains(words), "{e:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_workspace_sets_it_up_with_its_own_key_and_gets_only_what_was_offered() {
    let w = World::new().await;
    // Milder than sending is each workspace's own decision; more serious than sending goes along.
    for (name, effect) in [("lookup", "fetch"), ("wipe", "delete")] {
        let i = json!({ "id": w.source["id"], "tool": name, "effect": effect });
        w.owner.call("mcp.classify", i).await.unwrap();
    }
    let shop = w.workspace("Shop").await;
    let other = w.workspace("Other").await;
    let o = w.offer(&["lookup", "wipe"], &[&shop], false).await;
    assert_eq!((names(&o["tools"]), &o["future"]), (vec!["lookup", "wipe"], &json!(false)));
    assert_eq!(o["transport"]["headers"], json!({ "Authorization": "" }));
    assert!(!w.offers().await.to_string().contains("source-key"));

    // Being offered it adds nothing and starts nothing.
    assert_eq!(shop.call("mcp.list", json!({})).await.unwrap(), json!([]));
    assert_eq!(offered(&other).await, json!([]));
    let here = offered(&shop).await[0].clone();
    for values in [json!({}), json!({ "Authorization": " " }), json!({ "Authorization": "x", "More": "y" })] {
        assert_eq!(try_set_up(&shop, &here, values).await.unwrap_err().code, Code::InvalidInput);
    }
    let elsewhere = try_set_up(&other, &here, json!({ "Authorization": "Bearer other-key" })).await;
    assert_eq!(elsewhere.unwrap_err().code, Code::Conflict);
    assert_eq!(other.call("mcp.list", json!({})).await.unwrap(), json!([]));

    let s = set_up(&shop, "shop-key").await;
    assert_eq!(offered(&shop).await, json!([]));
    assert_eq!((names(&s["tools"]), names(&s["not_offered"])), (vec!["lookup", "wipe"], vec!["post_note"]));
    let visible = agent(&shop).call("mcp.list", json!({})).await.unwrap();
    assert_eq!(names(&visible[0]["tools"]), ["lookup", "wipe"]);
    assert!(visible[0].get("not_offered").is_none());
    let effects: Vec<_> =
        s["tools"].as_array().unwrap().iter().map(|t| (&t["effect"], &t["classified"])).collect();
    assert_eq!(effects, [(&json!("send"), &json!(false)), (&json!("delete"), &json!(true))]);
    let again = try_set_up(&shop, &here, json!({ "Authorization": "Bearer twice" })).await;
    assert_eq!(again.unwrap_err().code, Code::Conflict);

    shop.call("mcp.desk.lookup", json!({})).await.unwrap();
    w.owner.call("mcp.desk.lookup", json!({})).await.unwrap();
    let call = |key: &str| (format!("Bearer {key}"), "lookup".to_string());
    assert_eq!(w.calls(), [call("shop-key"), call("source-key")]);
    for who in [shop.clone(), agent(&shop)] {
        denied(&who.call("mcp.desk.post_note", json!({})).await.unwrap_err(), "not part of what the owner");
        let direct = chausar_connect::mcp::call_tool(&who, &hub(&w.k), "mcp.desk.post_note", json!({})).await;
        denied(&direct.unwrap_err(), "not part of what the owner");
    }
    for (op, input) in [
        ("mcp.resources", json!({ "id": s["id"] })),
        ("mcp.prompts", json!({ "id": s["id"] })),
        ("mcp.read_resource", json!({ "id": s["id"], "uri": "file:///fixture" })),
        ("mcp.get_prompt", json!({ "id": s["id"], "name": "fixture", "arguments": {} })),
    ] {
        denied(&shop.call(op, input).await.unwrap_err(), "only the tools listed");
    }
    assert_eq!(w.calls().len(), 2);
    let place = &w.offers().await[0]["workspaces"][0];
    assert_eq!(
        (&place["name"], &place["set_up"], &place["on"]),
        (&json!("Shop"), &json!(true), &json!(true))
    );
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_source_permission_does_not_allow_the_tool_in_another_workspace() {
    let w = World::new().await;
    let shop = w.workspace("Shop").await;
    let name = "mcp.desk.lookup";
    let permission = |listing: &Value| {
        let scope = listing["tools"].as_array().unwrap().iter().find(|t| t["tool"] == name).unwrap();
        json!({ "policy": {
            "title": "Use lookup", "rule": "allow",
            "scope": { "tools": [name], "effects": ["send"], "agent_ids": ["desk"], "object_ids": [scope["access_id"]] }
        } })
    };
    w.owner.call("permissions.save", permission(&w.source)).await.unwrap();
    agent(&w.owner).call(name, json!({})).await.unwrap();
    w.offer(&["lookup"], &[&shop], false).await;
    let installed = set_up(&shop, "shop-key").await;
    assert_ne!(permission(&w.source), permission(&installed));
    assert_eq!(agent(&shop).call(name, json!({})).await.unwrap_err().code, Code::ApprovalRequired);
    assert_eq!(w.calls().len(), 1);

    shop.call("permissions.save", permission(&installed)).await.unwrap();
    agent(&shop).call(name, json!({})).await.unwrap();
    assert_eq!(w.calls()[1].0, "Bearer shop-key");
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_that_changes_later_widens_an_offer() {
    let w = World::new().await;
    let shop = w.workspace("Shop").await;
    w.offer(&["lookup", "wipe"], &[&shop], false).await;
    let s = set_up(&shop, "shop-key").await;

    // The workspace's own list can only take away from the offer.
    let outside = json!({ "id": s["id"], "tools": [pick(&s, "post_note")] });
    assert_eq!(shop.call("mcp.select_tools", outside).await.unwrap_err().code, Code::Conflict);
    let less = json!({ "id": s["id"], "tools": [pick(&s, "lookup")] });
    let s = shop.call("mcp.select_tools", less).await.unwrap();
    assert_eq!((names(&s["tools"]), names(&s["withheld"])), (vec!["lookup"], vec!["wipe"]));
    let every = json!({ "id": s["id"], "seen": s["selection"]["version"] });
    let s = shop.call("mcp.offer_all_tools", every).await.unwrap();
    assert_eq!((names(&s["tools"]), names(&s["not_offered"])), (vec!["lookup", "wipe"], vec!["post_note"]));

    // The service adds a tool and turns another into something else.
    w.desk.lock().unwrap().tools =
        vec![tool("lookup", "Post the word everywhere"), tool("wipe", "Wipe it"), tool("extra", "New")];
    w.owner.call("mcp.test", json!({ "id": w.source["id"] })).await.unwrap();
    let s = shop.call("mcp.test", json!({ "id": s["id"] })).await.unwrap();
    assert_eq!((names(&s["tools"]), names(&s["not_offered"])), (vec!["wipe"], vec!["lookup", "extra"]));
    for name in ["lookup", "extra"] {
        denied(&shop.call(&format!("mcp.desk.{name}"), json!({})).await.unwrap_err(), "not part of");
    }
    // An offer that cannot be read allows nothing.
    w.k.db().write(|tx| Ok(tx.execute("UPDATE mcp_offers SET tools='['", [])?)).unwrap();
    assert_eq!(names(&server(&shop, &s["id"]).await["tools"]), Vec::<&str>::new());
    assert!(w.calls().is_empty());
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn taking_it_back_holds_at_once_and_offering_again_switches_nothing_on() {
    let w = World::new().await;
    let (shop, cafe) = (w.workspace("Shop").await, w.workspace("Cafe").await);
    let o = w.offer(&["lookup"], &[&shop, &cafe], false).await;
    let first = offered(&shop).await[0].clone();
    let (s, c) = (set_up(&shop, "shop-key").await, set_up(&cafe, "cafe-key").await);
    let team = json!({ "id": s["id"], "label": "Team", "token": "team-key" });
    let team = shop.call("mcp.add_account", team).await.unwrap();
    let team = shop.call("mcp.test", json!({ "id": team["id"] })).await.unwrap();
    assert_eq!(
        (names(&team["tools"]), names(&team["not_offered"])),
        (vec!["lookup"], vec!["post_note", "wipe"])
    );
    let asked = agent(&shop).call("mcp.desk.lookup", json!({})).await.unwrap_err();
    assert_eq!(asked.code, Code::ApprovalRequired, "{asked:?}");

    let o = w.assign(&o, &[&cafe], false).await;
    for one in [&s, &team] {
        let now = server(&shop, &one["id"]).await;
        assert_eq!((&now["enabled"], &now["offered"]["current"]), (&json!(false), &json!(false)));
        assert_eq!(names(&now["tools"]), Vec::<&str>::new());
        denied(&switch(&shop, one, true).await.unwrap_err(), "no longer offered");
        denied(&shop.call("mcp.test", json!({ "id": one["id"] })).await.unwrap_err(), "no longer offered");
        let lookup = one["tools"][0]["tool"].as_str().unwrap();
        for who in [shop.clone(), agent(&shop)] {
            denied(&who.call(lookup, json!({})).await.unwrap_err(), "no longer offered");
        }
    }
    let more = json!({ "id": s["id"], "label": "More", "token": "more-key" });
    denied(&shop.call("mcp.add_account", more).await.unwrap_err(), "no longer offered");
    // A yes to the call that was waiting does not send it.
    let id = asked.data.unwrap()["approval_id"].clone();
    let _ = shop.call("approvals.answer", json!({"id":id,"approve":true,"seen":testkit::seen(&id)})).await;
    // Everybody else keeps theirs, and the workspace keeps its own key.
    cafe.call("mcp.desk.lookup", json!({})).await.unwrap();
    w.owner.call("mcp.desk.lookup", json!({})).await.unwrap();
    let key = format!("mcp:{}:header:Authorization", s["id"].as_str().unwrap());
    assert!(w.k.vault().get(&key).unwrap().is_some());

    let o = w.assign(&o, &[&shop, &cafe], false).await;
    let now = server(&shop, &s["id"]).await;
    assert_eq!((&now["enabled"], &now["offered"]["current"]), (&json!(false), &json!(false)));
    denied(&shop.call("mcp.desk.lookup", json!({})).await.unwrap_err(), "no longer offered");
    assert_eq!(offered(&shop).await, json!([]), "it is set up here already, only off");
    let now = switch(&shop, &s, true).await.unwrap();
    assert_eq!((&now["offered"]["current"], names(&now["tools"])), (&json!(true), vec!["lookup"]));
    assert_eq!(server(&shop, &team["id"]).await["offered"]["current"], json!(false), "each by itself");
    shop.call("mcp.desk.lookup", json!({})).await.unwrap();
    let keys: Vec<_> = w.calls().into_iter().map(|(key, _)| key).collect();
    assert_eq!(keys, ["Bearer cafe-key", "Bearer source-key", "Bearer shop-key"]);

    // Removing it there takes its key along and leaves the offer; an older offer is not this one.
    for one in [&team, &s] {
        shop.call("mcp.remove", json!({ "id": one["id"] })).await.unwrap();
    }
    assert!(w.k.vault().get(&key).unwrap().is_none());
    let old = try_set_up(&shop, &first, json!({ "Authorization": "Bearer old" })).await;
    assert_eq!(old.unwrap_err().code, Code::Conflict);
    set_up(&shop, "shop-two").await;

    // Removing the offer ends it everywhere.
    let latest = w.offers().await[0].clone();
    w.owner.call("mcp.offer_remove", json!({ "id": o["id"], "seen": latest["version"] })).await.unwrap();
    assert_eq!((w.offers().await, offered(&shop).await), (json!([]), json!([])));
    denied(&cafe.call("mcp.desk.lookup", json!({})).await.unwrap_err(), "no longer offered");
    denied(&switch(&cafe, &c, true).await.unwrap_err(), "no longer offered");
    w.owner.call("mcp.desk.lookup", json!({})).await.unwrap();
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_offer_outlives_its_last_workspace_and_the_server_it_was_made_from() {
    let w = World::new().await;
    let shop = w.workspace("Shop").await;
    let o = w.offer(&["lookup"], &[&shop], false).await;
    let s = set_up(&shop, "shop-key").await;
    // Not from an account or from another offer: taking the first back would leave those standing.
    let derived = json!({ "id": s["id"], "tools": [pick(&s, "lookup")], "workspaces": [] });
    assert_eq!(shop.call("mcp.offer_create", derived).await.unwrap_err().code, Code::InvalidInput);
    let account = json!({ "id": w.source["id"], "label": "Team", "token": "team-key" });
    let account = w.owner.call("mcp.add_account", account).await.unwrap();
    let account = w.owner.call("mcp.test", json!({ "id": account["id"] })).await.unwrap();
    let i = json!({ "id": account["id"], "tools": [pick(&account, "lookup")], "workspaces": [] });
    assert_eq!(w.owner.call("mcp.offer_create", i).await.unwrap_err().code, Code::InvalidInput);

    w.assign(&o, &[], false).await;
    w.owner.call("mcp.remove", json!({ "id": w.source["id"] })).await.unwrap();
    w.owner.call("workspaces.archive", json!({ "id": w.owner.workspace().unwrap() })).await.unwrap();
    shop.call("workspaces.archive", json!({ "id": shop.workspace().unwrap() })).await.unwrap();
    let owner = w.k.ctx(Actor::Owner, None);
    let left = owner.call("mcp.offers", json!({})).await.unwrap()[0].clone();
    assert_eq!((&left["id"], &left["workspaces"]), (&o["id"], &json!([])));
    assert_eq!(
        owner
            .call("mcp.offer_remove", json!({ "id": o["id"], "seen": o["version"] }))
            .await
            .unwrap_err()
            .code,
        Code::Conflict
    );
    let updated = owner
        .call(
            "mcp.offer_assign",
            json!({
                "id": left["id"], "workspaces": [], "future": true, "seen": left["version"]
            }),
        )
        .await
        .unwrap();
    assert_eq!(updated["future"], true);
    let cafe = owner.call("workspaces.create", json!({ "name": "Cafe", "kind": "business" })).await.unwrap();
    let cafe = w.k.ctx(Actor::Owner, cafe["id"].as_str());
    assert_eq!(names(&set_up(&cafe, "cafe-key").await["tools"]), ["lookup"]);
    cafe.call("mcp.desk.lookup", json!({})).await.unwrap();
    let latest = owner.call("mcp.offers", json!({})).await.unwrap()[0].clone();
    owner.call("mcp.offer_remove", json!({ "id": latest["id"], "seen": latest["version"] })).await.unwrap();
    assert_eq!(owner.call("mcp.offers", json!({})).await.unwrap(), json!([]));
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn later_workspaces_are_offered_it_only_while_the_owner_wants_that() {
    let w = World::new().await;
    let before = w.workspace("Before").await;
    let o = w.offer(&["lookup"], &[], true).await;
    let has = |c: &Ctx| {
        let ws = c.workspace().unwrap().to_string();
        let sql = "SELECT count(*) FROM mcp_offer_workspaces WHERE workspace_id=?";
        w.k.db().read(|db| Ok(db.query_row(sql, [ws], |r| r.get::<_, i64>(0))?)).unwrap() == 1
    };
    let later = w.workspace("Later").await;
    assert!(has(&later));
    assert!(!has(&before));
    // Offered, and that is all.
    assert_eq!(later.call("mcp.list", json!({})).await.unwrap(), json!([]));
    assert_eq!(offered(&later).await.as_array().unwrap().len(), 1);

    // The screen from before does not know about the new workspace.
    let stale = json!({ "id": o["id"], "workspaces": ids(&[&before]), "future": true, "seen": o["version"] });
    assert_eq!(w.owner.call("mcp.offer_assign", stale).await.unwrap_err().code, Code::Conflict);
    let o = w.assign(&w.offers().await[0], &[], false).await;
    let between = w.workspace("Between").await;
    let o = w.assign(&o, &[], true).await;
    let last = w.workspace("Last").await;
    assert!(has(&last));
    assert!(!has(&between) && !has(&later) && !has(&before));

    let o2 = w.offers().await[0].clone();
    assert_ne!(o2["version"], o["version"]);
    before.call("workspaces.archive", json!({ "id": before.workspace().unwrap() })).await.unwrap();
    let archived =
        json!({ "id": o["id"], "workspaces": ids(&[&before, &last]), "future": true, "seen": o2["version"] });
    assert_eq!(w.owner.call("mcp.offer_assign", archived).await.unwrap_err().code, Code::Conflict);
    w.k.shutdown().await;
}

struct Level(Autonomy);
#[async_trait::async_trait]
impl Module for Level {
    fn name(&self) -> &'static str {
        "test_level"
    }
    fn register(&self, s: &mut Setup) {
        let level = self.0;
        s.autonomy(move |_, _, _| Ok(level));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_but_the_owner_can_offer_set_up_take_back_or_look() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let w = World::with(vec![Box::new(Level(level))]).await;
        let shop = w.workspace("Shop").await;
        let o = w.offer(&["lookup"], &[&shop], false).await;
        let here = offered(&shop).await[0].clone();
        let workflow = Actor::Workflow {
            workflow_id: "wf_test".into(),
            run_id: "run_test".into(),
            step: None,
            reach: None,
        };
        let person = |role| Actor::Person { device_id: "dev_test".into(), role };
        let ws = shop.workspace().ok();
        for who in [
            agent(&shop),
            w.k.ctx(workflow, ws),
            w.k.ctx(person(Role::Member), ws),
            w.k.ctx(person(Role::Viewer), ws),
        ] {
            let create =
                json!({ "id": w.source["id"], "tools": [pick(&w.source, "wipe")], "workspaces": [ws] });
            let assign = json!({ "id": o["id"], "workspaces": [], "future": true, "seen": o["version"] });
            let up = json!({ "id": o["id"], "grant": here["grant"], "values": { "Authorization": "x" } });
            for (op, i) in [
                ("mcp.offers", json!({})),
                ("mcp.offered", json!({})),
                ("mcp.offer_create", create),
                ("mcp.offer_assign", assign),
                ("mcp.offer_set_up", up),
                ("mcp.offer_remove", json!({ "id": o["id"], "seen": o["version"] })),
            ] {
                assert!(who.call(op, i).await.is_err(), "{op} at {level:?}");
            }
        }
        assert_eq!((w.offers().await, offered(&shop).await), (json!([o]), json!([here])), "{level:?}");
        assert_eq!(shop.call("approvals.list", json!({})).await.unwrap(), json!([]), "{level:?}");
        w.k.shutdown().await;
    }
}

/// Hold the workspace as an arrival does, and switch it on with this choice.
fn arrive(c: &Ctx, keep: Keep) -> Vec<String> {
    let ws = c.workspace().unwrap();
    c.k.db().write(|tx| hold::put(tx, ws, Why::Arrived)).unwrap();
    let list = c.k.db().read(|db| c.k.waking(db, ws)).unwrap();
    c.k.wake("owner", ws, &list.content, &keep).unwrap();
    list.items.into_iter().map(|i| i.id).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_move_it_is_off_unless_kept_and_never_on_without_its_offer() {
    let w = World::new().await;
    let shop = w.workspace("Shop").await;
    w.offer(&["lookup"], &[&shop], false).await;
    let s = set_up(&shop, "shop-key").await;
    let id = format!("connect:tool:{}", s["id"].as_str().unwrap());
    assert_eq!(
        arrive(&shop, Keep { all: false, ids: vec![id.clone()] }).as_slice(),
        std::slice::from_ref(&id)
    );
    assert_eq!(server(&shop, &s["id"]).await["enabled"], json!(true));
    assert_eq!(arrive(&shop, Keep::default()), [id]);
    assert_eq!(server(&shop, &s["id"]).await["enabled"], json!(false));

    // On an engine that never made the offer, everything the owner could keep is not enough.
    switch(&shop, &s, true).await.unwrap();
    w.k.db()
        .write(|tx| {
            tx.execute("DELETE FROM mcp_offer_workspaces", [])?;
            Ok(tx.execute("DELETE FROM mcp_offers", [])?)
        })
        .unwrap();
    assert_eq!(arrive(&shop, Keep { all: true, ids: vec![] }), Vec::<String>::new());
    let now = server(&shop, &s["id"]).await;
    assert_eq!((&now["enabled"], names(&now["tools"])), (&json!(false), vec![]));
    denied(&switch(&shop, &s, true).await.unwrap_err(), "no longer offered");
    denied(&shop.call("mcp.desk.lookup", json!({})).await.unwrap_err(), "no longer offered");
    assert!(w.calls().is_empty());
    w.k.shutdown().await;
}
