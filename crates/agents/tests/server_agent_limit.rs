mod common;

use chausar_kernel::{Actor, Code, Error, Role};
use chausar_providers::testkit::Scripted;
use common::{Desk, id};
use serde_json::{Value, json};

const READ: &str = "agents.server_limit";
const SAVE: &str = "agents.set_server_limit";

fn limit(limit: Option<i64>, expected: Option<i64>) -> Value {
    json!({"limit":limit,"expected_limit":expected})
}

fn full(error: Error) {
    assert_eq!(error.code, Code::Conflict, "{error:?}");
    assert_eq!(error.message, "This server has reached its agent limit.");
    assert!(error.detail.is_none() && error.data.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_owner_can_set_a_valid_limit_and_reset_it_after_restart() {
    let d = Desk::new(Scripted::echo()).await;
    assert_eq!(d.ok(READ, json!({})).await, json!({"limit":null,"default_limit":100,"agent_count":1}));
    for n in [json!(-1), json!(0), json!(501), json!(1.5), json!("25")] {
        assert_eq!(d.call(SAVE, json!({"limit":n})).await.unwrap_err().code, Code::InvalidInput);
    }
    assert_eq!(d.ok(SAVE, limit(Some(500), None)).await["limit"], 500);
    assert_eq!(d.call(SAVE, limit(Some(1), None)).await.unwrap_err().code, Code::Conflict);
    for actor in [
        Actor::Person { device_id: "fixture-member".into(), role: Role::Member },
        Actor::Person { device_id: "fixture-viewer".into(), role: Role::Viewer },
        Actor::Agent { agent_id: id(&d.ok("agents.lead", json!({})).await), run_id: "fixture-run".into() },
        Actor::System { name: "fixture".into() },
    ] {
        let scoped = d.owner().with_actor(actor);
        assert!(scoped.call(READ, json!({})).await.is_err());
        assert!(scoped.call(SAVE, limit(None, Some(500))).await.is_err());
    }
    for (op, input) in
        [("settings.get", json!({"key":READ})), ("settings.set", json!({"key":READ,"value":501}))]
    {
        assert_eq!(d.call(op, input).await.unwrap_err().code, Code::NotFound);
    }
    let d = d.restart().await;
    assert_eq!(d.ok(READ, json!({})).await["limit"], 500);
    assert_eq!(d.ok(SAVE, limit(None, Some(500))).await["limit"], Value::Null);
    assert_eq!(d.restart().await.ok(READ, json!({})).await["default_limit"], 100);
}

#[tokio::test(flavor = "multi_thread")]
async fn capacity_spans_workspaces_and_archived_agents_and_rolls_back_a_bulk_import() {
    let d = Desk::new(Scripted::echo()).await;
    let worker = d.ok("agents.create", json!({"name":"Gardener"})).await;
    let copy = json!({"id":worker["id"]});
    let home = d.owner();
    let other = id(&d.ok("workspaces.create", json!({"name":"Orchard","kind":"business"})).await);
    let remote = d.k.ctx(Actor::Owner, Some(&other));
    assert_eq!(d.ok(SAVE, limit(Some(1), None)).await["agent_count"], 3);
    assert_eq!(home.call("agents.archive", copy.clone()).await.unwrap()["state"], "archived");
    assert_eq!(d.ok(READ, json!({})).await["agent_count"], 3);
    assert_eq!(home.call("agents.restore", copy.clone()).await.unwrap()["state"], "active");
    assert_eq!(remote.call("agents.lead", json!({})).await.unwrap()["lead"], true);
    full(remote.call("agents.create", json!({"name":"Extra"})).await.unwrap_err());
    full(home.call("agents.duplicate", copy.clone()).await.unwrap_err());
    full(d.call("workspaces.create", json!({"name":"No room","kind":"business"})).await.unwrap_err());
    assert_eq!(d.ok("workspaces.list", json!({})).await.as_array().unwrap().len(), 2);

    let bundle = json!({"bundle":{"format":"chausar.agents/1","agents":[
        {"agent":{"name":"Waterer"}},{"agent":{"name":"Planter"}}
    ]}});
    d.ok(SAVE, limit(Some(4), Some(1))).await;
    full(remote.call("agents.import", bundle.clone()).await.unwrap_err());
    assert_eq!(remote.call("agents.list", json!({})).await.unwrap().as_array().unwrap().len(), 1);
    assert_eq!(d.ok(READ, json!({})).await["agent_count"], 3);
    home.call("agents.remove", copy).await.unwrap();
    assert_eq!(remote.call("agents.import", bundle).await.unwrap()["agents"].as_array().unwrap().len(), 2);
    assert_eq!(d.ok(READ, json!({})).await["agent_count"], 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_last_slot_is_atomic_and_startup_can_restore_a_reserved_lead() {
    let d = Desk::new(Scripted::echo()).await;
    let other = id(&d.ok("workspaces.create", json!({"name":"Workshop","kind":"business"})).await);
    d.ok(SAVE, limit(Some(3), None)).await;
    let (a, b) = tokio::join!(
        d.call("agents.create", json!({"name":"Woodworker"})),
        d.call("agents.create", json!({"name":"Painter"})),
    );
    let [success, failure] = if a.is_ok() { [a, b] } else { [b, a] };
    success.unwrap();
    full(failure.unwrap_err());

    // Simulate an older installation where the workspace existed before its lead was created.
    d.k.db()
        .write(|tx| {
            tx.execute("DELETE FROM agents WHERE workspace_id=? AND lead=1", [&other])?;
            Ok(())
        })
        .unwrap();
    full(d.call("agents.create", json!({"name":"Reserved"})).await.unwrap_err());
    d.ok(SAVE, limit(Some(1), Some(3))).await;
    let d = d.restart().await;
    assert_eq!(d.ok(READ, json!({})).await["agent_count"], 3);
    let remote = d.k.ctx(Actor::Owner, Some(&other));
    assert_eq!(remote.call("agents.lead", json!({})).await.unwrap()["lead"], true);
}
