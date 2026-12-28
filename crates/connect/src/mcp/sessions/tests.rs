use super::*;
use chausar_kernel::testkit;

fn agent(k: &Kernel, run: &str) -> Ctx {
    k.ctx(Actor::Agent { agent_id: "desk".into(), run_id: run.into() }, Some(&testkit::first_workspace(k)))
}

async fn local(fixture: &str) -> (Kernel, Ctx, McpServer) {
    let k = testkit::kernel(vec![Box::new(crate::Connect::with(vec![]))]).await;
    let owner = testkit::owner(&k);
    let script = format!("{}/tests/fixtures/{fixture}", env!("CARGO_MANIFEST_DIR"));
    let added = owner
        .call(
            "mcp.add",
            json!({
                "name":"desk","transport":{"kind":"stdio","command":"python3","args":[script]}
            }),
        )
        .await
        .unwrap();
    let id = added["id"].as_str().unwrap();
    owner.call("mcp.test", json!({"id":id})).await.unwrap();
    owner.call("mcp.classify", json!({"id":id,"tool":"lookup","effect":"fetch"})).await.unwrap();
    let server = owner.read(|db| get(db, owner.workspace()?, id)).unwrap();
    (k, owner, server)
}

#[tokio::test]
async fn only_the_same_oauth_installation_and_grant_can_share_between_runs() {
    let k = testkit::kernel(vec![Box::new(crate::Connect::with(vec![]))]).await;
    let owner = testkit::owner(&k);
    let url = "https://fixture.example.invalid/mcp";
    let server =
        owner.call("mcp.add", json!({"name":"desk","transport":{"kind":"http","url":url}})).await.unwrap();
    let id = server["id"].as_str().unwrap();
    let named =
        owner.call("mcp.add_account", json!({"id":id,"label":"Desk","token":"fixture"})).await.unwrap();
    let load = |id: &str| owner.read(|db| get(db, owner.workspace()?, id)).unwrap();
    let (a, b) = (agent(&k, "a"), agent(&k, "b"));
    let plain = load(id);
    let token = load(named["id"].as_str().unwrap());
    for s in [&plain, &token] {
        assert!(Key::new(&a.actor, s) != Key::new(&b.actor, s));
        assert!(Key::new(&a.actor, s) != Key::new(&owner.actor, s));
    }
    assert!(Key::new(&a.actor, &plain) != Key::new(&a.actor, &token));
    let saved = revisions(&owner, &token).unwrap();
    owner
        .write(|tx| {
            k.vault().put(
                tx,
                &format!("mcp:{}:header:Authorization", token.id),
                &Secret::new("Bearer replacement"),
            )
        })
        .unwrap();
    assert!(saved != revisions(&owner, &token).unwrap());

    let sign_in = || {
        owner
            .write(|tx| {
                let oauth = json!({
                    "resource":url, "client_id":"fixture",
                    "token_endpoint":"https://fixture.example.invalid/token"
                });
                tx.execute(
                    "UPDATE mcp_servers SET oauth=?,event_epoch=event_epoch+1 WHERE id=?",
                    params![oauth.to_string(), id],
                )?;
                k.vault().put(tx, &format!("mcp:{id}:token"), &Secret::new("fixture"))
            })
            .unwrap()
    };
    sign_in();
    let oauth = load(id);
    let mut binding = revisions(&owner, &oauth).unwrap();
    binding.confirm_token(&owner, &oauth, &Secret::new("fixture")).unwrap();
    assert!(binding.confirm_token(&owner, &oauth, &Secret::new("wrong")).is_err());
    let shared = Key::new(&a.actor, &oauth);
    assert!(shared == Key::new(&b.actor, &oauth));
    assert!(shared.run().is_none());
    assert!(shared != Key::new(&a.actor, &token));
    let mut elsewhere = oauth.clone();
    elsewhere.workspace_id = "another".into();
    assert!(shared != Key::new(&a.actor, &elsewhere));
    sign_in();
    assert!(shared != Key::new(&a.actor, &load(id)));
    assert!(binding.confirm_token(&owner, &oauth, &Secret::new("fixture")).is_err());
    k.shutdown().await;
}

