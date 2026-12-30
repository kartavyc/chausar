//! Script access is an additional host limit. It is never a grant or a routine approval.
use chausar_kernel::kernel::Reach;
use chausar_kernel::{Actor, Autonomy, Clock, Code, Ctx, Role, testkit};
use chausar_providers::testkit::Scripted;
use serde_json::{Value, json};

const READ: &str = "agents.script_access";
const SET: &str = "agents.set_script_access";

async fn read(c: &Ctx, agent: &Value) -> Value {
    c.call(READ, json!({"agent_id":agent})).await.unwrap()
}

async fn change(c: &Ctx, agent: &Value, choice: &str) -> Value {
    let previous = read(c, agent).await;
    c.call(SET, json!({"previous":previous,"choice":choice})).await.unwrap()
}

#[tokio::test]
async fn inheritance_rejoin_stale_writes_and_workspace_boundaries_survive_restart() {
    let home = testkit::temp_home();
    let clock = Clock::manual(testkit::START);
    let k = testkit::open(home.clone(), clock.clone(), chausar_engine::modules());
    let c = testkit::owner(&k);
    let ws = c.workspace().unwrap().to_string();
    let agent = c.call("agents.create", json!({"name":"Fictional printer"})).await.unwrap();
    let id = &agent["id"];
    let other =
        c.call("workspaces.create", json!({"kind":"business","name":"Fictional branch"})).await.unwrap();
    let branch = k.ctx(Actor::Owner, other["id"].as_str());
    let peer = branch.call("agents.lead", json!({})).await.unwrap();
    let original = read(&c, id).await;
    assert_eq!(original["choice"], "default");
    assert_eq!(original["effective_on"], true);
    assert_eq!(branch.call(READ, json!({"agent_id":id})).await.unwrap_err().code, Code::NotFound);
    let mut swapped = original.clone();
    swapped["agent_id"] = peer["id"].clone();
    assert_eq!(
        branch.call(SET, json!({"previous":swapped,"choice":"off"})).await.unwrap_err().code,
        Code::Conflict
    );
    let stale = json!({"previous":original,"choice":"on"});
    assert_eq!(branch.call(SET, stale.clone()).await.unwrap_err().code, Code::NotFound);
    let host = read(&c, &Value::Null).await;
    assert_eq!(
        c.call(SET, json!({"previous":host,"choice":"default"})).await.unwrap_err().code,
        Code::InvalidInput
    );
    change(&c, &Value::Null, "off").await;
    assert_eq!(read(&branch, &peer["id"]).await["effective_on"], false);
    assert_eq!(c.call(SET, stale.clone()).await.unwrap_err().code, Code::Conflict);
    let pin = change(&c, id, "on").await;
    assert_eq!(pin["default_on"], false);
    assert_eq!(pin["effective_on"], true);
    change(&branch, &peer["id"], "off").await;
    change(&c, &Value::Null, "on").await;
    assert_eq!(read(&branch, &peer["id"]).await["effective_on"], false);
    change(&c, id, "default").await;
    assert_eq!(c.call(SET, stale).await.unwrap_err().code, Code::Conflict);
    change(&branch, &Value::Null, "off").await;
    assert_eq!(read(&c, id).await["effective_on"], false);
    let fresh = c.call("agents.create", json!({"name":"Fictional folder"})).await.unwrap();
    assert_eq!(read(&c, &fresh["id"]).await["effective_on"], false);
    for op in ["settings.get", "settings.set"] {
        let mut input = json!({"key":"account:script_access"});
        if op == "settings.set" {
            input["value"] = json!({});
        }
        assert_eq!(c.call(op, input).await.unwrap_err().code, Code::NotFound);
    }
    drop((c, branch));
    k.shutdown().await;
    drop(k);
    let k = testkit::open(home, clock, chausar_engine::modules());
    let c = k.ctx(Actor::Owner, Some(&ws));
    assert_eq!(read(&c, id).await["choice"], "default");
    assert_eq!(read(&c, id).await["effective_on"], false);
    assert_eq!(read(&k.ctx(Actor::Owner, other["id"].as_str()), &peer["id"]).await["choice"], "off");
    k.shutdown().await;
}

#[tokio::test]
async fn only_direct_host_controls_the_setting_at_every_autonomy() {
    let k = testkit::open(testkit::temp_home(), Clock::System, chausar_engine::modules());
    let c = testkit::owner(&k);
    let ws = c.workspace().unwrap();
    let previous = read(&c, &Value::Null).await;
    let mut others = vec![
        c.clone().with_remote_origin(true),
        c.clone().with_device(Some("fake_paired_owner"), true),
        c.clone().with_local_script(),
        k.ctx(Actor::system("fixture"), Some(ws)),
        testkit::agent(&k, "agt_fixture"),
    ];
    for role in [Role::Member, Role::Viewer] {
        others.push(k.ctx(Actor::Person { device_id: "fake_device".into(), role }, Some(ws)));
    }
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        others.push(k.ctx(
            Actor::Workflow {
                workflow_id: "wfl_fixture".into(),
                run_id: "wfr_fixture".into(),
                step: None,
                reach: Some(Reach { autonomy, agents: vec![], tools: None, author: None }),
            },
            Some(ws),
        ));
    }
    for caller in others {
        for (op, input) in [(READ, json!({})), (SET, json!({"previous":previous,"choice":"off"}))] {
            assert!(caller.call(op, input.clone()).await.is_err());
            assert!(caller.call("tools.call", json!({"name":op,"input":input})).await.is_err());
        }
    }
    assert_eq!(read(&c, &Value::Null).await, previous);
    k.shutdown().await;
}

#[tokio::test]
async fn a_queued_local_request_cannot_revive_after_off_then_on() {
    let brain = Scripted::echo();
    let mut modules = chausar_engine::modules();
    modules.retain(|m| m.name() != "providers");
    modules.push(Box::new(chausar_providers::testkit::module(brain.clone())));
    // No worker until both owner decisions have committed.
    let k = testkit::open(testkit::temp_home(), Clock::manual(testkit::START), modules);
    let c = testkit::owner(&k);
    let target = c.call("agents.create", json!({"name":"Fictional clerk"})).await.unwrap();
    let routine = c
        .call(
            "routines.save",
            json!({
                "title":"Count samples","paused":true,"schedule":{"every":"1h"},
                "do":{"agent_id":target["id"],"prompt":"Count sample boxes."}
            }),
        )
        .await
        .unwrap();
    let script = c.clone().with_local_script();
    let request = json!({"id":routine["id"],"key":"first-batch"});
    let queued = script.call("routines.run_now", request.clone()).await.unwrap();
    change(&c, &target["id"], "off").await;
    assert_eq!(script.call("routines.run_now", request).await.unwrap()["id"], queued["id"]);
    change(&c, &target["id"], "on").await;
    k.start().await.unwrap();
    testkit::eventually("stale script start rejected", || {
        c.read(|db| {
            Ok(db
                .prepare("SELECT 1 FROM workflow_runs WHERE id=? AND state='failed'")?
                .exists([queued["id"].as_str().unwrap()])?)
        })
        .unwrap()
    })
    .await;
    assert!(brain.seen().is_empty());
    assert_eq!(
        c.read(|db| Ok(db.query_row("SELECT count(*) FROM runs", [], |r| r.get::<_, i64>(0))?)).unwrap(),
        0
    );
    k.shutdown().await;
}
