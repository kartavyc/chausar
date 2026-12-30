//! The second login is provisioned through the very same operations as Settings.
use super::*;
use chausar_kernel::{Actor, MINUTE};
use chausar_providers::{Choice, ProviderHub};

fn pick(id: &str) -> Choice {
    Choice { provider_id: Some(id.into()), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn named_account_needs_its_own_review_in_each_workspace() {
    let (c, id) = start().await;
    let hub = c.k.ext::<ProviderHub>().unwrap();
    let studio = c.call("workspaces.create", json!({"kind":"business","name":"Studio"})).await.unwrap();
    let ws = studio["id"].as_str().unwrap();
    let other = c.k.ctx(Actor::Owner, Some(ws));
    let p = account(&c, &id).await;
    assert!(hub.resolve(&c.k, ws, &pick(&id)).is_err());
    assert!(other.call("providers.test", json!({"id":id})).await.is_err());
    assert!(other.call("providers.set_default", json!({"id":id})).await.is_err());
    for token in [Value::Null, p["work_revision"].clone()] {
        assert!(
            other
                .call("providers.allow_work", json!({"id":id,"allowed":true,"reviewed":token}))
                .await
                .is_err()
        );
    }
    let agent =
        c.k.ctx(Actor::Agent { agent_id: "agt_sample".into(), run_id: "run_sample".into() }, Some(ws));
    assert!(!agent.call("providers.list", json!({})).await.unwrap().to_string().contains(&id));
    let seen = account(&other, &id).await;
    let allow = json!({"id":id,"allowed":true,"reviewed":seen["work_revision"]});
    other.call("providers.allow_work", allow.clone()).await.unwrap();
    assert!(hub.resolve(&c.k, ws, &pick(&id)).is_ok());
    assert!(account(&agent, &id).await["account"].is_null());
    other.call("providers.allow_work", json!({"id":id,"allowed":false})).await.unwrap();
    assert!(other.call("providers.allow_work", allow).await.is_err());
    assert!(hub.resolve(&c.k, ws, &pick(&id)).is_err());
    assert!(hub.resolve(&c.k, c.workspace().unwrap(), &pick(&id)).is_ok());
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn explicit_shared_pool_prefers_only_fresh_capacity_without_moving_a_pin() {
    let (c, id) = start().await;
    let hub = c.k.ext::<ProviderHub>().unwrap();
    let ws = c.workspace().unwrap();
    let list = json!([{"id":MAIN},{"id":id}]);
    let reviewed =
        json!([account(&c, MAIN).await["backup_revision"], account(&c, &id).await["backup_revision"]]);
    let saved = c
        .call("providers.set_fallback", json!({"providers":list,"previous":[],"reviewed":reviewed}))
        .await
        .unwrap();
    let next =
        |own: &[Choice]| c.read(|db| hub.fallback_in(db, ws, own, true, &[])).unwrap().unwrap().provider_id;
    assert_eq!(next(&[]), MAIN);
    c.call("providers.set_fallback",json!({"providers":list,"previous":saved["fallback"],"quota_order":true,"quota_revision":saved["quota_revision"]})).await.unwrap();
    assert_eq!(next(&[]), id);
    assert_eq!(next(&[pick(MAIN)]), MAIN);
    assert_eq!(hub.resolve(&c.k, ws, &Choice::default()).unwrap().provider_id, MAIN);
    c.k.clock().advance(MINUTE);
    assert_eq!(next(&[]), MAIN);
    c.call("providers.allow_work", json!({"id":id,"allowed":false})).await.unwrap();
    assert!(c.read(|db| hub.fallback_in(db, ws, &[], true, &[MAIN.into()])).unwrap().is_none());
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn switched_login_cannot_receive_a_prompt_or_replace_a_reviewed_account() {
    let (c, id) = start().await;
    let dir = folder(c.k.home(), &id);
    let main = folder(c.k.home(), MAIN);
    let before = account(&c, &id).await;
    let remove = json!({"id":id,"reviewed_connection":before["continuity"]["revision"]});
    for extra in [
        json!({"key":"fixture"}),
        json!({"base_url":"https://example.test"}),
        json!({"command":"program"}),
        json!({"service":"openai"}),
    ] {
        let mut request = extra;
        request["name"] = "Separate".into();
        request["codex_account"] = true.into();
        assert!(c.call("providers.add", request).await.is_err());
    }
    assert!(c.call("providers.add", json!({"name":"SECOND","codex_account":true})).await.is_err());
    assert!(c.call("providers.remove", json!({"id":id})).await.is_err());
    fs::write(dir.join("mode"), "changed").unwrap();
    let test = c.call("providers.test", json!({"id":id})).await.unwrap();
    assert_eq!(test["ok"], false);
    assert_eq!(fs::read_to_string(dir.join("calls")).unwrap().matches("turn/start").count(), 1);
    c.call("providers.allow_work", json!({"id":id,"allowed":false})).await.unwrap();
    assert!(c.call("providers.remove", remove).await.is_err());
    let current = account(&c, &id).await;
    c.call("providers.disconnect", json!({"id":id,"reviewed_connection":current["continuity"]["revision"]}))
        .await
        .unwrap();
    assert!(dir.join("signed-in").exists());
    let reconnected = c.call("providers.connect", json!({"id":id})).await.unwrap();
    assert_ne!(reconnected["state"], "ready");
    assert_eq!(reconnected["works_here"], false);
    assert!(
        c.call(
            "providers.allow_work",
            json!({"id":id,"allowed":true,"reviewed":reconnected["work_revision"]})
        )
        .await
        .is_err()
    );
    c.call("providers.remove", json!({"id":id,"reviewed_connection":reconnected["continuity"]["revision"]}))
        .await
        .unwrap();
    assert!(!dir.exists());
    assert!(main.join("calls").exists());
    let fresh = c.call("providers.add", json!({"name":"Second","codex_account":true})).await.unwrap();
    assert_ne!(fresh["id"], id);
    assert_eq!(fresh["works_here"], false);
    assert_eq!(fresh["connected"], false);
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sign_in_errors_name_the_selected_login() {
    use chausar_providers::testkit::{Tools, request};
    let (c, id) = start().await;
    let hub = c.k.ext::<ProviderHub>().unwrap();
    let resolved = hub.resolve(&c.k, c.workspace().unwrap(), &pick(&id)).unwrap();
    let dir = folder(c.k.home(), &id);
    fs::write(dir.join("mode"), "signed-out").unwrap();
    let (turn, _keep) = request("Private", &c.k.home().dir("tmp").unwrap(), Tools::none());
    let (events, _read) = tokio::sync::mpsc::channel(16);
    let error = resolved.runtime.turn(turn, events).await.unwrap_err();
    assert_eq!(error.code, chausar_kernel::Code::AuthRequired);
    assert_eq!(error.data.unwrap()["provider"], id);
    assert_eq!(fs::read_to_string(dir.join("calls")).unwrap().matches("turn/start").count(), 1);
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fresh_chat_respects_the_agent_pin_even_when_another_login_has_more_capacity() {
    let (c, id) = start().await;
    let main = account(&c, MAIN).await;
    let second = account(&c, &id).await;
    assert_eq!(main["limits"][0]["used_percent"], 85.0);
    assert_eq!(second["limits"][0]["used_percent"], 20.0);
    let list = json!([{"id":MAIN},{"id":id}]);
    let reviewed = json!([main["backup_revision"], second["backup_revision"]]);
    let saved = c
        .call("providers.set_fallback", json!({"providers":list,"previous":[],"reviewed":reviewed}))
        .await
        .unwrap();
    c.call(
        "providers.set_fallback",
        json!({"providers":list,"previous":saved["fallback"],"quota_order":true,
               "quota_revision":saved["quota_revision"]}),
    )
    .await
    .unwrap();
    for login in [MAIN, &id] {
        fs::write(folder(c.k.home(), login).join("mode"), "recovered").unwrap();
    }
    for (name, login) in [("Bindery", MAIN), ("Shipping", id.as_str())] {
        let agent = c
            .call("agents.create", json!({"name":name,"provider_id":login,"wait_for_ai":true}))
            .await
            .unwrap();
        let chat = c.call("conversations.create", json!({"agent_ids":[agent["id"]]})).await.unwrap();
        let prompt = format!("Check the parcel for {name}.");
        let sent =
            c.call("messages.send", json!({"conversation_id":chat["id"],"text":prompt})).await.unwrap();
        let current = || c.read(|db| run::get(db, sent["run_id"].as_str().unwrap())).unwrap();
        testkit::eventually("first answer", || !current().state.is_open()).await;
        let finished = current();
        assert_eq!(finished.state, RunState::Done);
        assert!(finished.tried.is_empty());
        assert_eq!(finished.choice.provider_id.as_deref(), Some(login));
        for account in [MAIN, &id] {
            let path = folder(c.k.home(), account).join(format!("thread-{account}-input"));
            assert_eq!(fs::read_to_string(path).unwrap_or_default().contains(&prompt), account == login);
        }
    }
    assert_eq!(account(&c, MAIN).await["default"], true);
    c.k.shutdown().await;
}
