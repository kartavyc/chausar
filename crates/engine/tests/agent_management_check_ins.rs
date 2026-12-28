//! A routine's live occurrence is its authority. An agent cannot supply it in the tool input.
use chausar_agents::Agents;
use chausar_kernel::{Actor, Clock, Code, Ctx, testkit};
use chausar_providers::testkit::{Scripted, Step, module};
use chausar_workflows::Workflows;
use serde_json::{Value, json};

async fn call(c: &Ctx, name: &str, input: Value) -> Value {
    c.call(name, input).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

#[tokio::test]
async fn an_owner_check_in_needs_opt_in_and_still_requires_an_approval() {
    let model = Scripted::new([Step::Hang]);
    let k = testkit::open(
        testkit::temp_home(),
        Clock::manual(testkit::START),
        vec![Box::new(module(model.clone())), Box::new(Agents), Box::new(Workflows)],
    );
    k.start().await.unwrap();
    let owner = testkit::owner(&k);
    let lead = call(&owner, "agents.lead", json!({})).await;
    let target = call(&owner, "agents.create", json!({"name":"Editor"})).await;
    let routine = call(
        &owner,
        "routines.save",
        json!({
            "title":"Review team roles","schedule":{"every":"1h"},
            "do":{"prompt":"Review team roles.","agent_id":lead["id"]}
        }),
    )
    .await;
    call(&owner, "routines.run_now", json!({"id":routine["id"]})).await;
    testkit::eventually("check-in started", || model.last().is_some()).await;
    let agent = k.ctx(
        Actor::Agent {
            agent_id: lead["id"].as_str().unwrap().to_owned(),
            run_id: model.last().unwrap().run_id,
        },
        Some(owner.workspace().unwrap()),
    );
    let edit = json!({"id":target["id"],"role":"Copy editor"});
    assert!(agent.tool("agents.update").await.is_err());
    assert_eq!(agent.call("agents.update", edit.clone()).await.unwrap_err().code, Code::Denied);
    let grant = call(
        &owner,
        "agents.update",
        json!({"id":lead["id"],
        "management":{"mode":"chat_and_check_ins","revision":lead["management"]["revision"]}}),
    )
    .await;
    assert!(agent.tool("agents.update").await.is_ok());
    assert!(agent.tool("agents.propose_profile").await.is_err());
    let e = agent.call("agents.update", edit.clone()).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    let card = e.data.unwrap()["approval_id"].clone();
    call(
        &owner,
        "agents.update",
        json!({"id":lead["id"],
        "management":{"mode":"chat","revision":grant["management"]["revision"]}}),
    )
    .await;
    assert_eq!(call(&owner, "approvals.get", json!({"id":card})).await["state"], "withdrawn");
    assert_eq!(agent.call("agents.update", edit).await.unwrap_err().code, Code::Denied);
    assert_eq!(call(&owner, "agents.get", json!({"id":target["id"]})).await["role"], "");
    k.shutdown().await;
}