#[tokio::test]
async fn run_end_closes_only_its_own_sessions_and_reclassification_revokes_siblings() {
    let (k, owner, server) = local("mcp_server.py").await;
    let h = hub(&owner).unwrap();
    let (a, b) = (agent(&k, "one"), agent(&k, "two"));
    for ctx in [&a, &b] {
        ctx.call("mcp.desk.lookup", json!({"word":"fixture"})).await.unwrap();
    }
    let first = h.mcp.client(&a, &server).await.unwrap();
    let second = h.mcp.client(&b, &server).await.unwrap();
    assert!(!Arc::ptr_eq(&first, &second));
    assert!(Arc::ptr_eq(&first, &h.mcp.client(&a, &server).await.unwrap()));
    let workflow = |step: &str| {
        k.ctx(
            Actor::Workflow {
                workflow_id: "desk".into(),
                run_id: "one".into(),
                step: Some(step.into()),
                reach: None,
            },
            Some(&server.workspace_id),
        )
    };
    let flow = h.mcp.client(&workflow("first"), &server).await.unwrap();
    assert!(Arc::ptr_eq(&flow, &h.mcp.client(&workflow("next"), &server).await.unwrap()));
    assert!(!Arc::ptr_eq(&flow, &first));

    let event = |topic: &str, to: &str| {
        owner
            .write(|tx| {
                tx.emit(NewEvent::new(&server.workspace_id, topic, "state", "one", json!({"to":to})))?;
                Ok(())
            })
            .unwrap()
    };
    event("runs", "waiting");
    event("workflow_runs", "cancelled");
    testkit::eventually("workflow client closed", || flow.is_closed()).await;
    assert!(!first.is_closed());
    event("runs", "done");
    testkit::eventually("agent client closed", || first.is_closed()).await;
    assert!(!second.is_closed());
    owner.call("mcp.classify", json!({"id":server.id,"tool":"lookup","effect":"send"})).await.unwrap();
    assert!(second.is_closed());
    let direct = h.mcp.client(&owner, &server).await.unwrap();
    owner.call("mcp.set_enabled", json!({"id":server.id,"enabled":false})).await.unwrap();
    assert!(direct.is_closed());
    assert!(h.mcp.running.lock().await.is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn idle_cleanup_spares_a_long_request_and_counts_from_its_end() {
    let (k, owner, server) = local("mcp_server.py").await;
    let h = hub(&owner).unwrap();
    let a = agent(&k, "paused");
    let client = h.mcp.client(&a, &server).await.unwrap();
    let key = Key::new(&a.actor, &server);
    let active = client.service().other();
    tokio::time::pause();
    tokio::time::advance(IDLE).await;
    assert!(!client.is_closed());
    drop(active);
    drop(client);
    tokio::time::advance(IDLE - Duration::from_secs(1)).await;
    assert!(!key.idle(&h.mcp.running.lock().await[&key]));
    tokio::time::timeout(Duration::from_secs(65), async {
        while h.mcp.running.lock().await.contains_key(&key) {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    })
    .await
    .expect("an idle run should be swept");
    tokio::time::resume();
    k.shutdown().await;
}

#[tokio::test]
async fn ending_one_run_closes_only_its_form_on_the_same_account() {
    let (k, owner, server) = local("mcp_form.py").await;
    let start = |run| {
        let ctx = agent(&k, run);
        tokio::spawn(async move { ctx.call("mcp.desk.lookup", json!({})).await })
    };
    let first = start("one");
    let second = start("two");
    let forms = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let forms = owner.call("mcp.forms", json!({})).await.unwrap();
            if forms.as_array().unwrap().len() == 2 {
                break forms;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .unwrap();
    let decline = |run: &str| {
        let form = forms.as_array().unwrap().iter().find(|f| f["run_id"] == run).unwrap();
        json!({"id":form["id"],"accept":false})
    };
    owner
        .write(|tx| {
            tx.emit(NewEvent::new(&server.workspace_id, "runs", "state", "one", json!({"to":"stopped"})))?;
            Ok(())
        })
        .unwrap();
    testkit::eventually("first lookup stopped", || first.is_finished()).await;
    assert!(owner.call("mcp.answer_form", decline("one")).await.is_err());
    assert!(!second.is_finished());
    owner.call("mcp.answer_form", decline("two")).await.unwrap();
    assert_eq!(second.await.unwrap().unwrap()["text"], "decline");
    k.shutdown().await;
}
