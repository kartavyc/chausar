use super::*;
use chausar_kernel::{Autonomy, Reach};
use chausar_server::devices::Sessions;

const REVIEW: &str = "devices.review_team_agents";
const LIMIT: &str = "devices.limit_team_agents";

async fn team(k: &Kernel) -> Value {
    testkit::owner(k)
        .call(
            "devices.team_create",
            json!({
                "id":"sample-workshop","shared":{"name":"Workshop"},
                "first_name":"Lee","first":{"name":"Lee personal"},
                "second_name":"Nila","second":{"name":"Nila personal"}
            }),
        )
        .await
        .unwrap()
}

fn invite(t: &Value, source: Option<&str>) -> Value {
    json!({"team_id":t["id"],"name":"Lee","role":"member",
        "workspaces":[t["first_id"],t["shared_id"]],"additional_device_for":source})
}

fn decision(review: &Value) -> Value {
    let limits = review["agents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| (a["id"].as_str().unwrap().to_owned(), json!("none")))
        .collect::<Map<_, _>>();
    json!({"personal_id":review["personal_id"],"revision":review["revision"],"limits":limits})
}

#[tokio::test(flavor = "multi_thread")]
async fn reviewed_team_limits_close_all_affected_sockets_and_travel_to_additional_devices() {
    let k = testkit::kernel(modules()).await;
    let t = team(&k).await;
    let ws = t["shared_id"].as_str().unwrap();
    let private = t["first_id"].as_str().unwrap();
    let host = k.ctx(Actor::Owner, Some(ws));
    let (url, owner) = served(&k).await;
    let (phone, id) = pair_for_real(&url, &owner, invite(&t, None)).await;
    let (pad, pad_id) = pair_for_real(&url, &owner, invite(&t, Some(&id))).await;
    let (desk, desk_id) = pair_for_real(&url, &owner, invite(&t, Some(&id))).await;
    let (other, other_id) =
        pair_for_real(&url, &owner, json!({"role":"member","name":"Lee","workspaces":[ws]})).await;
    let (_, owner_id) = pair_for_real(&url, &owner, json!({"role":"owner","name":"Lee"})).await;
    host.call("devices.set_role", json!({"id":pad_id,"role":"viewer"})).await.unwrap();
    let visible = host.call("agents.create", json!({"name":"Orders"})).await.unwrap();
    let visible = visible["id"].as_str().unwrap();
    let hidden = host.call("agents.create", json!({"name":"Accounts"})).await.unwrap();
    let hidden = hidden["id"].as_str().unwrap();
    let private_agent = k
        .ctx(Actor::Owner, Some(private))
        .call("agents.create", json!({"name":"Personal notes"}))
        .await
        .unwrap();
    let private_agent = private_agent["id"].as_str().unwrap();
    host.call(
        "devices.set_agents",
        json!({"id":id,"workspace_id":private,"agents":{(private_agent):"view"}}),
    )
    .await
    .unwrap();
    let role = json!({"workspace_id":ws,"name":"Receipts","agents":{(visible):"view",(hidden):"chat"}});
    host.call("devices.save_custom_role", role.clone()).await.unwrap();
    let saved = host.call("devices.custom_roles", json!({"workspace_id":ws})).await.unwrap();
    host.call(
        "devices.apply_custom_roles",
        json!({"workspace_id":ws,"device_id":desk_id,
        "roles":[saved["roles"][0]], "reviewed_agents":role["agents"]}),
    )
    .await
    .unwrap();

    let input = json!({"personal_id":private});
    let prior = host.call(REVIEW, input.clone()).await.unwrap();
    let list = host.call("devices.custom_roles", json!({"workspace_id":ws})).await.unwrap();
    let mut renamed = role.clone();
    renamed["review"] = list["roles"][0].clone();
    renamed["name"] = json!("Receipts desk");
    host.call("devices.save_custom_role", renamed).await.unwrap();
    assert_eq!(host.call(LIMIT, decision(&prior)).await.unwrap_err().code, Code::Conflict);

    let pending = host.call("devices.pair_start", invite(&t, Some(&id))).await.unwrap();
    let sessions = k.ext::<Sessions>().unwrap();
    let mut first = socket(&url, &phone).await;
    let mut second = socket(&url, &pad).await;
    let mut third = socket(&url, &desk).await;
    let _other = socket(&url, &other).await;
    let review = host.call(REVIEW, input.clone()).await.unwrap();
    let devices = review["devices"].as_array().unwrap();
    assert_eq!(devices.len(), 3);
    assert!(devices.iter().all(|d| d["live"] == 1));
    let device = |key: &str| devices.iter().find(|d| d["device"]["id"] == key).unwrap();
    assert_eq!(device(&pad_id)["levels"][visible], "view");
    assert_eq!(device(&desk_id)["levels"], role["agents"]);
    assert_eq!(device(&desk_id)["roles"], json!(["Receipts desk"]));
    assert_eq!(device(&id)["includes_future"], true);
    assert_eq!(device(&desk_id)["includes_future"], false);
    assert_eq!(review["invites"][0]["id"], pending["id"]);
    for excluded in [private_agent, &owner_id, &other_id, pending["code"].as_str().unwrap()] {
        assert!(!review.to_string().contains(excluded));
    }
    let mut change = decision(&review);
    change["limits"][visible] = json!("chat");
    // A new connection changes the count, not the reviewed permission.
    let mut another = socket(&url, &phone).await;
    assert_eq!(host.call(REVIEW, input.clone()).await.unwrap()["revision"], review["revision"]);
    let (one, two) = tokio::join!(host.call(LIMIT, change.clone()), host.call(LIMIT, change.clone()));
    one.unwrap();
    two.unwrap();
    for socket in [&mut first, &mut second, &mut third, &mut another] {
        assert!(until_closed(socket).await.last().is_some_and(|m| m.contains("disconnected by the owner")));
    }
    assert_eq!(sessions.count(&other_id), 1);
    assert_eq!(http(&url, &other, "agents.get", Some(ws), json!({"id":hidden})).await.0, 200);
    let used = reqwest::Client::new()
        .post(format!("{url}/api/pair"))
        .json(&json!({"code":pending["code"]}))
        .send()
        .await
        .unwrap();
    assert_eq!(used.status().as_u16(), 404);
    let future = host.call("agents.create", json!({"name":"New accounts"})).await.unwrap();
    // Expanding a reusable role must not reopen a hidden agent or override the new device cap.
    let list = host.call("devices.custom_roles", json!({"workspace_id":ws})).await.unwrap();
    host.call(
        "devices.save_custom_role",
        json!({
            "workspace_id":ws,"name":"Receipts desk","review":list["roles"][0],
            "agents":{(visible):"manage",(hidden):"manage",(future["id"].as_str().unwrap()):"manage"}
        }),
    )
    .await
    .unwrap();
    let (next, _) = pair_for_real(&url, &owner, invite(&t, Some(&id))).await;
    for (token, level) in [(&phone, "chat"), (&pad, "view"), (&desk, "view"), (&next, "chat")] {
        let me = http(&url, token, "people.me", Some(ws), json!({})).await.1;
        assert_eq!(me["ok"]["agents"], json!({(visible):level}));
        assert_eq!(http(&url, token, "agents.get", Some(ws), json!({"id":hidden})).await.0, 404);
        assert_eq!(http(&url, token, "agents.get", Some(ws), json!({"id":future["id"]})).await.0, 404);
        assert_eq!(
            http(&url, token, "agents.update", Some(ws), json!({"id":visible,"pinned":true})).await.0,
            403
        );
        assert!(http(&url, token, REVIEW, Some(ws), input.clone()).await.0 >= 400);
    }
    assert_eq!(
        http(&url, &phone, "people.me", Some(private), json!({})).await.1["ok"]["agents"],
        json!({(private_agent):"view"})
    );
    // A device editor left open before the team decision cannot silently clear the new ceiling.
    assert_eq!(
        host.call(
            "devices.set_agents",
            json!({"id":id,"workspace_id":ws,"agents":null,
        "review":{"role":"member","agents":null}})
        )
        .await
        .unwrap_err()
        .code,
        Code::Conflict
    );
    host.call("devices.set_agents", json!({"id":id,"workspace_id":ws,"agents":null})).await.unwrap();
    let _fresh = socket(&url, &phone).await;
    host.call(LIMIT, change).await.unwrap();
    assert_eq!(sessions.count(&id), 1);
    assert_eq!(http(&url, &phone, "agents.get", Some(ws), json!({"id":future["id"]})).await.0, 200);
    assert_eq!(
        k.db()
            .read(|db| Ok(db.query_row(
                "SELECT count(*) FROM events WHERE kind='team_agents_limited'",
                [],
                |r| r.get::<_, i64>(0)
            )?))
            .unwrap(),
        1
    );
    k.shutdown().await;
}

#[tokio::test]
async fn team_review_rejects_stale_decisions_wrong_login_and_partial_writes() {
    let k = testkit::kernel(modules()).await;
    let t = team(&k).await;
    let ws = t["shared_id"].as_str().unwrap();
    let host = k.ctx(Actor::Owner, Some(ws));
    let (url, owner) = served(&k).await;
    let (_, id) = pair_for_real(&url, &owner, invite(&t, None)).await;
    let input = json!({"personal_id":t["first_id"]});
    let read = || host.call(REVIEW, input.clone());
    let first = decision(&read().await.unwrap());
    let (_, second) = pair_for_real(&url, &owner, invite(&t, Some(&id))).await;
    assert_eq!(host.call(LIMIT, first).await.unwrap_err().code, Code::Conflict);
    let (_, owner_device) = pair_for_real(&url, &owner, json!({"role":"owner"})).await;
    let paired = host.clone().with_device(Some(&owner_device), true);
    let by_paired = decision(&paired.call(REVIEW, input.clone()).await.unwrap());
    assert_eq!(host.call(LIMIT, by_paired.clone()).await.unwrap_err().code, Code::Conflict);
    host.call("devices.set_role", json!({"id": owner_device,"role":"viewer","workspaces":[ws]}))
        .await
        .unwrap();
    assert!(paired.call(LIMIT, by_paired.clone()).await.is_err());
    host.call("devices.set_role", json!({"id":owner_device,"role":"owner"})).await.unwrap();
    assert_eq!(paired.call(LIMIT, by_paired).await.unwrap_err().code, Code::Conflict);
    let before = decision(&read().await.unwrap());
    host.call("agents.create", json!({"name":"Review"})).await.unwrap();
    assert_eq!(host.call(LIMIT, before).await.unwrap_err().code, Code::Conflict);
    let before = decision(&read().await.unwrap());
    for agents in [json!({}), Value::Null] {
        host.call("devices.set_agents", json!({"id":id,"workspace_id":ws,"agents":agents})).await.unwrap();
    }
    assert_eq!(host.call(LIMIT, before).await.unwrap_err().code, Code::Conflict);
    let before = decision(&read().await.unwrap());
    k.db().write(|tx| {
        tx.execute("INSERT INTO email_accounts(id,email,created_at) VALUES('new','new@example.test',?)",[tx.now])?;
        tx.execute("INSERT INTO account_sessions(device,account_id,started_at,expires_at,generation) VALUES('host','new',?,?,'sample')",[tx.now,tx.now+60000])?;
        Ok(())
    }).unwrap();
    assert_eq!(host.call(LIMIT, before).await.unwrap_err().code, Code::Conflict);
    let before = decision(&read().await.unwrap());
    let pending = host.call("devices.pair_start", invite(&t, Some(&id))).await.unwrap();
    assert_eq!(host.call(LIMIT, before).await.unwrap_err().code, Code::Conflict);
    let change = decision(&read().await.unwrap());
    let mut invalid = change.clone();
    invalid["limits"]["other_agent"] = json!("manage");
    assert!(host.call(LIMIT, invalid).await.is_err());
    assert!(testkit::owner(&k).call(LIMIT, change.clone()).await.is_err());
    let mut denied = vec![
        person(&k, &id, Role::Member, Some(ws)),
        host.clone().with_device(Some(&id), true),
        k.ctx(Actor::system("fixture"), Some(ws)),
    ];
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        denied.push(k.ctx(
            Actor::Workflow {
                workflow_id: "fictional".into(),
                run_id: "run".into(),
                step: None,
                reach: Some(Reach { autonomy, agents: vec![], tools: None, author: None }),
            },
            Some(ws),
        ));
    }
    for actor in denied {
        assert!(actor.call(REVIEW, input.clone()).await.is_err());
        assert!(actor.call(LIMIT, change.clone()).await.is_err());
    }
    let sessions = k.ext::<Sessions>().unwrap();
    let (_, a) = sessions.open(&id);
    let (_, b) = sessions.open(&second);
    k.db()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER fail_limits BEFORE INSERT ON events WHEN NEW.kind='team_agents_limited'
            BEGIN SELECT RAISE(ABORT,'synthetic failure'); END;",
            )?;
            Ok(())
        })
        .unwrap();
    assert!(host.call(LIMIT, change.clone()).await.is_err());
    assert!(!a.is_cancelled() && !b.is_cancelled());
    let review = read().await.unwrap();
    assert_eq!(review["invites"][0]["id"], pending["id"]);
    assert_eq!(decision(&review), change);
    k.db()
        .write(|tx| {
            tx.execute_batch("DROP TRIGGER fail_limits;")?;
            Ok(())
        })
        .unwrap();
    host.call(LIMIT, change).await.unwrap();
    assert!(a.is_cancelled() && b.is_cancelled());
    let mut broaden = decision(&read().await.unwrap());
    let key = broaden["limits"].as_object().unwrap().keys().next().unwrap().clone();
    broaden["limits"][key] = json!("view");
    assert_eq!(host.call(LIMIT, broaden).await.unwrap_err().code, Code::Conflict);
    k.shutdown().await;
}

