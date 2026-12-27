use super::{call, engine, pair};
use chausar_kernel::{Actor, Autonomy, Ctx, Module, Reach, Setup, testkit};
use chausar_server::{ServerModule, devices::Sessions};
use serde_json::{Value, json};

const ORIGIN: &str = "chrome-extension://dlafggcplmhdoobgmfgjbojhgldjjabj";
const READ: &str = "devices.chrome_access";
const SET: &str = "devices.set_chrome_access";

async fn switch(c: &Ctx, enabled: bool) -> Value {
    let permission = c.call(READ, json!({})).await.unwrap();
    c.call(SET, json!({"enabled":enabled,"revision":permission["revision"]})).await.unwrap()
}

async fn panel(url: &str, path: &str, token: &str, input: Value) -> (u16, Value) {
    let response = reqwest::Client::new()
        .post(format!("{url}/api/{path}"))
        .header("origin", ORIGIN)
        .bearer_auth(token)
        .json(&input)
        .send()
        .await
        .unwrap();
    (response.status().as_u16(), response.json().await.unwrap())
}

#[tokio::test]
async fn only_the_direct_owner_can_enable_chrome_and_issue_its_codes() {
    let (k, url, owner) = engine().await;
    let c = testkit::owner(&k);
    let ws = testkit::first_workspace(&k);
    let initial = c.call(READ, json!({})).await.unwrap();
    assert_eq!(initial["enabled"], false);
    let enable = json!({"enabled":true,"revision":initial["revision"]});
    let issue = json!({"chrome_grant":initial["revision"],"workspaces":[ws]});
    assert!(c.call("devices.pair_start", issue).await.is_err());
    for header in ["x-forwarded-for", "via", "x-chausar-relay"] {
        let response = reqwest::Client::new()
            .post(format!("{url}/api/op/{SET}"))
            .header(header, "local")
            .bearer_auth(&owner)
            .json(&enable)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 403);
    }
    let p = c.call("devices.pair_start", json!({"role":"owner"})).await.unwrap();
    let (_, device) = pair(&url, p["code"].as_str().unwrap()).await;
    let paired = device["ok"]["token"].as_str().unwrap();
    assert_eq!(call(&url, paired, READ, json!({})).await.1["ok"], Value::Null);
    assert_eq!(call(&url, paired, SET, enable.clone()).await.0, 403);
    assert_eq!(call(&url, paired, "settings.set", json!({"key":"chrome_access","value":true})).await.0, 200);
    assert_eq!(c.call(READ, json!({})).await.unwrap(), initial);
    let access = switch(&c, true).await;
    let code = json!({"chrome_grant":access["revision"],"workspaces":[ws]});
    assert_eq!(call(&url, paired, "devices.pair_start", code.clone()).await.0, 403);
    assert!(c.clone().with_remote_origin(true).call("devices.pair_start", code).await.is_err());
    for invalid in [
        json!({"role":"owner","workspaces":[ws]}),
        json!({"role":"viewer","workspaces":[ws]}),
        json!({"every":true}),
        json!({"workspaces":[ws,ws]}),
    ] {
        let mut input = invalid;
        input["chrome_grant"] = access["revision"].clone();
        assert!(c.call("devices.pair_start", input).await.is_err());
    }
    switch(&c, false).await;
    assert!(c.call(SET, enable).await.is_err(), "a delayed click cannot undo revocation");
    k.shutdown().await;
}

#[tokio::test]
async fn disabled_panels_lose_connections_tokens_and_codes_across_workspaces() {
    let (k, url, _) = engine().await;
    let c = testkit::owner(&k);
    let ws = testkit::first_workspace(&k);
    let other =
        c.call("workspaces.create", json!({"name":"Fictional press","kind":"business"})).await.unwrap();
    let ordinary = c.call("devices.pair_start", json!({"workspaces":[ws]})).await.unwrap();
    let exchange = |code: &Value| json!({"code":code,"panel_protocol":1,"platform":"Phone"});
    assert_eq!(panel(&url, "pair", "", exchange(&ordinary["code"])).await.0, 404);
    let access = switch(&c, true).await;
    assert_eq!(panel(&url, "pair", "", exchange(&ordinary["code"])).await.0, 404);
    let (_, phone) = pair(&url, ordinary["code"].as_str().unwrap()).await;
    let phone = phone["ok"]["token"].as_str().unwrap();
    assert_eq!(panel(&url, "op/workspaces.list", phone, json!({})).await.0, 401);
    let issue = |workspace: &str| json!({"chrome_grant":access["revision"],"workspaces":[workspace]});
    let sessions = k.ext::<Sessions>().unwrap();
    let mut panels = vec![];
    for space in [ws.as_str(), other["id"].as_str().unwrap()] {
        let invitation = c.call("devices.pair_start", issue(space)).await.unwrap();
        assert!(invitation["url"].is_null() && invitation["qr_svg"].is_null());
        let code = &invitation["code"];
        assert_eq!(pair(&url, code.as_str().unwrap()).await.0, 404);
        assert_eq!(panel(&url, "pair", "", json!({"code":code})).await.0, 404);
        let (status, response) = panel(&url, "pair", "", exchange(code)).await;
        assert_eq!(status, 200);
        let id = response["ok"]["device_id"].as_str().unwrap();
        let token = response["ok"]["token"].as_str().unwrap();
        assert_eq!(call(&url, token, "workspaces.list", json!({})).await.0, 401);
        let (status, rooms) = panel(&url, "op/workspaces.list", token, json!({})).await;
        assert_eq!(status, 200);
        assert_eq!(rooms["ok"][0]["id"], space);
        assert_eq!(rooms["ok"].as_array().unwrap().len(), 1);
        let waiting = reqwest::Client::new()
            .post(format!("{url}/api/op/agents.list"))
            .header("origin", ORIGIN)
            .header("x-chausar-workspace", space)
            .bearer_auth(token)
            .json(&json!({}))
            .send();
        let running = tokio::spawn(waiting);
        testkit::eventually("panel read in flight", || sessions.count(id) == 1 || running.is_finished())
            .await;
        assert!(!running.is_finished());
        panels.push((token.to_owned(), running));
    }
    let next = c.call("devices.pair_start", issue(&ws)).await.unwrap();
    let other_invite = c.call("devices.pair_start", json!({"workspaces":[ws]})).await.unwrap();
    switch(&c, false).await;
    let pending = c.call("devices.pairings", json!({})).await.unwrap();
    assert_eq!(pending.as_array().unwrap().len(), 1);
    assert_eq!(pending[0]["id"], other_invite["id"]);
    for (token, running) in &mut panels {
        let response =
            tokio::time::timeout(std::time::Duration::from_secs(2), running).await.unwrap().unwrap().unwrap();
        assert_eq!(response.status(), 401);
        assert_eq!(panel(&url, "op/workspaces.list", token, json!({})).await.0, 401);
    }
    assert_eq!(call(&url, phone, "workspaces.list", json!({})).await.0, 200);
    let fresh = switch(&c, true).await;
    assert_ne!(fresh, access);
    assert!(c.call("devices.pair_start", issue(&ws)).await.is_err());
    assert_eq!(panel(&url, "pair", "", exchange(&next["code"])).await.0, 404);
    for (token, _) in panels {
        assert_eq!(panel(&url, "op/workspaces.list", &token, json!({})).await.0, 401);
    }
    k.shutdown().await;
}

