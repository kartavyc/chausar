//! Synthetic catalogues. No transport or event subscribers are needed to
//! exercise the same authorization check as a request waiting in the SDK.
use super::*;
use chausar_kernel::kernel::Reach;
use chausar_kernel::{Autonomy, Clock, Kernel, Role, testkit};
use rmcp::model::CallToolRequest;

const LIST: &str = "mcp.team_tool_policies";
const SET: &str = "mcp.set_team_tools";
const DESK: &str = "https://desk.example.invalid/mcp";

fn engine() -> Kernel {
    testkit::open(
        testkit::temp_home(),
        Clock::System,
        vec![Box::new(crate::Connect::with(vec![])), Box::new(chausar_server::ServerModule::default())],
    )
}

async fn team(owner: &Ctx, id: &str) -> [Ctx; 3] {
    let t = owner
        .call(
            "devices.team_create",
            json!({
                "id":id, "shared":{"name":format!("{id} desk")},
                "first_name":"Asha", "first":{"name":format!("{id} first")},
                "second_name":"Mira", "second":{"name":format!("{id} second")}
            }),
        )
        .await
        .unwrap();
    ["shared_id", "first_id", "second_id"]
        .map(|key| owner.k.ctx(Actor::Owner, Some(t[key].as_str().unwrap())))
}

fn catalogue(c: &Ctx, added: Value) -> McpServer {
    let id = added["id"].as_str().unwrap();
    c.write(|tx| {
        let server = get(tx, c.workspace()?, id)?;
        let tools = ["read", "write", "other"].map(|name| McpTool {
            tool: format!("mcp.{}.{name}", server.name),
            name: name.into(),
            description: name.into(),
            input_schema: json!({"type":"object"}),
            output_schema: None,
            hint: None,
            effect: Effect::Send,
            classified: false,
            access_id: Some(new_id("access")),
            definition: String::new(),
        });
        tx.execute("UPDATE mcp_servers SET tools=? WHERE id=?", params![catalog::checked(&tools)?, id])?;
        tx.advance::<McpServerMachine>(id, McpServerEvent::Connect, None)?;
        get(tx, c.workspace()?, id)
    })
    .unwrap()
}

async fn desk(c: &Ctx) -> McpServer {
    let input = json!({"name":"Desk","transport":{"kind":"http","url":DESK}});
    catalogue(c, c.call("mcp.add", input).await.unwrap())
}

async fn install(c: &Ctx) -> McpServer {
    let offered = c.call("mcp.offered", json!({})).await.unwrap();
    let input = json!({"id":offered[0]["id"],"grant":offered[0]["grant"]});
    catalogue(c, c.call("mcp.offer_set_up", input).await.unwrap())
}

fn chosen(t: &McpTool) -> Value {
    json!({"name":t.name, "definition":t.definition})
}

fn change(policy: &Value, tools: Value) -> Value {
    json!({"team_id":policy["team_id"],"id":policy["id"],"seen":policy["version"],"tools":tools})
}

fn names(c: &Ctx, s: &McpServer) -> Vec<String> {
    let now = c.read(|db| get(db, c.workspace()?, &s.id)).unwrap();
    now.tools.into_iter().map(|t| t.name).collect()
}

