//! Owner setup against disposable loopback fixtures on OS-assigned ports.
mod support;
#[path = "compatible_setup/verification.rs"]
mod verification;

use axum::{
    Json, Router,
    routing::{get, post},
};
use chausar_kernel::{Actor, Clock, Code, Kernel, testkit};
use chausar_providers::{Choice, ProviderHub, manage::Providers, models::Kind};
use serde_json::{Value, json};
use std::{
    fmt::{Debug, Write},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use support::{
    api::{Say, Seen, Server, says, speak, sse},
    desk::{one, op},
};
use tokio::sync::Notify;
use tracing::{
    Event, Metadata, Subscriber,
    field::{Field, Visit},
    span::{Attributes, Id, Record},
};

const A_KEY: &str = "fixture-studio-token";
const B_KEY: &str = "fixture-ollama-token";
const ECHO: &str = "fixture private complaint";

fn ready(model: &str) -> Say {
    Say::Stream(speak(Kind::Compatible, &says("ready")).replace("acme/large", model))
}

fn assert_no_echo_in_diagnostics(k: &Kernel) {
    let diagnostics = k
        .db()
        .read(|db| {
            let mut q = db.prepare(
                "SELECT request || COALESCE(response, '') || COALESCE(error, '') FROM receipts
             UNION ALL SELECT models || setup || COALESCE(reason, '') || COALESCE(fix, '') FROM providers
             UNION ALL SELECT data FROM events WHERE topic = 'providers'
             UNION ALL SELECT COALESCE(reason, '') FROM transitions WHERE machine IN ('provider', 'receipt')
             UNION ALL SELECT COALESCE(model, '') FROM usage_records",
            )?;
            Ok(q.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?)
        })
        .unwrap();
    for text in diagnostics {
        assert!(![A_KEY, B_KEY, ECHO, "fixture%2Dstudio-token"].iter().any(|marker| text.contains(*marker)));
    }
}

#[derive(Clone, Default)]
struct LogCapture {
    text: Arc<Mutex<String>>,
    spans: Arc<AtomicU64>,
}

impl Subscriber for LogCapture {
    fn enabled(&self, meta: &Metadata<'_>) -> bool {
        *meta.level() <= tracing::Level::DEBUG
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(self.spans.fetch_add(1, Ordering::Relaxed) + 1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn enter(&self, _: &Id) {}
    fn exit(&self, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        struct Fields<'a>(&'a mut String);
        impl Visit for Fields<'_> {
            fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
                writeln!(self.0, "{}={value:?}", field.name()).unwrap();
            }
        }
        event.record(&mut Fields(&mut self.text.lock().unwrap()));
    }
}