struct Level(Autonomy);
impl Module for Level {
    fn name(&self) -> &'static str {
        "fictional"
    }
    fn register(&self, setup: &mut Setup) {
        let level = self.0;
        setup.autonomy(move |_, _, _| Ok(level));
    }
}

#[tokio::test]
async fn automation_never_grants_access_at_any_level() {
    use Autonomy::*;
    for level in [Suggest, Prepare, WithinLimits, Autonomous] {
        let k = testkit::kernel(vec![Box::new(ServerModule::default()), Box::new(Level(level))]).await;
        let c = testkit::owner(&k);
        let ws = testkit::first_workspace(&k);
        let workflow = Actor::Workflow {
            workflow_id: "fiction".into(),
            run_id: "run".into(),
            step: None,
            reach: Some(Reach { autonomy: level, agents: vec![], tools: None, author: None }),
        };
        let actors = [testkit::agent(&k, "fiction"), k.ctx(workflow, Some(&ws))];
        let initial = c.call(READ, json!({})).await.unwrap();
        for actor in &actors {
            assert!(actor.call(SET, json!({"enabled":true,"revision":initial["revision"]})).await.is_err());
        }
        assert_eq!(c.call(READ, json!({})).await.unwrap(), initial);
        let access = switch(&c, true).await;
        for actor in actors {
            assert!(
                actor
                    .call("devices.pair_start", json!({"chrome_grant":access["revision"],"workspaces":[ws]}))
                    .await
                    .is_err()
            );
        }
        assert_eq!(c.call("devices.pairings", json!({})).await.unwrap(), json!([]));
        k.shutdown().await;
    }
}

#[tokio::test]
async fn ordinary_restart_keeps_the_choice_but_a_copy_of_the_database_does_not() {
    let home = testkit::temp_home();
    let copy = testkit::temp_home();
    let open = |home| {
        testkit::open(
            home,
            chausar_kernel::Clock::manual(testkit::START),
            vec![Box::new(ServerModule::default())],
        )
    };
    let k = open(home.clone());
    k.start().await.unwrap();
    let granted = switch(&testkit::owner(&k), true).await;
    k.shutdown().await;
    assert!(k.db().close(std::time::Duration::from_secs(5)));

    let k = open(home);
    k.start().await.unwrap();
    assert_eq!(testkit::owner(&k).call(READ, json!({})).await.unwrap(), granted);
    std::fs::create_dir_all(copy.root()).unwrap();
    k.db().backup_to(&copy.root().join("chausar.sqlite")).unwrap();
    k.shutdown().await;
    let restored = open(copy);
    restored.start().await.unwrap();
    let status = restored.ctx(Actor::Owner, None).call(READ, json!({})).await.unwrap();
    assert_eq!(status["enabled"], false);
    restored.shutdown().await;
}

#[test]
fn upgrade_disconnects_legacy_panels_and_expires_their_codes() {
    let db = chausar_kernel::rusqlite::Connection::open_in_memory().unwrap();
    db.execute_batch(include_str!("../../src/server.sql")).unwrap();
    db.execute_batch("INSERT INTO devices(id,name,role,platform,token_hash,created_at)
        VALUES ('one','Renamed','member','Chrome panel','fiction1',1),('two','Phone','member','Phone','fiction2',1);
        INSERT INTO pairings(id,code_hash,name,role,expires_at,created_at)
        VALUES('a','fiction3','Chrome · Studio','member',100,1),('b','fiction4','Phone','member',100,1);").unwrap();
    db.execute_batch(include_str!("../../src/server_9.sql")).unwrap();
    let left = |sql| db.query_row(sql, [], |r| r.get::<_, String>(0)).unwrap();
    assert_eq!(left("SELECT group_concat(id) FROM devices WHERE revoked_at IS NULL"), "two");
    assert_eq!(left("SELECT group_concat(id) FROM pairings WHERE expires_at>0"), "b");
}
