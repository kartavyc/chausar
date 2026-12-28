//! Keys for the content studio's generators: checked with a free call against local stand-ins,
//! ready only when accepted, and a key saved in Settings is used only when the owner chooses it.

mod common;

use axum::http::{HeaderMap, StatusCode};
use axum::routing::get;
use chausar_connect::{Conn, Connect, Connector, Identity, adapters::studio, manifest::Manifest};
use chausar_kernel::{Autonomy, Code, Kernel, Module, Result as EngineResult, Secret, Setup, testkit};
use common::*;
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

const GOOD: &str = "good-key";
const REPLACEMENT: &str = "fixture-replacement";

fn has(h: &HeaderMap, name: &str, want: &str) -> bool {
    h.get(name).and_then(|v| v.to_str().ok()) == Some(want)
}
fn deny() -> (StatusCode, axum::Json<Value>) {
    (StatusCode::UNAUTHORIZED, axum::Json(json!({ "error": { "message": "Incorrect API key provided" } })))
}

fn router() -> axum::Router {
    axum::Router::new()
        .route("/openai/v1/models", get(|h: HeaderMap| async move {
            if has(&h, "authorization", &format!("Bearer {GOOD}")) { (StatusCode::OK, axum::Json(json!({ "object": "list", "data": [] }))) } else { deny() }
        }))
        .route("/gemini/v1beta/models", get(|h: HeaderMap| async move {
            if has(&h, "x-goog-api-key", GOOD) { (StatusCode::OK, axum::Json(json!({ "models": [] }))) } else { (StatusCode::BAD_REQUEST, axum::Json(json!({ "error": { "code": 400, "message": "API key not valid. Please pass a valid API key.", "status": "INVALID_ARGUMENT" } }))) }
        }))
        .route("/replicate/v1/account", get(|h: HeaderMap| async move {
            if has(&h, "authorization", &format!("Bearer {GOOD}")) { (StatusCode::OK, axum::Json(json!({ "type": "user", "username": "asha-studio", "name": "Asha Studio" }))) } else { deny() }
        }))
        .route("/eleven/v1/user", get(|h: HeaderMap| async move {
            if has(&h, "xi-api-key", GOOD) { (StatusCode::OK, axum::Json(json!({ "user_id": "u1", "first_name": "Asha" }))) } else { deny() }
        }))
        .route("/fal/fal-ai/flux/requests/{id}/status", get(|h: HeaderMap| async move {
            if has(&h, "authorization", &format!("Key {GOOD}")) { (StatusCode::NOT_FOUND, axum::Json(json!({ "detail": "Request not found" }))) } else { deny() }
        }))
        .route("/higgs/requests/{id}/status", get(|h: HeaderMap| async move {
            if has(&h, "authorization", "Key id1:secret1") { (StatusCode::NOT_FOUND, axum::Json(json!({ "detail": "Not found" }))) } else if has(&h, "authorization", "Key broken:broken") { (StatusCode::INTERNAL_SERVER_ERROR, axum::Json(json!({}))) } else { deny() }
        }))
}

