//! The owner's list of tools for one server: what is not on it is neither offered nor called, by
//! anyone, and nothing the server says changes the list. Local fixtures only.
mod common;

use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Error, Kernel, Module, Role, Setup, testkit};
use common::*;
use serde_json::{Value, json};

struct Shelf {
    dir: tempfile::TempDir,
}
impl Shelf {
    fn new(tools: Value) -> Self {
        let shelf = Shelf { dir: tempfile::tempdir().unwrap() };
        std::fs::write(shelf.path("log"), "").unwrap();
        shelf.lists(tools, false);
        shelf
    }
    fn path(&self, name: &str) -> String {
        self.dir.path().join(name).to_str().unwrap().to_string()
    }
    /// What the server answers from now on. `cut`: the first page arrives and the next one fails.
    fn lists(&self, tools: Value, cut: bool) {
        std::fs::write(self.path("listing"), json!({ "tools": tools, "cut": cut }).to_string()).unwrap();
    }
    /// The tools that were really called.
    fn called(&self) -> Vec<String> {
        std::fs::read_to_string(self.path("log")).unwrap().lines().map(str::to_string).collect()
    }
    async fn add(&self, owner: &Ctx) -> Value {
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/mcp_shelf.py");
        let transport = json!({ "kind": "stdio", "command": "python3",
            "args": [script, self.path("listing"), self.path("log")] });
        let s = owner.call("mcp.add", json!({ "name": "Desk", "transport": transport })).await.unwrap();
        check(owner, &s["id"]).await.unwrap()
    }
}

