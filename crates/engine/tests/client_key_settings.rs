use chausar_kernel::kernel::Reach;
use chausar_kernel::policy::Autonomy;
use chausar_kernel::{Actor, Clock, Code, Ctx, Role, testkit};
use serde_json::json;

const OP: &str = "devices.client_key_settings";

const SET: &str = "devices.set_client_request_limit";

async fn denied(c: Ctx) {
    assert_eq!(
        c.call(SET, json!({"per_hour":60,"expected_per_hour":30})).await.unwrap_err().code,
        Code::Denied
    );
    assert_eq!(c.call(OP, json!({})).await.unwrap_err().code, Code::Denied);
}

#[tokio::test]
async fn client_key_settings_belong_to_the_owner_on_this_computer() {
    let k = testkit::open(testkit::temp_home(), Clock::System, chausar_engine::modules());
    let ws = testkit::first_workspace(&k);
    let owner = k.ctx(Actor::Owner, Some(&ws));
    assert_eq!(
        owner.call(OP, json!({})).await.unwrap(),
        json!({"requests_per_hour":30,"requests_per_minute":60,"key_limit":50,"keys_in_use":0,"mcp":{"endpoint":null,"keys":[]},"model":{"endpoint":null,"keys":[]},"readers":[]}),
    );
    let missing = k.ctx(Actor::Owner, Some("ws_fixture_missing"));
    assert_eq!(missing.call(OP, json!({})).await.unwrap_err().code, Code::NotFound);

    denied(owner.clone().with_remote_origin(true)).await;
    denied(owner.with_device(Some("fixture-owner-device"), true)).await;
    denied(k.ctx(Actor::system("client-keys-fixture"), Some(&ws))).await;
    for role in [Role::Member, Role::Viewer] {
        denied(k.ctx(Actor::Person { device_id: "fixture-device".into(), role }, Some(&ws))).await;
    }

    let agent = Actor::Agent { agent_id: "agt_fixture".into(), run_id: "run_fixture".into() };
    denied(k.ctx(agent, Some(&ws))).await;
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let workflow = Actor::Workflow {
            workflow_id: "workflow_fixture".into(),
            run_id: "run_fixture".into(),
            step: None,
            reach: Some(Reach { autonomy, agents: vec![], tools: None, author: None }),
        };
        let ctx = k.ctx(workflow, Some(&ws));
        denied(ctx.clone()).await;
        assert_eq!(
            ctx.call("tools.call", json!({"name":OP,"input":{}})).await.unwrap_err().code,
            Code::Denied
        );
    }
    k.shutdown().await;
}

#[tokio::test]
async fn client_limits_survive_restart_and_only_committed_requests_count() {
    let home = testkit::temp_home();
    let clock = Clock::manual(testkit::START);
    let k = testkit::open(home.clone(), clock.clone(), chausar_engine::modules());
    let owner = testkit::owner(&k);
    for bad in [0, 31, 999, 1001] {
        assert_eq!(
            owner.call(SET, json!({"per_hour":bad,"expected_per_hour":30})).await.unwrap_err().code,
            Code::InvalidInput
        );
    }
    owner.call(SET, json!({"per_hour":60,"expected_per_hour":30})).await.unwrap();
    assert_eq!(
        owner.call(SET, json!({"per_hour":120,"expected_per_hour":30})).await.unwrap_err().code,
        Code::Conflict
    );
    let request = |tx: &chausar_kernel::Tx| chausar_server::admit_client_request(tx, "agt_a");
    let failed: chausar_kernel::Result<()> = k.db().write(|tx| {
        request(tx)?;
        Err(chausar_kernel::Error::conflict("Synthetic rollback"))
    });
    assert!(failed.is_err());
    for _ in 0..60 {
        k.db().write(request).unwrap();
    }
    drop(owner);
    k.shutdown().await;
    drop(k);
    let k = testkit::open(home, clock.clone(), chausar_engine::modules());
    let owner = testkit::owner(&k);
    assert_eq!(owner.call(OP, json!({})).await.unwrap()["requests_per_hour"], 60);
    clock.advance(3_599_999);
    assert_eq!(k.db().write(request).unwrap_err().code, Code::RateLimited);
    k.db().write(|tx| chausar_server::admit_client_request(tx, "agt_b")).unwrap();
    clock.advance(1);
    k.db().write(request).unwrap();
    assert_eq!(
        k.db()
            .read(|db| Ok(db.query_row("SELECT count(*) FROM client_requests", [], |r| r.get::<_, u32>(0))?))
            .unwrap(),
        2
    );
    k.shutdown().await;
}