async fn try_key(
    ctx: &chausar_kernel::Ctx,
    connector: &str,
    base: &str,
    key: &str,
) -> Result<Value, chausar_kernel::Error> {
    let step = ctx
        .call("connections.start", json!({ "connector": connector, "config": { "base_url": base } }))
        .await?;
    assert_eq!(step["step"], "form", "{step}");
    ctx.call(
        "connections.finish",
        json!({ "connection_id": step["connection_id"], "values": { "token": key } }),
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn keys_are_ready_only_when_a_free_check_accepts_them() {
    let url = serve(router()).await;
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let cases = [
        ("openai", "/openai", GOOD),
        ("gemini", "/gemini", GOOD),
        ("replicate", "/replicate", GOOD),
        ("elevenlabs", "/eleven", GOOD),
        ("fal", "/fal", GOOD),
        ("higgsfield", "/higgs", "id1:secret1"),
    ];
    for (id, path, key) in cases {
        let base = format!("{url}{path}");
        let e = try_key(&ctx, id, &base, "wrong").await.unwrap_err();
        assert_eq!(e.code, chausar_kernel::Code::AuthRequired, "{id}: {e:?}");
        let done = try_key(&ctx, id, &base, key).await.unwrap();
        assert_eq!(done["connection"]["state"], "ready", "{id}: {done}");
        let cid = done["connection_id"].as_str().unwrap();
        // The studio reads the key here, and nowhere else.
        assert_eq!(k.vault().get(&format!("connection:{cid}:token")).unwrap().unwrap().expose(), key, "{id}");
        assert!(!done.to_string().contains(key), "the key never comes back: {id}");
    }
    let card = ctx.call("connectors.list", json!({ "need": "make a voice over" })).await.unwrap();
    assert_eq!(card["recommendations"][0]["connector"], "elevenlabs", "{card}");
    let fal = card["connectors"].as_array().unwrap().iter().find(|c| c["id"] == "fal").unwrap();
    assert_eq!(fal["verification"], "unverified");
    assert!(fal["cost"].as_str().unwrap().starts_with("Costs money"), "{fal}");

    // An answer that is neither "refused" nor "no such request" proves nothing: not ready.
    let e = try_key(&ctx, "higgsfield", &format!("{url}/higgs"), "broken:broken").await.unwrap_err();
    assert_eq!(e.code, chausar_kernel::Code::Unavailable, "{e:?}");
    k.shutdown().await;
}

// Checks below have no transport. Change a key or a grant at the exact point
// where validation has started but a replacement must not yet have been stored.
struct Check {
    manifest: Manifest,
    calls: AtomicUsize,
    during: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

#[async_trait::async_trait]
impl Connector for Check {
    fn manifest(&self) -> &Manifest {
        &self.manifest
    }
    async fn check_studio_key(&self, key: &Secret) -> Result<(), Code> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if let Some(f) = self.during.lock().unwrap().take() {
            f();
        }
        if matches!(key.expose(), GOOD | REPLACEMENT) { Ok(()) } else { Err(Code::AuthRequired) }
    }
    async fn identify(&self, _: &Conn) -> EngineResult<Identity> {
        panic!("must not save before checking")
    }
    async fn call(&self, _: &Conn, _: &str, _: Value) -> EngineResult<Value> {
        panic!("must not run a tool")
    }
}

struct Level(Autonomy);

#[async_trait::async_trait]
impl Module for Level {
    fn name(&self) -> &'static str {
        "test_level"
    }
    fn register(&self, s: &mut Setup) {
        let level = self.0;
        s.autonomy(move |_, _, _| Ok(level));
    }
    fn migrations(&self) -> Vec<chausar_kernel::Migration> {
        // Use the registry schema without starting any provider or background discovery.
        chausar_providers::manage::Providers::only(vec![]).migrations()
    }
}

async fn fixture(level: Autonomy) -> (Kernel, Arc<Check>) {
    let mut adapters = chausar_connect::adapters::all();
    let mock = Arc::new(Check {
        manifest: studio::all().into_iter().find(|s| s.manifest().id == "openai").unwrap().manifest().clone(),
        calls: AtomicUsize::new(0),
        during: Mutex::new(None),
    });
    adapters.retain(|a| a.manifest().id != "openai");
    adapters.push(mock.clone());
    let k = testkit::kernel(vec![Box::new(Connect::with(adapters)), Box::new(Level(level))]).await;
    let ws = testkit::first_workspace(&k);
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO providers(id,name,kind,state,setup,connected_at,created_at,updated_at)
            VALUES('openai','Fixture','api','ready',json_object('scoped',1),1,1,1)",
                [],
            )?;
            tx.execute("INSERT INTO provider_allowed VALUES('openai',?,1)", [&ws])?;
            k.vault().put(tx, "provider:openai:key", &Secret::new(GOOD))
        })
        .unwrap();
    (k, mock)
}

fn confirm(step: &Value) -> Value {
    json!({"connection_id":step["connection_id"],"use_settings_key":true,"settings_choice":step["settings_choice"]})
}

