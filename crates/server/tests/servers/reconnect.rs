use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn reconnect_requires_a_fresh_owner_code_and_preserves_the_working_server() {
    use chausar_kernel::{Code, Role};
    let (a, _, _ta) = engine().await;
    let (b, url, _tb) = engine().await;
    let from = testkit::owner(&a);
    let there = testkit::owner(&b);
    let code = |role: &str| there.call("devices.pair_start", json!({"role":role, "minutes":1}));
    let issued = code("owner").await.unwrap();
    let linked =
        from.call("servers.add", json!({"name":"Studio","url":url,"code":issued["code"]})).await.unwrap();
    let id = linked["id"].as_str().unwrap();
    let ws = from.call("workspaces.create", json!({"name":"Dispatch", "kind":"business"})).await.unwrap();
    let seen = from.call("transfer.waking", json!({"workspace_id":ws["id"]})).await.unwrap();
    let worker = from
        .call("servers.give", json!({"server_id":id, "workspace_id":ws["id"],"seen":seen["content"]}))
        .await
        .unwrap();
    let old = there.call("devices.list", json!({})).await.unwrap();
    there.call("devices.revoke", json!({"id":old[0]["id"]})).await.unwrap();
    assert_eq!(from.call("servers.health", json!({"id":id})).await.unwrap_err().code, Code::AuthRequired);
    assert_eq!(from.call("servers.remove", json!({"id":id})).await.unwrap_err().code, Code::NotAllowedNow);
    let input = |p: &Value| json!({"id":id,"url":url,"code":p["code"]});
    let repair = |p: &Value| from.call("servers.reconnect", input(p));
    let limited = code("member").await.unwrap();
    assert_eq!(repair(&limited).await.unwrap_err().code, Code::InvalidInput);
    assert_eq!(there.call("devices.pairings", json!({})).await.unwrap()[0]["id"], limited["id"]);
    let expired = code("owner").await.unwrap();
    b.clock().advance(61_000);
    assert_eq!(repair(&expired).await.unwrap_err().code, Code::InvalidInput);
    assert_eq!(state(&a, "servers", id), "refused");
    let fresh = code("owner").await.unwrap();
    let mut other = input(&fresh);
    other["url"] = json!(format!("{url}/wrong"));
    assert_eq!(from.call("servers.reconnect", other).await.unwrap_err().code, Code::Conflict);
    let paired = testkit::owner(&a).with_paired(true);
    assert_eq!(paired.call("servers.reconnect", input(&fresh)).await.unwrap_err().code, Code::Denied);
    let relayed = testkit::owner(&a).with_remote_origin(true);
    assert_eq!(relayed.call("servers.reconnect", input(&fresh)).await.unwrap_err().code, Code::Denied);
    for role in [Role::Viewer, Role::Member] {
        let member = a.ctx(Actor::Person { device_id: "unpaired".into(), role }, None);
        assert!(member.call("servers.reconnect", input(&fresh)).await.is_err());
        assert!(member.call("servers.list", json!({})).await.is_err());
    }
    let result = repair(&fresh).await.unwrap();
    assert_eq!(result["id"], id);
    assert_eq!(result["state"], "answering");
    assert_eq!(repair(&fresh).await.unwrap_err().code, Code::Conflict);
    assert_eq!(from.call("servers.list", json!({})).await.unwrap().as_array().unwrap().len(), 1);
    // The login and the original work assignment must survive a lost reply and a restart.
    _ta.abort();
    let home = testkit::power_cut(&a).home(&a).await;
    let a = testkit::open(home, a.clock().clone(), vec![Box::new(ServerModule::default())]);
    a.start().await.unwrap();
    let from = testkit::owner(&a);
    from.call("servers.health", json!({"id":id})).await.unwrap();
    let wake = from.call("servers.take_back_list", json!({"worker_id":worker["id"]})).await.unwrap();
    let back = from
        .call("servers.take_back", json!({"worker_id":worker["id"],"seen":wake["content"]}))
        .await
        .unwrap();
    assert_eq!(back["state"], "back");
    a.shutdown().await;
    b.shutdown().await;
}

#[tokio::test]
async fn a_limited_login_can_check_its_connection_but_cannot_give_work() {
    let (a, _, _ta) = engine().await;
    let (b, url, _tb) = engine().await;
    let from = testkit::owner(&a);
    let there = testkit::owner(&b);
    let group =
        there.call("workspaces.create", json!({"name":"Shared studio","kind":"business"})).await.unwrap();
    let ticket =
        there.call("devices.pair_start", json!({"role":"member","workspaces":[group["id"]]})).await.unwrap();
    let linked =
        from.call("servers.add", json!({"name":"Team","url":url,"code":ticket["code"]})).await.unwrap();
    let id = &linked["id"];
    let devices = there.call("devices.list", json!({})).await.unwrap();
    for role in ["member", "viewer"] {
        there.call("devices.set_role", json!({"id":devices[0]["id"],"role":role})).await.unwrap();
        let health = from.call("servers.health", json!({"id":id})).await.unwrap();
        assert_eq!(health, json!({"role":role,"health":null,"resources":null}));
        let listed = from.call("servers.work", json!({"id":id})).await.unwrap();
        assert_eq!(listed["role"], role);
        assert_eq!(listed["workspaces"].as_array().unwrap().len(), 1);
        assert_eq!(listed["workspaces"][0]["id"], group["id"]);
        let room = testkit::first_workspace(&a);
        let e = from
            .call("servers.give", json!({"workspace_id":room,"server_id":id,"seen":"sample"}))
            .await
            .unwrap_err();
        assert_eq!(e.code, chausar_kernel::Code::Denied);
        assert!(e.recovery.is_some());
        assert!(!a.is_held(&room));
        assert_eq!(from.call("servers.workers", json!({})).await.unwrap(), json!([]));
    }
    a.shutdown().await;
    b.shutdown().await;
}

