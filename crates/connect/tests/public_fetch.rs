mod common;
use axum::{
    Router,
    response::{Html, Redirect},
    routing::get,
};
use chausar_kernel::{Code, Effect, testkit};
use common::{hub, serve};
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[tokio::test]
async fn public_links_are_read_without_granting_permission_to_invent_addresses() {
    let k = testkit::kernel(vec![Box::new(chausar_connect::Connect::default())]).await;
    hub(&k).allow_private.store(true, Ordering::Relaxed);
    let agent = testkit::agent(&k, "researcher");
    let hits = Arc::new(AtomicUsize::new(0));
    let other_hits = hits.clone();
    let other = serve(Router::new().fallback(move || async move {
        other_hits.fetch_add(1, Ordering::Relaxed);
        "other"
    }))
    .await;
    let local_hits = hits.clone();
    let payments = hits.clone();
    let first = serve(
        Router::new()
            .route("/index", get(|| async { Redirect::temporary("/jobs/") }))
            .route(
                "/jobs/",
                get(|| async {
                    Html(
                        r#"<main>
            <a href="analyst">Finance analyst · Salary ₹60,000</a>
            <a href="./analyst">Duplicate</a>
            <a href="/jobs/rate">Contractor · Hourly rate $50</a>
            <a href="/jobs/data?details=example">Data</a>
            <a href="/jobs/x%40example.test">Encoded</a>
            <a href="https://other.invalid/jobs">Elsewhere</a>
            <a hidden href="/unseen">Invisible</a>
            <p>https://other.invalid/?details=example</p></main>"#,
                    )
                }),
            )
            .route("/jobs/analyst", get(|| async { Html("<h1>Finance analyst</h1><p>Salary ₹60,000</p>") }))
            .route("/jobs/rate", get(|| async { "Hourly rate $50" }))
            .route(
                "/pay",
                get(move || async move {
                    payments.fetch_add(1, Ordering::Relaxed);
                    "payment"
                }),
            )
            .route("/purchase-link", get(|| async { Redirect::temporary("/pay") }))
            .route("/other", get(move || async move { Redirect::temporary(&other) }))
            .route("/bounce", get(|| async { Redirect::temporary("/private?details=example") }))
            .route(
                "/private",
                get(move || async move {
                    local_hits.fetch_add(1, Ordering::Relaxed);
                    "private"
                }),
            )
            .fallback(|| async { "plain" }),
    )
    .await;
    let call = |path: &str| json!({"url":format!("{first}{path}")});
    for path in ["/other", "/bounce", "/purchase-link"] {
        let err = agent.call("web.fetch", call(path)).await.unwrap_err();
        assert_eq!(err.code, Code::Denied, "{err:?}");
        assert!(err.recovery.is_some());
    }
    let page = agent.call("web.fetch", call("/index")).await.unwrap();
    assert_eq!(page["links"], json!([format!("{first}/jobs/analyst"), format!("{first}/jobs/rate")]));
    assert_eq!(page["untrusted"], true);
    for path in ["/first", "/second"] {
        agent.call("web.fetch", call(path)).await.unwrap();
    }
    for path in ["/jobs/analyst", "/jobs/rate", "/jobs/analyst"] {
        let page = agent.call("web.fetch", call(path)).await.unwrap();
        assert_eq!(page["status"], 200);
        assert!(page["receipt_id"].is_null());
    }
    for input in [
        call("/unseen"),
        call("/jobs/data?details=example"),
        call("/jobs/x%40example.test"),
        json!({"url":"https://other.invalid/?details=example"}),
        json!({"url":"https://jobs.wd5.myworkdayjobs.com/a?name=sample"}),
    ] {
        let (_, f) = agent.facts("web.fetch", &input).await.unwrap();
        assert_eq!(f.effect, Some(Effect::Send), "{input}");
        assert!(f.payment.is_none());
        assert!(f.summary.as_deref().unwrap().contains(input["url"].as_str().unwrap()));
        if input["url"].as_str().unwrap().starts_with(&first) {
            assert_eq!(agent.call("web.fetch", input).await.unwrap_err().code, Code::ApprovalRequired);
        }
    }
    for url in [
        format!("{first}/pay"),
        format!("{first}/%70ay"),
        format!("{first}/private?action=place_order"),
        format!("{first}/private?access_token=example"),
        first.replace("http://", "http://sample@"),
    ] {
        let err = agent.call("web.fetch", json!({"url":url})).await.unwrap_err();
        assert_eq!(err.code, Code::InvalidInput);
        assert!(!err.message.contains("sample"));
    }
    for (address, host, others) in [
        ("https://jobs.example.com./search?q=test", "jobs.example.com", vec!["example.com"]),
        ("https://example.com./search?q=test", "example.com", vec![]),
    ] {
        let (_, f) = agent.facts("web.fetch", &json!({"url":address})).await.unwrap();
        assert_eq!(f.recipient.as_deref(), Some(host));
        assert_eq!(f.recipients, others);
        if host == "jobs.example.com" {
            assert!(f.summary.unwrap().contains("Rules for example.com"));
        }
    }
    assert_eq!(hits.load(Ordering::Relaxed), 0);
    k.shutdown().await;
}
