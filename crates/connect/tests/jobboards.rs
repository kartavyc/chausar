//! Public board reads against loopback only. Exercise the registered operation as an agent.
mod common;
use axum::{Json, Router, extract::Query, http::StatusCode, routing::get};
use chausar_kernel::{
    Code, DAY,
    testkit::{self, START},
};
use common::*;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

#[tokio::test(flavor = "multi_thread")]
async fn missing_invalid_failed_empty_and_recovered_are_distinct() {
    let hits = Arc::new(AtomicUsize::new(0));
    let seen = hits.clone();
    let url = serve(Router::new().route("/v1/boards/{name}/jobs",get(move |axum::extract::Path(name): axum::extract::Path<String>| {
        seen.fetch_add(1,Ordering::Relaxed);
        async move {
            match name.as_str() {
                "gone" => (StatusCode::NOT_FOUND, Json(json!({"message":"wrong board"}))),
                "private" => (StatusCode::FORBIDDEN, Json(json!({}))),
                "broken" => (StatusCode::OK, Json(json!({"error":"missing jobs"}))),
                "empty" => (StatusCode::OK, Json(json!({"jobs":[]}))),
                _ => (StatusCode::OK, Json(json!({"jobs":[{"id":1,"title":"Analyst","first_published":iso(START),"absolute_url":"https://example.test/a"}]}))),
            }
        }
    }))).await;
    let k = kernel(None).await;
    hub(&k).set_base("jobboards", &url);
    let c = testkit::agent(&k, "board_reader");
    for input in [
        json!({"source":"greenhouse"}),
        json!({"source":"greenhouse","company":".."}),
        json!({"source":"greenhouse","company":"Fake Company"}),
        json!({"source":"greenhouse","url":"https://jobs.lever.co/other"}),
        json!({"source":"greenhouse","url":"https://boards.greenhouse.io/right","company":"wrong"}),
        json!({"source":"workday","url":"https://a.wd5.myworkdayjobs.com/"}),
    ] {
        let err = c.call("jobboards.list", input).await.unwrap_err();
        assert_eq!(err.code, Code::InvalidInput, "{err:?}");
        assert!(err.recovery.unwrap().contains("link"));
    }
    assert_eq!(hits.load(Ordering::Relaxed), 0);
    for (name, code) in [("gone", Code::NotFound), ("private", Code::Denied), ("broken", Code::Unavailable)] {
        let err = c.call("jobboards.list", json!({"source":"greenhouse","company":name})).await.unwrap_err();
        assert_eq!(err.code, code, "{err:?}");
        assert!(err.recovery.unwrap().contains("employer"));
    }
    let empty = c.call("jobboards.list", json!({"source":"greenhouse","company":"empty"})).await.unwrap();
    assert_eq!(empty["seen"], 0);
    let recovered = c
        .call(
            "jobboards.list",
            json!({"source":"greenhouse","url":"https://boards.greenhouse.io/right/jobs/1"}),
        )
        .await
        .unwrap();
    assert_eq!(recovered["postings"][0]["company"], "right");
    assert_eq!(hits.load(Ordering::Relaxed), 5, "no name probes or retries");
    k.shutdown().await;
}

fn iso(at: i64) -> String {
    chrono::DateTime::from_timestamp_millis(at).unwrap().to_rfc3339()
}

