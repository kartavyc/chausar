//! Exercise the authenticated kernel door without a network listener.
use super::*;

struct Workshop {
    k: Kernel,
    host: Ctx,
    manager: Ctx,
    ws: String,
    a: String,
    b: String,
}

const MANAGER: &str = "dev_11111111";
const TWIN: &str = "dev_22222222";
const MEMBER: &str = "dev_33333333";
const EXTRA: &str = "dev_44444444";
const OTHER: &str = "dev_55555555";

impl Workshop {
    async fn new() -> Self {
        let k = testkit::kernel(modules()).await;
        let t = team(&k).await;
        let ws = t["shared_id"].as_str().unwrap().to_owned();
        let host = k.ctx(Actor::Owner, Some(&ws));
        let manager = login(&k, MANAGER, &ws);
        for (id, room) in [(MANAGER, "first_id"), (TWIN, "first_id"), (MEMBER, "second_id")] {
            let personal = t[room].as_str().unwrap();
            pair(&k, id, "member", Some(&[&ws, personal]));
            k.db()
                .write(|tx| {
                    tx.execute(
                        "UPDATE devices SET name='Private desk',team_room=? WHERE id=?",
                        [personal, id],
                    )?;
                    Ok(())
                })
                .unwrap();
        }
        pair(&k, EXTRA, "member", Some(&[&ws]));
        host.call("devices.rename", json!({"id":EXTRA,"name":"Nila"})).await.unwrap();
        pair(&k, OTHER, "member", Some(&[&ws, &testkit::first_workspace(&k)]));
        let agent = |name: &'static str| host.call("agents.create", json!({"name":name}));
        let a = agent("Orders").await.unwrap()["id"].as_str().unwrap().to_owned();
        let b = agent("Accounts").await.unwrap()["id"].as_str().unwrap().to_owned();
        Self { k, host, manager, ws, a, b }
    }

    async fn assign(&self, targets: Value) -> Value {
        let r = self.host.call(CANDIDATES, json!({})).await.unwrap();
        let i = json!({"revision":r["revision"],"device_id":MANAGER,"targets":targets});
        self.host.call(DESIGNATE, i.clone()).await.unwrap();
        i
    }

    async fn grant(&self) {
        self.assign(json!({(MEMBER):[self.b],(EXTRA):[self.a]})).await;
    }
}

fn login(k: &Kernel, id: &str, ws: &str) -> Ctx {
    person(k, id, Role::Member, Some(ws)).with_device(Some(id), true)
}

