//! Keys for the content studio's generators: checked with a free call against local stand-ins,
//! ready only when accepted, and a key saved in Settings is used only when the owner chooses it.

mod common;

use axum::http::{HeaderMap, StatusCode};
use axum::routing::get;
use chausar_kernel::{Secret, testkit};
use common::*;
use serde_json::{Value, json};

const GOOD: &str = "good-key";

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

#[tokio::test(flavor = "multi_thread")]
async fn a_key_saved_in_settings_is_offered_not_taken() {
    let url = serve(router()).await;
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    k.db().write(|tx| k.vault().put(tx, "provider:openai:key", &Secret::new(GOOD))).unwrap();
    // A configurable address, even a reachable provider stand-in, cannot receive a Settings key.
    let custom = ctx
        .call(
            "connections.start",
            json!({"connector":"openai","config":{"base_url":format!("{url}/openai")}}),
        )
        .await
        .unwrap();
    assert!(custom.get("reuse").is_none());
    assert!(
        ctx.call(
            "connections.finish",
            json!({"connection_id":custom["connection_id"],"use_settings_key":true})
        )
        .await
        .is_err()
    );
    // Install the fixture in the test transport instead of changing the connection.
    k.ext::<chausar_connect::Hub>().unwrap().set_base("openai", &format!("{url}/openai"));
    let step = ctx.call("connections.start", json!({"connector":"openai"})).await.unwrap();
    assert_eq!(step["step"], "form", "nothing happens without the owner choosing: {step}");
    assert!(step["reuse"].as_str().unwrap().contains("saved in Settings"), "{step}");
    let id = step["connection_id"].clone();
    let c = ctx.call("connections.get", json!({ "id": id })).await.unwrap();
    assert_eq!(c["state"], "signing_in");

    // Replicate has no Settings key to offer.
    let other = ctx.call("connections.start", json!({ "connector": "replicate" })).await.unwrap();
    assert!(other.get("reuse").is_none(), "{other}");

    let done = ctx
        .call("connections.finish", json!({ "connection_id": id, "use_settings_key": true }))
        .await
        .unwrap();
    assert_eq!(done["connection"]["state"], "ready", "{done}");
    let cid = done["connection_id"].as_str().unwrap();
    assert_eq!(k.vault().get(&format!("connection:{cid}:token")).unwrap().unwrap().expose(), GOOD);
    k.shutdown().await;
}