#[tokio::test]
async fn offer_and_team_together_bound_existing_accounts_pending_sends_and_later_installs() {
    let k = engine();
    let owner = testkit::owner(&k);
    let [shared, first, second] = team(&owner, "fixture-one").await;
    let [other, _, _] = team(&owner, "fixture-two").await;
    let source = desk(&owner).await;
    let [read, write, extra] = [0, 1, 2].map(|n| chosen(&source.tools[n]));
    let offer = owner.call("mcp.offer_create",json!({
        "id":source.id,"tools":[read,write],
        "workspaces":[shared.workspace().unwrap(),first.workspace().unwrap(),second.workspace().unwrap(),other.workspace().unwrap()]
    })).await.unwrap();
    let a = install(&shared).await;
    let b = install(&first).await;
    let outside = install(&other).await;
    let independent = desk(&first).await;
    let local = first.call("mcp.select_tools", json!({"id":b.id,"tools":[write]})).await.unwrap();
    let named = catalogue(
        &first,
        first
            .call(
                "mcp.add_account",
                json!({
                    "id":b.id,"label":"One","token":"fixture"
                }),
            )
            .await
            .unwrap(),
    );
    assert_eq!(names(&first, &named), ["write"]);
    let pending = dispatch::Pending::new(&first, &named, &named.tools[0]);
    let mut request = CallToolRequest::new(CallToolRequestParams::new("write"));
    pending.attach(&mut request);

    let before = &shared.call(LIST, json!({})).await.unwrap()[0];
    assert_eq!(before["id"], offer["id"]);
    assert!(before["selected"].is_null());
    assert_eq!(owner.call(LIST, json!({})).await.unwrap(), json!([]));
    assert_eq!(other.call(SET, change(before, json!([]))).await.unwrap_err().code, Code::NotFound);
    for bad in [extra, json!({"name":"read","definition":"unknown"})] {
        assert_eq!(shared.call(SET, change(before, json!([bad]))).await.unwrap_err().code, Code::Conflict);
    }
    let limited = first.call(SET, change(before, json!([read, read]))).await.unwrap();
    assert_eq!(limited["selected"], json!([read]));
    assert_eq!(shared.call(SET, change(before, Value::Null)).await.unwrap_err().code, Code::Conflict);
    let mut missing = change(&limited, Value::Null);
    missing.as_object_mut().unwrap().remove("tools");
    assert!(shared.call(SET, missing).await.is_err());
    assert_eq!(
        request
            .extensions
            .get::<dispatch::Handoff>()
            .unwrap()
            .check(rmcp::model::RequestId::Number(1))
            .unwrap_err()
            .code,
        Code::Denied
    );
    assert_eq!(pending.rejection().unwrap().code, Code::Denied);
    assert_eq!(names(&shared, &a), ["read"]);
    assert!(names(&first, &b).is_empty());
    assert!(names(&first, &named).is_empty());
    assert_eq!(names(&first, &independent), ["read", "write", "other"]);
    assert_eq!(names(&owner, &source), ["read", "write", "other"]);
    assert_eq!(names(&other, &outside), ["read", "write"]);
    assert_eq!(owner.call("mcp.offers", json!({})).await.unwrap()[0]["tools"], offer["tools"]);
    assert_eq!(second.call("mcp.offered", json!({})).await.unwrap()[0]["tools"].as_array().unwrap().len(), 1);
    let later = install(&second).await;
    assert_eq!(names(&second, &later), ["read"]);
    let agent = k.ctx(Actor::Agent { agent_id: "desk".into(), run_id: "run".into() }, first.workspace().ok());
    let visible = agent.call("mcp.list", json!({})).await.unwrap();
    let account = visible.as_array().unwrap().iter().find(|s| s["id"] == named.id).unwrap();
    assert!(account.get("selection").is_none() && account.get("not_offered").is_none());
    assert!(agent.tool(&named.tools[0].tool).await.is_err());
    assert!(k.tools(&agent).await.unwrap().iter().all(|t| t.name != named.tools[0].tool));

    let none = shared.call(SET, change(&limited, json!([]))).await.unwrap();
    assert!(names(&shared, &a).is_empty());
    let peer = &other.call(LIST, json!({})).await.unwrap()[0];
    assert!(peer["selected"].is_null());
    other.call(SET, change(peer, json!([write]))).await.unwrap();
    assert_eq!(names(&other, &outside), ["write"]);
    assert!(names(&second, &later).is_empty());
    assert_eq!(first.call(SET, change(&none, Value::Null)).await.unwrap_err().code, Code::Conflict);
    let current = &second.call(LIST, json!({})).await.unwrap()[0];
    let reset = second.call(SET, change(current, Value::Null)).await.unwrap();
    assert!(reset["selected"].is_null());
    assert_eq!(names(&shared, &a), ["read", "write"]);
    assert_eq!(names(&first, &named), ["write"]);
    assert_eq!(names(&other, &outside), ["write"]);
    let restored = first.read(|db| get(db, first.workspace()?, &b.id)).unwrap();
    assert_eq!(json!(restored.selection), local["selection"]);
    // A broken envelope must never become the original, unrestricted offer.
    k.db()
        .write(|tx| {
            tx.execute("UPDATE mcp_offers SET tools=json_set(tools,'$.teams',null)", [])?;
            Ok(())
        })
        .unwrap();
    assert!(names(&shared, &a).is_empty() && names(&other, &outside).is_empty());
    assert_eq!(shared.call(LIST, json!({})).await.unwrap(), json!([]));
    k.shutdown().await;
}

