//! A stand-in for Meta's Graph API that keeps what was posted, and can refuse, be slow, or take a
//! post and never answer. Nothing here reaches a real network.
#![allow(dead_code)]

use axum::extract::{Multipart, Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use chausar_kernel::{Autonomy, Ctx, Kernel, Module, Setup, testkit};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub const TOKEN: &str = "test-page-token";

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Mode {
    /// Posts and answers.
    #[default]
    Normal,
    /// Refuses before anything is posted.
    Refuse,
    /// Takes the post, then never answers.
    DropAnswer,
    /// Takes the post and answers late (after the caller's time limit).
    Slow,
}

#[derive(Default)]
pub struct Meta {
    pub mode: Mutex<Mode>,
    /// What is up on the account.
    pub posts: Mutex<Vec<Value>>,
    /// Every request that arrived, as `METHOD path`.
    pub log: Mutex<Vec<String>>,
}
impl Meta {
    pub fn up(&self) -> Vec<Value> {
        self.posts.lock().unwrap().clone()
    }
    pub fn set(&self, m: Mode) {
        *self.mode.lock().unwrap() = m;
    }
}

fn denied() -> Response {
    (
        StatusCode::BAD_REQUEST,
        axum::Json(
            json!({ "error": { "message": "Invalid parameter", "type": "OAuthException", "code": 100 } }),
        ),
    )
        .into_response()
}

async fn who(
    State(m): State<Arc<Meta>>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    m.log.lock().unwrap().push(format!("GET /{id}"));
    if q.get("access_token").map(String::as_str) != Some(TOKEN) {
        return (
            StatusCode::UNAUTHORIZED,
            axum::Json(json!({ "error": { "message": "Invalid OAuth access token", "code": 190 } })),
        )
            .into_response();
    }
    axum::Json(json!({ "id": id, "name": "Mehta Homes", "username": "mehta.homes", "permalink": format!("https://www.example.test/p/{id}") })).into_response()
}

async fn list(State(m): State<Arc<Meta>>, Path((id, edge)): Path<(String, String)>) -> Response {
    m.log.lock().unwrap().push(format!("GET /{id}/{edge}"));
    let posts = m.up();
    let data: Vec<Value> = posts
        .iter()
        .map(|p| json!({ "id": p["id"], "message": p["text"], "caption": p["text"], "permalink_url": format!("https://www.example.test/{}", p["id"].as_str().unwrap()), "permalink": format!("https://www.example.test/{}", p["id"].as_str().unwrap()) }))
        .collect();
    axum::Json(json!({ "data": data })).into_response()
}

async fn finish(m: &Meta, post: Value, answer: Value) -> Response {
    let mode = *m.mode.lock().unwrap();
    match mode {
        Mode::Refuse => return denied(),
        Mode::DropAnswer => {
            m.posts.lock().unwrap().push(post);
            tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
        }
        Mode::Slow => {
            m.posts.lock().unwrap().push(post);
            tokio::time::sleep(std::time::Duration::from_secs(4)).await;
        }
        Mode::Normal => m.posts.lock().unwrap().push(post),
    }
    axum::Json(answer).into_response()
}

async fn photos(State(m): State<Arc<Meta>>, Path(page): Path<String>, mut mp: Multipart) -> Response {
    m.log.lock().unwrap().push(format!("POST /{page}/photos"));
    let mut fields: HashMap<String, String> = HashMap::new();
    let (mut bytes, mut name) = (vec![], String::new());
    while let Ok(Some(f)) = mp.next_field().await {
        let n = f.name().unwrap_or_default().to_string();
        if n == "source" {
            name = f.file_name().unwrap_or_default().to_string();
            bytes = f.bytes().await.unwrap_or_default().to_vec();
        } else {
            fields.insert(n, f.text().await.unwrap_or_default());
        }
    }
    if fields.get("access_token").map(String::as_str) != Some(TOKEN) {
        return (
            StatusCode::UNAUTHORIZED,
            axum::Json(json!({ "error": { "message": "Invalid OAuth access token", "code": 190 } })),
        )
            .into_response();
    }
    let n = m.up().len() + 1;
    let id = format!("ph{n}");
    let post = json!({
        "id": format!("{page}_{id}"), "kind": "photo", "text": fields.get("caption"), "alt": fields.get("alt_text_custom"),
        "file": name, "bytes": bytes.len(), "sha256": hex::encode(Sha256::digest(&bytes)),
    });
    finish(&m, post, json!({ "id": id, "post_id": format!("{page}_{id}") })).await
}

async fn feed(
    State(m): State<Arc<Meta>>,
    Path(page): Path<String>,
    axum::Form(f): axum::Form<HashMap<String, String>>,
) -> Response {
    m.log.lock().unwrap().push(format!("POST /{page}/feed"));
    if f.get("access_token").map(String::as_str) != Some(TOKEN) {
        return (
            StatusCode::UNAUTHORIZED,
            axum::Json(json!({ "error": { "message": "Invalid OAuth access token", "code": 190 } })),
        )
            .into_response();
    }
    let id = format!("{page}_f{}", m.up().len() + 1);
    finish(&m, json!({ "id": id, "kind": "feed", "text": f.get("message") }), json!({ "id": id })).await
}

/// Instagram: a container from a public address, then published.
async fn media(
    State(m): State<Arc<Meta>>,
    Path(ig): Path<String>,
    axum::Form(f): axum::Form<HashMap<String, String>>,
) -> Response {
    m.log
        .lock()
        .unwrap()
        .push(format!("POST /{ig}/media {}", f.get("image_url").cloned().unwrap_or_default()));
    if f.get("access_token").map(String::as_str) != Some(TOKEN)
        || !f.get("image_url").is_some_and(|u| u.starts_with("https://"))
    {
        return denied();
    }
    axum::Json(json!({ "id": format!("c{}", m.log.lock().unwrap().len()) })).into_response()
}
async fn media_publish(
    State(m): State<Arc<Meta>>,
    Path(ig): Path<String>,
    axum::Form(f): axum::Form<HashMap<String, String>>,
) -> Response {
    m.log.lock().unwrap().push(format!("POST /{ig}/media_publish"));
    let id = format!("ig{}", m.up().len() + 1);
    let seen =
        m.log.lock().unwrap().iter().rev().find(|l| l.contains("/media https")).cloned().unwrap_or_default();
    let _ = f;
    finish(&m, json!({ "id": id, "kind": "instagram", "text": null, "from": seen }), json!({ "id": id }))
        .await
}

pub fn app(m: Arc<Meta>) -> axum::Router {
    axum::Router::new()
        .route("/{id}", get(who))
        .route("/{id}/{edge}", get(list))
        .route("/{page}/photos", post(photos))
        .route("/{page}/feed", post(feed))
        .route("/{ig}/media", post(media))
        .route("/{ig}/media_publish", post(media_publish))
        .with_state(m)
}

pub async fn serve(router: axum::Router) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, router).await.ok() });
    format!("http://{addr}")
}

