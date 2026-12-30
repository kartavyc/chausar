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
    let mut retired = make.clone();
    retired["name"] = json!("past_sponsor");
    agent.call("objects.type_save", retired).await.unwrap();
    let mut target = json!({"workspace_id":ws,"table":"past_sponsor","creator_id":id,"creator_name":"Meera",
        "version":1,"restore":false});
    let review = me.call(PREVIEW, target.clone()).await.unwrap();
    me.call(APPLY, json!({"target":target,"revision":review["revision"]})).await.unwrap();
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
    assert!(!types.as_array().unwrap().iter().any(|v| v["name"] == "past_sponsor"));
    target["restore"] = json!(true);
    let review = owner.call(PREVIEW, target.clone()).await.unwrap();
    owner.call(APPLY, json!({"target":target,"revision":review["revision"]})).await.unwrap();
    let restored = owner.call("objects.type_get", json!({"name":"past_sponsor"})).await.unwrap();
    assert_eq!(restored["schema_agent_id"], id);
    assert!(restored.get("table_archived_at").is_none());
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

const PREVIEW: &str = "objects.preview_table_archive";
const APPLY: &str = "objects.set_table_archive";

#[tokio::test]
async fn retiring_a_table_keeps_rows_history_live_dashboards_and_the_original_agents_links() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let ws = testkit::first_workspace(&k);
    let owner = testkit::owner(&k);
    let create = json!({"name":"Studio", "autonomy":"autonomous"});
    let maker = owner.call("agents.create", create.clone()).await.unwrap();
    let reader = owner.call("agents.create", json!({"name":"Desk","autonomy":"autonomous"})).await.unwrap();
    let id = maker["id"].as_str().unwrap();
    let agent = testkit::agent(&k, id);
    let desk = testkit::agent(&k, reader["id"].as_str().unwrap());
    let mut kind = json!({"name":"partner", "title":"Partner","plural":"Partners","title_field":"name",
        "agent_owned":true,"fields":[{"key":"name","title":"Name","kind":"text"}]});
    let original = agent.call("objects.type_save", kind.clone()).await.unwrap();
    let mut target = json!({"workspace_id":ws,"table":"partner","version":1,"creator_id":id,
        "creator_name":"Studio","restore":false});
    let empty = owner.call(PREVIEW, target.clone()).await.unwrap();
    assert_eq!(empty["records"], 0);
    assert_eq!(empty["archived_records"], 0);
    let action = |target: &serde_json::Value, review: &serde_json::Value| json!({"target":target,"revision":review["revision"]});
    for who in [
        &agent,
        &desk,
        &owner.clone().with_remote_origin(true),
        &owner.clone().with_paired(true),
        &owner.clone().with_local_script(),
        &k.ctx(Actor::Person { device_id: "dev_owner".into(), role: chausar_kernel::Role::Owner }, Some(&ws)),
    ] {
        assert!(who.call(PREVIEW, target.clone()).await.is_err());
        assert!(who.call(APPLY, action(&target, &empty)).await.is_err());
    }
    for (key, wrong) in [
        ("creator_id", reader["id"].clone()),
        ("creator_name", json!("Desk")),
        ("table", json!("customer")),
        ("workspace_id", json!("another")),
        ("version", json!(2)),
        ("restore", json!(true)),
    ] {
        let mut bad = target.clone();
        bad[key] = wrong;
        assert!(owner.call(PREVIEW, bad.clone()).await.is_err());
        assert!(owner.call(APPLY, action(&bad, &empty)).await.is_err());
    }
    let row = owner
        .call("objects.create", json!({"type":"partner","fields":{"name":"Cloud"},"source":"import:studio"}))
        .await
        .unwrap();
    let old = owner.call("objects.create", json!({"type":"partner","fields":{"name":"Moon"}})).await.unwrap();
    owner.call("objects.archive", json!({"id":old["id"]})).await.unwrap();
    assert_eq!(owner.call(APPLY, action(&target, &empty)).await.unwrap_err().code, Code::Conflict);
    let before = owner.call(PREVIEW, target.clone()).await.unwrap();
    let mut link = json!({"workspace_id":ws,"table":"partner","version":1,"revision":"", "creator_id":id,
        "creator_name":"Studio","recipient_id":reader["id"],"recipient_name":"Desk","share":true});
    owner.call("objects.set_table_link", link.clone()).await.unwrap();
    assert_eq!(owner.call(APPLY, action(&target, &before)).await.unwrap_err().code, Code::Conflict);
    let reviewed = owner.call(PREVIEW, target.clone()).await.unwrap();
    assert_eq!(reviewed["records"], 1);
    assert_eq!(reviewed["archived_records"], 1);
    assert_eq!(reviewed["links"], 1);
    assert!(!reviewed.to_string().contains("Cloud"));
    owner.call("objects.update", json!({"id":row["id"],"fields":{"name":"Cloud studio"}})).await.unwrap();
    assert_eq!(owner.call(APPLY, action(&target, &reviewed)).await.unwrap_err().code, Code::Conflict);
    let board = owner.call("dashboards.save",json!({"title":"Work","pages":[{"title":"Daily","widgets":[
        {"id":"live","kind":"records","title":"Partners","options":{"columns":[]},"query":{"records":{"type":"partner","limit":25}}}
    ]}]})).await.unwrap();
    let read = json!({"id":row["id"], "lineage":true});
    let record = owner.call("objects.get", read.clone()).await.unwrap();
    let history = owner.call("objects.history", json!({"id":row["id"]})).await.unwrap();
    let review = owner.call(PREVIEW, target.clone()).await.unwrap();
    let archive = action(&target, &review);
    owner.call(APPLY, archive.clone()).await.unwrap();
    assert_eq!(owner.call(APPLY, archive.clone()).await.unwrap_err().code, Code::Conflict);
    let list = desk.call("objects.types", json!({})).await.unwrap();
    assert!(!list.as_array().unwrap().iter().any(|k| k["name"] == "partner"));
    let all = desk.call("objects.types", json!({"include_archived":true})).await.unwrap();
    let saved = all.as_array().unwrap().iter().find(|k| k["name"] == "partner").unwrap();
    assert!(saved["table_archived_at"].is_number());
    assert!(saved.get("shared_with_me").is_none());
    assert_eq!(saved["version"], 1);
    assert_eq!(saved["schema_agent_id"], id);
    let data = owner.call("dashboards.data", json!({"id":board["id"]})).await.unwrap();
    assert_eq!(data["live"]["rows"][0]["title"], "Cloud studio");
    assert_eq!(owner.call("objects.get", read.clone()).await.unwrap(), record);
    kind["agent_owned"] = json!(false);
    kind["version"] = json!(1);
    for who in [&owner, &agent] {
        assert_eq!(who.call("objects.type_save", kind.clone()).await.unwrap_err().code, Code::Conflict);
    }
    let links = owner.call("objects.table_links", json!({})).await.unwrap();
    assert_eq!(links["tables"]["partner"]["recipients"], json!([reader["id"]]));
    link["revision"] = links["tables"]["partner"]["revision"].clone();
    let other = owner.call("agents.create", json!({"name":"Marketing"})).await.unwrap();
    link["recipient_id"] = other["id"].clone();
    link["recipient_name"] = other["name"].clone();
    assert!(owner.call("objects.set_table_link", link).await.is_err());
    target["restore"] = json!(true);
    let before = owner.call(PREVIEW, target.clone()).await.unwrap();
    owner
        .call(
            "permissions.save",
            json!({"policy":{"title":"No searches","rule":"deny",
        "scope":{"tools":["objects.query"],"agent_ids":[reader["id"]]}}}),
        )
        .await
        .unwrap();
    let rules = owner.call("permissions.list", json!({})).await.unwrap();
    assert_eq!(owner.call(APPLY, action(&target, &before)).await.unwrap_err().code, Code::Conflict);
    let restore = owner.call(PREVIEW, target.clone()).await.unwrap();
    assert_eq!(restore["unavailable_links"], 1);
    owner.call(APPLY, action(&target, &restore)).await.unwrap();
    assert_eq!(owner.call(APPLY, archive).await.unwrap_err().code, Code::Conflict);
    assert_eq!(owner.call("objects.type_get", json!({"name":"partner"})).await.unwrap(), original);
    assert_eq!(owner.call("objects.get", read).await.unwrap(), record);
    assert_eq!(owner.call("objects.history", json!({"id":row["id"]})).await.unwrap(), history);
    assert_eq!(owner.call("objects.get", json!({"id":old["id"]})).await.unwrap()["archived"], true);
    assert_eq!(owner.call("permissions.list", json!({})).await.unwrap(), rules);
    assert!(desk.call("objects.query", json!({"type":"partner"})).await.is_err());
    let rows = desk.call("objects.types", json!({})).await.unwrap();
    assert!(rows.as_array().unwrap().iter().all(|t| t.get("shared_with_me").is_none()));
    assert_eq!(
        owner.call("objects.table_links", json!({})).await.unwrap()["tables"]["partner"]["recipients"],
        json!([reader["id"]])
    );

    target["restore"] = json!(false);
    let review = owner.call(PREVIEW, target.clone()).await.unwrap();
    owner.call(APPLY, action(&target, &review)).await.unwrap();
    target["restore"] = json!(true);
    let prior = owner.call(PREVIEW, target.clone()).await.unwrap();
    owner.call("agents.remove", json!({"id":id})).await.unwrap();
    let replacement = owner.call("agents.create", create).await.unwrap();
    assert!(owner.call(APPLY, action(&target, &prior)).await.is_err());
    let mut wrong = target.clone();
    wrong["creator_id"] = replacement["id"].clone();
    assert!(owner.call(PREVIEW, wrong).await.is_err());
    target["creator_name"] = json!(null);
    let current = owner.call(PREVIEW, target.clone()).await.unwrap();
    owner.call(APPLY, action(&target, &current)).await.unwrap();
    assert_eq!(owner.call("objects.type_get", json!({"name":"partner"})).await.unwrap(), original);
}
