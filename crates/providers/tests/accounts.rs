//! Synthetic servers only. Never use external credentials or let the software discover a real AI.
mod support;

use chausar_kernel::{Actor, Clock, Code, Error, Role, testkit};
use chausar_providers::{Choice, ProviderHub, manage::Providers, models::Kind};
use serde_json::{Value, json};
use support::api::{Say, Server, says, speak};
use support::desk::{one, op};

fn server(url: &str, name: &str, key: &str) -> Value {
    json!({"name":name,"base_url":url,"key":key,"manual_model":"fleet/mini:4b"})
}

#[tokio::test]
async fn separate_credentials_do_not_cross_workspaces_or_replace_each_other() {
    let reply = || Say::Stream(speak(Kind::OpenRouter, &says("ready")));
    let s = Server::start(vec![]).await.always(reply());
    let home = testkit::temp_home();
    let start =
        || testkit::open(home.clone(), Clock::manual(testkit::START), vec![Box::new(Providers::known(&[]))]);
    let k = start();
    k.start().await.unwrap();
    let personal = testkit::first_workspace(&k);
    let ws = op(&k, "workspaces.create", json!({"kind":"business","name":"Studio"})).await.unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let studio = k.ctx(Actor::Owner, Some(&ws));
    let member = k.ctx(Actor::Person { device_id: "dev_teammate".into(), role: Role::Member }, Some(&ws));
    let studio_agent = k.ctx(Actor::Agent { agent_id: "agt_one".into(), run_id: "run_1".into() }, Some(&ws));
    let a = op(&k, "providers.add", server(&s.url, "Personal", "test-personal")).await.unwrap();
    let p = a["id"].as_str().unwrap();
    let a_id = json!({"id":p});
    assert_eq!(a["state"], "ready");
    assert_eq!(a["manual_model"], "fleet/mini:4b");
    assert_eq!(a["models"][0]["id"], "fleet/mini:4b");
    assert!(a["models"][0]["efforts"].as_array().unwrap().is_empty());
    assert_eq!(
        member.call("providers.add", server(&s.url, "Office", "test-office")).await.unwrap_err().code,
        Code::Denied
    );
    let b = studio.call("providers.add", server(&s.url, "Office", "test-office")).await.unwrap();
    let office = b["id"].as_str().unwrap();
    let b_id = json!({"id":office});
    assert_ne!(p, office);
    assert_eq!(one(&k, p).await["default"], true);
    assert_eq!(one(&k, office).await["works_here"], false);
    assert_eq!(studio.call("providers.test", a_id.clone()).await.unwrap_err().code, Code::Missing);
    assert!(studio.call("providers.set_default", a_id.clone()).await.is_err());
    assert!(member.call("providers.test", b_id.clone()).await.is_err());
    let agent_list = studio_agent.call("providers.list", json!({})).await.unwrap();
    assert_eq!(agent_list.as_array().unwrap().len(), 1);
    assert_eq!(agent_list[0]["id"], office);
    assert_eq!(agent_list[0]["base_url"], Value::Null);
    assert!(agent_list[0].get("backup_revision").is_none());
    assert_eq!(s.count(), 2);
    assert!(s.asked.lock().unwrap().is_empty(), "no model discovery");
    let hub = k.ext::<ProviderHub>().unwrap();
    let pick =
        Choice { provider_id: Some(office.into()), model: Some("fleet/mini:4b".into()), ..Choice::default() };
    assert!(hub.resolve(&k, &personal, &pick).is_err());
    assert!(hub.resolve(&k, &ws, &pick).is_ok());
    k.db().read(|db| hub.check_pick(db, &ws, &pick)).unwrap();
    assert!(k.db().read(|db| hub.check_pick(db, &personal, &pick)).is_err());
    studio.call("providers.set_fallback", json!({"providers":[b_id]})).await.unwrap();
    let down = Error::unavailable("unavailable");
    assert!(hub.fallback(&k, &personal, &[], &down).unwrap().is_none());
    assert!(hub.fallback(&k, &ws, &[], &down).unwrap().is_some());
    op(&k, "providers.allow_work", json!({"id":office,"allowed":true})).await.unwrap();
    assert!(hub.resolve(&k, &personal, &pick).is_ok());
    op(&k, "providers.allow_work", json!({"id":office,"allowed":false})).await.unwrap();
    assert!(hub.resolve(&k, &personal, &pick).is_err());
    assert!(hub.fallback(&k, &personal, &[], &down).unwrap().is_none());
    k.shutdown().await;

    let k = start();
    k.start().await.unwrap();
    let studio = k.ctx(Actor::Owner, Some(&ws));
    assert!(op(&k, "providers.test", a_id.clone()).await.unwrap()["ok"].as_bool().unwrap());
    assert!(studio.call("providers.test", b_id.clone()).await.unwrap()["ok"].as_bool().unwrap());
    assert_eq!(one(&k, office).await["works_here"], false);
    op(&k, "providers.remove", a_id).await.unwrap();
    assert!(studio.call("providers.test", b_id).await.unwrap()["ok"].as_bool().unwrap());
    let seen = s.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 5);
    for (request, label) in seen.iter().zip(["personal", "office", "personal", "office", "office"]) {
        assert_eq!(request.path, "/chat/completions");
        assert_eq!(request.headers["authorization"], format!("Bearer test-{label}"));
        assert_eq!(request.body["model"], "fleet/mini:4b");
    }
    k.shutdown().await;
}