#[tokio::test(flavor = "multi_thread")]
async fn filter_before_limiting_and_show_exact_work_terms() {
    let url=serve(Router::new().route("/v0/postings/firm",get(|Query(q): Query<HashMap<String,String>>|async move{
        let job=|id:usize,kind:&str,place:&str| json!({"id":id.to_string(),"text":"Analyst","workplaceType":"remote","hostedUrl":format!("https://jobs.lever.co/firm/{id}"),"createdAt":START-DAY,"descriptionPlain":"Advise freelance clients.","categories":{"commitment":kind,"location":place},"salaryRange":{"min":45,"currency":"USD","interval":"per-hour-wage"}});
        if q["skip"]=="0" {Json(Value::Array((0..100).map(|i|job(i,"Full-time","Worldwide")).collect()))}
        else {Json(json!([job(101,"Contract","US only"),job(102,"Contract","Remote, Worldwide"),job(103,"Freelance","Remote")]))}
    }))).await;
    let k = kernel(None).await;
    hub(&k).set_base("jobboards", &url);
    let c = testkit::agent(&k, "board_reader");
    let r=c.call("jobboards.list",json!({"source":"lever","url":"https://jobs.lever.co/firm","freelance_only":true,"worldwide_remote_only":true,"limit":1})).await.unwrap();
    assert_eq!(r["seen"], 103);
    assert_eq!(r["matched"], 1, "{r}");
    assert_eq!(r["excluded"]["contract_unconfirmed"], 100);
    assert_eq!(r["excluded"]["worldwide_unconfirmed"], 2);
    assert_eq!(r["complete"], true);
    assert_eq!(r["checked_at"], START);
    assert_eq!(r["untrusted"], true);
    let p = &r["postings"][0];
    assert_eq!(p["url"], "https://jobs.lever.co/firm/102");
    assert_eq!(p["contract_evidence"], "Contract");
    assert_eq!(p["compensation"], "from 45 USD (per-hour-wage)");
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn edited_expired_and_future_posts_do_not_become_openings() {
    let url=serve(Router::new()
        .route("/v1/boards/firm/jobs",get(||async {Json(json!({"meta":{"total":9},"jobs":[
            {"id":1,"title":"Edited","updated_at":iso(START),"absolute_url":"https://example.test/a"},
            {"id":2,"title":"Expired","first_published":iso(START-DAY),"application_deadline":iso(START-1),"absolute_url":"https://example.test/b"},
            {"id":3,"title":"Future","first_published":iso(START+1),"absolute_url":"https://example.test/c"},
            {"id":4,"title":"Bad link","first_published":iso(START),"absolute_url":"javascript:alert(1)"}
        ]}))}))
        .route("/careers",get(||async {
            let j=json!({"@type":["JobPosting"],"title":"Advisor","url":"/a","employmentType":"CONTRACTOR","datePosted":iso(START-DAY),"validThrough":iso(START+DAY),"jobLocationType":"TELECOMMUTE","applicantLocationRequirements":[{"name":"Canada"}],"baseSalary":{"currency":"CAD","value":{"unitText":"HOUR","minValue":55,"maxValue":80}}});
            let mut expired=j.clone();
            expired["validThrough"]=json!(iso(START-5));
            axum::response::Html(format!(r#"<script type="application/ld+json">{{"itemListElement":[{{"item":{j}}},{expired}]}}</script>"#))
        }))).await;
    let k = kernel(None).await;
    hub(&k).set_base("jobboards", &url);
    hub(&k).allow_private.store(true, Ordering::Relaxed);
    let c = testkit::owner(&k);
    let r = c.call("jobboards.list", json!({"source":"greenhouse","company":"firm"})).await.unwrap();
    assert_eq!(r["complete"], false);
    assert_eq!(r["postings"], json!([]));
    assert_eq!(r["excluded"], json!({"undated":1,"closed":1,"invalid":1,"outside_window":1}));
    let r = c
        .call(
            "jobboards.list",
            json!({"source":"jsonld","url":format!("{url}/careers"),"freelance_only":true}),
        )
        .await
        .unwrap();
    assert_eq!(r["excluded"]["closed"], 1);
    let p = &r["postings"][0];
    assert_eq!(p["worldwide_remote"], false, "{r}");
    assert_eq!(p["applicant_locations"], "Canada");
    assert_eq!(p["compensation"], "55 to 80 CAD (HOUR)");
    assert_eq!(p["url"], format!("{url}/a"));
    k.shutdown().await;
}