#[tokio::test]
async fn scoped_admin_review_matches_selection_for_namesakes_and_all_their_devices() {
    let f = Workshop::new().await;
    let Workshop { k, host, ws, a, .. } = &f;
    // Creation now rejects duplicate names. Simulate an existing team with identical labels.
    let rooms: [String; 2] = k
        .db()
        .write(|tx| {
            Ok(tx.query_row(
                "UPDATE device_teams SET first_name=second_name
                 WHERE shared_id=? RETURNING first_id,second_id",
                [ws],
                |row| Ok([row.get(0)?, row.get(1)?]),
            )?)
        })
        .unwrap();
    let review = host.call(CANDIDATES, json!({})).await.unwrap();
    assert!(
        review["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["member"] == "Nila" && c["teammate"] == "Nila")
    );
    for room in rooms {
        assert!(!review.to_string().contains(&room));
    }
    assert_eq!(
        review["eligible_target_ids"],
        json!({
            (MANAGER): [MEMBER, EXTRA],
            (TWIN): [MEMBER, EXTRA],
            (MEMBER): [MANAGER, TWIN, EXTRA],
        })
    );
    let request = |id: &str| json!({"revision":review["revision"],"device_id":MANAGER,"targets":{(id):[a]}});
    assert_eq!(host.call(DESIGNATE, request(TWIN)).await.unwrap_err().code, Code::Conflict);
    assert_eq!(host.call(CANDIDATES, json!({})).await.unwrap(), review);
    host.call("devices.set_agents", json!({"id":MEMBER,"workspace_id":ws,"agents":{}})).await.unwrap();
    let fresh = host.call(CANDIDATES, json!({})).await.unwrap();
    assert_ne!(fresh["revision"], review["revision"]);
    assert_eq!(fresh["eligible_target_ids"][MANAGER], json!([EXTRA]));
    // Even a still-eligible standalone target needs the new review.
    assert_eq!(host.call(DESIGNATE, request(EXTRA)).await.unwrap_err().code, Code::Conflict);
    f.assign(json!({(EXTRA):[a]})).await;
    k.shutdown().await;
}

#[tokio::test]
async fn scoped_admin_chooses_exact_namesake_cannot_raise_or_touch_other_agents_and_disconnects_only_target()
{
    let f = Workshop::new().await;
    let Workshop { k, host, manager, ws, a, b } = &f;
    let set = json!({"id":EXTRA,"workspace_id":ws,"agents":{(a):"chat",(b):"manage"}});
    host.call("devices.set_agents", set).await.unwrap();
    let r = host.call(CANDIDATES, json!({})).await.unwrap();
    for bad in [
        json!({}),
        json!({(MANAGER):[a]}),
        json!({(TWIN):[a]}),
        json!({(OTHER):[a]}),
        json!({(EXTRA):["not-here"]}),
        json!({(EXTRA):[a,a]}),
    ] {
        let i = json!({"revision":r["revision"],"device_id":MANAGER,"targets":bad});
        assert!(host.call(DESIGNATE, i).await.is_err());
    }
    let change = json!({"revision":r["revision"],"device_id":MANAGER,"targets":{(EXTRA):[a]}});
    for actor in
        [host.clone().with_local_script(), host.clone().with_device(Some(MANAGER), true), manager.clone()]
    {
        assert!(actor.call(DESIGNATE, change.clone()).await.is_err());
    }
    let sessions = k.ext::<Sessions>().unwrap();
    let (_, old) = sessions.open(MANAGER);
    f.grant().await;
    assert!(old.is_cancelled());
    let owner = host.call(CANDIDATES, json!({})).await.unwrap();
    assert_eq!(owner["current_targets"].as_array().unwrap().len(), 2);
    let r = manager.call(REVIEW_OTHER, json!({})).await.unwrap();
    assert_eq!(r["targets"].as_array().unwrap().len(), 2);
    for private in [MEMBER, EXTRA, OTHER, "Private desk"] {
        assert!(!r.to_string().contains(private));
    }
    let target = &r["targets"][1]["key"];
    let selected = manager.call(REVIEW_OTHER, json!({"target":target})).await.unwrap();
    assert_eq!(selected["devices"][0]["levels"], json!({(a):"chat"}));
    assert!(!selected.to_string().contains(b));
    assert!(manager.call(REVIEW_OTHER, json!({"target":EXTRA})).await.is_err());
    let mut i = json!({"target":target,"revision":selected["revision"],"limits":{(a):"view"}});
    for bad in [json!({(a):"manage"}), json!({(a):"chat"}), json!({(a):"none",(b):"none"}), json!({})] {
        i["limits"] = bad;
        assert!(manager.call(LOWER, i.clone()).await.is_err());
    }
    i["limits"] = json!({(a):"view"});
    i["target"] = r["targets"][0]["key"].clone();
    assert!(manager.call(LOWER, i.clone()).await.is_err());
    i["target"] = target.clone();
    for actor in [
        login(k, TWIN, ws),
        login(k, EXTRA, ws),
        login(k, MANAGER, &testkit::first_workspace(k)),
        manager.clone().with_model_request("fictional".into()),
    ] {
        assert!(actor.call(LOWER, i.clone()).await.is_err());
    }
    assert!(
        manager
            .call("agents.update", json!({"id":a,"management":{"mode":"chat_and_check_ins","revision":""}}))
            .await
            .is_err()
    );
    let (_, extra) = sessions.open(EXTRA);
    let (_, mate) = sessions.open(MEMBER);
    assert!(!extra.is_cancelled());
    manager.call(LOWER, i.clone()).await.unwrap();
    manager.call(LOWER, i).await.unwrap();
    assert!(extra.is_cancelled() && !mate.is_cancelled());
    assert_eq!(
        login(k, EXTRA, ws).call("people.me", json!({})).await.unwrap()["agents"],
        json!({(a):"view",(b):"manage"})
    );
    let change = json!({"target":r["target"],"revision":r["revision"],"limits":{(b):"none"}});
    manager.call(LOWER, change).await.unwrap();
    assert!(mate.is_cancelled());
    assert_eq!(login(k, MEMBER, ws).call("people.me", json!({})).await.unwrap()["agents"][a], "manage");
    k.shutdown().await;
}

#[tokio::test]
async fn scoped_admin_rechecks_replacements_downgrades_restore_and_stale_decisions() {
    let f = Workshop::new().await;
    let Workshop { k, host, manager, ws, a, b } = &f;
    let r = host.call(CANDIDATES, json!({})).await.unwrap();
    let i = json!({"revision":r["revision"],"device_id":MANAGER,"targets":{(EXTRA):[a]}});
    host.call("devices.set_agents", json!({"id":EXTRA,"workspace_id":ws,"agents":{(a):"chat"}}))
        .await
        .unwrap();
    assert!(host.call(DESIGNATE, i).await.is_err());
    f.grant().await;
    let r = manager.call(REVIEW_OTHER, json!({})).await.unwrap();
    let change = json!({"target":r["target"],"revision":r["revision"],"limits":{(b):"none"}});
    for role in ["viewer", "member"] {
        host.call("devices.set_role", json!({"id":MEMBER,"role":role})).await.unwrap();
        assert!(manager.call(LOWER, change.clone()).await.is_err());
        assert!(manager.call(REVIEW_OTHER, json!({"target":r["target"]})).await.is_err());
    }
    let r = manager.call(REVIEW_OTHER, json!({})).await.unwrap();
    let change = json!({"target":r["target"],"revision":r["revision"],"limits":{(a):"none"}});
    for level in ["view", "chat"] {
        host.call("devices.set_agents", json!({"id":EXTRA,"workspace_id":ws,"agents":{(a):level}}))
            .await
            .unwrap();
        assert!(manager.call(LOWER, change.clone()).await.is_err());
    }
    let sessions = k.ext::<Sessions>().unwrap();
    let (_, old) = sessions.open(MANAGER);
    f.assign(json!({(EXTRA):[a]})).await;
    assert!(old.is_cancelled());
    assert!(manager.call(REVIEW_OTHER, json!({"target":r["target"]})).await.is_err());
    let (_, live) = sessions.open(MANAGER);
    designate(host, None).await;
    assert!(live.is_cancelled());
    assert!(manager.call(LOG, json!({})).await.is_err());
    f.grant().await;
    assert!(manager.call(LOWER, change).await.is_err());
    for agents in [json!({(a):"view"}), Value::Null] {
        host.call("devices.set_agents", json!({"id":MANAGER,"workspace_id":ws,"agents":agents}))
            .await
            .unwrap();
        assert!(manager.call(REVIEW_OTHER, json!({})).await.is_err());
    }
    f.grant().await;
    k.db()
        .write(|tx| {
            tx.execute("UPDATE settings SET value='lin_after_restore' WHERE key='engine.lineage'", [])?;
            Ok(())
        })
        .unwrap();
    assert!(manager.call(LOG, json!({})).await.is_err());
    assert!(host.call(CANDIDATES, json!({})).await.unwrap()["current_targets"].is_null());
    k.shutdown().await;
}

#[tokio::test]
async fn scoped_admin_preserves_legacy_scope_and_custom_role_caps() {
    let f = Workshop::new().await;
    let Workshop { k, host, manager, ws, a, b } = &f;
    designate(host, Some(MANAGER)).await;
    let legacy = manager.call(REVIEW_OTHER, json!({})).await.unwrap();
    assert_eq!(legacy["devices"].as_array().unwrap().len(), 1);
    assert_eq!(legacy["devices"][0]["device"]["id"], "333333");
    assert!(legacy["target"].is_null());
    assert!(manager.call(REVIEW_OTHER, json!({"target":EXTRA})).await.is_err());

    let cap = json!({(a):"chat",(b):"view"});
    host.call("devices.save_custom_role", json!({"workspace_id":ws,"name":"Stock desk","agents":cap}))
        .await
        .unwrap();
    let roles = host.call("devices.custom_roles", json!({"workspace_id":ws})).await.unwrap();
    host.call(
        "devices.apply_custom_roles",
        json!({"workspace_id":ws,"device_id":EXTRA,
        "roles":[roles["roles"][0]],"reviewed_agents":cap}),
    )
    .await
    .unwrap();
    f.assign(json!({(EXTRA):[a]})).await;
    assert!(manager.call(LOWER, delegated(&legacy)).await.is_err());
    let preview = manager.call(REVIEW_OTHER, json!({})).await.unwrap();
    let change = json!({"target":preview["target"],"revision":preview["revision"],"limits":{(a):"view"}});
    assert_eq!(preview["agents"][0]["maximum"], "chat");
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let actor = k.ctx(
            Actor::Workflow {
                workflow_id: "fixture".into(),
                run_id: "fixture".into(),
                step: None,
                reach: Some(Reach { autonomy, agents: vec![], tools: None, author: None }),
            },
            Some(ws),
        );
        assert!(actor.call(LOWER, change.clone()).await.is_err());
        assert!(actor.call(REVIEW_OTHER, json!({})).await.is_err());
    }
    let roles = host.call("devices.custom_roles", json!({"workspace_id":ws})).await.unwrap();
    host.call(
        "devices.save_custom_role",
        json!({"workspace_id":ws,"name":"Stock team","agents":cap,
        "review":roles["roles"][0]}),
    )
    .await
    .unwrap();
    assert!(manager.call(LOWER, change).await.is_err());
    let r = manager.call(REVIEW_OTHER, json!({})).await.unwrap();
    manager
        .call(LOWER, json!({"target":r["target"],"revision":r["revision"],"limits":{(a):"view"}}))
        .await
        .unwrap();
    let roles = host.call("devices.custom_roles", json!({"workspace_id":ws})).await.unwrap();
    host.call(
        "devices.save_custom_role",
        json!({"workspace_id":ws,"name":"Stock team",
        "agents":{(a):"manage",(b):"manage"},"review":roles["roles"][0]}),
    )
    .await
    .unwrap();
    assert_eq!(
        login(k, EXTRA, ws).call("people.me", json!({})).await.unwrap()["agents"],
        json!({(a):"view",(b):"view"})
    );
    host.call("devices.revoke", json!({"id":EXTRA})).await.unwrap();
    assert!(manager.call(REVIEW_OTHER, json!({})).await.is_err());
    let (_, live) = k.ext::<Sessions>().unwrap().open(MANAGER);
    host.call("devices.revoke", json!({"id":MANAGER})).await.unwrap();
    assert!(live.is_cancelled());
    assert!(manager.call(LOG, json!({})).await.is_err());
    k.shutdown().await;
}

