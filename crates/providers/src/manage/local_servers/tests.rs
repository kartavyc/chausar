use super::*;
use crate::manage::Providers;
use axum::{Router, extract::Request, response::IntoResponse};
use chausar_kernel::{
    Actor,
    testkit::{agent, kernel, owner},
};
use std::sync::{Arc, Mutex};
use tokio::task::JoinHandle;

struct Fixture {
    target: Target,
    requests: Arc<Mutex<Vec<(reqwest::Method, String, bool)>>>,
    server: JoinHandle<()>,
}

impl Fixture {
    async fn start(target: Target, response: impl IntoResponse) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let response = Arc::new(Mutex::new(Some(response.into_response())));
        let app = Router::new().fallback({
            let requests = requests.clone();
            move |req: Request| {
                let (requests, response) = (requests.clone(), response.clone());
                async move {
                    requests.lock().unwrap().push((
                        req.method().clone(),
                        req.uri().to_string(),
                        req.headers().contains_key("authorization"),
                    ));
                    response.lock().unwrap().take().unwrap_or_else(|| StatusCode::NOT_FOUND.into_response())
                }
            }
        });
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self { target: Target { port, ..target }, requests, server }
    }

    fn assert_only_catalogue_request(&self) {
        assert_eq!(*self.requests.lock().unwrap(), [(reqwest::Method::GET, "/v1/models".into(), false)]);
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
    }
}

#[tokio::test]
async fn discovery_uses_only_the_chosen_catalogue_and_rejects_redirects() {
    use serde_json::json;

    let (ollama, studio) = tokio::join!(
        Fixture::start(OLLAMA, axum::Json(json!({"data":[{"id":"same"},{"id":"ollama-only"}]}))),
        Fixture::start(LM_STUDIO, axum::Json(json!({"data":[{"id":"same"},{"id":"studio-only"}]})))
    );
    let k = kernel(vec![Box::new(Providers::known(&[]))]).await;
    let results = scan_targets(&owner(&k), ollama.target, studio.target).await.unwrap();
    for ((server, fixture), unique_model) in
        results.into_iter().zip([&ollama, &studio]).zip(["ollama-only", "studio-only"])
    {
        assert_eq!(server.status, Status::Available);
        assert_eq!(server.name, fixture.target.name);
        assert_eq!(server.base_url, format!("http://127.0.0.1:{}/v1", fixture.target.port));
        assert_eq!(server.models.into_iter().map(|m| m.id).collect::<Vec<_>>(), ["same", unique_model]);
    }
    let (redirect, private, malformed, large) = tokio::join!(
        Fixture::start(
            OLLAMA,
            (
                StatusCode::TEMPORARY_REDIRECT,
                [("location", format!("http://127.0.0.1:{}/v1/models", studio.target.port))]
            )
        ),
        Fixture::start(OLLAMA, (StatusCode::UNAUTHORIZED, "fixture response")),
        Fixture::start(LM_STUDIO, axum::Json(json!({"error":"fixture response","data":[{"id":"hidden"}]}))),
        Fixture::start(LM_STUDIO, "x".repeat(1024 * 1024 + 1))
    );
    for (fixture, status) in [
        (&redirect, Status::Unavailable),
        (&private, Status::KeyRequired),
        (&malformed, Status::InvalidList),
        (&large, Status::InvalidList),
    ] {
        let result = probe(fixture.target).await;
        assert_eq!(result.status, status);
        assert!(result.models.is_empty());
        assert!(!serde_json::to_string(&result).unwrap().contains("fixture response"));
        fixture.assert_only_catalogue_request();
    }
    ollama.assert_only_catalogue_request();
    studio.assert_only_catalogue_request();
    k.shutdown().await;
}

#[tokio::test]
async fn registry_rejects_every_non_host_caller_and_caller_supplied_target() {
    assert_eq!((OLLAMA.port, LM_STUDIO.port), (11434, 1234));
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
