use chausar_kernel::{Code, Ctx, testkit};
use chausar_server::transfer;
use serde_json::{Value, json};
use std::path::Path;

const FULL: &str = "This server has reached its agent limit.";

async fn ok(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn workspace_transfer_checks_destination_capacity_and_leaves_its_settings_in_place() {
    let origin = testkit::kernel(chausar_engine::modules()).await;
    let destination = testkit::kernel(chausar_engine::modules()).await;
    let source = testkit::owner(&origin);
    let target = testkit::owner(&destination);
    let ws = testkit::first_workspace(&origin);
    let imported = ok(&source, "agents.create", json!({"name":"Copy editor"})).await;
    ok(&source, "agents.archive", json!({"id":imported["id"]})).await;
    ok(&source, "agents.set_server_limit", json!({"limit":500})).await;
    let export = ok(&source, "transfer.export", json!({"workspace_id":ws})).await;
    let file = origin
        .home()
        .root()
        .join("transfers")
        .join(format!("{}.chausar", export["file_id"].as_str().unwrap()));
    let received = transfer::receive_file(&destination, &file).unwrap();
    let request = json!({"file_id":received});

    ok(&target, "agents.set_server_limit", json!({"limit":2})).await;
    let e = target.call("transfer.import", request.clone()).await.unwrap_err();
    assert_eq!(e.code, Code::Conflict);
    assert_eq!(e.message, FULL);
    assert_eq!(ok(&target, "workspaces.list", json!({})).await.as_array().unwrap().len(), 1);
    assert_eq!(ok(&target, "agents.server_limit", json!({})).await["agent_count"], 1);

    ok(&target, "agents.set_server_limit", json!({"limit":3,"expected_limit":2})).await;
    ok(&target, "transfer.import", request).await;
    assert_eq!(
        ok(&target, "agents.server_limit", json!({})).await,
        json!({"limit":3,"default_limit":100,"agent_count":3})
    );
    let foreign = destination.ctx(chausar_kernel::Actor::Owner, Some(&ws));
    assert_eq!(ok(&foreign, "agents.get", json!({"id":imported["id"]})).await["state"], "archived");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_playbook_install_can_resume_its_blocked_agent_when_capacity_is_raised() {
    fn modules() -> Vec<Box<dyn chausar_kernel::Module>> {
        vec![
            Box::new(chausar_business::Business),
            Box::new(chausar_agents::Agents),
            Box::new(chausar_workflows::Workflows),
            Box::new(chausar_outreach::Outreach),
            Box::new(chausar_dashboards::Dashboards),
            Box::new(chausar_market::Market::new(modules)),
        ]
    }
    let k = testkit::kernel(modules()).await;
    let owner = testkit::owner(&k);
    let files = chausar_market::load::read_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../market/tests/fixtures/tidy-books"),
    )
    .unwrap();
    let mut request = json!({"files":files,"answers":{
        "business_name":"Tidy Books Test","monthly_fee":"3000","setup_fee":"1000",
        "hourly_rate":"800","success_share":"5","tax_rate":"18","desk_mailbox":"con_desk",
        "part_months":"full"
    }});
    let preview = ok(&owner, "playbooks.preview", request.clone()).await;
    request["fingerprint"] = preview["fingerprint"].clone();
    ok(&owner, "agents.set_server_limit", json!({"limit":1})).await;
    let blocked = ok(&owner, "playbooks.install", request).await;
    assert_eq!(blocked["state"], "failed", "{blocked:#}");
    assert!(blocked["error"].as_str().unwrap().contains(FULL), "{blocked:#}");
    assert_eq!(ok(&owner, "agents.server_limit", json!({})).await["agent_count"], 1);

    ok(&owner, "agents.set_server_limit", json!({"limit":2,"expected_limit":1})).await;
    let retry = ok(&owner, "playbooks.resume", json!({"installation":blocked["installation"]})).await;
    assert_eq!(retry["state"], "installed", "{retry:#}");
    assert_eq!(ok(&owner, "agents.server_limit", json!({})).await["agent_count"], 2);
}
