//! No sign-in or remote services. The already-running stdio fixture records every actual call.
use chausar_kernel::kernel::Reach;
use chausar_kernel::{Actor, Autonomy, Clock, Code, Ctx, Role, testkit};
use serde_json::{Value, json};

const GET: &str = "devices.team_integration_policy";
const SET: &str = "devices.set_team_integration_policy";
const LOOKUP: &str = "mcp.shelf.lookup";

async fn team(owner: &Ctx, name: &str) -> [String; 4] {
    let team = owner
        .call(
            "devices.team_create",
            json!({
                "id": format!("team-{name}"), "shared": {"name": format!("{name} shared")},
                "first_name": "Asha", "first": {"name": format!("{name} first")},
                "second_name": "Mira", "second": {"name": format!("{name} second")},
            }),
        )
        .await
        .unwrap();
    ["id", "shared_id", "first_id", "second_id"].map(|key| team[key].as_str().unwrap().into())
}

fn change(team: &str, allowed: bool) -> Value {
    json!({"team_id":team,"allow_personal_integrations":allowed})
}

async fn refused(c: &Ctx, name: &str, input: Value) {
    for (name, input) in [(name, input.clone()), ("tools.call", json!({"name":name,"input":input}))] {
        let error = c.call(name, input).await.unwrap_err();
        assert_eq!(error.code, Code::Denied, "{name}: {error:?}");
    }
}

fn remote(origin: &str) -> Value {
    json!({"name":"Fictional plugin", "origin":origin, "transport":{"kind":"http","url":"https://plugin.example.test/mcp"}})
}

