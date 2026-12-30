use super::*;
use crate::backend::{Found, Health};
use crate::hub::{Choice, ProviderHub, Resolved};
use crate::manage::{Look, Providers, service::AccountService, store::Reach};
use crate::models::Api;
use crate::testkit::{Tools, request};
use axum::{Json, Router, extract::State, http::header, routing::post};
use chausar_kernel::{Actor, Clock, Role, Secret, testkit};
use serde_json::Value;
use std::sync::Mutex;

const ANTHROPIC: &str = "anthropic";
const NAMED: &str = "provider_studio";
const OTHER: &str = "provider_workshop";
const MODEL: &str = "claude-opus-5-5";
const OP: &str = "providers.set_prompt_cache";

fn connect(tx: &Tx, id: &str) -> Result<()> {
    store::connect(tx, id)?;
    store::apply(tx, id, &Health::new(Found::Proven), Look::Check)?;
    store::outcome(tx, id, None, None)
}

async fn setting(c: &Ctx, id: &str) -> Value {
    let providers = c.call("providers.list", json!({})).await.unwrap();
    providers.as_array().unwrap().iter().find(|p| p["id"] == id).unwrap()["prompt_cache"].clone()
}

async fn set(c: &Ctx, id: &str, before: &Value, mode: &str) -> Result<Value> {
    c.call(OP, json!({ "id": id, "revision": before["revision"], "mode": mode })).await
}

#[tokio::test]
async fn scoped_settings_survive_restart_and_old_edits_cannot_restore_access_or_a_choice() {
    let home = testkit::temp_home();
    let open = || {
        testkit::open(
            home.clone(),
            Clock::manual(testkit::START),
            vec![Box::new(Providers::known(&[ANTHROPIC, "openai", claude::ID]))],
        )
    };
    let k = open();
    k.db()
        .write(|tx| {
            store::ensure(tx, claude::ID, "Claude Code", store::ProviderKind::Program, &Reach::default())?;
            // Exercise the host setting without looking for or loading any installed program.
            tx.execute("UPDATE providers SET disabled=1 WHERE id=?", [claude::ID])?;
            Ok(())
        })
        .unwrap();
    k.start().await.unwrap();
    let a = testkit::owner(&k);
    let first = a.workspace().unwrap();
    let created = a.call("workspaces.create", json!({ "name": "Studio", "kind": "business" })).await.unwrap();
    let second = created["id"].as_str().unwrap();
    let b = k.ctx(Actor::Owner, Some(second));
    k.db()
        .write(|tx| {
            for id in [NAMED, OTHER] {
                let reach = Reach {
                    scoped: true,
                    custom: true,
                    service: Some(AccountService::Anthropic),
                    ..Reach::default()
                };
                store::ensure(tx, id, id, store::ProviderKind::Api, &reach)?;
                store::allow(tx, id, first, true)?;
                if id == NAMED {
                    store::allow(tx, id, second, true)?;
                }
                connect(tx, id)?;
            }
            store::connect(tx, ANTHROPIC)?;
            Ok(())
        })
        .unwrap();
    let hub = k.ext::<ProviderHub>().unwrap();
    for id in [NAMED, OTHER] {
        let p = k.db().read(|db| store::get(db, id)).unwrap();
        let listed = Listed::custom(id, id, &p.reach);
        hub.add_backend(id, id, &p.reach.client_id, listed.build_saved(&k, &p.reach).unwrap());
    }

    let original = setting(&a, NAMED).await;
    let default_b = setting(&b, NAMED).await;
    assert_eq!(original["mode"], "default");
    assert_eq!(set(&b, NAMED, &original, "no_request").await.unwrap_err().code, Code::Conflict);
    assert_eq!(set(&a, OTHER, &original, "no_request").await.unwrap_err().code, Code::Conflict);
    let input = json!({ "id": NAMED, "revision": original["revision"], "mode": "no_request" });
    let member = k.ctx(Actor::Person { device_id: "dev_fixture".into(), role: Role::Member }, Some(first));
    for blocked in [
        a.clone().with_paired(true),
        a.clone().with_remote_origin(true),
        member,
        testkit::agent(&k, "agt_fixture"),
    ] {
        assert_eq!(blocked.call(OP, input.clone()).await.unwrap_err().code, Code::Denied);
    }
    assert!(setting(&a.clone().with_paired(true), NAMED).await.get("revision").is_none());
    assert_eq!(set(&a, NAMED, &original, "no_request").await.unwrap()["mode"], "no_request");
    assert_eq!(set(&a, NAMED, &original, "one_hour").await.unwrap_err().code, Code::Conflict);
    assert_eq!(setting(&a, OTHER).await["mode"], "default");
    assert_eq!(setting(&b, NAMED).await, default_b);
    assert_eq!(setting(&a, "openai").await, json!({"kind":"automatic"}));
    assert_eq!(set(&a, "openai", &original, "no_request").await.unwrap_err().code, Code::InvalidInput);

    let claude = setting(&a, claude::ID).await;
    assert_eq!(claude["mode"], "default");
    assert_eq!(set(&a, claude::ID, &claude, "no_request").await.unwrap_err().code, Code::InvalidInput);
    let launch = set(&a, claude::ID, &claude, "one_hour").await.unwrap();
    assert_eq!(setting(&b, claude::ID).await, launch);
    assert_eq!(host_mode(&k)().unwrap(), CacheMode::OneHour);

    let access = |allowed| json!({ "id": NAMED, "allowed": allowed });
    b.call("providers.allow_work", access(false)).await.unwrap();
    assert!(setting(&b, NAMED).await.get("mode").is_none());
    assert_eq!(set(&b, NAMED, &default_b, "one_hour").await.unwrap_err().code, Code::Missing);
    b.call("providers.allow_work", access(true)).await.unwrap();
    assert_eq!(set(&b, NAMED, &default_b, "one_hour").await.unwrap_err().code, Code::Conflict);

    k.shutdown().await;
    let restarted = open();
    restarted.start().await.unwrap();
    let a = restarted.ctx(Actor::Owner, Some(first));
    let b = restarted.ctx(Actor::Owner, Some(second));
    assert_eq!(setting(&a, NAMED).await["mode"], "no_request");
    assert_eq!(setting(&b, NAMED).await["mode"], "default");
    assert_eq!(setting(&a, claude::ID).await["mode"], "one_hour");
    assert_eq!(host_mode(&restarted)().unwrap(), CacheMode::OneHour);
    let before = setting(&a, NAMED).await;
    a.call("providers.disconnect", json!({ "id": NAMED })).await.unwrap();
    restarted
        .db()
        .write(|tx| {
            store::allow(tx, NAMED, first, true)?;
            store::connect(tx, NAMED)?;
            Ok(())
        })
        .unwrap();
    assert_eq!(setting(&a, NAMED).await["mode"], "default");
    assert_eq!(set(&a, NAMED, &before, "one_hour").await.unwrap_err().code, Code::Conflict);
    restarted.shutdown().await;
}