#[tokio::test]
async fn only_a_current_owner_can_view_or_change_the_team_selection() {
    let k = engine();
    let owner = testkit::owner(&k);
    let [room, _, _] = team(&owner, "team-authority").await;
    let ws = room.workspace().unwrap();
    let source = desk(&owner).await;
    owner
        .call(
            "mcp.offer_create",
            json!({
                "id":source.id,"tools":[chosen(&source.tools[0])],"workspaces":[ws]
            }),
        )
        .await
        .unwrap();
    let policy = &room.call(LIST, json!({})).await.unwrap()[0];
    let input = change(policy, json!([]));
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES
            ('fixture','Owner','owner','fixture-device',0,'*')",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let paired = room.clone().with_device(Some("fixture"), true);
    assert_eq!(paired.call(LIST, json!({})).await.unwrap()[0], *policy);
    k.db()
        .write(|tx| {
            tx.execute("UPDATE devices SET revoked_at=1 WHERE id='fixture'", [])?;
            Ok(())
        })
        .unwrap();
    let mut callers = vec![
        paired,
        k.ctx(Actor::Person { device_id: "member".into(), role: Role::Member }, Some(ws)),
        k.ctx(Actor::Agent { agent_id: "desk".into(), run_id: "run".into() }, Some(ws)),
        k.ctx(Actor::system("fixture"), Some(ws)),
    ];
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        callers.push(k.ctx(
            Actor::Workflow {
                workflow_id: "test".into(),
                run_id: "test".into(),
                step: None,
                reach: Some(Reach { autonomy, agents: vec![], tools: None, author: None }),
            },
            Some(ws),
        ));
    }
    for c in callers {
        for (op, args) in [(LIST, json!({})), (SET, input.clone())] {
            assert!(c.call(op, args.clone()).await.is_err());
            assert!(c.call("tools.call", json!({"name":op,"input":args})).await.is_err());
        }
    }
    assert_eq!(room.call(LIST, json!({})).await.unwrap(), json!([policy]));
    assert_eq!(room.call("approvals.list", json!({})).await.unwrap(), json!([]));
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn tightening_retires_live_sessions_and_rediscovery_cannot_expand_the_offer() {
    let k = engine();
    let owner = testkit::owner(&k);
    let [shared, first, _] = team(&owner, "team-discovery").await;
    let dir = tempfile::tempdir().unwrap();
    let listing = dir.path().join("tools.json");
    let log = dir.path().join("calls.log");
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/mcp_shelf.py");
    let tool = |name: &str, description: &str| json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":{}}});
    let original = json!({"tools":[tool("lookup","Lookup"),tool("post","Post")]});
    std::fs::write(&listing, original.to_string()).unwrap();
    let added = owner
        .call(
            "mcp.add",
            json!({
                "name":"Shelf","transport":{"kind":"stdio","command":"python3","args":[script,listing,log]}
            }),
        )
        .await
        .unwrap();
    let h = hub(&owner).unwrap();
    let source = refresh(&owner, &h, added["id"].as_str().unwrap()).await.unwrap();
    let tools: Vec<_> = source.tools.iter().map(chosen).collect();
    owner
        .call(
            "mcp.offer_create",
            json!({
                "id":source.id,"tools":tools,"workspaces":[first.workspace().unwrap()]
            }),
        )
        .await
        .unwrap();
    let offer = &first.call("mcp.offered", json!({})).await.unwrap()[0];
    let setup =
        first.call("mcp.offer_set_up", json!({"id":offer["id"],"grant":offer["grant"]})).await.unwrap();
    let installed = refresh(&first, &h, setup["id"].as_str().unwrap()).await.unwrap();
    first.call("mcp.shelf.post", json!({})).await.unwrap();
    let session = h.mcp.client(&first, &installed).await.unwrap();
    let unrelated = h.mcp.client(&owner, &source).await.unwrap();
    let policy = &shared.call(LIST, json!({})).await.unwrap()[0];
    shared.call(SET, change(policy, json!([tools[0]]))).await.unwrap();
    assert!(session.is_closed());
    assert!(!unrelated.is_closed());
    assert_eq!(first.call("mcp.shelf.post", json!({})).await.unwrap_err().code, Code::Denied);
    first.call("mcp.shelf.lookup", json!({})).await.unwrap();
    std::fs::write(&listing, json!({"tools":[tool("lookup","Changed"),tool("new","New")]}).to_string())
        .unwrap();
    let changed = refresh(&first, &h, &installed.id).await.unwrap();
    assert!(changed.tools.is_empty());
    for name in ["mcp.shelf.lookup", "mcp.shelf.new"] {
        assert_eq!(call_tool(&first, &h, name, json!({})).await.unwrap_err().code, Code::Denied);
    }
    std::fs::write(&listing, original.to_string()).unwrap();
    let back = refresh(&first, &h, &installed.id).await.unwrap();
    assert_eq!(names(&first, &back), ["lookup"]);
    assert_eq!(std::fs::read_to_string(log).unwrap(), "post\nlookup\n");
    k.shutdown().await;
}