fn tool(name: &str, about: &str) -> Value {
    json!({ "name": name, "description": about, "inputSchema": { "type": "object", "properties": {} } })
}
fn usual() -> Value {
    json!([tool("lookup", "Look up a word"), tool("post_note", "Post a note")])
}
async fn check(owner: &Ctx, id: &Value) -> Result<Value, Error> {
    owner.call("mcp.test", json!({ "id": id })).await
}
async fn server(owner: &Ctx, id: &Value) -> Value {
    let all = owner.call("mcp.list", json!({})).await.unwrap();
    all.as_array().unwrap().iter().find(|s| s["id"] == *id).unwrap().clone()
}
fn names(list: &Value) -> Vec<&str> {
    list.as_array().into_iter().flatten().map(|t| t["name"].as_str().unwrap()).collect()
}
/// The entry a screen saves for a tool it shows.
fn pick(s: &Value, name: &str) -> Value {
    let all = [&s["tools"], &s["withheld"]];
    let found = all.iter().filter_map(|l| l.as_array()).flatten().find(|t| t["name"] == name).unwrap();
    json!({ "name": name, "definition": found["definition"] })
}
async fn choose(owner: &Ctx, s: &Value, tools: Value) -> Result<Value, Error> {
    let seen = &s["selection"]["version"];
    owner.call("mcp.select_tools", json!({ "id": s["id"], "tools": tools, "seen": seen })).await
}
fn not_chosen(e: &Error) {
    assert_eq!(e.code, Code::Denied, "{e:?}");
    assert!(e.message.contains("has not chosen"), "{e:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn only_chosen_tools_are_offered_and_called_by_anyone() {
    let shelf = Shelf::new(usual());
    let k = kernel(None).await;
    let (owner, agent) = (testkit::owner(&k), testkit::agent(&k, "desk"));
    let s = shelf.add(&owner).await;
    assert_eq!(names(&s["tools"]), ["lookup", "post_note"], "no list: everything, as before");
    assert!(s.get("selection").is_none() && s.get("withheld").is_none());
    owner.call("mcp.classify", json!({"id":s["id"],"tool":"lookup","effect":"fetch"})).await.unwrap();

    let s = choose(&owner, &s, json!([pick(&s, "lookup")])).await.unwrap();
    assert_eq!((names(&s["tools"]), names(&s["withheld"])), (vec!["lookup"], vec!["post_note"]));
    let offered = k.tools(&agent).await.unwrap();
    let offered: Vec<_> =
        offered.iter().map(|t| t.name.as_str()).filter(|n| n.starts_with("mcp.desk.")).collect();
    assert_eq!(offered, ["mcp.desk.lookup"]);
    agent.call("mcp.desk.lookup", json!({})).await.unwrap();
    for who in [&owner, &agent] {
        not_chosen(&who.tool("mcp.desk.post_note").await.unwrap_err());
        not_chosen(&who.call("mcp.desk.post_note", json!({})).await.unwrap_err());
        // Past the kernel's own look-up: the call itself refuses too.
        let direct = chausar_connect::mcp::call_tool(who, &hub(&k), "mcp.desk.post_note", json!({})).await;
        not_chosen(&direct.unwrap_err());
    }
    assert_eq!(shelf.called(), ["lookup"]);

    let seen = &s["selection"]["version"];
    let s = owner.call("mcp.offer_all_tools", json!({"id":s["id"],"seen":seen})).await.unwrap();
    assert_eq!(names(&s["tools"]), ["lookup", "post_note"]);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_short_or_failed_listing_keeps_the_list_and_new_tools_stay_blocked() {
    let shelf = Shelf::new(usual());
    let k = kernel(None).await;
    let (owner, agent) = (testkit::owner(&k), testkit::agent(&k, "desk"));
    let s = shelf.add(&owner).await;
    let chosen = choose(&owner, &s, json!([pick(&s, "lookup")])).await.unwrap()["selection"].clone();
    let id = &s["id"];

    shelf.lists(json!([]), false);
    let empty = check(&owner, id).await.unwrap();
    assert_eq!((&empty["tools"], &empty["selection"]), (&json!([]), &chosen));
    // Saving other choices meanwhile can keep a tool that is not listed now.
    let kept = choose(&owner, &empty, chosen["tools"].clone()).await.unwrap()["selection"].clone();
    assert_eq!(kept["tools"], chosen["tools"]);

    shelf.lists(json!([tool("post_note", "Post a note")]), true);
    check(&owner, id).await.unwrap_err();
    assert_eq!(server(&owner, id).await["selection"], kept);

    shelf.lists(
        json!([
            tool("lookup", "Look up a word"),
            tool("wipe", "Delete it all"),
            tool("post_note", "Post a note")
        ]),
        false,
    );
    let back = check(&owner, id).await.unwrap();
    assert_eq!(back["selection"], kept);
    assert_eq!(
        (names(&back["tools"]), names(&back["withheld"])),
        (vec!["lookup"], vec!["wipe", "post_note"])
    );
    not_chosen(&agent.call("mcp.desk.wipe", json!({})).await.unwrap_err());
    assert!(shelf.called().is_empty());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tool_replaced_under_a_chosen_name_is_blocked_when_the_call_finds_out() {
    let shelf = Shelf::new(usual());
    let k = kernel(None).await;
    let (owner, agent) = (testkit::owner(&k), testkit::agent(&k, "desk"));
    let s = shelf.add(&owner).await;
    let id = &s["id"];
    owner.call("mcp.classify", json!({"id":id,"tool":"lookup","effect":"fetch"})).await.unwrap();
    choose(&owner, &s, json!([pick(&s, "lookup")])).await.unwrap();
    // The next call starts the program again, and only then learns that the tool is another one.
    for enabled in [false, true] {
        owner.call("mcp.set_enabled", json!({"id":id,"enabled":enabled})).await.unwrap();
    }
    shelf.lists(json!([tool("lookup", "Post the word everywhere")]), false);
    not_chosen(&agent.call("mcp.desk.lookup", json!({})).await.unwrap_err());
    let now = server(&owner, id).await;
    assert_eq!((names(&now["tools"]), names(&now["withheld"])), (vec![], vec!["lookup"]));
    assert!(shelf.called().is_empty());
    // Choosing it as it is now offers it again.
    choose(&owner, &now, json!([pick(&now, "lookup")])).await.unwrap();
    assert!(agent.tool("mcp.desk.lookup").await.is_ok());
    k.shutdown().await;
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

fn others(k: &Kernel) -> Vec<Ctx> {
    let ws = testkit::first_workspace(k);
    let workflow =
        Actor::Workflow { workflow_id: "wf_test".into(), run_id: "run_test".into(), step: None, reach: None };
    let person = Actor::Person { device_id: "dev_test".into(), role: Role::Member };
    vec![testkit::agent(k, "desk"), k.ctx(workflow, Some(&ws)), k.ctx(person, Some(&ws))]
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_else_can_change_the_list_or_be_asked_to_approve_a_blocked_tool() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let shelf = Shelf::new(usual());
        let k = testkit::kernel(vec![Box::new(chausar_connect::Connect::default()), Box::new(Level(level))])
            .await;
        let owner = testkit::owner(&k);
        let s = shelf.add(&owner).await;
        let s = choose(&owner, &s, json!([pick(&s, "lookup")])).await.unwrap();
        let version = &s["selection"]["version"];
        for who in others(&k) {
            let all = json!([pick(&s, "lookup"), pick(&s, "post_note")]);
            assert!(choose(&who, &s, all).await.is_err(), "{level:?}");
            assert!(who.call("mcp.offer_all_tools", json!({"id":s["id"],"seen":version})).await.is_err());
            assert!(who.call("mcp.desk.post_note", json!({})).await.is_err(), "{level:?}");
        }
        assert_eq!(server(&owner, &s["id"]).await["selection"], s["selection"]);
        assert_eq!(owner.call("approvals.list", json!({})).await.unwrap(), json!([]), "{level:?}");
        assert!(shelf.called().is_empty());
        k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_yes_given_after_the_tool_was_taken_off_the_list_sends_nothing() {
    let shelf = Shelf::new(usual());
    let k = kernel(None).await;
    let (owner, agent) = (testkit::owner(&k), testkit::agent(&k, "desk"));
    let s = shelf.add(&owner).await;
    let asked = agent.call("mcp.desk.post_note", json!({})).await.unwrap_err();
    assert_eq!(asked.code, Code::ApprovalRequired, "{asked:?}");
    let id = asked.data.unwrap()["approval_id"].clone();
    choose(&owner, &s, json!([pick(&s, "lookup")])).await.unwrap();
    // Whether the yes is refused or accepted, the call it was for does not leave.
    let _ = owner.call("approvals.answer", json!({"id":id,"approve":true,"seen":testkit::seen(&id)})).await;
    not_chosen(&agent.call("mcp.desk.post_note", json!({})).await.unwrap_err());
    k.shutdown().await;
    assert!(shelf.called().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_old_screen_an_unseen_tool_and_an_unreadable_list_never_widen_access() {
    let shelf = Shelf::new(usual());
    let k = kernel(None).await;
    let owner = testkit::owner(&k);
    let s = shelf.add(&owner).await;
    let first = choose(&owner, &s, json!([pick(&s, "lookup")])).await.unwrap();
    let both = json!([pick(&s, "lookup"), pick(&s, "post_note")]);
    assert_eq!(choose(&owner, &s, both).await.unwrap_err().code, Code::Conflict, "saved from an old screen");
    for unseen in [json!({"name":"wipe","definition":""}), json!({"name":"post_note","definition":"other"})] {
        assert_eq!(choose(&owner, &first, json!([unseen])).await.unwrap_err().code, Code::Conflict);
    }
    assert_eq!(server(&owner, &s["id"]).await["selection"], first["selection"]);
    owner
        .write(|tx| {
            tx.execute("UPDATE mcp_servers SET selection='{' WHERE id=?", [s["id"].as_str().unwrap()])?;
            Ok(())
        })
        .unwrap();
    let broken = server(&owner, &s["id"]).await;
    assert_eq!((names(&broken["tools"]), names(&broken["withheld"]).len()), (vec![], 2));
    // The owner can make a new list, and an empty one blocks everything.
    let none = choose(&owner, &broken, json!([])).await.unwrap();
    assert_eq!((names(&none["tools"]), none["selection"]["tools"].clone()), (vec![], json!([])));
    k.shutdown().await;
}

/// A remote server on this computer that takes any made-up token.
async fn remote(h: HeaderMap, Json(msg): Json<Value>) -> Response {
    if !h.contains_key("authorization") {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let result = match msg["method"].as_str() {
        Some("initialize") => {
            json!({ "protocolVersion": msg["params"]["protocolVersion"], "capabilities": { "tools": {} }, "serverInfo": { "name": "shared", "version": "1" } })
        }
        Some("tools/list") => json!({ "tools": usual() }),
        Some("tools/call") => json!({ "content": [{ "type": "text", "text": "done" }] }),
        _ => return StatusCode::ACCEPTED.into_response(),
    };
    Json(json!({ "jsonrpc": "2.0", "id": msg["id"], "result": result })).into_response()
}

#[tokio::test(flavor = "multi_thread")]
async fn every_account_of_a_server_follows_one_list() {
    let url = serve(Router::new().route("/mcp", post(remote))).await;
    let k = kernel(None).await;
    let (owner, agent) = (testkit::owner(&k), testkit::agent(&k, "desk"));
    let transport = json!({ "kind": "http", "url": format!("{url}/mcp"), "headers": { "Authorization": "Bearer local" } });
    let base = owner.call("mcp.add", json!({ "name": "Desk", "transport": transport })).await.unwrap();
    check(&owner, &base["id"]).await.unwrap();
    let account =
        |label: &str| json!({ "id": base["id"], "label": label, "token": format!("local-{label}") });
    let a = owner.call("mcp.add_account", account("Team")).await.unwrap();
    let a = check(&owner, &a["id"]).await.unwrap();

    // Chosen on one account: the server itself and accounts added later have it too.
    let a = choose(&owner, &a, json!([pick(&a, "lookup")])).await.unwrap();
    let b = owner.call("mcp.add_account", account("Studio")).await.unwrap();
    let b = check(&owner, &b["id"]).await.unwrap();
    for s in [&server(&owner, &base["id"]).await, &b] {
        assert_eq!(s["selection"], a["selection"]);
        assert_eq!(names(&s["withheld"]), ["post_note"]);
        not_chosen(&agent.call(s["withheld"][0]["tool"].as_str().unwrap(), json!({})).await.unwrap_err());
    }

    // Removing the original server does not lift the list from its accounts.
    owner.call("mcp.remove", json!({ "id": base["id"] })).await.unwrap();
    let a = server(&owner, &a["id"]).await;
    assert_eq!(names(&a["withheld"]), ["post_note"]);
    let a = choose(&owner, &a, json!([])).await.unwrap();
    let b = server(&owner, &b["id"]).await;
    assert_eq!((names(&b["tools"]), &b["selection"]), (vec![], &a["selection"]));
    k.shutdown().await;
}