#[tokio::test]
async fn shared_backups_bind_each_review_to_the_workspace_and_the_current_account() {
    let s = Server::start(vec![]).await.always(Say::Stream(speak(Kind::OpenRouter, &says("ready"))));
    let k = testkit::kernel(vec![Box::new(Providers::known(&[]))]).await;
    let add = async |label, key| {
        op(&k, "providers.add", server(&s.url, label, key)).await.unwrap()["id"].as_str().unwrap().to_owned()
    };
    let a = add("First", "test-first").await;
    let b = add("Second", "test-second").await;
    let review = async |id: &str| one(&k, id).await["backup_revision"].as_str().unwrap().to_owned();
    let save = async |revisions: Value| {
        op(
            &k,
            "providers.set_fallback",
            json!({
                "previous": [], "providers":[{"id":a},{"id":b}], "reviewed": revisions,
            }),
        )
        .await
    };
    let (first, second) = (review(&a).await, review(&b).await);
    for wrong in [Value::Null, json!([first]), json!([second, first]), json!([first, first])] {
        assert_eq!(save(wrong).await.unwrap_err().code, Code::Conflict);
    }
    let ws = op(&k, "workspaces.create", json!({"kind":"business","name":"Studio"})).await.unwrap();
    let studio = k.ctx(Actor::Owner, ws["id"].as_str());
    studio.call("providers.allow_work", json!({"id":b,"allowed":true})).await.unwrap();
    let elsewhere = studio
        .call(
            "providers.set_fallback",
            json!({
                "previous":[], "providers":[{"id":b}], "reviewed":[second],
            }),
        )
        .await;
    assert_eq!(elsewhere.unwrap_err().code, Code::Conflict);
    for allowed in [false, true] {
        op(&k, "providers.allow_work", json!({"id":b,"allowed":allowed})).await.unwrap();
    }
    assert_eq!(save(json!([first, second])).await.unwrap_err().code, Code::Conflict);
    let before_default = json!([first, review(&b).await]);
    op(&k, "providers.set_default", json!({"id":a,"model":"fleet/mini:4b"})).await.unwrap();
    assert_eq!(save(before_default).await.unwrap_err().code, Code::Conflict);
    let current = json!([review(&a).await, review(&b).await]);
    let saved = save(current.clone()).await.unwrap();
    assert_eq!(s.count(), 2, "only the two initial connection tests");
    op(&k, "providers.set_fallback", json!({"previous":saved["fallback"],"providers":[]})).await.unwrap();
    assert_eq!(save(current).await.unwrap_err().code, Code::Conflict, "a removal ends an old review");

    let bare = op(&k, "providers.set_fallback", json!({"providers":[{"id":b}]})).await;
    assert_eq!(bare.unwrap_err().code, Code::Conflict, "omitting both review fields cannot restore access");
    save(json!([review(&a).await, review(&b).await])).await.unwrap();
    op(&k, "providers.connect", json!({"id":b,"key":"test-replacement"})).await.unwrap();
    let choices = op(&k, "providers.choices", json!({})).await.unwrap();
    assert_eq!(choices["fallback"].as_array().unwrap().len(), 1);
    assert_eq!(choices["fallback"][0]["provider_id"], a);
    let hub = k.ext::<ProviderHub>().unwrap();
    let next = hub.fallback(&k, &testkit::first_workspace(&k), &[a], &Error::unavailable("Down.")).unwrap();
    assert!(next.is_none(), "the new key must not inherit a shared backup");
    k.shutdown().await;
}

