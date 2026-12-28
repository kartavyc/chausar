//! Owner setup against disposable loopback fixtures on OS-assigned ports.
mod support;

use axum::{
    Json, Router,
    routing::{get, post},
};
use chausar_kernel::{Actor, Code, testkit};
use chausar_providers::{Choice, ProviderHub, manage::Providers, models::Kind};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use support::{
    api::{Say, Server, says, speak},
    desk::op,
};
use tokio::sync::Notify;

const A_KEY: &str = "fixture-studio-token";
const B_KEY: &str = "fixture-ollama-token";

fn ready(model: &str) -> Say {
    Say::Stream(speak(Kind::Compatible, &says("ready")).replace("acme/large", model))
}

#[tokio::test]
async fn tests_the_selected_model_and_keeps_each_server_catalogue_and_key_in_scope() {
    let a = Server::start(vec![ready("shared"), ready("studio-only")]).await.page(
        "/v1/models",
        200,
        json!({"data":[
            {"id":"studio-only"}, {"id":"shared","name":A_KEY}, {"id":A_KEY}
        ]}),
    );
    let b = Server::start(vec![ready("shared")]).await.page(
        "/v1/models",
        200,
        json!({"data":[{"id":"ollama-only"}, {"id":"shared"}]}),
    );
    let k = testkit::kernel(vec![Box::new(Providers::known(&[]))]).await;
    let other = op(&k, "workspaces.create", json!({"kind":"business","name":"Studio"})).await.unwrap();
    let ws = other["id"].as_str().unwrap();
    let studio = k.ctx(Actor::Owner, Some(ws));
    let add = |server: &Server, name: &str, key: &str| json!({"name":name,"base_url":format!("{}/v1", server.url),"key":key,"test_model":"shared"});
    let first = op(&k, "providers.add", add(&b, "Fixture Ollama", B_KEY)).await.unwrap();
    let second = studio.call("providers.add", add(&a, "Fixture Studio", A_KEY)).await.unwrap();
    assert_eq!(second["state"], "ready");
    assert_eq!(second["manual_model"], Value::Null);
    assert_eq!(second["models"][1]["name"], "shared");
    let ids = |p: &Value| p["models"].as_array().unwrap().iter().map(|m| m["id"].clone()).collect::<Vec<_>>();
    assert_eq!(ids(&second), [json!("studio-only"), json!("shared")]);
    assert_eq!(ids(&first), [json!("ollama-only"), json!("shared")]);
    for (fixture, key) in [(&a, A_KEY), (&b, B_KEY)] {
        assert_eq!(fixture.count(), 1);
        assert_eq!(fixture.bodies()[0]["model"], "shared");
        assert!(fixture.bodies()[0]["stream_options"].is_null());
        assert!(fixture.bodies()[0]["reasoning_effort"].is_null());
        for r in fixture.seen.lock().unwrap().iter().chain(fixture.asked.lock().unwrap().iter()) {
            assert_eq!(r.headers["authorization"], format!("Bearer {key}"));
        }
    }
    let a_id = second["id"].as_str().unwrap();
    let b_id = first["id"].as_str().unwrap();
    let personal = testkit::first_workspace(&k);
    let pick = |id: &str, model: &str| Choice {
        provider_id: Some(id.into()),
        model: Some(model.into()),
        ..Choice::default()
    };
    let hub = k.ext::<ProviderHub>().unwrap();
    assert!(hub.resolve(&k, ws, &pick(a_id, "shared")).is_ok());
    assert!(hub.resolve(&k, ws, &pick(b_id, "shared")).is_err());
    assert!(hub.resolve(&k, &personal, &pick(a_id, "shared")).is_err());
    assert_eq!(op(&k, "providers.choices", json!({})).await.unwrap()["default"]["provider_id"], b_id);
    assert_eq!(
        studio.call("providers.test", json!({"id":a_id,"model":"studio-only"})).await.unwrap()["ok"],
        true
    );
    let details: String = k.db().read(|db| Ok(db.query_row(
        "SELECT group_concat(request || COALESCE(response, '') || COALESCE(error, '')) FROM receipts WHERE tool='providers.add'",
        [], |r| r.get(0),
    )?)).unwrap();
    for key in [A_KEY, B_KEY] {
        assert!(!details.contains(key));
        assert!(!first.to_string().contains(key));
        assert!(!second.to_string().contains(key));
    }
    k.shutdown().await;
}

