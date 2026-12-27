//! The original creator, workspace data and permissions travel as one. A replacement agent
//! with the same display name does not inherit authority when the original is removed.
use chausar_kernel::{Actor, Code, testkit};
use chausar_server::transfer;
use serde_json::json;

#[tokio::test]
async fn moving_an_agent_table_retains_the_creator_until_only_the_owner_remains() {
    let a = testkit::kernel(chausar_engine::modules()).await;
    let b = testkit::kernel(chausar_engine::modules()).await;
    let ws = testkit::first_workspace(&a);
    let me = testkit::owner(&a);
    let profile = json!({"name":"Meera", "autonomy":"autonomous"});
    let id = me.call("agents.create", profile.clone()).await.unwrap()["id"].as_str().unwrap().to_string();
    let agent = testkit::agent(&a, &id);
    let make = json!({"name":"sponsor", "title":"Sponsor","plural":"Sponsors","title_field":"name","agent_owned":true,
        "fields":[{"key":"name","title":"Name","kind":"text"}]});
    agent.call("objects.type_save", make.clone()).await.unwrap();
    me.call("objects.create", json!({"type":"sponsor","fields":{"name":"Cloud studio"}})).await.unwrap();
    let export = me.call("transfer.export", json!({"workspace_id":ws})).await.unwrap();
    let file =
        a.home().root().join("transfers").join(format!("{}.chausar", export["file_id"].as_str().unwrap()));
    let file_id = transfer::receive_file(&b, &file).unwrap();
    let loaded = testkit::owner(&b).call("transfer.import", json!({"file_id":file_id})).await.unwrap();
    let owner = b.ctx(Actor::Owner, Some(&ws));
    let as_agent =
        |name: &str| b.ctx(Actor::Agent { agent_id: name.into(), run_id: "run_test".into() }, Some(&ws));
    let maker = as_agent(&id);
    let mut change = make;
    change["agent_owned"] = json!(false);
    change["plural"] = json!("Local sponsors");
    change["version"] = json!(1);
    assert_eq!(maker.call("objects.type_save", change.clone()).await.unwrap_err().code, Code::NotAllowedNow);
    owner.call("transfer.wake", json!({"workspace_id":ws,"seen":loaded["waking"]["content"]})).await.unwrap();
    let updated = maker.call("objects.type_save", change.clone()).await.unwrap();
    assert_eq!(updated["schema_agent_id"], id);
    owner.call("agents.remove", json!({"id":id})).await.unwrap();
    let replacement = owner.call("agents.create", profile).await.unwrap();
    let other = as_agent(replacement["id"].as_str().unwrap());
    change["version"] = json!(2);
    change["plural"] = json!("Partners");
    assert_eq!(other.call("objects.type_save", change.clone()).await.unwrap_err().code, Code::Denied);
    assert_eq!(owner.call("objects.type_save", change).await.unwrap()["plural"], "Partners");
    let rows = owner.call("objects.query", json!({"type":"sponsor"})).await.unwrap();
    assert_eq!(rows["rows"][0]["title"], "Cloud studio");
}