#[tokio::test]
async fn interrupted_repair_keeps_the_original_vault_entry_and_never_retries_the_code() {
    use chausar_kernel::Code;
    let (a, _, _ta) = engine().await;
    let (b, url, _tb) = engine().await;
    let from = testkit::owner(&a);
    let there = testkit::owner(&b);
    let ticket = there.call("devices.pair_start", json!({"role":"owner"})).await.unwrap();
    let saved =
        from.call("servers.add", json!({"name":"Studio","url":url,"code":ticket["code"]})).await.unwrap();
    let id = saved["id"].as_str().unwrap();
    let prior = there.call("devices.list", json!({})).await.unwrap();
    there.call("devices.revoke", json!({"id":prior[0]["id"]})).await.unwrap();
    assert!(from.call("servers.health", json!({"id":id})).await.is_err());
    let fresh = there.call("devices.pair_start", json!({"role":"owner"})).await.unwrap();
    let revision = || a.db().read(|db| a.vault().revision_in(db, &format!("server:{id}:token"))).unwrap();
    let before = revision();
    a.db()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER fail_save BEFORE UPDATE OF state ON servers
            BEGIN SELECT RAISE(ABORT,'test interrupted save'); END;",
            )?;
            Ok(())
        })
        .unwrap();
    let e =
        from.call("servers.reconnect", json!({"id":id,"url":url,"code":fresh["code"]})).await.unwrap_err();
    assert_eq!(e.code, Code::Uncertain);
    assert!(e.recovery.is_some());
    assert!(!e.message.contains(fresh["code"].as_str().unwrap()));
    assert_eq!(revision(), before);
    assert_eq!(state(&a, "servers", id), "refused");
    let devices = there.call("devices.list", json!({})).await.unwrap();
    assert_eq!(devices.as_array().unwrap().len(), 2);
    assert_eq!(there.call("devices.pairings", json!({})).await.unwrap(), json!([]));
    a.shutdown().await;
    b.shutdown().await;
}

#[tokio::test]
async fn automation_cannot_exchange_an_owner_code_at_any_level() {
    use Autonomy::*;
    use chausar_kernel::{Autonomy, Module, Reach, Setup};
    struct Level(Autonomy);
    impl Module for Level {
        fn name(&self) -> &'static str {
            "fictional"
        }
        fn register(&self, setup: &mut Setup) {
            let level = self.0;
            setup.autonomy(move |_, _, _| Ok(level));
        }
    }
    let (remote, url, _server) = engine().await;
    let there = testkit::owner(&remote);
    let fresh = there.call("devices.pair_start", json!({"role":"owner"})).await.unwrap();
    for level in [Suggest, Prepare, WithinLimits, Autonomous] {
        let k = testkit::kernel(vec![Box::new(ServerModule::default()), Box::new(Level(level))]).await;
        let ws = testkit::first_workspace(&k);
        let workflow = Actor::Workflow {
            workflow_id: "fiction".into(),
            run_id: "run".into(),
            step: None,
            reach: Some(Reach { autonomy: level, agents: vec![], tools: None, author: None }),
        };
        let saved = add(&k, &url, "refused").await;
        let id = saved["id"].as_str().unwrap();
        assert!(testkit::owner(&k).call("servers.health", json!({"id":id})).await.is_err());
        for actor in [testkit::agent(&k, "fiction"), k.ctx(workflow, Some(&ws))] {
            assert!(
                actor
                    .call("servers.reconnect", json!({"id":id,"url":url,"code":fresh["code"]}))
                    .await
                    .is_err()
            );
        }
        assert_eq!(state(&k, "servers", id), "refused");
        assert_eq!(there.call("devices.pairings", json!({})).await.unwrap()[0]["id"], fresh["id"]);
        k.shutdown().await;
    }
    remote.shutdown().await;
}

#[tokio::test]
async fn a_server_address_cannot_embed_login_details_or_an_invitation() {
    let (k, url, _server) = engine().await;
    let owner = testkit::owner(&k);
    for address in [
        url.replace("://", "://user:password@"),
        format!("{url}/join"),
        format!("{url}?code=test"),
        format!("{url}#invite"),
    ] {
        let e = owner
            .call("servers.add", json!({"name":"Studio","url":address,"code":"unused"}))
            .await
            .unwrap_err();
        assert_eq!(e.code, chausar_kernel::Code::InvalidInput);
        assert!(!e.message.contains(&address));
    }
    assert_eq!(owner.call("servers.list", json!({})).await.unwrap(), json!([]));
    k.shutdown().await;
}