#[tokio::test]
async fn first_setup_uses_the_tested_model_and_preserves_a_concurrent_usual_choice_edit() {
    let catalogue = json!({"data":[{"id":"first-listed"},{"id":"selected"}]});
    let server = Server::start(vec![ready("selected")]).await.page("/v1/models", 200, catalogue.clone());
    let k = testkit::kernel(vec![Box::new(Providers::known(&[]))]).await;
    let add = |url: &str, name: &str| {
        json!({
            "name":name, "base_url":format!("{url}/v1"),
            "test_model":"selected", "use_as_first_default":true,
        })
    };
    let first = op(&k, "providers.add", add(&server.url, "First fixture")).await.unwrap();
    assert_eq!(first["models"].as_array().unwrap().len(), 2);
    let personal = testkit::first_workspace(&k);
    let hub = k.ext::<ProviderHub>().unwrap();
    let resolved = hub.resolve(&k, &personal, &Choice::default()).unwrap();
    assert_eq!(first["id"], resolved.provider_id);
    assert_eq!(resolved.model.as_deref(), Some("selected"));

    let duplicate = op(&k, "providers.add", add(&server.url, "first fixture")).await.unwrap_err();
    assert_eq!(duplicate.code, Code::Conflict);
    assert_eq!(duplicate.data.unwrap()["need"], "different_name");
    assert_eq!(server.count(), 1);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let second_url = format!("http://{}", listener.local_addr().unwrap());
    let probe_arrived = Arc::new(Notify::new());
    let release_probe = Arc::new(Notify::new());
    let app = Router::new().route("/v1/models", get(move || async move { Json(catalogue) })).route(
        "/v1/chat/completions",
        post({
            let (probe_arrived, release_probe) = (probe_arrived.clone(), release_probe.clone());
            move |Json(body): Json<Value>| async move {
                assert_eq!(body["model"], "selected");
                probe_arrived.notify_one();
                release_probe.notified().await;
                let reply = speak(Kind::Compatible, &says("ready")).replace("acme/large", "selected");
                ([("content-type", "text/event-stream")], reply)
            }
        }),
    );
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let edit = async {
        tokio::time::timeout(Duration::from_secs(15), probe_arrived.notified()).await.unwrap();
        let choice = op(&k, "providers.set_default", json!({"id":first["id"], "model":"first-listed"})).await;
        release_probe.notify_one();
        choice.unwrap()
    };
    let (second, choice) = tokio::join!(op(&k, "providers.add", add(&second_url, "Second fixture")), edit);
    let second = second.unwrap();
    assert_eq!(second["state"], "ready");
    assert_eq!(second["default"], false);
    assert_eq!(op(&k, "providers.choices", json!({})).await.unwrap(), choice);
    task.abort();
    k.shutdown().await;
}

#[tokio::test]
async fn stale_selection_and_redirects_do_not_send_a_key_or_leave_an_account() {
    let other = Server::start(vec![]).await.page("/v1/models", 200, json!({"data":[{"id":"shared"}]}));
    let selected = Server::start(vec![
        Say::Fail(
            307,
            vec![("location", format!("{}/v1/chat/completions", other.url))],
            json!({"error":{"code": A_KEY,"message": A_KEY}}),
        ),
        Say::Fail(400, vec![], json!({"error":{"code": A_KEY,"message": A_KEY}})),
    ])
    .await
    .page("/v1/models", 200, json!({"data":[{"id":"shared"}]}));
    let k = testkit::kernel(vec![Box::new(Providers::known(&[]))]).await;
    let add = |model| json!({"name":"Fixture","base_url":format!("{}/v1", selected.url),"key":A_KEY,"test_model":model});
    let stale = op(&k, "providers.add", add("no-longer-listed")).await.unwrap_err();
    assert_eq!(stale.code, Code::Conflict);
    assert_eq!(stale.data.unwrap()["need"], "fresh_model_list");
    assert_eq!(selected.count(), 0);
    for _ in 0..2 {
        let error = op(&k, "providers.add", add("shared")).await.unwrap_err();
        assert!(!format!("{error:?}").contains(A_KEY));
    }
    assert_eq!(selected.count(), 2);
    assert_eq!(other.count(), 0);
    assert!(other.asked.lock().unwrap().is_empty());
    assert_eq!(op(&k, "providers.list", json!({})).await.unwrap(), json!([]));
    k.shutdown().await;
}