pub struct Level(pub Autonomy);
#[async_trait::async_trait]
impl Module for Level {
    fn name(&self) -> &'static str {
        "test_level"
    }
    fn register(&self, s: &mut Setup) {
        let l = self.0;
        s.autonomy(move |_, _, _| Ok(l));
    }
}

pub const LEVELS: [Autonomy; 4] =
    [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous];

pub struct World {
    pub k: Kernel,
    pub meta: Arc<Meta>,
    pub url: String,
    pub owner: Ctx,
    /// A Facebook Page account.
    pub page: String,
    /// An Instagram account.
    pub ig: String,
}

pub async fn world(level: Autonomy) -> World {
    world_with(level, vec![]).await
}

/// The same, with other modules running beside (Content, for a piece handed over).
pub async fn world_with(level: Autonomy, extra: Vec<Box<dyn Module>>) -> World {
    let meta = Arc::new(Meta::default());
    let url = serve(app(meta.clone())).await;
    let mut modules: Vec<Box<dyn Module>> = vec![
        Box::new(chausar_connect::Connect::default()),
        Box::new(chausar_files::FilesModule::default()),
        Box::new(chausar_business::Business),
        Box::new(chausar_social::Social),
        Box::new(Level(level)),
    ];
    modules.extend(extra);
    let k = testkit::kernel(modules).await;
    let owner = testkit::owner(&k);
    let page = connect(
        &owner,
        "facebook_page",
        json!({ "token": TOKEN, "page_id": "PAGE1" }),
        json!({ "base_url": url, "timeout_seconds": 1 }),
    )
    .await;
    let ig = connect(
        &owner,
        "instagram",
        json!({ "token": TOKEN, "page_id": "IG1" }),
        json!({ "base_url": url, "timeout_seconds": 1 }),
    )
    .await;
    World { k, meta, url, owner, page, ig }
}

pub async fn connect(ctx: &Ctx, connector: &str, values: Value, config: Value) -> String {
    let step =
        ctx.call("connections.start", json!({ "connector": connector, "config": config })).await.unwrap();
    assert_eq!(step["step"], "form", "{step}");
    let id = step["connection_id"].as_str().unwrap().to_string();
    let done =
        ctx.call("connections.finish", json!({ "connection_id": id, "values": values })).await.unwrap();
    assert_eq!(done["step"], "done", "{done}");
    id
}

/// A picture in Files; returns its id.
pub async fn picture(owner: &Ctx, path: &str, bytes: &[u8]) -> String {
    use base64::Engine;
    owner
        .call(
            "files.write",
            json!({ "path": path, "base64": base64::engine::general_purpose::STANDARD.encode(bytes) }),
        )
        .await
        .unwrap();
    owner.call("files.get", json!({ "path": path })).await.unwrap()["id"].as_str().unwrap().to_string()
}

pub const HOUR: i64 = 3_600_000;

/// Move the clock on until `f` is true, up to a minute of real time.
pub async fn advance_until(k: &Kernel, what: &str, mut f: impl FnMut() -> bool) {
    let start = std::time::Instant::now();
    while !f() {
        assert!(start.elapsed() < std::time::Duration::from_secs(60), "timed out waiting for {what}");
        k.clock().advance(60_000);
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
    }
}

pub async fn state_of(owner: &Ctx, id: &str) -> Value {
    owner.call("social.get", json!({ "id": id })).await.unwrap()
}
