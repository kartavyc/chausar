use super::*;

const DESIGNATE: &str = "devices.set_team_admin";
const CANDIDATES: &str = "devices.review_team_admin";
const LOG: &str = "team_access.history";
const REVIEW_OTHER: &str = "team_access.review";
const LOWER: &str = "team_access.limit";

async fn designate(host: &Ctx, device: Option<&str>) {
    let r = host.call(CANDIDATES, json!({})).await.unwrap();
    host.call(DESIGNATE, json!({"revision":r["revision"],"device_id":device})).await.unwrap();
}

fn delegated(review: &Value) -> Value {
    let mut i = decision(review);
    i.as_object_mut().unwrap().remove("personal_id");
    i
}

#[tokio::test(flavor = "multi_thread")]
async fn host_delegates_to_one_device_only_and_admin_can_only_reduce_the_other_members_shared_levels() {
    let k = testkit::kernel(modules()).await;
    let t = team(&k).await;
    let ws = t["shared_id"].as_str().unwrap();
    let private = t["second_id"].as_str().unwrap();
    let host = k.ctx(Actor::Owner, Some(ws));
    let (url, owner) = served(&k).await;
    let (admin, id) = pair_for_real(&url, &owner, invite(&t, None)).await;
    let (twin, other_id) =
        pair_for_real(&url, &owner, json!({"role":"member","name":"Lee","workspaces":[ws]})).await;
    let (mate, mid) = pair_for_real(
        &url,
        &owner,
        json!({"team_id":t["id"],"role":"member","name":"Nila","workspaces":[private,ws]}),
    )
    .await;
    let (paired, _) = pair_for_real(&url, &owner, json!({"role":"owner","name":"Lee"})).await;
    let a = host.call("agents.create", json!({"name":"Workshop orders"})).await.unwrap();
    let a = a["id"].as_str().unwrap();
    let b = host.call("agents.create", json!({"name":"Purchases"})).await.unwrap();
    let b = b["id"].as_str().unwrap();
    let secret = k
        .ctx(Actor::Owner, Some(private))
        .call("agents.create", json!({"name":"Fictional private notebook"}))
        .await
        .unwrap();
    let secret = secret["id"].as_str().unwrap();
    host.call("devices.set_agents", json!({"id":mid,"workspace_id":private,"agents":{(secret):"view"}}))
        .await
        .unwrap();
    host.call("devices.set_agents", json!({"id":mid,"workspace_id":ws,"agents":{(a):"chat",(b):"manage"}}))
        .await
        .unwrap();
    host.call(
        "devices.save_custom_role",
        json!({"workspace_id":ws,"name":"Team admin","agents":{(a):"manage",(b):"view"}}),
    )
    .await
    .unwrap();
    let roles = host.call("devices.custom_roles", json!({"workspace_id":ws})).await.unwrap();
    host.call("devices.apply_custom_roles",json!({"workspace_id":ws,"device_id":mid,"roles":[roles["roles"][0]],"reviewed_agents":{(a):"chat",(b):"view"}})).await.unwrap();
    let candidates = host.call(CANDIDATES, json!({})).await.unwrap();
    assert_eq!(candidates["candidates"].as_array().unwrap().len(), 1);
    assert_eq!(candidates["candidates"][0]["device_id"], id);
    for device in [&mid, &other_id] {
        assert!(
            host.call(DESIGNATE, json!({"revision":candidates["revision"],"device_id":device}))
                .await
                .is_err()
        );
    }
    let assign = json!({"revision":candidates["revision"],"device_id":id});
    for token in [&admin, &twin, &mate, &paired] {
        assert!(http(&url, token, DESIGNATE, Some(ws), assign.clone()).await.0 >= 400);
    }
    for token in [&admin, &twin, &mate] {
        assert_eq!(http(&url, token, LOG, Some(ws), json!({})).await.0, 403);
        assert!(
            !http(&url, token, "people.me", Some(ws), json!({})).await.1["ok"]["may"]
                .to_string()
                .contains("team_access.")
        );
    }
    let mut first = socket(&url, &admin).await;
    host.call(DESIGNATE, assign.clone()).await.unwrap();
    until_closed(&mut first).await;
    let me = http(&url, &admin, "people.me", Some(ws), json!({})).await.1;
    assert_eq!(me["ok"]["role"], "member");
    for op in [LOG, REVIEW_OTHER, LOWER] {
        assert!(me["ok"]["may"].as_array().unwrap().contains(&json!(op)), "{op}");
    }
    let (second, _) = pair_for_real(&url, &owner, invite(&t, Some(&id))).await;
    for token in [&second, &twin, &mate] {
        assert_eq!(http(&url, token, LOG, Some(ws), json!({})).await.0, 403);
    }
    for (op, input) in [
        (DESIGNATE, assign.clone()),
        ("devices.history", json!({})),
        ("devices.list", json!({})),
        ("devices.set_role", json!({"id":id,"role":"owner"})),
        ("devices.set_agents", json!({"id":mid,"workspace_id":ws,"agents":null})),
        (
            "devices.apply_custom_roles",
            json!({"device_id":id,"workspace_id":ws,"roles":[],"reviewed_agents":{}}),
        ),
        (REVIEW, json!({"personal_id":private})),
        (REVIEW_OTHER, json!({"personal_id":t["first_id"]})),
    ] {
        assert!(http(&url, &admin, op, Some(ws), input).await.0 >= 400, "{op}");
    }
    for room in [None, Some(private), t["first_id"].as_str()] {
        assert!(http(&url, &admin, LOG, room, json!({})).await.0 >= 400);
    }
    assert!(http(&url, &admin, "agents.get", Some(private), json!({"id":secret})).await.0 >= 400);
    let (status, r) = http(&url, &admin, REVIEW_OTHER, Some(ws), json!({})).await;
    assert_eq!(status, 200, "{r}");
    let review = &r["ok"];
    assert_eq!(review["member_name"], "Nila");
    for field in ["personal_id", "invites"] {
        assert!(review.get(field).is_none());
    }
    assert!(review["devices"][0].get("live").is_none());
    assert_eq!(review["devices"][0]["levels"], json!({(a):"chat",(b):"view"}));
    let mut lower = delegated(review);
    lower["limits"][a] = json!("view");
    let mut higher = lower.clone();
    higher["limits"][b] = json!("manage");
    assert!(http(&url, &admin, LOWER, Some(ws), higher).await.0 >= 400);
    let mut wrong = lower.clone();
    wrong["personal_id"] = t["first_id"].clone();
    assert!(http(&url, &admin, LOWER, Some(ws), wrong).await.0 >= 400);
    let mut live = socket(&url, &mate).await;
    let (status, reply) = http(&url, &admin, LOWER, Some(ws), lower.clone()).await;
    assert_eq!(status, 200, "{reply}");
    until_closed(&mut live).await;
    assert_eq!(http(&url, &admin, LOWER, Some(ws), lower.clone()).await.0, 200);
    assert_eq!(
        http(&url, &mate, "people.me", Some(ws), json!({})).await.1["ok"]["agents"],
        json!({(a):"view"})
    );
    assert_eq!(
        http(&url, &mate, "people.me", Some(private), json!({})).await.1["ok"]["agents"],
        json!({(secret):"view"})
    );
    let log = http(&url, &admin, LOG, Some(ws), json!({})).await.1;
    let changes = &log["ok"];
    assert_eq!(*changes, host.call(LOG, json!({})).await.unwrap());
    assert_eq!(changes[0]["kind"], "agents");
    assert!(changes[0]["changed_by"].as_str().unwrap().contains("Lee"));
    assert!(changes.to_string().contains("admin_granted"));
    assert!(changes.to_string().contains("joined"));
    for excluded in
        [secret, private, "Fictional private notebook", "Nila personal", "Lee personal", &mid, &other_id]
    {
        assert!(!changes.to_string().contains(excluded));
        assert!(!review.to_string().contains(excluded));
    }
    let stale = delegated(&http(&url, &admin, REVIEW_OTHER, Some(ws), json!({})).await.1["ok"]);
    let mut old = socket(&url, &admin).await;
    designate(&host, None).await;
    until_closed(&mut old).await;
    assert_eq!(http(&url, &admin, LOG, Some(ws), json!({})).await.0, 403);
    assert!(host.call(DESIGNATE, assign).await.is_err());
    designate(&host, Some(&id)).await;
    assert!(http(&url, &admin, LOWER, Some(ws), stale).await.0 >= 400);
    for agents in [json!({}), Value::Null] {
        host.call("devices.set_agents", json!({"id":id,"workspace_id":ws,"agents":agents})).await.unwrap();
        assert!(http(&url, &admin, LOG, Some(ws), json!({})).await.0 >= 400);
    }
    assert_eq!(host.call(CANDIDATES, json!({})).await.unwrap()["current"], Value::Null);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn team_admin_history_is_independent_bounded_and_not_granted_to_automation_or_old_sessions() {
    let k = testkit::kernel(modules()).await;
    let t = team(&k).await;
    let ws = t["shared_id"].as_str().unwrap();
    let host = k.ctx(Actor::Owner, Some(ws));
    let (url, owner) = served(&k).await;
    let (_, id) = pair_for_real(&url, &owner, invite(&t, None)).await;
    let (_, other) = pair_for_real(
        &url,
        &owner,
        json!({"team_id":t["id"],"role":"member","name":"Nila","workspaces":[t["second_id"],ws]}),
    )
    .await;
    let admin = person(&k, &id, Role::Member, Some(ws)).with_device(Some(&id), true);
    let other_login = person(&k, &other, Role::Member, Some(ws)).with_device(Some(&other), true);
    designate(&host, Some(&id)).await;
    let review = admin.call(REVIEW_OTHER, json!({})).await.unwrap();
    let assign = host.call(CANDIDATES, json!({})).await.unwrap();
    let promote = json!({"revision":assign["revision"],"device_id":other});
    let mut denied = vec![
        person(&k, &id, Role::Member, Some(ws)),
        person(&k, &id, Role::Viewer, Some(ws)).with_device(Some(&id), true),
        person(&k, &id, Role::Member, Some(ws)).with_device(Some(&other), true),
        admin.clone().with_model_request("fictional".into()),
        k.ctx(Actor::system("fixture"), Some(ws)),
        k.ctx(Actor::Agent { agent_id: "fictional".into(), run_id: "run".into() }, Some(ws)),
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
        for (op, input) in [
            (CANDIDATES, json!({})),
            (DESIGNATE, promote.clone()),
            (LOG, json!({})),
            (REVIEW_OTHER, json!({})),
            (LOWER, delegated(&review)),
        ] {
            assert!(actor.call(op, input).await.is_err(), "{op} allowed for {:?}", actor.actor);
        }
    }
    let pending = host
        .call(
            "devices.pair_start",
            json!({"team_id":t["id"],"role":"member","name":"Nila",
            "workspaces":[t["second_id"],ws],"additional_device_for":other}),
        )
        .await
        .unwrap();
    assert!(admin.call(REVIEW_OTHER, json!({})).await.is_err());
    assert!(admin.call(LOWER, delegated(&review)).await.is_err());
    assert!(
        !admin.call(LOG, json!({})).await.unwrap().to_string().contains(pending["code"].as_str().unwrap())
    );
    for i in 0..502 {
        let role = if i % 2 == 0 { "viewer" } else { "member" };
        host.call("devices.set_role", json!({"id":other,"role":role})).await.unwrap();
    }
    let rows = admin.call(LOG, json!({})).await.unwrap();
    let values = rows.as_array().unwrap();
    assert_eq!(values.len(), 500);
    assert!(
        values
            .windows(2)
            .all(|pair| pair[0]["seq"].as_i64().unwrap() == pair[1]["seq"].as_i64().unwrap() + 1)
    );
    assert!(values.iter().all(|v| v["kind"] == "role" && v["granted"]["rooms"] == json!(["Workshop"])));
    assert_eq!(values[0]["prior"]["role"], "viewer");
    assert_eq!(values[0]["granted"]["role"], "member");
    let n: i64 = k
        .db()
        .read(|db| {
            Ok(db.query_row("SELECT count(*) FROM device_team_history WHERE shared_id=?", [ws], |r| {
                r.get(0)
            })?)
        })
        .unwrap();
    assert_eq!(n, 500);
    let unrelated = testkit::first_workspace(&k);
    let (_, unrelated_id) =
        pair_for_real(&url, &owner, json!({"role":"member","name":"Nila","workspaces":[unrelated]})).await;
    host.call("devices.set_role", json!({"id":unrelated_id,"role":"viewer"})).await.unwrap();
    assert_eq!(admin.call(LOG, json!({})).await.unwrap(), rows);
    assert!(host.call(DESIGNATE, promote).await.is_err());
    let sessions = k.ext::<Sessions>().unwrap();
    let (_, a) = sessions.open(&id);
    let (_, b) = sessions.open(&other);
    designate(&host, Some(&other)).await;
    assert!(a.is_cancelled() && b.is_cancelled());
    assert!(admin.call(LOG, json!({})).await.is_err());
    assert!(admin.call(LOWER, delegated(&review)).await.is_err());
    assert_eq!(other_login.call(LOG, json!({})).await.unwrap()[0]["kind"], "admin_granted");
    for role in ["viewer", "member"] {
        host.call("devices.set_role", json!({"id":other,"role":role})).await.unwrap();
        assert!(other_login.call(LOG, json!({})).await.is_err());
    }
    designate(&host, Some(&other)).await;
    k.db()
        .write(|tx| {
            tx.execute("UPDATE settings SET value='lin_synthetic_restore' WHERE key='engine.lineage'", [])?;
            Ok(())
        })
        .unwrap();
    assert!(other_login.call(LOG, json!({})).await.is_err());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn team_admin_grants_require_audit_and_loss_of_shared_access_cannot_be_undone_by_a_stale_window() {
    let k = testkit::kernel(modules()).await;
    let t = team(&k).await;
    let ws = t["shared_id"].as_str().unwrap();
    let personal = t["first_id"].as_str().unwrap();
    let host = k.ctx(Actor::Owner, Some(ws));
    let (url, owner) = served(&k).await;
    let (_, id) = pair_for_real(&url, &owner, invite(&t, None)).await;
    let admin = person(&k, &id, Role::Member, Some(ws)).with_device(Some(&id), true);
    let review = host.call(CANDIDATES, json!({})).await.unwrap();
    let request = json!({"revision":review["revision"],"device_id":id});
    let sessions = k.ext::<Sessions>().unwrap();
    let (_, existing) = sessions.open(&id);
    let break_history = || {
        k.db()
            .write(|tx| {
                tx.execute_batch(
                    "CREATE TRIGGER fail_admin BEFORE INSERT ON device_team_history
                BEGIN SELECT RAISE(ABORT,'unavailable'); END;",
                )?;
                Ok(())
            })
            .unwrap();
    };
    break_history();
    assert!(host.call(DESIGNATE, request.clone()).await.is_err());
    assert!(!existing.is_cancelled());
    assert!(admin.call(LOG, json!({})).await.is_err());
    k.db()
        .write(|tx| {
            tx.execute_batch("DROP TRIGGER fail_admin;")?;
            Ok(())
        })
        .unwrap();
    host.call(DESIGNATE, request.clone()).await.unwrap();
    assert!(existing.is_cancelled());
    assert_eq!(host.call("devices.history", json!({})).await.unwrap()[0]["kind"], "admin_granted");
    let (_, live) = sessions.open(&id);
    break_history();
    designate(&host, None).await;
    assert!(live.is_cancelled());
    assert!(admin.call(LOG, json!({})).await.is_err());
    k.db()
        .write(|tx| {
            tx.execute_batch("DROP TRIGGER fail_admin;")?;
            Ok(())
        })
        .unwrap();
    designate(&host, Some(&id)).await;
    for rooms in [json!([personal]), json!([personal, ws])] {
        host.call("devices.set_workspaces", json!({"id":id,"workspaces":rooms})).await.unwrap();
        assert!(admin.call(LOG, json!({})).await.is_err());
    }
    assert!(host.call(DESIGNATE, request).await.is_err());
    designate(&host, Some(&id)).await;
    host.call("devices.revoke", json!({"id":id})).await.unwrap();
    assert!(admin.call(LOG, json!({})).await.is_err());
    assert!(host.call(CANDIDATES, json!({})).await.unwrap()["candidates"].as_array().unwrap().is_empty());
    k.shutdown().await;
}

#[path = "team_admin_scope.rs"]
mod scope;
