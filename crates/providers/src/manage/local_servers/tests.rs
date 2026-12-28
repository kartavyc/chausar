use super::*;
use crate::manage::Providers;
use axum::{Router, http::HeaderMap, response::IntoResponse, routing::get};
use chausar_kernel::{
    Actor,
    testkit::{agent, kernel, owner},
};

#[tokio::test]
async fn discovery_uses_only_the_chosen_catalogue_and_rejects_redirects() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let app = Router::new()
        .route(
            "/ollama/models",
            get(|headers: HeaderMap| async move {
                assert!(!headers.contains_key("authorization"));
                axum::Json(serde_json::json!({"data":[{"id":"same"},{"id":"ollama-only"}]}))
            }),
        )
        .route(
            "/studio/models",
            get(|| async { axum::Json(serde_json::json!({"data":[{"id":"same"},{"id":"studio-only"}]})) }),
        )
        .route(
            "/redirect/models",
            get(|| async {
                (StatusCode::TEMPORARY_REDIRECT, [("location", "/studio/models")]).into_response()
            }),
        )
        .route("/private/models", get(|| async { StatusCode::UNAUTHORIZED }))
        .route("/malformed/models", get(|| async { "private fixture response" }))
        .route("/large/models", get(|| async { "x".repeat(1024 * 1024 + 1) }));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let check = |path| {
        let url = &url;
        async move {
            let base_url = format!("{url}/{path}");
            probe(Target { name: "Fixture", base_url: &base_url }).await
        }
    };
    let (ollama, studio, redirected, private, malformed, large) = tokio::join!(
        check("ollama"),
        check("studio"),
        check("redirect"),
        check("private"),
        check("malformed"),
        check("large")
    );
    assert_eq!(ollama.status, Status::Available);
    assert_eq!(studio.status, Status::Available);
    let ids = |server: LocalServer| server.models.into_iter().map(|m| m.id).collect::<Vec<_>>();
    assert_eq!(ids(ollama), ["same", "ollama-only"]);
    assert_eq!(ids(studio), ["same", "studio-only"]);
    assert_eq!(redirected.status, Status::Unavailable);
    assert_eq!(private.status, Status::KeyRequired);
    assert_eq!(malformed.status, Status::InvalidList);
    assert_eq!(large.status, Status::InvalidList);
    server.abort();
}

#[tokio::test]
async fn registry_rejects_every_non_host_caller_and_caller_supplied_target() {
    let k = kernel(vec![Box::new(Providers::known(&[]))]).await;
    let local = owner(&k);
    assert!(require_owner(&local).is_ok());
    let op = "providers.find_local_servers";
    for ctx in [
        local.clone().with_paired(true),
        local.clone().with_remote_origin(true),
        local.clone().with_actor(Actor::System { name: "fixture".into() }),
        agent(&k, "fixture"),
    ] {
        assert_eq!(ctx.call(op, serde_json::json!({})).await.unwrap_err().code, Code::Denied);
    }
    assert!(serde_json::from_value::<Scan>(serde_json::json!({"url":"https://example.invalid"})).is_err());
    k.shutdown().await;
}
