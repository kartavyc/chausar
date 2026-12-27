//! The installed Codex with an empty home and a scripted model on this computer: no account is used
//! and nothing is sent out.

use axum::extract::State;
use axum::response::IntoResponse;
use axum::{Json, Router, routing::get, routing::post};
use chausar_providers::codex::Codex;
use chausar_providers::process::Launch;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// Plays the model: gives the next scripted answer and keeps every request.
#[derive(Clone, Default)]
pub struct Model {
    pub next: Arc<Mutex<VecDeque<Value>>>,
    pub seen: Arc<Mutex<Vec<Value>>>,
}
async fn answer(State(m): State<Model>, Json(body): Json<Value>) -> impl IntoResponse {
    m.seen.lock().unwrap().push(body);
    let item = m.next.lock().unwrap().pop_front().unwrap_or_else(|| {
        json!({ "type": "message", "role": "assistant", "id": "m", "content": [{ "type": "output_text", "text": "Done." }] })
    });
    let events = [
        json!({ "type": "response.created", "response": { "id": "r" } }),
        json!({ "type": "response.output_item.done", "output_index": 0, "item": item }),
        json!({ "type": "response.completed", "response": { "id": "r", "usage": { "input_tokens": 1, "output_tokens": 1, "total_tokens": 2 } } }),
    ];
    let body: String =
        events.iter().map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap())).collect();
    ([("content-type", "text/event-stream")], body)
}
pub async fn model() -> (String, Model) {
    let m = Model::default();
    let app = Router::new()
        .route("/v1/responses", post(answer))
        .route("/v1/models", get(|| async { Json(json!({ "models": [], "data": [] })) }))
        .with_state(m.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, m)
}

/// Codex as the only thing in `home`, asking the model at `url`.
pub fn alone(home: &Path, url: &str) -> Codex {
    let config = format!(
        "model_provider = \"local\"\n[model_providers.local]\nname = \"local\"\nbase_url = \"{url}\"\nwire_api = \"responses\"\n"
    );
    std::fs::write(home.join("config.toml"), config).unwrap();
    let mut l = Launch::new("codex", &["app-server"]); // found on the PATH
    for k in ["CODEX_HOME", "HOME"] {
        l.env.push((k.into(), home.display().to_string()));
    }
    Codex::new(Some(l))
}
