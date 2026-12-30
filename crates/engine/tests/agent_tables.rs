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
    let desk = me.call("agents.create", json!({"name":"Desk","autonomy":"autonomous"})).await.unwrap();
    let desk_id = desk["id"].as_str().unwrap();
    me.call(
        "objects.set_table_link",
        json!({"workspace_id":ws,"creator_id":id,"creator_name":"Meera","recipient_name":"Desk",
            "table":"sponsor","version":1,"revision":"","recipient_id":desk_id,"share":true}),
    )
    .await
    .unwrap();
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
    let links = owner.call("objects.table_links", json!({})).await.unwrap();
    assert_eq!(links["tables"]["sponsor"]["recipients"], json!([desk_id]));
    let types = as_agent(desk_id).call("objects.types", json!({})).await.unwrap();
    let kind = types.as_array().unwrap().iter().find(|v| v["name"] == "sponsor").unwrap();
    assert_eq!(kind["shared_with_me"], true);
    // A link survives the move without transferring control of the table.
    assert_eq!(
        as_agent(desk_id).call("objects.type_save", change.clone()).await.unwrap_err().code,
        Code::Denied
    );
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

#[tokio::test]
async fn a_table_link_highlights_for_one_agent_without_granting_access() {
    use chausar_kernel::Role;
    const READ: &str = "objects.table_links";
    const SET: &str = "objects.set_table_link";
    let k = testkit::kernel(chausar_engine::modules()).await;
    let ws = testkit::first_workspace(&k);
    let owner = k.ctx(Actor::Owner, Some(&ws));
    let other_ws =
        owner.call("workspaces.create", json!({"name":"Other shop","kind":"business"})).await.unwrap();
    let other = k.ctx(Actor::Owner, Some(other_ws["id"].as_str().unwrap()));
    let create = |name: &str| json!({"name":name, "autonomy":"autonomous"});
    let maker = owner.call("agents.create", create("Meera")).await.unwrap();
    let out = other.call("agents.create", create("Rani")).await.unwrap();
    let id = maker["id"].as_str().unwrap();
    let in_shop = |agent_id: &str| {
        k.ctx(Actor::Agent { agent_id: agent_id.into(), run_id: "run_studio".into() }, Some(&ws))
    };
    let maker = in_shop(id);
    let mut schema = json!({"name":"vendor","title":"Vendor","plural":"Vendors","title_field":"name",
        "agent_owned":true,"fields":[{"key":"name","title":"Name","kind":"text"}]});
    maker.call("objects.type_save", schema.clone()).await.unwrap();
    let mut input = json!({"workspace_id":ws,"creator_id":id,"creator_name":"Meera","recipient_name":"Rani",
        "table":"vendor","version":1,"revision":"","recipient_id":out["id"],"share":true});
    assert!(owner.call(SET, input.clone()).await.is_err());
    assert!(other.call(SET, input.clone()).await.is_err());
    let mut recipients = vec![];
    for autonomy in ["suggest", "prepare", "within_limits", "autonomous"] {
        let a = owner
            .call("agents.create", json!({"name": format!("Rani {}",recipients.len()),"autonomy":autonomy}))
            .await
            .unwrap();
        let recipient = in_shop(a["id"].as_str().unwrap());
        input["recipient_id"] = a["id"].clone();
        input["recipient_name"] = a["name"].clone();
        assert!(recipient.call(READ, json!({})).await.is_err());
        assert!(recipient.call(SET, input.clone()).await.is_err());
        recipients.push(recipient);
    }
    let recipient = recipients.last().unwrap();
    let member = k.ctx(Actor::Person { device_id: "dev_test".into(), role: Role::Member }, Some(&ws));
    for who in [&member, &maker] {
        assert!(who.call(READ, json!({})).await.is_err());
        assert!(who.call(SET, input.clone()).await.is_err());
    }
    let mut wrong = input.clone();
    wrong["recipient_name"] = json!("Someone else");
    assert!(owner.call(SET, wrong).await.is_err());
    let rules = owner.call("permissions.list", json!({})).await.unwrap();
    owner.call(SET, input.clone()).await.unwrap();
    assert_eq!(owner.call("permissions.list", json!({})).await.unwrap(), rules);
    let review = owner.call(READ, json!({})).await.unwrap();
    assert_eq!(review["tables"]["vendor"]["recipients"], json!([input["recipient_id"]]));
    assert_eq!(other.call(READ, json!({})).await.unwrap()["tables"], json!({}));
    for (index, a) in recipients.iter().enumerate() {
        let all = a.call("objects.types", json!({})).await.unwrap();
        let kind = all.as_array().unwrap().iter().find(|v| v["name"] == "vendor").unwrap();
        assert_eq!(kind["shared_with_me"] == true, index == 3);
        assert_eq!(kind["version"], 1);
    }
    schema["version"] = json!(1);
    assert_eq!(recipient.call("objects.type_save", schema.clone()).await.unwrap_err().code, Code::Denied);
    schema["agent_owned"] = json!(false);
    maker.call("objects.type_save", schema).await.unwrap();
    input["revision"] = review["tables"]["vendor"]["revision"].clone();
    input["share"] = json!(false);
    assert_eq!(owner.call(SET, input.clone()).await.unwrap_err().code, Code::Conflict);
    input["version"] = json!(2);
    owner.call(SET, input.clone()).await.unwrap();
    let stale = input.clone();
    input["revision"] = owner.call(READ, json!({})).await.unwrap()["tables"]["vendor"]["revision"].clone();
    input["share"] = json!(true);
    owner.call(SET, input.clone()).await.unwrap();
    assert_eq!(owner.call(SET, stale).await.unwrap_err().code, Code::Conflict);
    owner
        .call(
            "permissions.save",
            json!({"policy":{"title":"No record searches","rule":"deny",
        "scope":{"tools":["objects.query"],"agent_ids":[input["recipient_id"]]}}}),
        )
        .await
        .unwrap();
    let review = owner.call(READ, json!({})).await.unwrap();
    assert!(!review["eligible"].as_array().unwrap().contains(&input["recipient_id"]));
    assert!(recipient.call("objects.query", json!({"type":"vendor"})).await.is_err());
    input["revision"] = review["tables"]["vendor"]["revision"].clone();
    input["share"] = json!(false);
    owner.call(SET, input.clone()).await.unwrap();
    input["revision"] = owner.call(READ, json!({})).await.unwrap()["tables"]["vendor"]["revision"].clone();
    input["share"] = json!(true);
    assert!(owner.call(SET, input.clone()).await.is_err());

    // Removing a deleted agent's link must never affect a new agent with its old name.
    let desk = owner.call("agents.create", create("Desk")).await.unwrap();
    input["recipient_id"] = desk["id"].clone();
    input["recipient_name"] = desk["name"].clone();
    owner.call(SET, input.clone()).await.unwrap();
    owner.call("agents.remove", json!({"id":desk["id"]})).await.unwrap();
    let replacement = owner.call("agents.create", create("Desk")).await.unwrap();
    let rows = in_shop(replacement["id"].as_str().unwrap()).call("objects.types", json!({})).await.unwrap();
    assert!(rows.as_array().unwrap().iter().all(|kind| kind.get("shared_with_me").is_none()));
    input["revision"] = owner.call(READ, json!({})).await.unwrap()["tables"]["vendor"]["revision"].clone();
    input["share"] = json!(false);
    assert_eq!(owner.call(SET, input.clone()).await.unwrap_err().code, Code::Conflict);
    input["recipient_name"] = json!(null);
    owner.call(SET, input).await.unwrap();
    assert_eq!(owner.call(READ, json!({})).await.unwrap()["tables"]["vendor"]["recipients"], json!([]));
}