#[tokio::test]
async fn invitations_logins_and_decisions_stay_on_the_issuing_engine() {
    let a = testkit::kernel(modules()).await;
    let b = testkit::kernel(modules()).await;
    let left = team(&a).await;
    let right = team(&b).await;
    let (url_a, _) = served(&a).await;
    let (url_b, owner_b) = served(&b).await;
    let room_a = left["shared_id"].as_str().unwrap();
    let room_b = right["shared_id"].as_str().unwrap();
    let host_a = a.ctx(Actor::Owner, Some(room_a));
    let host_b = b.ctx(Actor::Owner, Some(room_b));
    let ticket = host_a.call("devices.pair_start", invite(&left, None)).await.unwrap();
    let client = reqwest::Client::new();
    let preview = |url: &str| {
        client.post(format!("{url}/api/pair/preview")).json(&json!({"code":ticket["code"]})).send()
    };
    assert_eq!(preview(&url_b).await.unwrap().status().as_u16(), 404);
    let shown = preview(&url_a).await.unwrap().json::<Value>().await.unwrap();
    assert_eq!(shown["ok"]["role"], "member");
    assert_eq!(shown["ok"]["rooms"].as_array().unwrap().len(), 2);
    let paired = client
        .post(format!("{url_a}/api/pair"))
        .json(&json!({
            "code":ticket["code"],"revision":shown["ok"]["revision"],"platform":"test"
        }))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    let token_a = paired["ok"]["token"].as_str().unwrap();
    assert_eq!(preview(&url_a).await.unwrap().status().as_u16(), 404);
    let (token_b, id_b) = pair_for_real(&url_b, &owner_b, invite(&right, None)).await;
    assert_eq!(http(&url_b, token_a, "people.me", Some(room_b), json!({})).await.0, 401);
    let access_a = host_a.call(REVIEW, json!({"personal_id":left["first_id"]})).await.unwrap();
    let access_b = host_b.call(REVIEW, json!({"personal_id":right["first_id"]})).await.unwrap();
    let mut wrong = decision(&access_b);
    wrong["revision"] = access_a["revision"].clone();
    assert_eq!(host_b.call(LIMIT, wrong).await.unwrap_err().code, Code::Conflict);
    let _live = socket(&url_b, &token_b).await;
    host_a.call(LIMIT, decision(&access_a)).await.unwrap();
    assert_eq!(b.ext::<Sessions>().unwrap().count(&id_b), 1);
    assert_eq!(
        http(&url_a, token_a, "people.me", Some(room_a), json!({})).await.1["ok"]["agents"],
        json!({})
    );
    assert!(http(&url_b, &token_b, "people.me", Some(room_b), json!({})).await.1["ok"]["agents"].is_null());
    a.shutdown().await;
    b.shutdown().await;
}