#[tokio::test]
async fn tests_the_selected_model_and_keeps_each_server_catalogue_and_key_in_scope() {
    let a = Server::start(vec![ready("shared"), ready("studio-only")]).await.page(
        "/v1/models",
        200,
        json!({"data":[
            {"id":"studio-only"}, {"id":"shared","name":"fixture%2Dstudio-token"},
            {"id":A_KEY}, {"id":"fixture%2Dstudio-token"}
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
    assert_no_echo_in_diagnostics(&k);
    for key in [A_KEY, B_KEY] {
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
    let logs = LogCapture::default();
    let _logging = tracing::subscriber::set_default(logs.clone());
    let other = Server::start(vec![]).await.page("/v1/models", 200, json!({"data":[{"id":"shared"}]}));
    let selected = Server::start(vec![
        Say::Fail(
            307,
            vec![("location", format!("{}/v1/chat/completions?echo={A_KEY}", other.url))],
            json!({"error":{"code": A_KEY,"message": A_KEY}}),
        ),
        Say::Fail(400, vec![], json!({"error":{"code": A_KEY,"message": format!("{ECHO}: {A_KEY}")}})),
        Say::Stream(sse(&[json!({"error":{"code": format!("model_not_found-{A_KEY}"),"message": ECHO}})])),
    ])
    .await
    .page("/v1/models", 200, json!({"data":[{"id":"shared"}]}));
    let k = testkit::kernel(vec![Box::new(Providers::known(&[]))]).await;
    let add = |model| json!({"name":"Fixture","base_url":format!("{}/v1", selected.url),"key":A_KEY,"test_model":model});
    let stale = op(&k, "providers.add", add("no-longer-listed")).await.unwrap_err();
    assert_eq!(stale.code, Code::Conflict);
    assert_eq!(stale.data.unwrap()["need"], "fresh_model_list");
    assert_eq!(selected.count(), 0);
    for code in [Code::InvalidInput, Code::InvalidInput, Code::NotFound] {
        let error = op(&k, "providers.add", add("shared")).await.unwrap_err();
        assert_eq!(error.code, code);
        assert!(error.detail.as_deref().unwrap().contains("custom server response omitted"));
        tracing::debug!(error = ?error, "selected provider test failed");
    }
    assert_eq!(selected.count(), 3);
    assert_eq!(other.count(), 0);
    assert!(other.asked.lock().unwrap().is_empty());
    assert_eq!(op(&k, "providers.list", json!({})).await.unwrap(), json!([]));
    let receipts: i64 = k
        .db()
        .read(|db| {
            Ok(db.query_row(
                "SELECT COUNT(*) FROM receipts WHERE tool='providers.add' AND error IS NOT NULL",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(receipts, 3);
    assert_no_echo_in_diagnostics(&k);
    k.shutdown().await;
    let logged = logs.text.lock().unwrap();
    assert!(logged.contains("custom server response omitted"));
    assert!(!logged.contains(A_KEY) && !logged.contains(ECHO));
}

#[tokio::test]
async fn saving_and_refreshing_a_catalogue_never_load_a_model() {
    let server = Server::start(vec![
        Say::Fail(
            404,
            vec![],
            json!({"error":{"code": "model_not_found", "message": format!("{ECHO}: {A_KEY}")}}),
        ),
        ready("only-old"),
    ])
    .await
    .page("/old/models", 200, json!({"data":[{"id":"only-old"}]}))
    .page("/new/models", 200, json!({"data":[]}));
    let k = testkit::kernel(vec![Box::new(Providers::known(&[]))]).await;
    let added = op(
        &k,
        "providers.add",
        json!({"name":"Fixture","base_url":format!("{}/old", server.url),"key":A_KEY}),
    )
    .await
    .unwrap();
    let id = &added["id"];
    assert_eq!(added["models"][0]["id"], "only-old");
    assert!(added["answered_at"].is_null());
    assert_eq!(server.count(), 0);

    let pasted_key = "fixture%2Dstudio-token";
    for (operation, input) in [
        ("providers.connect", json!({"id":id, "manual_model":pasted_key})),
        ("providers.test", json!({"id":id, "model":pasted_key})),
    ] {
        let failure = op(&k, operation, input).await.unwrap_err();
        assert_eq!(failure.code, Code::InvalidInput);
        assert!(!format!("{failure:?}").contains(pasted_key));
    }
    assert_eq!(server.count(), 0);
    let test = json!({"id":id,"model":"only-old"});
    let failed = op(&k, "providers.test", test.clone()).await.unwrap();
    assert_eq!(failed["ok"], false);
    assert!(failed["provider"]["reason"].as_str().unwrap().contains("This model is not available"));
    assert_no_echo_in_diagnostics(&k);
    assert_eq!(op(&k, "providers.test", test).await.unwrap()["ok"], true);
    assert_eq!(server.count(), 2);

    let moved =
        op(&k, "providers.connect", json!({"id":id,"base_url":format!("{}/new", server.url)})).await.unwrap();
    assert!(moved["answered_at"].is_null());
    assert_eq!(moved["models"], json!([]));
    let after = op(&k, "providers.detect", json!({"id":id})).await.unwrap();
    assert_eq!(after[0]["models"], json!([]));
    assert_eq!(server.count(), 2);
    let asked = server.asked.lock().unwrap().clone();
    assert!(asked.iter().any(|r| r.path == "/new/models"));
    for request in asked {
        match request.path.as_str() {
            "/old/models" => assert_eq!(request.headers["authorization"], format!("Bearer {A_KEY}")),
            "/new/models" => assert!(!request.headers.contains_key("authorization")),
            path => panic!("unexpected catalogue path {path}"),
        }
    }
    assert_no_echo_in_diagnostics(&k);
    k.shutdown().await;
}

fn assert_protocol_auth(request: &Seen, protocol: &str, key: &str) {
    if protocol == "messages" {
        assert_eq!(request.headers["x-api-key"], key);
        assert!(!request.headers["anthropic-version"].is_empty());
        assert!(!request.headers.contains_key("authorization"));
    } else {
        assert_eq!(request.headers["authorization"], format!("Bearer {key}"));
        assert!(!request.headers.contains_key("x-api-key"));
        assert!(!request.headers.contains_key("anthropic-version"));
    }
}

#[tokio::test]
async fn each_custom_protocol_uses_its_saved_wire_after_restart() {
    let home = testkit::temp_home();
    let start =
        || testkit::open(home.clone(), Clock::manual(testkit::START), vec![Box::new(Providers::known(&[]))]);
    let k = start();
    k.start().await.unwrap();
    let mut connections = Vec::new();
    let model = "gateway-model";
    for (protocol, kind, root, endpoint, input_field) in [
        ("chat_completions", Kind::Compatible, "/v1", "/chat/completions", "messages"),
        ("responses", Kind::OpenAi, "/gateway/v2", "/responses", "input"),
        ("messages", Kind::Anthropic, "/v1", "/messages", "messages"),
    ] {
        let discovery = format!("{root}/models");
        let server = Server::start(vec![]).await.always(Say::Stream(speak(kind, &says("ready")))).page(
            &discovery,
            200,
            json!({"data":[{"id":model, "name":A_KEY}, {"id":A_KEY}]}),
        );
        let mut add = json!({"name":protocol, "base_url":format!("{}{root}/", server.url), "key":A_KEY});
        if protocol != "chat_completions" {
            add["protocol"] = json!(protocol);
        }
        let p = op(&k, "providers.add", add).await.unwrap();
        assert_eq!(p["protocol"], protocol);
        assert_eq!(p["models"].as_array().unwrap().len(), 1);
        assert_eq!(p["models"][0]["id"], model);
        assert_eq!(p["models"][0]["name"], model);
        let id = p["id"].as_str().unwrap().to_owned();
        if protocol == "messages" {
            let change = op(&k, "providers.connect", json!({"id":id, "protocol":"responses"})).await;
            match change {
                Ok(p) => assert_eq!(p["protocol"], protocol),
                Err(e) => assert_eq!(e.code, Code::InvalidInput),
            }
        }
        assert_eq!(server.count(), 0);
        let asked = server.asked.lock().unwrap().clone();
        assert!(!asked.is_empty());
        for request in asked {
            assert_eq!(request.path, discovery);
            assert_protocol_auth(&request, protocol, A_KEY);
        }
        connections.push((id, protocol, format!("{root}{endpoint}"), input_field, server));
    }
    k.shutdown().await;

    let k = start();
    k.start().await.unwrap();
    for (id, protocol, path, input_field, server) in connections {
        assert_eq!(one(&k, &id).await["protocol"], protocol);
        let tested = op(&k, "providers.test", json!({"id":id, "model":model})).await.unwrap();
        assert_eq!(tested["ok"], true);
        {
            let seen = server.seen.lock().unwrap();
            assert_eq!(seen.len(), 1);
            let request = &seen[0];
            assert_eq!(request.path, path);
            assert_protocol_auth(request, protocol, A_KEY);
            assert_eq!(request.body["model"], model);
            assert_eq!(request.body["stream"], true);
            assert!(request.body[input_field].is_array());
        }
        if protocol == "messages" {
            let asked = server.asked.lock().unwrap().len();
            let reconnected = op(
                &k,
                "providers.connect",
                json!({"id":id, "key":B_KEY, "manual_model":"manual-gateway-model"}),
            )
            .await
            .unwrap();
            assert_eq!(reconnected["state"], "ready");
            assert_eq!(reconnected["protocol"], protocol);
            assert_eq!(reconnected["manual_model"], "manual-gateway-model");
            assert_eq!(server.asked.lock().unwrap().len(), asked);
            let seen = server.seen.lock().unwrap();
            assert_eq!(seen.len(), 2);
            assert_eq!(seen[1].path, path);
            assert_eq!(seen[1].body["model"], "manual-gateway-model");
            assert_protocol_auth(&seen[1], protocol, B_KEY);
        }
    }
    assert_no_echo_in_diagnostics(&k);
    k.shutdown().await;
}

#[tokio::test]
async fn custom_protocol_failures_bound_discovery_and_never_switch_wires() {
    let server = Server::start(vec![Say::Fail(
        404,
        vec![],
        json!({"type":"error", "error":{"type":"not_found_error", "message":format!("model: {ECHO}: {A_KEY}")}}),
    )])
    .await
    .always(ready("gateway-model"))
    .page("/v1/models", 200, json!({"data":[{"id":"gateway-model"}]}))
    .page(
        "/oversized/v1/models",
        200,
        json!({"data":[{"id":"gateway-model"}], "metadata":"x".repeat(1024 * 1024)}),
    );
    let k = testkit::kernel(vec![Box::new(Providers::known(&[]))]).await;
    let add = |root| {
        json!({"name":"Gateway", "base_url":format!("{}{root}", server.url),
               "protocol":"messages", "key":A_KEY, "test_model":"gateway-model"})
    };
    let oversized = op(&k, "providers.add", add("/oversized/v1")).await.unwrap_err();
    assert_eq!(oversized.code, Code::Unavailable);
    assert_eq!(oversized.data.unwrap()["reason"], "protocol");
    assert_eq!(server.count(), 0);
    {
        let asked = server.asked.lock().unwrap();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].path, "/oversized/v1/models");
        assert_protocol_auth(&asked[0], "messages", A_KEY);
    }

    let error = op(&k, "providers.add", add("/v1")).await.unwrap_err();
    assert_eq!(error.code, Code::NotFound);
    let diagnostic = format!("{error:?}");
    assert!(diagnostic.contains("custom server response omitted"));
    assert!(!diagnostic.contains(A_KEY) && !diagnostic.contains(ECHO));
    {
        let seen = server.seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].path, "/v1/messages");
        assert_protocol_auth(&seen[0], "messages", A_KEY);
    }

    // Leave the key out so both forms are safe to submit even if validation regresses.
    let mut native = json!({"name":"Named fixture", "service":"openai"});
    let missing_key = op(&k, "providers.add", native.clone()).await.unwrap_err();
    native["protocol"] = json!("chat_completions");
    let invalid = op(&k, "providers.add", native).await.unwrap_err();
    assert_eq!(invalid.code, Code::InvalidInput);
    assert_ne!(invalid.message, missing_key.message);
    let command =
        json!({"name":"Program fixture", "command":"unused-fixture-command", "protocol":"chat_completions"});
    assert_eq!(op(&k, "providers.add", command).await.unwrap_err().code, Code::InvalidInput);
    assert_eq!(op(&k, "providers.list", json!({})).await.unwrap(), json!([]));
    assert_no_echo_in_diagnostics(&k);
    k.shutdown().await;
}
