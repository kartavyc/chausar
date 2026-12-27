use chausar_kernel::kernel::Reach;
use chausar_kernel::policy::Autonomy;
use chausar_kernel::{Actor, Clock, Code, Ctx, Role, testkit};
use serde_json::json;

const OP: &str = "devices.client_key_settings";

async fn denied(c: Ctx) {
    assert_eq!(c.call(OP, json!({})).await.unwrap_err().code, Code::Denied);
}

#[tokio::test]
async fn client_key_settings_belong_to_the_owner_on_this_computer() {
    let k = testkit::open(testkit::temp_home(), Clock::System, chausar_engine::modules());
    let ws = testkit::first_workspace(&k);
    let owner = k.ctx(Actor::Owner, Some(&ws));
    assert_eq!(
        owner.call(OP, json!({})).await.unwrap(),
        json!({"mcp":{"endpoint":null,"keys":[]},"model":{"endpoint":null,"keys":[]},"readers":[]}),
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