#[tokio::test]
async fn history_only_replaces_management_without_exposing_private_changes_or_authorizing_limits() {
    let f = Workshop::new().await;
    let Workshop { k, host, manager, ws, a, .. } = &f;
    let sessions = k.ext::<Sessions>().unwrap();
    let other = testkit::first_workspace(k);
    host.call("devices.set_role", json!({"id":OTHER,"role":"viewer"})).await.unwrap();
    host.call("devices.set_role", json!({"id":MEMBER,"role":"viewer"})).await.unwrap();
    assert!(manager.call(LOG, json!({})).await.is_err());
    designate(host, Some(MANAGER)).await;
    let old_limits = delegated(&manager.call(REVIEW_OTHER, json!({})).await.unwrap());
    let review = host.call(CANDIDATES, json!({})).await.unwrap();
    assert_eq!(review["history_only"], false);
    let read = json!({"revision":review["revision"],"device_id":MANAGER,"history_only":true});
    for invalid in [
        json!({"revision":review["revision"],"history_only":true}),
        json!({"revision":review["revision"],"device_id":MANAGER,"history_only":true,"targets":{(EXTRA):[a]}}),
        json!({"revision":review["revision"],"device_id":OTHER,"history_only":true}),
    ] {
        assert!(host.call(DESIGNATE, invalid).await.is_err());
    }
    assert!(manager.call(DESIGNATE, read.clone()).await.is_err());
    let (_, old) = sessions.open(MANAGER);
    host.call(DESIGNATE, read.clone()).await.unwrap();
    assert!(old.is_cancelled());
    assert!(host.call(DESIGNATE, read).await.is_err());
    let review = host.call(CANDIDATES, json!({})).await.unwrap();
    assert_eq!(review["history_only"], true);
    assert_eq!(review["current"], MANAGER);
    assert!(review["current_targets"].is_null());
    assert!(host.call(DESIGNATE, json!({"revision":review["revision"],"device_id":TWIN})).await.is_err());
    let reader = login(k, MANAGER, ws);
    let me = reader.call("people.me", json!({})).await.unwrap();
    let may = me["may"].as_array().unwrap();
    assert_eq!(me["role"], "member");
    assert!(may.contains(&json!(LOG)));
    for (op, input) in [
        (REVIEW_OTHER, json!({})),
        (LOWER, old_limits),
        ("devices.history", json!({})),
        ("devices.list", json!({})),
        (CANDIDATES, json!({})),
    ] {
        assert!(!may.contains(&json!(op)), "{op}");
        assert!(reader.call(op, input).await.is_err(), "{op}");
    }
    for denied in [
        login(k, TWIN, ws),
        login(k, MANAGER, &other),
        reader.clone().with_model_request("fixture".into()),
        person(k, MANAGER, Role::Member, Some(ws)),
    ] {
        assert!(denied.call(LOG, json!({})).await.is_err());
    }
    let log = reader.call(LOG, json!({})).await.unwrap();
    assert_eq!(log, host.call(LOG, json!({})).await.unwrap());
    assert_eq!(log[0]["kind"], "history_granted");
    assert_eq!(log[1]["kind"], "admin_ended");
    assert_eq!(log[3]["kind"], "role");
    assert!(log[3].to_string().contains("Orders"));
    for private in ["Private desk", OTHER, MEMBER, MANAGER, &other] {
        assert!(!log.to_string().contains(private));
    }
    let owner_log = host.call("devices.history", json!({})).await.unwrap();
    assert!(owner_log.to_string().contains(OTHER));
    assert_eq!(owner_log[0]["kind"], "history_granted");
    let (_, open) = sessions.open(MANAGER);
    designate(host, None).await;
    assert!(open.is_cancelled());
    assert!(reader.call(LOG, json!({})).await.is_err());
    assert_eq!(host.call(LOG, json!({})).await.unwrap()[0]["kind"], "history_ended");
    k.shutdown().await;
}

