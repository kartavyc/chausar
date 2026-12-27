//! A stand-in for Google's OAuth and Gmail REST endpoints, shared by the tests that need a mailbox.
#![allow(dead_code)]

use super::serve;
use axum::extract::{Form, Query, State};
use axum::routing::{get, post};
use base64::Engine;
use chausar_kernel::testkit;
use serde_json::{Value, json};
use sha2::Digest;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct G {
    pub challenge: Mutex<Option<String>>,
    pub verifier_ok: Mutex<bool>,
    pub refreshes: Mutex<u32>,
    pub token: Mutex<String>,
    pub refuse: Mutex<bool>,
    pub sent: Mutex<Vec<Value>>,
    pub history: Mutex<Vec<String>>,
    pub message_errors: Mutex<HashMap<String, axum::http::StatusCode>>,
    pub token_unavailable: std::sync::atomic::AtomicBool,
    pub next_page: Mutex<Option<Vec<String>>>,
    pub starts: Mutex<Vec<String>>,
    pub expire_once: std::sync::atomic::AtomicBool,
    pub block_message: std::sync::atomic::AtomicBool,
    pub message_ready: tokio::sync::Notify,
    pub release: tokio::sync::Notify,
    pub events: Mutex<Vec<Value>>,
}

pub type S = State<Arc<G>>;

async fn authorize(State(g): S, Query(q): Query<HashMap<String, String>>) -> axum::response::Redirect {
    assert_eq!(q["code_challenge_method"], "S256");
    assert_eq!(q["access_type"], "offline");
    *g.challenge.lock().unwrap() = Some(q["code_challenge"].clone());
    axum::response::Redirect::to(&format!("{}?code=c0de&state={}", q["redirect_uri"], q["state"]))
}

async fn token(
    State(g): S,
    Form(f): Form<HashMap<String, String>>,
) -> Result<axum::Json<Value>, axum::http::StatusCode> {
    if g.token_unavailable.load(std::sync::atomic::Ordering::SeqCst) {
        return Err(axum::http::StatusCode::NOT_FOUND);
    }
    assert_eq!(f["client_id"], "owner-client.apps.googleusercontent.com");
    assert_eq!(f.get("client_secret").map(String::as_str), Some("owner-secret"));
    if f["grant_type"] == "authorization_code" {
        let want = g.challenge.lock().unwrap().clone().unwrap();
        let got = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(sha2::Sha256::digest(f["code_verifier"].as_bytes()));
        *g.verifier_ok.lock().unwrap() = want == got;
        *g.token.lock().unwrap() = "at-1".into();
        return Ok(axum::Json(
            json!({ "access_token": "at-1", "refresh_token": "rt-1", "expires_in": 3599, "scope": "https://www.googleapis.com/auth/gmail.modify openid email", "token_type": "Bearer" }),
        ));
    }
    assert_eq!(f["grant_type"], "refresh_token");
    assert_eq!(f["refresh_token"], "rt-1");
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let mut n = g.refreshes.lock().unwrap();
    *n += 1;
    let t = format!("at-{}", *n + 1);
    *g.token.lock().unwrap() = t.clone();
    *g.refuse.lock().unwrap() = false;
    Ok(axum::Json(json!({ "access_token": t, "expires_in": 3599, "token_type": "Bearer" })))
}

fn authed(g: &G, h: &axum::http::HeaderMap) -> bool {
    let want = format!("Bearer {}", g.token.lock().unwrap());
    !*g.refuse.lock().unwrap() && h.get("authorization").and_then(|v| v.to_str().ok()) == Some(want.as_str())
}