#[tokio::test]
async fn failed_manual_model_change_leaves_the_working_selection_in_place() {
    let ok = || Say::Stream(speak(Kind::OpenRouter, &says("yes")));
    let s = Server::start(vec![ok(), Say::Fail(401, vec![], json!({"error":{"message":"wrong key"}})), ok()])
        .await;
    let k = testkit::kernel(vec![Box::new(Providers::known(&[]))]).await;
    let a = op(&k, "providers.add", server(&s.url, "Private", "test-first")).await.unwrap();
    let id = &a["id"];
    let err = op(&k, "providers.connect", json!({"id":id,"manual_model":"wrong-model","key":"test-second"}))
        .await
        .unwrap_err();
    assert_eq!(err.code, Code::AuthRequired);
    let current = one(&k, id.as_str().unwrap()).await;
    assert_eq!(current["state"], "ready");
    assert_eq!(current["manual_model"], "fleet/mini:4b");
    assert_eq!(op(&k, "providers.test", json!({"id":id})).await.unwrap()["ok"], true);
    assert_eq!(s.seen.lock().unwrap()[2].headers["authorization"], "Bearer test-first");
    assert!(op(&k, "providers.add", server(&s.url, "private", "test-second")).await.is_err());
    assert!(op(&k, "providers.add", server(&s.url, "test-first", "test-first")).await.is_err());
    assert_eq!(s.count(), 3);
    k.shutdown().await;
}

#[tokio::test]
async fn a_native_account_rejects_overrides_before_any_request() {
    let k = testkit::kernel(vec![Box::new(Providers::known(&[]))]).await;
    for service in ["openai", "gemini", "anthropic", "openrouter"] {
        for extra in [
            json!({}),
            json!({"base_url":"http://127.0.0.1:9","key":"test-key"}),
            json!({"command":"never","key":"test-key"}),
            json!({"manual_model":"other","key":"test-key"}),
        ] {
            let mut add = extra;
            add["service"] = json!(service);
            add["name"] = json!("Studio");
            assert_eq!(op(&k, "providers.add", add).await.unwrap_err().code, Code::InvalidInput);
        }
    }
    assert_eq!(op(&k, "providers.list", json!({})).await.unwrap(), json!([]));
    k.shutdown().await;
}

#[tokio::test]
async fn an_older_turn_cannot_send_the_replacement_key_to_the_previous_address() {
    use chausar_providers::testkit::{Tools, request};
    let serve = || Say::Stream(speak(Kind::OpenRouter, &says("ready")));
    let first = Server::start(vec![]).await.always(serve());
    let next = Server::start(vec![]).await.always(serve());
    let k = testkit::kernel(vec![Box::new(Providers::known(&[]))]).await;
    let a = op(&k, "providers.add", server(&first.url, "Design", "test-one")).await.unwrap();
    let id = a["id"].as_str().unwrap();
    let hub = k.ext::<ProviderHub>().unwrap();
    let old = hub.runtime(&k, id).unwrap();
    let update = json!({"id":id,"base_url":next.url,"manual_model":"fleet/mini:4b","key":"test-two"});
    op(&k, "providers.connect", update).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (req, _steer) = request("A follow-up", dir.path(), Tools::none());
    let err = old.turn(req, support::collect().0).await.unwrap_err();
    assert_eq!(err.code, Code::AuthRequired);
    assert_eq!(first.count(), 1);
    assert_eq!(next.count(), 1);
    assert_eq!(next.seen.lock().unwrap()[0].headers["authorization"], "Bearer test-two");
    k.shutdown().await;
}