#[tokio::test]
async fn history_only_ends_on_role_change_and_does_not_return_on_reconnect() {
    let f = Workshop::new().await;
    let Workshop { k, host, manager, ws, .. } = &f;
    let grant = || async {
        let review = host.call(CANDIDATES, json!({})).await.unwrap();
        let input = json!({"revision":review["revision"],"device_id":MANAGER,"history_only":true});
        host.call(DESIGNATE, input).await.unwrap();
        assert!(manager.call(LOG, json!({})).await.is_ok());
        k.ext::<Sessions>().unwrap().open(MANAGER).1
    };
    let live = grant().await;
    for role in ["viewer", "member"] {
        host.call("devices.set_role", json!({"id":MANAGER,"role":role})).await.unwrap();
        assert!(live.is_cancelled());
        assert!(manager.call(LOG, json!({})).await.is_err());
        assert!(login(k, MANAGER, ws).call(LOG, json!({})).await.is_err());
    }
    let live = grant().await;
    host.call("devices.revoke", json!({"id":MANAGER})).await.unwrap();
    assert!(live.is_cancelled());
    assert!(manager.call(LOG, json!({})).await.is_err());
    assert!(host.call(CANDIDATES, json!({})).await.unwrap()["current"].is_null());
    k.shutdown().await;
}