#[tokio::test]
async fn a_key_saved_in_settings_is_offered_not_taken() {
    let (k, mock) = fixture(Autonomy::Prepare).await;
    let ctx = testkit::owner(&k);
    let step = ctx.call("connections.start", json!({"connector":"openai"})).await.unwrap();
    assert_eq!(step["step"], "form");
    assert!(step["reuse"].as_str().unwrap().contains("saved in Settings"));
    assert!(step["settings_choice"].is_string());
    assert!(!step.to_string().contains(GOOD));
    let id = step["connection_id"].as_str().unwrap();
    let slot = format!("connection:{id}:token");
    let c = ctx.call("connections.get", json!({ "id": id })).await.unwrap();
    assert_eq!(c["state"], "signing_in");
    let other = ctx.call("connections.start", json!({ "connector": "replicate" })).await.unwrap();
    assert!(other.get("reuse").is_none());
    let custom = ctx
        .call(
            "connections.start",
            json!({"connector":"openai","config":{"base_url":"https://example.invalid"}}),
        )
        .await
        .unwrap();
    assert!(custom.get("reuse").is_none());
    let mut wrong = confirm(&step);
    wrong["connection_id"] = custom["connection_id"].clone();
    for invalid in [
        wrong,
        json!({"connection_id":id,"use_settings_key":true}),
        json!({"connection_id":id,"settings_choice":step["settings_choice"]}),
        json!({"connection_id":id,"use_settings_key":true,"settings_choice":step["settings_choice"],"values":{"token":"fixture"}}),
    ] {
        assert!(ctx.call("connections.finish", invalid).await.is_err());
    }
    assert!(k.vault().get(&slot).unwrap().is_none());
    assert_eq!(mock.calls.load(Ordering::SeqCst), 0);
    let done = ctx.call("connections.finish", confirm(&step)).await.unwrap();
    assert_eq!(done["connection"]["state"], "ready");
    assert!(!done.to_string().contains(GOOD));
    assert!(ctx.call("connections.finish", confirm(&step)).await.is_err());
    assert_eq!(mock.calls.load(Ordering::SeqCst), 1);
    assert!(k.vault().get(&slot).unwrap().unwrap().expose() == GOOD);

    let repair = ctx.call("connections.repair", json!({"id":id})).await.unwrap();
    k.db().write(|tx| k.vault().put(tx, "provider:openai:key", &Secret::new("rotated"))).unwrap();
    let err = ctx.call("connections.finish", confirm(&repair)).await.unwrap_err();
    assert_eq!(err.code, Code::Conflict);
    assert_eq!(mock.calls.load(Ordering::SeqCst), 1);
    let fresh = ctx.call("connections.repair", json!({"id":id})).await.unwrap();
    assert_ne!(repair["settings_choice"], fresh["settings_choice"]);
    let refused = ctx.call("connections.finish", confirm(&fresh)).await.unwrap_err();
    assert_eq!(refused.code, Code::AuthRequired);
    assert!(!format!("{refused:?}").contains("rotated"));
    assert!(k.vault().get(&slot).unwrap().unwrap().expose() == GOOD);
    k.db().write(|tx| k.vault().put(tx, "provider:openai:key", &Secret::new(REPLACEMENT))).unwrap();
    let reviewed = ctx.call("connections.repair", json!({"id":id})).await.unwrap();
    assert!(k.vault().get(&slot).unwrap().unwrap().expose() == GOOD);
    let replaced = ctx.call("connections.finish", confirm(&reviewed)).await.unwrap();
    assert!(k.vault().get(&slot).unwrap().unwrap().expose() == REPLACEMENT);
    let visible = json!([reviewed, replaced, k.db().events_after(0, 500).unwrap()]).to_string();
    assert!(!visible.contains(GOOD) && !visible.contains(REPLACEMENT));
    ctx.call("connections.remove", json!({"id":id})).await.unwrap();
    assert!(k.vault().get(&slot).unwrap().is_none());
    assert!(k.vault().get("provider:openai:key").unwrap().is_some());
    k.shutdown().await;
}

