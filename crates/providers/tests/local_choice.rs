//! Real provider operations against disposable, loopback-only model servers.
mod support;

use chausar_kernel::testkit::{agent, first_workspace, kernel};
use chausar_providers::{Choice, ProviderHub, manage::Providers, models::Kind};
use serde_json::{Value, json};
use support::{
    api::{Say, Server, says, speak},
    desk::{one, op, settled},
};

const CHOOSE: &str = "providers.choose_local";
fn pick(p: &Value) -> Value {
    let m = &p["models"].as_array().unwrap().iter().find(|m| m["id"] == "second").unwrap();
    json!({
        "id": p["id"], "address": p["base_url"],
        "model": m["id"], "revision": m["hosted"]["revision"],
        "connected": true, "previous": {"provider_id": p["id"]}
    })
}
#[tokio::test]
async fn checks_the_exact_model_before_an_owner_changes_the_default() {
    let reply = speak(Kind::LmStudio, &says("ready"));
    let catalog = json!({"data":[
        {"id":"first", "state":"loaded"},
        {"id":"second", "type":"vlm", "capabilities":["tool_use"]}
    ]});
    let s = Server::start(vec![
        Say::Stream(reply.clone()),
        Say::Stream(reply.replacen("acme/large", "second", 1)),
        Say::Stream(reply.replace("\"model\":\"acme/large\",", "")),
        Say::Stream(reply.replace("acme/large", "second")),
    ])
    .await
    .page("/api/v0/models", 200, catalog);
    let k = kernel(vec![Box::new(Providers::known(&["lmstudio"]))]).await;
    settled(&k).await;
    let p = op(&k, "providers.connect", json!({"id":"lmstudio","base_url":s.url})).await.unwrap();
    assert_eq!(s.count(), 0, "entering a host must not load its first model");
    let hub = k.ext::<ProviderHub>().unwrap();
    assert!(
        hub.resolve(&k, &first_workspace(&k), &Choice::default()).is_err(),
        "discovery alone must not allow queued work"
    );
    let i = pick(&p);
    assert!(agent(&k, "waiter").call(CHOOSE, i.clone()).await.is_err());
    for (field, value) in [
        ("previous", Value::Null),
        ("model", json!("missing")),
        ("revision", json!("stale")),
        ("address", json!("http://127.0.0.1:1")),
    ] {
        let mut stale = i.clone();
        stale[field] = value;
        assert!(op(&k, CHOOSE, stale).await.is_err());
    }
    assert_eq!(s.count(), 0);
    for _ in 0..3 {
        let error = op(&k, CHOOSE, i.clone()).await.unwrap_err();
        assert!(error.message.contains("did not confirm"), "{error:?}");
        assert!(op(&k, "providers.choices", json!({})).await.unwrap()["default"].is_null());
        assert!(one(&k, "lmstudio").await["answered_at"].is_null());
    }
    let now = op(&k, CHOOSE, i.clone()).await.unwrap();
    assert_eq!(now["state"], "ready");
    assert!(op(&k, CHOOSE, i).await.is_err(), "an old dialog cannot replace a new choice");
    assert_eq!(s.count(), 4);
    for body in s.bodies() {
        assert_eq!(body["model"], "second");
        assert_eq!(body["messages"].as_array().unwrap().len(), 1);
        assert!(body["tools"].is_null());
    }
    let receipts: i64 = k
        .db()
        .read(|db| {
            Ok(db.query_row(
                "SELECT COUNT(*) FROM receipts WHERE tool='providers.choose_local' AND state='confirmed'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(receipts, 4, "every server reply is accounted for, even a mismatching model");
    let chosen = hub.resolve(&k, &first_workspace(&k), &Choice::default()).unwrap();
    assert_eq!(chosen.model.as_deref(), Some("second"));
    k.shutdown().await;
}

#[tokio::test]
async fn a_removed_replaced_or_newly_priced_model_needs_a_fresh_decision() {
    let catalog = json!({"models":[
        {"name":"second","digest":"abc","remote_host":"example.invalid","pricing":{"input":1}}
    ]});
    let s = Server::start(vec![]).await.page("/api/tags", 200, catalog);
    let k = kernel(vec![Box::new(Providers::known(&["ollama"]))]).await;
    settled(&k).await;
    let p = op(&k, "providers.connect", json!({"id":"ollama","base_url":s.url})).await.unwrap();
    let i = pick(&p);
    assert_eq!(p["models"][0]["hosted"]["cloud"], true);
    assert_eq!(p["models"][0]["hosted"]["priced"], true);
    assert!(!p.to_string().contains("example.invalid"));
    for models in [
        json!([]),
        json!([{"name":"second","digest":"abc","remote_host":"example.invalid","pricing":{"input":2}}]),
        json!([{"name":"second","digest":"xyz","remote_host":"example.invalid","pricing":{"input":1}}]),
    ] {
        s.clone().page("/api/tags", 200, json!({"models":models}));
        let e = op(&k, CHOOSE, i.clone()).await.unwrap_err();
        assert!(e.message.contains("Refresh"), "{e:?}");
    }
    assert_eq!(s.count(), 0);
    k.shutdown().await;
}

#[tokio::test]
async fn listing_candidates_keeps_the_previous_default_and_never_follows_a_replacement_host() {
    let old = Server::start(vec![Say::Stream(speak(Kind::OpenAi, &says("ready")))]).await.page(
        "/models",
        200,
        json!({"data":[{"id":"old","object":"model","created":3}]}),
    );
    let catalog = json!({"data":[{"id":"second"}]});
    let host = Server::start(vec![]).await.page("/api/v0/models", 200, catalog.clone());
    let replacement = Server::start(vec![]).await.page("/api/v0/models", 200, catalog);
    let k = kernel(vec![Box::new(Providers::known(&["lmstudio", "openai"]))]).await;
    settled(&k).await;
    op(&k, "providers.connect", json!({"id":"openai","base_url":old.url,"key":support::api::KEY}))
        .await
        .unwrap();
    let p = op(&k, "providers.connect", json!({"id":"lmstudio","base_url":host.url})).await.unwrap();
    let mut offer = pick(&p);
    offer["previous"] = json!({"provider_id":"openai"});
    op(&k, "providers.connect", json!({"id":"lmstudio","base_url":replacement.url})).await.unwrap();
    assert!(op(&k, CHOOSE, offer).await.is_err());
    assert_eq!(host.count() + replacement.count(), 0);
    let chosen =
        k.ext::<ProviderHub>().unwrap().resolve(&k, &first_workspace(&k), &Choice::default()).unwrap();
    assert_eq!(chosen.provider_id, "openai");
    k.shutdown().await;
}
