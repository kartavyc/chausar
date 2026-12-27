use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn custom_roles_stay_within_device_grants_and_close_connected_access() {
    let k = testkit::kernel(modules()).await;
    let ws = testkit::first_workspace(&k);
    let host = k.ctx(Actor::Owner, Some(&ws));
    let elsewhere =
        host.call("workspaces.create", json!({"name":"Sample studio","kind":"business"})).await.unwrap();
    let other = elsewhere["id"].as_str().unwrap();
    let (url, owner_token) = served(&k).await;
    let (token, id) =
        pair_for_real(&url, &owner_token, json!({"role":"member","workspaces":[ws, other]})).await;
    pair(&k, "second", "member", Some(&[&ws]));
    pair(&k, "viewer", "viewer", Some(&[&ws]));
    pair(&k, "owner-device", "owner", None);
    pair(&k, "outside", "member", Some(&[other]));
    let member = person(&k, &id, Role::Member, Some(&ws));
    let outside_owner = k.ctx(Actor::Owner, Some(other));
    let remote_agent =
        outside_owner.call("agents.create", json!({"name":"Other studio agent"})).await.unwrap();
    let reader = host.call("agents.create", json!({"name":"Sample proofreader"})).await.unwrap();
    let chat = host.call("agents.create", json!({"name":"Sample reviewer"})).await.unwrap();
    let hidden = host.call("agents.create", json!({"name":"Sample archivist"})).await.unwrap();
    let read_id = reader["id"].as_str().unwrap();
    let chat_id = chat["id"].as_str().unwrap();
    let hidden_id = hidden["id"].as_str().unwrap();
    let remote_id = remote_agent["id"].as_str().unwrap();
    host.call(
        "devices.set_agents",
        json!({"id":id,"workspace_id":ws,"agents":{(read_id):"view",(chat_id):"manage"}}),
    )
    .await
    .unwrap();

    let workspace = json!({"workspace_id":ws});
    let draft = |review: Value, agents: Value| json!({"workspace_id":ws,"review":review,"name":"Proof team","agents":agents});
    let role_agents = json!({(read_id):"manage",(chat_id):"chat",(hidden_id):"manage"});
    for (op, input) in [
        ("devices.custom_roles", workspace.clone()),
        ("devices.save_custom_role", draft(Value::Null, role_agents.clone())),
        ("devices.apply_custom_role", json!({"workspace_id":ws,"device_id":id,"reviewed_agents":{}})),
    ] {
        assert_eq!(member.call(op, input).await.unwrap_err().code, Code::Denied, "{op}");
    }
    assert_eq!(
        host.call("devices.save_custom_role", draft(Value::Null, json!({(remote_id):"view"})))
            .await
            .unwrap_err()
            .code,
        Code::NotFound
    );
    host.call("devices.save_custom_role", draft(Value::Null, role_agents.clone())).await.unwrap();
    let read_roles = || host.call("devices.custom_roles", workspace.clone());
    let initial = read_roles().await.unwrap();
    assert_eq!(initial["assignments"], json!({}));
    assert_eq!(
        member.call("people.me", json!({})).await.unwrap()["agents"],
        json!({(read_id):"view",(chat_id):"manage"})
    );
    let role_id = initial["roles"][0]["id"].as_str().unwrap();
    let review = |revision: &Value| json!({"id":role_id,"revision":revision});
    let first = review(&initial["roles"][0]["revision"]);
    let apply = |room: &str, device: &str, prior: Value, role: Value, agents: Value| {
        host.call("devices.apply_custom_role", json!({"workspace_id":room,"device_id":device,"prior":prior,"role":role,"reviewed_agents":agents}))
    };
    for (room, device, code) in [
        (ws.as_str(), "viewer", Code::InvalidInput),
        (ws.as_str(), "owner-device", Code::InvalidInput),
        (ws.as_str(), "outside", Code::InvalidInput),
        (other, "outside", Code::NotFound),
    ] {
        assert_eq!(
            apply(room, device, Value::Null, first.clone(), role_agents.clone()).await.unwrap_err().code,
            code
        );
    }
    assert_eq!(
        apply(&ws, &id, Value::Null, first.clone(), role_agents).await.unwrap_err().code,
        Code::Conflict
    );
    assert_eq!(read_roles().await.unwrap(), initial);

    let mut live = socket(&url, &token).await;
    let effective = json!({(read_id):"view",(chat_id):"chat"});
    apply(&ws, &id, Value::Null, first.clone(), effective.clone()).await.unwrap();
    assert!(heard(&mut live).await.iter().any(|m| m.to_string().contains("disconnected")));
    assert_eq!(member.call("people.me", json!({})).await.unwrap()["agents"], effective);
    assert_eq!(
        member.call("agents.update", json!({"id":read_id,"pinned":true})).await.unwrap_err().code,
        Code::Denied
    );
    assert_eq!(http(&url, &token, "agents.get", Some(&ws), json!({"id":hidden_id})).await.0, 404);
    let after_apply = read_roles().await.unwrap();
    assert_eq!(after_apply["assignments"][id.as_str()], role_id);
    assert!(after_apply["assignments"].get("second").is_none());
    let conversation = host.call("conversations.create", json!({"agent_ids":[chat_id]})).await.unwrap();
    let conversation_id = &conversation["id"];
    host.call("conversations.pause", json!({"id":conversation_id})).await.unwrap();
    let waiting = member
        .call("messages.send", json!({"conversation_id":conversation_id,"text":"Proof the sample"}))
        .await
        .unwrap();
    assert_eq!(waiting["delivery"], "queued");

    let mut live = socket(&url, &token).await;
    let narrowed = json!({(read_id):"view"});
    assert_eq!(
        host.call("devices.save_custom_role", draft(first, narrowed.clone())).await.unwrap_err().code,
        Code::Conflict
    );
    host.call(
        "devices.save_custom_role",
        draft(review(&after_apply["roles"][0]["revision"]), narrowed.clone()),
    )
    .await
    .unwrap();
    assert!(heard(&mut live).await.iter().any(|m| m.to_string().contains("disconnected")));
    assert_eq!(member.call("people.me", json!({})).await.unwrap()["agents"], narrowed);
    host.call("conversations.resume", json!({"id":conversation_id})).await.unwrap();
    assert_eq!(
        host.call("messages.queue", json!({"conversation_id":conversation_id})).await.unwrap(),
        json!([])
    );
    let newcomer = host.call("agents.create", json!({"name":"Sample new agent"})).await.unwrap();
    assert_eq!(
        member.call("agents.get", json!({"id":newcomer["id"]})).await.unwrap_err().code,
        Code::NotFound
    );

    let mut live = socket(&url, &token).await;
    let latest = read_roles().await.unwrap();
    apply(&ws, &id, review(&latest["roles"][0]["revision"]), Value::Null, json!({})).await.unwrap();
    assert!(heard(&mut live).await.iter().any(|m| m.to_string().contains("disconnected")));
    let revoked = read_roles().await.unwrap();
    assert_eq!(revoked["assignments"].get(id.as_str()), Some(&Value::Null));
    assert_eq!(member.call("agents.list", json!({})).await.unwrap(), json!([]));
    assert_eq!(member.call("people.me", json!({})).await.unwrap()["role"], "member");
    assert_eq!(http(&url, &token, "agents.get", Some(other), json!({"id":remote_id})).await.0, 200);
    let unaffected = person(&k, "second", Role::Member, Some(&ws));
    unaffected.call("agents.get", json!({"id":hidden_id})).await.unwrap();
    apply(&ws, "second", Value::Null, review(&revoked["roles"][0]["revision"]), narrowed.clone())
        .await
        .unwrap();
    assert_eq!(unaffected.call("people.me", json!({})).await.unwrap()["agents"], narrowed);
    assert_eq!(member.call("agents.list", json!({})).await.unwrap(), json!([]));
    k.shutdown().await;
}