#[tokio::test]
async fn history_follows_saved_agent_levels_through_role_changes_and_workspace_removal() {
    let k = testkit::kernel(modules()).await;
    let t = team(&k).await;
    let ws = t["shared_id"].as_str().unwrap();
    let personal = t["first_id"].as_str().unwrap();
    let host = k.ctx(Actor::Owner, Some(ws));
    let (url, owner) = served(&k).await;
    let (token, id) = pair_for_real(&url, &owner, invite(&t, None)).await;
    let orders = host.call("agents.create", json!({"name":"Order desk"})).await.unwrap();
    let orders = orders["id"].as_str().unwrap();
    let stock = host.call("agents.create", json!({"name":"Stock room"})).await.unwrap();
    let stock = stock["id"].as_str().unwrap();
    let history = || host.call("devices.history", json!({}));
    let edit = || http(&url, &token, "agents.update", Some(ws), json!({"id":orders,"pinned":true}));
    let read = || http(&url, &token, "agents.get", Some(ws), json!({"id":orders}));
    host.call(
        "devices.set_agents",
        json!({"id":id,"workspace_id":ws,
        "agents":{(orders):"manage",(stock):"view"}}),
    )
    .await
    .unwrap();
    assert_eq!(edit().await.0, 200);

    for (role, before, after, status) in
        [("viewer", "manage", "view", 403), ("member", "view", "manage", 200)]
    {
        host.call("devices.set_role", json!({"id":id,"role":role})).await.unwrap();
        let log = history().await.unwrap();
        assert_eq!(log[0]["kind"], "role");
        let row = &log[1];
        assert_eq!(row["kind"], "agents");
        assert_eq!(row["prior"]["role"], log[0]["prior"]["role"]);
        assert_eq!(row["granted"]["role"], role);
        assert_eq!(row["granted"]["rooms"], json!(["Workshop"]));
        assert_eq!(
            row["granted"]["agent_changes"]["levels"],
            json!([{"name":"Order desk","before":before,"after":after}])
        );
        assert_eq!(edit().await.0, status);
        assert_eq!(read().await.0, 200);
        let (status, denied) = http(&url, &token, "devices.history", Some(ws), json!({})).await;
        assert!(status >= 400);
        for private in ["Order desk", "Stock room", "Workshop", "Lee personal", orders, ws] {
            assert!(!denied.to_string().contains(private));
        }
    }

    let review =
        host.call("devices.preview_remove_team_member", json!({"personal_id":personal})).await.unwrap();
    host.call("devices.remove_team_member", json!({"personal_id":personal,"revision":review["revision"]}))
        .await
        .unwrap();
    assert!(read().await.0 >= 400);
    assert_eq!(http(&url, &token, "people.me", Some(personal), json!({})).await.0, 200);
    let saved = history().await.unwrap();
    assert_eq!(saved[0]["kind"], "workspaces");
    assert_eq!(
        saved[1]["granted"]["agent_changes"]["levels"],
        json!([
            {"name":"Order desk","before":"manage","after":"none"},
            {"name":"Stock room","before":"view","after":"none"}
        ])
    );
    for private in [personal, ws, orders, stock, "Lee personal", &id, &token] {
        assert!(!saved[1].to_string().contains(private));
    }
    host.call("agents.update", json!({"id":orders,"name":"Renamed desk"})).await.unwrap();
    host.call("agents.archive", json!({"id":stock})).await.unwrap();
    host.call("devices.rename", json!({"id":id,"name":"Renamed device"})).await.unwrap();
    assert_eq!(history().await.unwrap(), saved);

    host.call("devices.set_workspaces", json!({"id":id,"workspaces":[ws,personal]})).await.unwrap();
    assert_eq!(read().await.0, 200);
    let restored = history().await.unwrap();
    assert_eq!(
        restored[1]["granted"]["agent_changes"]["levels"][0],
        json!({"name":"Renamed desk","before":"none","after":"manage"})
    );
    host.write(|tx| {
        tx.execute_batch(
            "CREATE TRIGGER fail_history BEFORE INSERT ON device_access_history
            WHEN NEW.kind='agents' BEGIN SELECT RAISE(ABORT,'broken history'); END;",
        )?;
        Ok(())
    })
    .unwrap();
    host.call("devices.set_agents", json!({"id":id,"workspace_id":ws,"agents":{}})).await.unwrap();
    assert_eq!(read().await.0, 404);
    assert_eq!(history().await.unwrap(), restored);
    k.shutdown().await;
}

#[path = "team_admin.rs"]
mod team_admin;

#[path = "access_history.rs"]
mod access_history;
