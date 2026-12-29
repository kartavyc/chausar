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
    until_closed(&mut live).await;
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
    until_closed(&mut live).await;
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
    until_closed(&mut live).await;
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

async fn create_role(host: &Ctx, ws: &str, name: &str, agents: Value) -> Value {
    host.call("devices.save_custom_role", json!({"workspace_id":ws,"name":name,"agents":agents}))
        .await
        .unwrap();
    role_review(host, ws, name).await
}

async fn role_review(host: &Ctx, ws: &str, name: &str) -> Value {
    let data = host.call("devices.custom_roles", json!({"workspace_id":ws})).await.unwrap();
    let role = data["roles"].as_array().unwrap().iter().find(|role| role["name"] == name).unwrap();
    json!({"id":role["id"],"revision":role["revision"]})
}

#[tokio::test(flavor = "multi_thread")]
async fn multiple_custom_roles_add_only_live_local_grants_up_to_current_device_limits() {
    let k = testkit::kernel(modules()).await;
    let ws = testkit::first_workspace(&k);
    let host = k.ctx(Actor::Owner, Some(&ws));
    let remote =
        host.call("workspaces.create", json!({"name":"Sample shop","kind":"business"})).await.unwrap();
    let other = remote["id"].as_str().unwrap();
    let outsider = k.ctx(Actor::Owner, Some(other));
    let foreign = outsider.call("agents.create", json!({"name":"Shop agent"})).await.unwrap();
    let foreign_id = foreign["id"].as_str().unwrap();
    let outside_role = create_role(&outsider, other, "Shop readers", json!({(foreign_id):"view"})).await;
    let primary = host.call("agents.create", json!({"name":"Sample reader"})).await.unwrap();
    let supporting = host.call("agents.create", json!({"name":"Sample helper"})).await.unwrap();
    let primary_id = primary["id"].as_str().unwrap();
    let supporting_id = supporting["id"].as_str().unwrap();
    let (url, token) = served(&k).await;
    let (linked_token, linked) =
        pair_for_real(&url, &token, json!({"role":"member","workspaces":[ws]})).await;
    let member = person(&k, &linked, Role::Member, Some(&ws));
    pair(&k, "unassigned", "member", Some(&[&ws]));
    pair(&k, "outside", "member", Some(&[other]));
    host.call(
        "devices.set_agents",
        json!({"id":linked,"workspace_id":ws,"agents":{(primary_id):"chat",(supporting_id):"manage"}}),
    )
    .await
    .unwrap();
    let read = create_role(&host, &ws, "Readers", json!({(primary_id):"view",(supporting_id):"chat"})).await;
    let manage =
        create_role(&host, &ws, "Managers", json!({(primary_id):"manage",(supporting_id):"none"})).await;
    let effective = json!({(primary_id):"chat",(supporting_id):"chat"});
    let pick = |device: &str, prior: Value, roles: Value, reviewed: Value| json!({"workspace_id":ws,"device_id":device,"prior":prior,"roles":roles,"reviewed_agents":reviewed});
    let apply = |input| host.call("devices.apply_custom_roles", input);
    let picking = pick(&linked, Value::Null, json!([manage, read]), effective.clone());
    assert_eq!(
        member.call("devices.apply_custom_roles", picking.clone()).await.unwrap_err().code,
        Code::Denied
    );
    let missing = json!({"id":chausar_kernel::new_id("drole"),"revision":1});
    for (input, code) in [
        (pick(&linked, Value::Null, json!([read, missing]), effective.clone()), Code::NotFound),
        (pick(&linked, Value::Null, json!([read, outside_role]), effective.clone()), Code::NotFound),
        (pick("outside", Value::Null, json!([read]), effective.clone()), Code::InvalidInput),
        (pick(&linked, Value::Null, json!([read, read]), effective.clone()), Code::InvalidInput),
        (pick(&linked, Value::Null, json!([read, manage]), json!({})), Code::Conflict),
    ] {
        assert_eq!(apply(input).await.unwrap_err().code, code);
    }
    let list = || host.call("devices.custom_roles", json!({"workspace_id":ws}));
    assert_eq!(list().await.unwrap()["assignment_sets"], json!({}));
    apply(picking.clone()).await.unwrap();
    assert_eq!(apply(picking).await.unwrap_err().code, Code::Conflict);
    assert_eq!(member.call("people.me", json!({})).await.unwrap()["agents"], effective);
    let mut ids = [read["id"].as_str().unwrap(), manage["id"].as_str().unwrap()];
    ids.sort_unstable();
    assert_eq!(list().await.unwrap()["assignment_sets"][&linked], json!(ids));
    assert_eq!(
        host.call(
            "devices.apply_custom_role",
            json!({"workspace_id":ws,"device_id":linked,"reviewed_agents":{}}),
        )
        .await
        .unwrap_err()
        .code,
        Code::Conflict
    );
    assert_eq!(http(&url, &linked_token, "agents.get", Some(other), json!({"id":foreign_id})).await.0, 404);
    let ordinary = person(&k, "unassigned", Role::Member, Some(&ws));
    ordinary.call("agents.get", json!({"id":primary_id})).await.unwrap();
    host.call("devices.set_role", json!({"id":linked,"role":"viewer"})).await.unwrap();
    let (_, me) = http(&url, &linked_token, "people.me", Some(&ws), json!({})).await;
    assert_eq!(me["ok"]["agents"], json!({(primary_id):"view",(supporting_id):"view"}));
    let read = role_review(&host, &ws, "Readers").await;
    let manage = role_review(&host, &ws, "Managers").await;
    assert_eq!(
        apply(pick(&linked, json!([read, manage]), json!([read]), me["ok"]["agents"].clone()))
            .await
            .unwrap_err()
            .code,
        Code::InvalidInput
    );
    host.call("devices.set_role", json!({"id":linked,"role":"member"})).await.unwrap();

    // Previously saved JSON can still name a deleted or moved agent. Neither can grant access.
    k.db()
        .write(|tx| {
            tx.execute("DELETE FROM agents WHERE id=?", [supporting_id])?;
            tx.execute("UPDATE agents SET workspace_id=? WHERE id=?", [other, primary_id])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(member.call("people.me", json!({})).await.unwrap()["agents"], json!({}));
    assert_eq!(member.call("agents.list", json!({})).await.unwrap(), json!([]));
    assert!(list().await.unwrap()["roles"].as_array().unwrap().iter().all(|r| r["agents"] == json!({})));
    host.call("devices.revoke", json!({"id":linked})).await.unwrap();
    assert_eq!(http(&url, &linked_token, "agents.list", Some(&ws), json!({})).await.0, 401);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn custom_role_removal_is_reviewed_and_cuts_access_without_reopening_the_workspace() {
    use chausar_providers::testkit::{Scripted, Step};
    let brain = Scripted::replying(|_| vec![Step::Hang]);
    let mut all = chausar_engine::modules();
    all.retain(|m| m.name() != "providers");
    all.push(Box::new(chausar_providers::testkit::module(brain.clone())));
    let k = testkit::kernel(all).await;
    let ws = testkit::first_workspace(&k);
    let host = k.ctx(Actor::Owner, Some(&ws));
    let primary = host.call("agents.create", json!({"name":"Sample reviewer"})).await.unwrap();
    let agent = primary["id"].as_str().unwrap();
    let (url, owner) = served(&k).await;
    let (token, linked) = pair_for_real(&url, &owner, json!({"role":"member","workspaces":[ws]})).await;
    let member = person(&k, &linked, Role::Member, Some(&ws));
    pair(&k, "reader", "member", Some(&[&ws]));
    pair(&k, "ordinary", "member", Some(&[&ws]));
    let writing = create_role(&host, &ws, "Writers", json!({(agent):"manage"})).await;
    let reading = create_role(&host, &ws, "Readers", json!({(agent):"view"})).await;
    let assign = |device: &str, roles: Value, access: Value| {
        host.call(
            "devices.apply_custom_roles",
            json!({"workspace_id":ws,"device_id":device,"prior":null,"roles":roles,"reviewed_agents":access}),
        )
    };
    assign(&linked, json!([writing, reading]), json!({(agent):"manage"})).await.unwrap();
    let writing = role_review(&host, &ws, "Writers").await;
    let show = |review: Value| json!({"workspace_id":ws,"review":review});
    let preview = |review| host.call("devices.preview_remove_custom_role", show(review));
    let review = preview(writing.clone()).await.unwrap();
    assert_eq!(review["members"].as_array().unwrap().len(), 1);
    assert_eq!(
        review["members"][0],
        json!({"device_id":linked,"device_name":"Shop phone","active":true,
               "remaining_roles":[reading["id"]],"before":{(agent):"manage"},"after":{(agent):"view"}})
    );
    let remove_input = |review: Value| json!({"workspace_id":ws,"preview":review});
    let remove = |review| host.call("devices.remove_custom_role", remove_input(review));
    assert_eq!(
        member.call("devices.preview_remove_custom_role", show(writing.clone())).await.unwrap_err().code,
        Code::Denied
    );
    assert_eq!(
        member.call("devices.remove_custom_role", remove_input(review.clone())).await.unwrap_err().code,
        Code::Denied
    );

    assign("reader", json!([writing]), json!({(agent):"manage"})).await.unwrap();
    assert_eq!(remove(review).await.unwrap_err().code, Code::Conflict);
    let writing = role_review(&host, &ws, "Writers").await;
    let review = preview(writing.clone()).await.unwrap();
    let cap = |level| json!({"id":linked,"workspace_id":ws,"agents":{(agent):level}});
    host.call("devices.set_agents", cap("chat")).await.unwrap();
    assert_eq!(remove(review).await.unwrap_err().code, Code::Conflict);
    assert_eq!(member.call("people.me", json!({})).await.unwrap()["agents"], json!({(agent):"chat"}));

    let conversation = host.call("conversations.create", json!({"agent_ids":[agent]})).await.unwrap();
    let chat = &conversation["id"];
    host.call("conversations.pause", json!({"id":chat})).await.unwrap();
    let queued = member
        .call("messages.send", json!({"conversation_id":chat,"text":"Review the sample"}))
        .await
        .unwrap();
    assert_eq!(queued["delivery"], "queued");
    let open_chat = host.call("conversations.create", json!({"agent_ids":[agent]})).await.unwrap();
    let open = member
        .call("messages.send", json!({"conversation_id":open_chat["id"],"text":"Start the sample review"}))
        .await
        .unwrap();
    let run_id = open["run_id"].as_str().unwrap();
    testkit::eventually("member's local test turn starts", || {
        brain.seen().iter().any(|seen| seen.run_id == run_id)
    })
    .await;
    let run_state = || {
        k.db()
            .read(|db| {
                Ok(db.query_row("SELECT state FROM runs WHERE id=?", [run_id], |r| r.get::<_, String>(0))?)
            })
            .unwrap()
    };
    let mut live = socket(&url, &token).await;
    let mut second = socket(&url, &token).await;
    let sessions = k.ext::<chausar_server::devices::Sessions>().unwrap();
    let review = preview(writing).await.unwrap();
    let mut altered = review.clone();
    let affected =
        altered["members"].as_array_mut().unwrap().iter_mut().find(|m| m["device_id"] == linked).unwrap();
    affected["after"] = json!({});
    assert_eq!(remove(altered).await.unwrap_err().code, Code::Conflict);
    assert_eq!(run_state(), "working");
    assert_eq!(sessions.count(&linked), 2);
    k.signal(Some(&ws), agent, "ready", json!({}));
    tokio::join!(wait_for_signal(&mut live, agent, "ready"), wait_for_signal(&mut second, agent, "ready"));
    // Leave a burst of permitted updates unread on both live subscriptions.
    for n in 0..64 {
        k.signal(Some(&ws), agent, "progress", json!({"n":n}));
    }
    remove(review.clone()).await.unwrap();
    assert_eq!(sessions.count(&linked), 0);
    k.signal(Some(&ws), agent, "progress", json!({"n":"after removal"}));
    assert_eq!(run_state(), "stopped");
    assert_eq!(remove(review).await.unwrap_err().code, Code::NotFound);
    for socket in [&mut live, &mut second] {
        let frames = until_closed(socket).await;
        assert!(!frames.iter().any(|frame| frame.contains("after removal")));
    }
    assert_eq!(member.call("people.me", json!({})).await.unwrap()["agents"], json!({(agent):"view"}));
    assert_eq!(http(&url, &token, "agents.get", Some(&ws), json!({"id":agent})).await.0, 200);
    let retry = json!({"conversation_id":chat,"text":"Try the old writing grant"});
    assert_eq!(http(&url, &token, "messages.send", Some(&ws), retry).await.0, 403);
    host.call("conversations.resume", json!({"id":chat})).await.unwrap();
    assert_eq!(host.call("messages.queue", json!({"conversation_id":chat})).await.unwrap(), json!([]));
    assert!(host.call("messages.get", json!({"id":queued["message_id"]})).await.is_err());
    let reader = person(&k, "reader", Role::Member, Some(&ws));
    assert_eq!(reader.call("agents.list", json!({})).await.unwrap(), json!([]));

    let review = preview(role_review(&host, &ws, "Readers").await).await.unwrap();
    assert_eq!(review["members"][0]["remaining_roles"], json!([]));
    assert_eq!(review["members"][0]["after"], json!({}));
    let mut reconnected = socket(&url, &token).await;
    remove(review).await.unwrap();
    until_closed(&mut reconnected).await;
    assert_eq!(http(&url, &token, "agents.get", Some(&ws), json!({"id":agent})).await.0, 404);
    host.call("devices.set_agents", json!({"id":linked,"workspace_id":ws,"agents":null})).await.unwrap();
    let list = host.call("devices.custom_roles", json!({"workspace_id":ws})).await.unwrap();
    assert_eq!(list["assignment_sets"][&linked], json!([]));
    assert_eq!(list["assignment_sets"]["reader"], json!([]));
    assert!(list["assignment_sets"].get("ordinary").is_none());
    assert_eq!(member.call("agents.list", json!({})).await.unwrap(), json!([]));
    assert_eq!(member.call("agents.get", json!({"id":agent})).await.unwrap_err().code, Code::NotFound);
    let ordinary = person(&k, "ordinary", Role::Member, Some(&ws));
    ordinary.call("agents.get", json!({"id":agent})).await.unwrap();
    k.shutdown().await;
}

#[test]
fn role_set_migration_preserves_legacy_grants_and_closed_assignments() {
    use chausar_kernel::rusqlite::Connection;
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "PRAGMA foreign_keys=ON;
         CREATE TABLE workspaces(id TEXT PRIMARY KEY);
         CREATE TABLE devices(id TEXT PRIMARY KEY);
         INSERT INTO workspaces VALUES('first'),('second');
         INSERT INTO devices VALUES('linked'),('closed'),('misfiled'),('unassigned');",
    )
    .unwrap();
    db.execute_batch(include_str!("../../../server/src/server_13.sql")).unwrap();
    db.execute_batch(
        "INSERT INTO device_custom_roles(id,workspace_id,name,agents) VALUES('role','first','Writers','{}');
         INSERT INTO device_custom_role_assignments VALUES
           ('linked','first','role'),('closed','first',NULL),('misfiled','second','role');",
    )
    .unwrap();
    db.execute_batch(include_str!("../../../server/src/server_20.sql")).unwrap();
    let count =
        |table| db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(count("device_custom_role_assignments"), 3);
    assert_eq!(count("device_custom_role_grants"), 1);
    assert_eq!(
        db.query_row("SELECT device_id FROM device_custom_role_grants", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "linked"
    );
    assert!(
        db.execute("INSERT INTO device_custom_role_grants VALUES('misfiled','second','role')", []).is_err()
    );
    db.execute("DELETE FROM device_custom_roles WHERE id='role'", []).unwrap();
    assert_eq!(count("device_custom_role_grants"), 0);
    assert_eq!(count("device_custom_role_assignments"), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn additional_team_device_inherits_both_scopes_and_later_role_edits() {
    let k = testkit::kernel(modules()).await;
    let host = testkit::owner(&k);
    let team = host
        .call(
            "devices.team_create",
            json!({
                "id":"sample-team", "shared":{"name":"Workshop"},
                "first_name":"Lee", "first":{"name":"Lee notes"},
                "second_name":"Mira","second":{"name":"Mira notes"}
            }),
        )
        .await
        .unwrap();
    let ws = team["shared_id"].as_str().unwrap();
    let personal = team["first_id"].as_str().unwrap();
    let shared = k.ctx(Actor::Owner, Some(ws));
    let shown = shared.call("agents.create", json!({"name":"Reader"})).await.unwrap();
    let hidden = shared.call("agents.create", json!({"name":"Archivist"})).await.unwrap();
    let agent = shown["id"].as_str().unwrap();
    let (url, owner) = served(&k).await;
    let mut invite = json!({"name":"Lee","role":"member","team_id":team["id"],"workspaces":[ws,personal]});
    let (_, id) = pair_for_real(&url, &owner, invite.clone()).await;
    invite["additional_device_for"] = json!(id);
    let first = create_role(&host, ws, "Readers", json!({(agent):"view"})).await;
    let second = create_role(&host, ws, "Helpers", json!({(agent):"manage"})).await;
    host.call(
        "devices.set_agents",
        json!({"id":id,"workspace_id":ws,
        "agents":{(agent):"chat",(hidden["id"].as_str().unwrap()):"manage"}}),
    )
    .await
    .unwrap();
    host.call(
        "devices.apply_custom_roles",
        json!({"workspace_id":ws, "device_id":id,
        "roles":[first,second],"reviewed_agents":{(agent):"chat"}}),
    )
    .await
    .unwrap();
    host.call(
        "devices.apply_custom_roles",
        json!({"workspace_id":personal, "device_id":id,
        "roles":[],"reviewed_agents":{}}),
    )
    .await
    .unwrap();
    let prior = role_review(&host, ws, "Helpers").await;
    let (token, linked) = pair_for_real(&url, &owner, invite).await;
    let check = async |room: &str| http(&url, &token, "people.me", Some(room), json!({})).await;
    assert_eq!(check(ws).await.1["ok"]["agents"], json!({(agent):"chat"}));
    assert_eq!(check(personal).await.1["ok"]["agents"], json!({}));
    assert_eq!(check(team["second_id"].as_str().unwrap()).await.0, 404);
    assert_eq!(http(&url, &token, "agents.get", Some(ws), json!({"id":hidden["id"]})).await.0, 404);
    let edit = |review: Value| {
        host.call(
            "devices.save_custom_role",
            json!({"workspace_id":ws,
        "name":"Helpers","review":review,"agents":{}}),
        )
    };
    assert_eq!(edit(prior).await.unwrap_err().code, Code::Conflict);
    let mut live = socket(&url, &token).await;
    edit(role_review(&host, ws, "Helpers").await).await.unwrap();
    until_closed(&mut live).await;
    assert_eq!(check(ws).await.1["ok"]["agents"], json!({(agent):"view"}));
    assert_eq!(
        person(&k, &linked, Role::Member, Some(ws))
            .call("agents.update", json!({"id":agent,"pinned":true}))
            .await
            .unwrap_err()
            .code,
        Code::Denied
    );
    k.shutdown().await;
}