#[tokio::test]
async fn a_retired_builtin_cannot_read_or_prove_the_new_client() {
    use chausar_providers::testkit::{Tools, request};
    let models = json!({"data":[{"id":"gpt-6.2-sol","object":"model","created":3}]});
    let old = Server::start(vec![Say::Stream(speak(Kind::OpenAi, &says("ready")))]).await.page(
        "/models",
        200,
        models.clone(),
    );
    let new = Server::start(vec![
        Say::Fail(503, vec![], json!({"error":{"message":"Unavailable"}})),
        Say::Stream(speak(Kind::OpenAi, &says("ready"))),
    ])
    .await
    .page("/models", 200, models);
    let k = testkit::kernel(vec![Box::new(Providers::known(&["openai"]))]).await;
    support::desk::settled(&k).await;
    let connect = |s: &Server, key: &str| json!({"id":"openai","base_url":s.url,"key":key});
    op(&k, "providers.connect", connect(&old, "test-first")).await.unwrap();
    let hub = k.ext::<ProviderHub>().unwrap();
    let ws = testkit::first_workspace(&k);
    let pick = Choice { provider_id: Some("openai".into()), ..Choice::default() };
    let first = hub.resolve(&k, &ws, &pick).unwrap();
    let changed = op(&k, "providers.connect", connect(&new, "test-second")).await.unwrap();
    assert_eq!(changed["state"], "unhealthy");
    hub.report_turn(&k, &first, None).unwrap();
    let ready = || {
        k.db()
            .read(|db| hub.verified_client(db, &ws, &pick, Some(&first.client_id), k.now()))
            .unwrap()
            .is_some()
    };
    assert!(!ready());
    assert!(one(&k, "openai").await["answered_at"].is_null());
    let dir = tempfile::tempdir().unwrap();
    let (req, _steer) = request("Private draft", dir.path(), Tools::none());
    assert_eq!(first.runtime.turn(req, support::collect().0).await.unwrap_err().code, Code::AuthRequired);
    assert_eq!((old.count(), new.count()), (1, 1));
    assert_eq!(op(&k, "providers.test", json!({"id":"openai"})).await.unwrap()["ok"], true);
    assert!(ready());
    assert!(k.vault().get("provider:openai:key").unwrap().is_some());
    k.shutdown().await;
}

#[tokio::test]
async fn reviewed_default_cannot_follow_a_replaced_login_or_a_different_business() {
    let s = Server::start(vec![]).await.always(Say::Stream(speak(Kind::OpenRouter, &says("ready"))));
    let k = testkit::kernel(vec![Box::new(Providers::known(&[]))]).await;
    let a = op(&k, "providers.add", server(&s.url, "Shop", "test-first")).await.unwrap();
    let b = op(&k, "providers.add", server(&s.url, "Press", "test-second")).await.unwrap();
    let id = b["id"].as_str().unwrap();
    let ws = op(&k, "workspaces.create", json!({"kind":"business","name":"Studio"})).await.unwrap();
    let studio = k.ctx(Actor::Owner, ws["id"].as_str());
    studio.call("providers.allow_work", json!({"id":id,"allowed":true})).await.unwrap();
    let review = async || {
        let account = one(&k, id).await;
        json!({"id":id, "model":"fleet/mini:4b", "reviewed":account["backup_revision"].as_str().unwrap()})
    };
    let save = "providers.set_default";
    let old = review().await;
    assert_eq!(studio.call(save, old.clone()).await.unwrap_err().code, Code::Conflict);
    for allowed in [false, true] {
        op(&k, "providers.allow_work", json!({"id":id,"allowed":allowed})).await.unwrap();
    }
    assert_eq!(op(&k, save, old).await.unwrap_err().code, Code::Conflict);
    let old = review().await;
    op(&k, save, json!({"id":a["id"],"model":"fleet/mini:4b"})).await.unwrap();
    assert_eq!(op(&k, save, old).await.unwrap_err().code, Code::Conflict);
    let old = review().await;
    op(&k, "providers.connect", json!({"id":id,"key":"test-replacement"})).await.unwrap();
    assert_eq!(op(&k, save, old).await.unwrap_err().code, Code::Conflict);
    assert_eq!(op(&k, "providers.choices", json!({})).await.unwrap()["default"]["provider_id"], a["id"]);
    let count = s.count();
    let saved = op(&k, save, review().await).await.unwrap();
    assert_eq!(saved["default"]["provider_id"], id);
    assert_eq!(saved["default"]["model"], "fleet/mini:4b");
    assert_eq!(s.count(), count);
    k.shutdown().await;
}
