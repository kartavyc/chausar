//! `workflows.http` when the other side is busy, says too much, or sends us elsewhere.

mod common;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use chausar_kernel::Code;
use common::*;
use serde_json::json;
use std::sync::{Arc, Mutex};

type Heard = Arc<Mutex<Vec<String>>>;

/// A site on this computer that writes down the headers it is sent, and answers by path.
async fn site(other: Option<String>) -> (String, Heard) {
    let heard: Heard = Arc::default();
    let h = heard.clone();
    let app = axum::Router::new().fallback(move |r: axum::extract::Request| {
        let (h, other) = (h.clone(), other.clone());
        async move {
            let sent = r.headers().iter().map(|(k, v)| format!("{k}={}", v.to_str().unwrap_or_default()));
            h.lock().unwrap().push(format!("{} {}", r.uri().path(), sent.collect::<Vec<_>>().join(" ")));
            let mut headers = HeaderMap::new();
            match r.uri().path() {
                "/busy" => {
                    headers.insert("retry-after", "7".parse().unwrap());
                    (StatusCode::TOO_MANY_REQUESTS, headers, "slow down").into_response()
                }
                "/big" => (StatusCode::OK, "x".repeat(3 * 1024 * 1024)).into_response(),
                "/away" => {
                    headers
                        .insert("location", format!("{}/landed", other.unwrap_or_default()).parse().unwrap());
                    (StatusCode::FOUND, headers).into_response()
                }
                "/here" => {
                    headers.insert("location", "/landed".parse().unwrap());
                    (StatusCode::FOUND, headers).into_response()
                }
                _ => axum::Json(json!({"ok": true})).into_response(),
            }
        }
    });
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await });
    (at, heard)
}

async fn bench() -> Bench {
    let b = Bench::new().await;
    b.k.db()
        .write(|tx| {
            chausar_kernel::base::set_setting(tx, "workflows.http_private_hosts", &json!(["127.0.0.1"]))
        })
        .unwrap();
    b
}

#[tokio::test(flavor = "multi_thread")]
async fn a_busy_site_says_when_to_come_back() {
    let (at, _) = site(None).await;
    let b = bench().await;
    let e = b.owner().call("workflows.http", json!({"url": format!("{at}/busy")})).await.unwrap_err();
    assert_eq!(e.code, Code::RateLimited, "{e:?}");
    assert_eq!(e.data.as_ref().unwrap()["retry_after"], 7, "{e:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_that_is_too_big_is_refused() {
    let (at, _) = site(None).await;
    let b = bench().await;
    let e = b.owner().call("workflows.http", json!({"url": format!("{at}/big")})).await.unwrap_err();
    assert_eq!(e.code, Code::InvalidInput, "{e:?}");
    assert!(e.message.contains("too big"), "{e:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn what_was_meant_for_one_site_does_not_follow_a_redirect_to_another() {
    let (there, heard_there) = site(None).await;
    let (at, heard) = site(Some(there.clone())).await;
    let b = bench().await;
    b.op("workflows.web_secret_save", json!({"name": "shop", "host": "127.0.0.1", "value": "Bearer s3cret"}))
        .await;
    let call = |path: &str| json!({"url": format!("{at}{path}"), "headers": {"x-team": "shop"}, "secrets": {"authorization": "shop"}});

    // Within the same site the headers and the secret go along.
    let a = b.op("workflows.http", call("/here")).await;
    assert_eq!(a["status"], 200, "{a}");
    let mine = heard.lock().unwrap().clone();
    assert!(mine.iter().any(|h| h.starts_with("/landed") && h.contains("x-team=shop")), "{mine:?}");
    assert!(mine.iter().any(|h| h.starts_with("/landed") && h.contains("Bearer s3cret")), "{mine:?}");

    // Another site (another port is another origin) gets neither.
    let a = b.op("workflows.http", call("/away")).await;
    assert_eq!(a["status"], 200, "{a}");
    let theirs = heard_there.lock().unwrap().clone();
    assert_eq!(theirs.len(), 1, "{theirs:?}");
    assert!(!theirs[0].contains("x-team"), "{theirs:?}");
    assert!(!theirs[0].contains("s3cret") && !theirs[0].contains("authorization"), "{theirs:?}");
}
