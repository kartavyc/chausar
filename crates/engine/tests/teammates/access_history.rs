use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn history_identifies_pairings_and_role_changes_without_extending_team_visibility() {
    let k = testkit::kernel(modules()).await;
    let t = team(&k).await;
    let ws = t["shared_id"].as_str().unwrap();
    let private = t["second_id"].as_str().unwrap();
    let host = k.ctx(Actor::Owner, Some(ws));
    let (url, owner) = served(&k).await;
    let (delegate, manager) = pair_for_real(&url, &owner, invite(&t, None)).await;
    let (phone, id) = pair_for_real(
        &url,
        &owner,
        json!({
            "team_id":t["id"], "name":"Nila", "role":"member", "workspaces":[ws,private]
        }),
    )
    .await;
    let (_, namesake) = pair_for_real(
        &url,
        &owner,
        json!({
            "role":"member","name":"Nila","workspaces":[ws]
        }),
    )
    .await;
    let review = host.call("devices.review_team_admin", json!({})).await.unwrap();
    host.call("devices.set_team_admin", json!({"revision":review["revision"],"device_id":manager}))
        .await
        .unwrap();
    for op in ["devices.history", "team_access.history"] {
        assert!(host.clone().with_model_request("fiction".into()).call(op, json!({})).await.is_err());
    }
    let logs = || host.call("devices.history", json!({}));
    let shared = || http(&url, &delegate, "team_access.history", Some(ws), json!({}));
    let devices = host.call("devices.list", json!({})).await.unwrap();
    let key = |device: &str| {
        devices.as_array().unwrap().iter().find(|d| d["id"] == device).unwrap()["history_ref"].clone()
    };
    let target = key(&id);
    assert!(target.is_string());
    assert_ne!(target, key(&namesake));
    let joined = logs().await.unwrap();
    assert_eq!(joined[1]["identity"]["device_ref"], key(&namesake));
    assert_eq!(joined[2]["identity"]["device_ref"], target);
    assert_eq!(joined[2]["identity"]["member"], "Nila");

    host.call("devices.rename", json!({"id":id, "name":"Private tablet"})).await.unwrap();
    let orders = host.call("agents.create", json!({"name":"Order desk"})).await.unwrap();
    let a = orders["id"].as_str().unwrap();
    k.ctx(Actor::Owner, Some(private)).call("agents.create", json!({"name":"Private draft"})).await.unwrap();
    host.call("devices.set_role", json!({"id":id,"role":"viewer"})).await.unwrap();
    let (status, snapshot) = shared().await;
    assert_eq!(status, 200);
    let changes = &snapshot["ok"];
    assert_eq!(changes[0]["kind"], "role");
    assert!(
        changes[0]["granted"]["workspace_levels"][0]["levels"]
            .as_array()
            .unwrap()
            .contains(&json!({"name":"Order desk","before":"manage","after":"view"}))
    );
    assert_eq!(changes[0]["granted"]["workspace_levels"].as_array().unwrap().len(), 1);
    assert_eq!(changes[0]["identity"], changes[2]["identity"]);
    assert_ne!(changes[0]["identity"]["device_ref"], target);
    host.call("devices.set_role", json!({"id":id,"role":"member"})).await.unwrap();
    let roles = || host.call("devices.custom_roles", json!({"workspace_id":ws}));
    host.call(
        "devices.save_custom_role",
        json!({"workspace_id":ws,"name":"Server admin","agents":{(a):"chat"}}),
    )
    .await
    .unwrap();
    let role = roles().await.unwrap()["roles"][0].clone();
    host.call(
        "devices.apply_custom_roles",
        json!({"device_id":id,"workspace_id":ws,"roles":[role],"reviewed_agents":{(a):"chat"}}),
    )
    .await
    .unwrap();
    for op in ["devices.history", "team_access.history"] {
        assert_eq!(http(&url, &phone, op, Some(ws), json!({})).await.0, 403);
    }
    let granted = logs().await.unwrap();
    assert_eq!(granted[0]["device"], "Private tablet");
    assert_eq!(granted[0]["identity"]["member"], "Nila");
    assert_eq!(granted[0]["granted"]["custom_roles"], json!(["Server admin"]));
    assert!(
        granted[0]["granted"]["agent_changes"]["levels"]
            .as_array()
            .unwrap()
            .contains(&json!({"name":"Order desk","before":"manage","after":"chat"}))
    );
    let before = shared().await.1;
    let role = roles().await.unwrap()["roles"][0].clone();
    host.call(
        "devices.save_custom_role",
        json!({"workspace_id":ws,"review":role,"name":"Order clerk","agents":{(a):"chat"}}),
    )
    .await
    .unwrap();
    let renamed = logs().await.unwrap();
    assert_eq!(renamed[0]["prior"]["custom_roles"], json!(["Server admin"]));
    assert_eq!(renamed[0]["granted"]["custom_roles"], json!(["Order clerk"]));
    assert_eq!(renamed[0]["granted"]["agent_changes"]["levels"], json!([]));
    assert_eq!(shared().await.1, before);
    let role = roles().await.unwrap()["roles"][0].clone();
    let preview = host
        .call("devices.preview_remove_custom_role", json!({"workspace_id":ws,"review":role}))
        .await
        .unwrap();
    host.call("devices.remove_custom_role", json!({"workspace_id":ws,"preview":preview})).await.unwrap();
    host.call("devices.revoke", json!({"id":id})).await.unwrap();
    let saved = logs().await.unwrap();
    assert_eq!(saved[0]["identity"]["device_ref"], target);
    assert_eq!(saved[1]["prior"]["custom_roles"], json!(["Order clerk"]));
    assert_eq!(saved[1]["granted"]["custom_roles"], json!([]));
    assert_eq!(saved[1]["granted"]["agent_changes"]["levels"][0]["after"], "none");
    assert!(saved.as_array().unwrap().contains(&joined[2]));
    assert!(saved.as_array().unwrap().contains(&granted[0]));
    let (status, team_log) = shared().await;
    assert_eq!(status, 200);
    assert_eq!(team_log["ok"][0]["kind"], "removed");
    for omitted in [
        private,
        "Private draft",
        "Private tablet",
        "Nila personal",
        "Server admin",
        "Order clerk",
        &id,
        &namesake,
        &manager,
        &phone,
        &delegate,
        target.as_str().unwrap(),
    ] {
        assert!(!team_log.to_string().contains(omitted), "{omitted}");
    }
    k.shutdown().await;
}