async fn api(
    State(g): S,
    uri: axum::http::Uri,
    method: axum::http::Method,
    h: axum::http::HeaderMap,
    body: String,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    if !authed(&g, &h) {
        return (
            axum::http::StatusCode::UNAUTHORIZED,
            axum::Json(json!({ "error": { "code": 401, "message": "Invalid Credentials" } })),
        )
            .into_response();
    }
    let path = uri.path();
    let q: HashMap<String, String> = uri
        .query()
        .map(|q| url::form_urlencoded::parse(q.as_bytes()).into_owned().collect())
        .unwrap_or_default();
    let j = |v: Value| axum::Json(v).into_response();
    match (method.as_str(), path) {
        ("GET", "/oauth2/v3/userinfo") => {
            j(json!({ "sub": "g-1", "email": "owner@example.test", "name": "Test Owner" }))
        }
        ("GET", "/gmail/v1/users/me/profile") => {
            let id = if g.starts.lock().unwrap().is_empty() { "100" } else { "200" };
            j(json!({ "emailAddress": "owner@example.test", "historyId": id }))
        }
        ("POST", "/gmail/v1/users/me/messages/send") => {
            let v: Value = serde_json::from_str(&body).unwrap();
            g.sent.lock().unwrap().push(v);
            j(json!({ "id": "m-out-1", "threadId": "t-1", "labelIds": ["SENT"] }))
        }
        ("GET", "/gmail/v1/users/me/labels") => j(json!({
            "labels":[{"id":"Label_7","name":"Quotes","type":"user"}]
        })),
        ("GET", "/gmail/v1/users/me/history") => {
            g.starts.lock().unwrap().push(q["startHistoryId"].clone());
            if g.expire_once.swap(false, std::sync::atomic::Ordering::SeqCst) {
                return (
                    axum::http::StatusCode::NOT_FOUND,
                    axum::Json(json!({"error":{"code":404,"message":"old history"}})),
                )
                    .into_response();
            }
            let history = match q["startHistoryId"].as_str() {
                "100" | "101" => "101",
                "200" | "201" => "201",
                other => panic!("unexpected history id {other}"),
            };
            let second = g.next_page.lock().unwrap().clone();
            let more = second.is_some() && !q.contains_key("pageToken");
            let ids = if q.contains_key("pageToken") {
                assert_eq!(q["pageToken"], "more");
                second.unwrap()
            } else {
                g.history.lock().unwrap().clone()
            };
            let mut result = json!({ "history": [{ "messagesAdded": ids.iter().map(|i| json!({ "message": { "id": i } })).collect::<Vec<_>>() }], "historyId": history });
            if more {
                result["nextPageToken"] = json!("more");
            }
            j(result)
        }
        ("GET", p) if p.starts_with("/gmail/v1/users/me/messages/") => {
            if g.block_message.swap(false, std::sync::atomic::Ordering::SeqCst) {
                g.message_ready.notify_one();
                g.release.notified().await;
            }
            if let Some(status) = g.message_errors.lock().unwrap().get(p.rsplit('/').next().unwrap()) {
                return (
                    *status,
                    [("retry-after", "180")],
                    axum::Json(json!({"error":{"code":status.as_u16()}})),
                )
                    .into_response();
            }
            let raw = "From: Asha Rao <asha@example.test>\r\nTo: owner@example.test\r\nSubject: Re: Quote\r\nMessage-ID: <their-2@example.test>\r\nIn-Reply-To: <ours-1@example.test>\r\nReferences: <ours-1@example.test>\r\nAuto-Submitted: auto-replied\r\nDate: Mon, 05 Jan 2026 04:00:00 +0000\r\n\r\nI am out of office until Monday.\r\n";
            j(
                json!({ "id": p.rsplit('/').next(), "threadId": "t-1", "labelIds": ["INBOX","Label_7"], "internalDate": "1767585600000",
                "raw": base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw) }),
            )
        }
        ("GET", "/gmail/v1/users/me/messages") => {
            j(json!({ "messages": [{ "id": "m-out-1", "threadId": "t-1" }] }))
        }
        ("GET", "/calendar/v3/users/me/calendarList") => j(
            json!({ "items": [{ "id": "primary@example.test", "summary": "Work", "timeZone": "Asia/Kolkata", "primary": true, "accessRole": "owner" }] }),
        ),
        ("GET", p) if p.ends_with("/events") => {
            // Two pages.
            if !q.contains_key("pageToken") {
                j(
                    json!({ "items": [{ "id": "e1", "summary": "Standup", "start": { "dateTime": "2026-01-05T11:00:00+05:30" }, "end": { "dateTime": "2026-01-05T11:30:00+05:30" } }], "nextPageToken": "p2" }),
                )
            } else {
                j(
                    json!({ "items": [{ "id": "e2", "summary": "Lunch", "start": { "dateTime": "2026-01-05T13:00:00+05:30" }, "end": { "dateTime": "2026-01-05T14:00:00+05:30" } }] }),
                )
            }
        }
        ("POST", p) if p.ends_with("/events") => {
            let v: Value = serde_json::from_str(&body).unwrap();
            g.events.lock().unwrap().push(json!({ "body": v, "send_updates": q.get("sendUpdates") }));
            j(json!({ "id": "e-new", "htmlLink": "https://calendar.example.test/e-new" }))
        }
        _ => (
            axum::http::StatusCode::NOT_FOUND,
            axum::Json(json!({ "error": { "code": 404, "message": "Not found" } })),
        )
            .into_response(),
    }
}

pub async fn sign_in(k: &chausar_kernel::Kernel, connector: &str, url: &str) -> String {
    let ctx = testkit::owner(k);
    let step = ctx
        .call("connections.start", json!({ "connector": connector, "config": {
            "base_url": format!("{url}{}", if connector == "gcal" { "/calendar/v3" } else { "" }),
            "userinfo_url": url,
            "oauth": { "authorize_url": format!("{url}/authorize"), "token_url": format!("{url}/token") } } }))
        .await
        .unwrap();
    assert_eq!(step["step"], "form", "{step}");
    let id = step["connection_id"].as_str().unwrap().to_string();
    let step = ctx
        .call("connections.finish", json!({ "connection_id": id, "values": { "client_id": "owner-client.apps.googleusercontent.com", "client_secret": "owner-secret" } }))
        .await
        .unwrap();
    assert_eq!(step["step"], "open_url", "{step}");
    // The owner's browser: follow the redirect back to the loopback listener.
    let page = reqwest::get(step["url"].as_str().unwrap()).await.unwrap().text().await.unwrap();
    assert!(page.contains("<h1"), "{page}");
    for _ in 0..200 {
        let c = ctx.call("connections.get", json!({ "id": id })).await.unwrap();
        if c["state"] == "ready" {
            assert_eq!(c["account"]["email"], "owner@example.test");
            assert!(c.to_string().find("at-1").is_none(), "no token in the connection view");
            return id;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("sign-in did not finish");
}

pub async fn fixture() -> (Arc<G>, String) {
    let g = Arc::new(G::default());
    let r = axum::Router::new()
        .route("/authorize", get(authorize))
        .route("/token", post(token))
        .fallback(api)
        .with_state(g.clone());
    (g.clone(), serve(r).await)
}