#[tokio::test]
async fn selection_requires_the_local_owner_and_current_workspace_grant() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let (k, mock) = fixture(level).await;
        let ctx = testkit::owner(&k);
        let step = ctx.call("connections.start", json!({"connector":"openai"})).await.unwrap();
        assert!(step["settings_choice"].is_string());
        for actor in [
            testkit::agent(&k, "test"),
            ctx.clone().with_actor(chausar_kernel::Actor::Workflow {
                workflow_id: "fixture".into(),
                run_id: "fixture".into(),
                step: None,
                reach: None,
            }),
            ctx.clone().with_paired(true),
            ctx.clone().with_remote_origin(true),
            ctx.clone().with_local_script(),
        ] {
            assert!(actor.call("connections.finish", confirm(&step)).await.is_err());
        }
        let other = ctx.call("workspaces.create", json!({"name":"Another","kind":"business"})).await.unwrap();
        let elsewhere = k.ctx(chausar_kernel::Actor::Owner, Some(other["id"].as_str().unwrap()));
        let no_grant = elsewhere.call("connections.start", json!({"connector":"openai"})).await.unwrap();
        assert!(no_grant.get("settings_choice").is_none());
        assert!(elsewhere.call("connections.finish", confirm(&step)).await.is_err());
        k.db()
            .write(|tx| {
                tx.execute("DELETE FROM provider_allowed", [])?;
                Ok(())
            })
            .unwrap();
        assert!(ctx.call("connections.finish", confirm(&step)).await.is_err());
        assert_eq!(mock.calls.load(Ordering::SeqCst), 0);
        k.shutdown().await;
    }
}

#[tokio::test]
async fn rotation_or_revocation_during_validation_never_commits_the_copy() {
    for revoke in [false, true] {
        let (k, mock) = fixture(Autonomy::Prepare).await;
        let ctx = testkit::owner(&k);
        let step = ctx.call("connections.start", json!({"connector":"openai"})).await.unwrap();
        let id = step["connection_id"].as_str().unwrap();
        let slot = format!("connection:{id}:token");
        let engine = k.clone();
        *mock.during.lock().unwrap() = Some(Box::new(move || {
            engine
                .db()
                .write(|tx| {
                    if revoke {
                        tx.execute("DELETE FROM provider_allowed", [])?;
                    } else {
                        engine.vault().put(tx, "provider:openai:key", &Secret::new("rotated"))?;
                    }
                    Ok(())
                })
                .unwrap();
        }));
        let err = ctx.call("connections.finish", confirm(&step)).await.unwrap_err();
        assert_eq!(err.code, Code::Conflict);
        assert_eq!(mock.calls.load(Ordering::SeqCst), 1);
        assert!(k.vault().get(&slot).unwrap().is_none());
        assert_eq!(ctx.call("connections.get", json!({"id":id})).await.unwrap()["state"], "signing_in");
        k.shutdown().await;
    }
}

#[tokio::test]
async fn secure_mac_entry_uses_the_studio_token_slot_and_rejects_overrides() {
    let (k, mock) = fixture(Autonomy::Prepare).await;
    let ctx = testkit::owner(&k);
    let ws = ctx.workspace().unwrap();
    let name: String = ctx
        .read(|db| Ok(db.query_row("SELECT name FROM workspaces WHERE id=?", [ws], |r| r.get(0))?))
        .unwrap();
    let step = ctx.call("connections.start", json!({"connector":"openai"})).await.unwrap();
    let id = step["connection_id"].as_str().unwrap();
    let item = ctx.call("connections.get", json!({"id":id})).await.unwrap();
    let input = json!({"connection_id":id,"connector":"openai","workspace_name":name,"origin":"https://api.openai.com","revision":item["updated_at"],"key":GOOD});
    let done = ctx.call("connections.native_key", input).await.unwrap();
    assert_eq!(done, json!({"ok":true}));
    assert!(k.vault().get(&format!("connection:{id}:token")).unwrap().unwrap().expose() == GOOD);
    let next = ctx.call("connections.start", json!({"connector":"openai"})).await.unwrap();
    hub(&k).set_base("openai", "https://example.invalid");
    assert!(ctx.call("connections.finish", confirm(&next)).await.is_err());
    assert_eq!(mock.calls.load(Ordering::SeqCst), 1);
    k.shutdown().await;
}