#[tokio::test(flavor = "multi_thread")]
async fn saved_integrations_stop_even_with_a_live_process_and_recover() {
    // Do not start subscribers. Calls must deny after the policy commits even
    // when the old transport is still cached and no refresh event has run.
    let k = testkit::open(testkit::temp_home(), Clock::System, chausar_engine::modules());
    let local = testkit::owner(&k);
    let [id, shared, first, second] = team(&local, "workshop").await;
    let [other_id, other, _, _] = team(&local, "studio").await;
    let share = k.ctx(Actor::Owner, Some(&shared));
    let personal = k.ctx(Actor::Owner, Some(&first));
    let private = k.ctx(Actor::Owner, Some(&second));
    let other_team = k.ctx(Actor::Owner, Some(&other));
    assert!(local.call(GET, json!({})).await.unwrap().is_null());
    assert_eq!(personal.call(GET, json!({})).await.unwrap(), change(&id, true));

    let dir = k.home().root().join("test-fixtures");
    std::fs::create_dir(&dir).unwrap();
    let listing = dir.join("listing.json");
    let log = dir.join("calls.log");
    std::fs::write(&log, "").unwrap();
    std::fs::write(
        &listing,
        json!({"tools":[{
            "name":"lookup", "description":"Look up test data",
            "inputSchema":{"type":"object","properties":{}}
        }]})
        .to_string(),
    )
    .unwrap();
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../connect/tests/fixtures/mcp_shelf.py");
    let settings = dir.join("settings.json");
    // The API helper also imports a stdio server with the legacy import:file origin.
    std::fs::write(
        &settings,
        json!({"mcpServers": {"Shelf": {
            "command":"python3", "args":[script,listing,log]
        }}})
        .to_string(),
    )
    .unwrap();
    personal.call("mcp.import", json!({"path":settings})).await.unwrap();
    let server_id = personal.call("mcp.list", json!({})).await.unwrap()[0]["id"].clone();
    personal.call("mcp.test", json!({"id":server_id})).await.unwrap();
    personal.call("mcp.classify", json!({"id":server_id,"tool":"lookup","effect":"fetch"})).await.unwrap();
    let saved = personal.call("mcp.list", json!({})).await.unwrap()[0].clone();
    assert_eq!(saved["origin"], "import:file");
    let tool = personal.tool(LOOKUP).await.unwrap();
    personal.call(&tool.name, json!({})).await.unwrap();

    let plugin = private.call("mcp.add", remote("import:plugin")).await.unwrap();
    let named =
        private.call("mcp.add_account", json!({"id":plugin["id"],"label":"Test account"})).await.unwrap();
    let ordinary = share.call("mcp.add", remote("owner")).await.unwrap();
    let offer =
        local.call("mcp.add", json!({"name":"Shared shelf","transport":saved["transport"]})).await.unwrap();
    let offer = local.call("mcp.test", json!({"id":offer["id"]})).await.unwrap();
    local
        .call(
            "mcp.offer_create",
            json!({"id":offer["id"],"workspaces":[shared],
        "tools":[{"name":"lookup", "definition":offer["tools"][0]["definition"]}]}),
        )
        .await
        .unwrap();
    let offered = share.call("mcp.offered", json!({})).await.unwrap()[0].clone();

    assert_eq!(share.call(SET, change(&id, false)).await.unwrap(), change(&id, false));
    for c in [&share, &personal, &private] {
        assert_eq!(c.call(GET, json!({})).await.unwrap(), change(&id, false));
        refused(c, "mcp.add", remote("offered")).await;
        refused(c, "mcp.import", json!({"path":settings})).await;
    }
    assert_eq!(other_team.call(GET, json!({})).await.unwrap(), change(&other_id, true));
    local.call("mcp.add", remote("owner")).await.unwrap();
    other_team.call("mcp.add", remote("owner")).await.unwrap();
    assert_eq!(share.call(SET, change(&other_id, false)).await.unwrap_err().code, Code::NotFound);
    assert!(k.tools(&personal).await.unwrap().iter().all(|t| t.name != LOOKUP));
    refused(&personal, &tool.name, json!({})).await;
    let hub = k.ext::<chausar_connect::Hub>().unwrap();
    assert_eq!(
        chausar_connect::mcp::call_tool(&personal, &hub, &tool.name, json!({})).await.unwrap_err().code,
        Code::Denied
    );
    for (name, input) in [
        ("mcp.test", json!({"id":server_id})),
        ("mcp.set_enabled", json!({"id":server_id,"enabled":true})),
        ("mcp.classify", json!({"id":server_id,"tool":"lookup","effect":"read"})),
        ("mcp.select_tools", json!({"id":server_id,"tools":[]})),
        ("mcp.resources", json!({"id":server_id})),
        ("mcp.remove", json!({"id":server_id})),
        ("mcp.offer_create", json!({"id":server_id,"tools":[],"workspaces":[shared]})),
    ] {
        refused(&personal, name, input).await;
    }
    refused(&share, "mcp.test", json!({"id":ordinary["id"]})).await;
    refused(&private, "mcp.sign_in", json!({"id":plugin["id"]})).await;
    refused(&private, "mcp.client_set", json!({"id":named["id"],"client_id":"fixture"})).await;
    refused(&private, "mcp.add_account", json!({"id":plugin["id"],"label":"Another"})).await;
    refused(&private, "mcp.event_types", json!({"id":plugin["id"]})).await;
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let workflow = k.ctx(
            Actor::Workflow {
                workflow_id: "workflow_fixture".into(),
                run_id: "run_fixture".into(),
                step: None,
                reach: Some(Reach { autonomy, agents: vec![], tools: None, author: None }),
            },
            Some(&first),
        );
        refused(&workflow, LOOKUP, json!({})).await;
        refused(&workflow, SET, change(&id, true)).await;
    }
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "lookup\n");
    let paused = personal.call("mcp.list", json!({})).await.unwrap()[0].clone();
    assert_eq!(paused["restricted"], true);
    assert_eq!(paused["tools"], saved["tools"]);
    assert_eq!(paused["transport"], saved["transport"]);
    assert_eq!(paused["enabled"], saved["enabled"]);

    let shared_server =
        share.call("mcp.offer_set_up", json!({"id":offered["id"],"grant":offered["grant"]})).await.unwrap();
    let ready = share.call("mcp.test", json!({"id":shared_server["id"]})).await.unwrap();
    assert_eq!(ready["restricted"], false);
    share.call(ready["tools"][0]["tool"].as_str().unwrap(), json!({})).await.unwrap();
    private.call(SET, change(&id, true)).await.unwrap();
    personal.call(LOOKUP, json!({})).await.unwrap();
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "lookup\nlookup\nlookup\n");
    let restored = personal.call("mcp.list", json!({})).await.unwrap()[0].clone();
    // Restoring access restores the installation, never an old confirmation.
    let previous = saved["removal_review"].as_str().unwrap();
    let current = restored["removal_review"].as_str().unwrap();
    assert_ne!(previous, current);
    let mut expected = saved.clone();
    expected["removal_review"] = json!(current);
    assert_eq!(restored, expected);
    let stale = personal.call("mcp.remove", json!({"id":server_id,"review":previous})).await.unwrap_err();
    assert_eq!(stale.code, Code::Conflict);
    assert_eq!(personal.call("mcp.list", json!({})).await.unwrap()[0], restored);
    k.shutdown().await;
    std::fs::remove_dir_all(k.home().root()).unwrap();
}

#[tokio::test]
async fn only_a_current_owner_can_change_the_policy() {
    let k = testkit::open(testkit::temp_home(), Clock::System, chausar_engine::modules());
    let [id, ws, _, _] = team(&testkit::owner(&k), "authority").await;
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES
            ('member','Fixture member','member','fixture-member',0,?),
            ('owner','Fixture owner','owner','fixture-owner',0,'*')",
                [json!([ws]).to_string()],
            )?;
            Ok(())
        })
        .unwrap();
    for actor in [
        Actor::Person { device_id: "member".into(), role: Role::Member },
        Actor::Agent { agent_id: "agent_fixture".into(), run_id: "run_fixture".into() },
        Actor::system("policy-fixture"),
    ] {
        let ctx = k.ctx(actor, Some(&ws));
        refused(&ctx, GET, json!({})).await;
        refused(&ctx, SET, change(&id, false)).await;
    }
    let owner = k.ctx(Actor::Owner, Some(&ws)).with_device(Some("owner"), true);
    owner.call(SET, change(&id, false)).await.unwrap();
    k.db()
        .write(|tx| {
            tx.execute("UPDATE devices SET role='member' WHERE id='owner'", [])?;
            Ok(())
        })
        .unwrap();
    refused(&owner, SET, change(&id, true)).await;
    assert_eq!(k.ctx(Actor::Owner, Some(&ws)).call(GET, json!({})).await.unwrap(), change(&id, false));
    k.shutdown().await;
    std::fs::remove_dir_all(k.home().root()).unwrap();
}
