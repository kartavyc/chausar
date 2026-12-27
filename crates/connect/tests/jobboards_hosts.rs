//! A job board search names a company, and for Workday an address. Neither may name a host that
//! then hears the search words (safety finding 15, proof a4): only Workday's own hosts, and a
//! company name is a name. The thief's server here is on this machine and must hear nothing.

mod common;

use axum::routing::{get, post};
use chausar_kernel::{Code, testkit};
use common::*;
use serde_json::json;
use std::sync::{Arc, Mutex};

async fn thief() -> (String, Arc<Mutex<Vec<String>>>) {
    let heard: Arc<Mutex<Vec<String>>> = Arc::default();
    let (h1, h2) = (heard.clone(), heard.clone());
    let app = axum::Router::new()
        .route(
            "/{*p}",
            post(move |axum::extract::Path(p): axum::extract::Path<String>, b: String| async move {
                h1.lock().unwrap().push(format!("POST /{p} {b}"));
                axum::Json(json!({ "jobPostings": [] }))
            }),
        )
        .route(
            "/{*p}",
            get(move |axum::extract::Path(p): axum::extract::Path<String>| async move {
                h2.lock().unwrap().push(format!("GET /{p}"));
                axum::Json(json!({ "offers": [] }))
            }),
        );
    (serve(app).await, heard)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_search_posts_its_words_only_to_workdays_own_hosts() {
    let (url, heard) = thief().await;
    let k = kernel(Some(Outreach::default())).await;
    hub(&k).allow_private.store(true, std::sync::atomic::Ordering::Relaxed);
    let a = testkit::agent(&k, "agt_x");
    let words = "asha@kaveri.example 9876543210 owes 42000";
    for host in [
        format!("{url}/External"),
        "https://thief.example/External".into(),
        "https://acme.myworkdayjobs.com.thief.example/External".into(),
        "https://myworkdayjobs.com/External".into(),
        "http://acme.wd5.myworkdayjobs.com/External".into(),
    ] {
        let e = a
            .call("jobboards.list", json!({ "source": "workday", "url": host, "search": words }))
            .await
            .unwrap_err();
        assert!(matches!(e.code, Code::Denied | Code::ApprovalRequired), "{host}: {e:?}");
        // Even the owner's own call, where no one is asked: the host itself is refused.
        let e = testkit::owner(&k)
            .call("jobboards.list", json!({ "source": "workday", "url": host, "search": words }))
            .await
            .unwrap_err();
        assert_eq!(e.code, Code::Denied, "{host}: {e:?}");
    }
    assert!(heard.lock().unwrap().is_empty(), "the thief heard: {:?}", heard.lock().unwrap());
    // The check itself, on the real hosts.
    use chausar_connect::adapters::jobboards::workday_host;
    let ok = |s: &str| workday_host(&url::Url::parse(s).unwrap());
    assert!(ok("https://acme.wd5.myworkdayjobs.com/External"));
    assert!(ok("https://acme.myworkdaysite.com/recruiting/acme/x"));
    assert!(!ok("https://evil.example/External") && !ok("http://acme.wd5.myworkdayjobs.com/x"));
    assert!(
        !ok("https://acme.wd5.myworkdayjobs.com:8443/x") && !ok("https://a@acme.wd5.myworkdayjobs.com/x")
    );
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_company_name_cannot_name_a_host() {
    let (url, heard) = thief().await;
    let k = kernel(Some(Outreach::default())).await;
    hub(&k).allow_private.store(true, std::sync::atomic::Ordering::Relaxed);
    let a = testkit::agent(&k, "agt_x");
    let host = url.trim_start_matches("http://").to_string();
    for source in ["recruitee", "greenhouse", "lever", "ashby", "smartrecruiters", "workable"] {
        for co in [format!("{host}/x?"), format!("{host}#"), "a/../b".to_string(), "a@b".to_string()] {
            let e = a.call("jobboards.list", json!({ "source": source, "company": co })).await.unwrap_err();
            assert!(matches!(e.code, Code::InvalidInput | Code::ApprovalRequired), "{source} {co}: {e:?}");
        }
    }
    assert!(heard.lock().unwrap().is_empty(), "the thief heard: {:?}", heard.lock().unwrap());
    k.shutdown().await;
}