type Requests = Arc<Mutex<Vec<Value>>>;
const REPLY: &str = concat!(
    "data: {\"type\":\"message_start\",\"message\":{\"model\":\"claude-opus-5-5\",\"usage\":{\"cache_creation_input_tokens\":100}}}\n\n",
    "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
    "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"ready\"}}\n\n",
    "data: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
    "data: {\"type\":\"message_stop\"}\n\n",
);

#[tokio::test]
async fn hub_sends_native_cache_controls_for_the_selected_workspace_without_reopening_the_client() {
    let k = testkit::kernel(vec![Box::new(Providers::known(&[ANTHROPIC]))]).await;
    testkit::eventually("the first provider check", || {
        k.db().read(|c| Ok(store::get(c, ANTHROPIC)?.glanced_at.is_some())).unwrap()
    })
    .await;
    let a = testkit::owner(&k);
    let created = a.call("workspaces.create", json!({"name":"Studio","kind":"business"})).await.unwrap();
    let b = k.ctx(Actor::Owner, created["id"].as_str());
    let requests = Requests::default();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let app = Router::new()
        .route(
            "/v1/messages",
            post(|State(seen): State<Requests>, Json(body): Json<Value>| async move {
                seen.lock().unwrap().push(body);
                ([(header::CONTENT_TYPE, "text/event-stream")], REPLY)
            }),
        )
        .with_state(requests.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    k.db().write(|tx| connect(tx, ANTHROPIC)).unwrap();
    let hub = k.ext::<ProviderHub>().unwrap();
    let runtime = Api::new(
        ANTHROPIC,
        "Anthropic fixture",
        Kind::Anthropic,
        &address,
        Arc::new(|| Ok(Some(Secret::new("fixture-only")))),
    )
    .unwrap()
    .as_official()
    .with_manual_model(Some(MODEL.into()))
    .with_prompt_cache(Some(workspace_mode(&k, ANTHROPIC, "")));
    hub.add_backend(ANTHROPIC, "Anthropic fixture", "", Arc::new(runtime));
    let want =
        Choice { provider_id: Some(ANTHROPIC.into()), model: Some(MODEL.into()), ..Default::default() };
    let from_a = hub.resolve(&k, a.workspace().unwrap(), &want).unwrap();
    let from_b = hub.resolve(&k, b.workspace().unwrap(), &want).unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let run = |r: Resolved| {
        let (mut req, _steer) = request("Check the cache request", cwd.path(), Arc::new(Tools::default()));
        req.model = Some(MODEL.into());
        async move { r.runtime.turn(req, tokio::sync::mpsc::channel(32).0).await.unwrap().usage.cost_micros }
    };

    let default_price = run(from_a.clone()).await.unwrap();
    assert_eq!(default_price, 500);
    let current = setting(&a, ANTHROPIC).await;
    let off = set(&a, ANTHROPIC, &current, "no_request").await.unwrap();
    assert_eq!(requests.lock().unwrap().len(), 1, "saving never sends a request");
    run(from_a.clone()).await;
    assert_eq!(run(from_b).await, Some(default_price));
    set(&a, ANTHROPIC, &off, "one_hour").await.unwrap();
    assert_eq!(run(from_a.clone()).await, Some(800));
    {
        let requests = requests.lock().unwrap();
        assert_eq!(requests.len(), 4);
        for (index, expected) in [
            (0, json!({"type":"ephemeral"})),
            (2, json!({"type":"ephemeral"})),
            (3, json!({"type":"ephemeral","ttl":"1h"})),
        ] {
            assert_eq!(requests[index]["cache_control"], expected);
            assert_eq!(requests[index]["system"][0]["cache_control"], expected);
        }
        assert!(requests[1].get("cache_control").is_none());
        assert!(requests[1]["system"][0].get("cache_control").is_none());
    }
    k.db()
        .write(|tx| {
            let mut reach = store::get(tx, ANTHROPIC)?.reach;
            reach.replace_client(true);
            store::set_reach(tx, ANTHROPIC, &reach)?;
            reset_account(tx, ANTHROPIC, None)
        })
        .unwrap();
    let (req, _steer) =
        request("A retired connection must not send this", cwd.path(), Arc::new(Tools::default()));
    let retired = from_a.runtime.turn(req, tokio::sync::mpsc::channel(32).0).await;
    assert_eq!(retired.err().unwrap().code, Code::Missing);
    assert_eq!(requests.lock().unwrap().len(), 4);
    k.shutdown().await;
}

#[cfg(unix)]
#[tokio::test]
async fn claude_starts_with_the_current_choice_and_retires_it_on_account_changes() {
    use crate::{claude::Claude, process::Launch, runtime::Runtime};
    use std::os::unix::fs::PermissionsExt;

    // Register the operations without starting discovery. The only executable is the fixture.
    let k = testkit::open(
        testkit::temp_home(),
        Clock::manual(testkit::START),
        vec![Box::new(Providers::known(&[claude::ID]))],
    );
    let owner = testkit::owner(&k);
    let id = claude::ID;
    k.db()
        .write(|tx| {
            store::ensure(tx, id, claude::NAME, store::ProviderKind::Program, &Reach::default())?;
            store::connect(tx, id)?;
            Ok(())
        })
        .unwrap();
    let login = |name: &str| {
        let mut health = Health::new(Found::Unproven);
        health.account = Some(name.into());
        k.db().write(|tx| store::apply(tx, id, &health, Look::Check)).unwrap();
    };
    let current = || {
        k.db()
            .read(|db| Ok(json!(view(db, CacheKind::ClaudeCode, &store::get(db, id)?, None, true)?)))
            .unwrap()
    };
    login("first@example.invalid, Claude max");
    let dir = tempfile::tempdir().unwrap();
    let child = dir.path().join("fixture");
    std::fs::write(
        &child,
        r#"#!/bin/sh
if [ "$1" = --version ]; then echo 2.1.340; exit 0; fi
read -r line || exit 1
echo "${ENABLE_PROMPT_CACHING_1H-unset}" >> choices
echo '{"type":"result","subtype":"success","is_error":false,"result":"ok"}'
"#,
    )
    .unwrap();
    std::fs::set_permissions(&child, std::fs::Permissions::from_mode(0o700)).unwrap();
    let runtime = Claude::at(Some(Launch::new(child, &[])), dir.path().join("home"))
        .with_prompt_cache(Some(host_mode(&k)));
    let turn = async || {
        let (req, _keep) = request("Hello", dir.path(), Tools::none());
        runtime.turn(req, tokio::sync::mpsc::channel(10).0).await.unwrap();
    };
    let original = current();
    turn().await;
    let opted_in = set(&owner, id, &original, "one_hour").await.unwrap();
    login("first@example.invalid, Claude pro");
    assert_eq!(current(), opted_in);
    assert_eq!(set(&owner, id, &original, "default").await.unwrap_err().code, Code::Conflict);
    turn().await;
    login("second@example.invalid, Claude max");
    assert_eq!(current()["mode"], "default");
    turn().await;
    login("first@example.invalid, Claude max");
    assert_eq!(set(&owner, id, &opted_in, "one_hour").await.unwrap_err().code, Code::Conflict);
    let saved = set(&owner, id, &current(), "one_hour").await.unwrap();
    k.db().write(|tx| store::disconnect(tx, id)).unwrap();
    assert_eq!(host_mode(&k)().unwrap(), CacheMode::Default);
    assert_eq!(set(&owner, id, &saved, "one_hour").await.unwrap_err().code, Code::Conflict);
    assert_eq!(std::fs::read_to_string(dir.path().join("choices")).unwrap(), "unset\n1\nunset\n");
}
