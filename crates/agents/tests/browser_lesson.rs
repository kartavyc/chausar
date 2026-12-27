mod common;
use chausar_kernel::{Code, testkit};
use chausar_providers::testkit::Scripted;
use common::*;
use serde_json::json;
#[tokio::test(flavor = "multi_thread")]
async fn lesson_is_an_owner_proposal_not_a_grant_or_overwrite() {
    let d = Desk::new(Scripted::echo()).await;
    let agent = d.agent("Review").await;
    let run = testkit::agent(&d.k, &agent);
    let op = "skills.propose_lesson";
    let input = json!({"name":"Check roles","description":"Check for listed roles","body":"Read the listing, leave before submitting."});
    assert!(run.call(op, input.clone()).await.is_err());
    let mut bad = input.clone();
    bad["body"] = json!("Look at {{ secrets.name }}");
    assert!(d.call(op, bad).await.is_err());
    let draft = d.ok(op, input.clone()).await;
    assert_eq!(draft["state"], "draft");
    assert_eq!(draft["proposed"]["version"], 1);
    assert!(draft["current"].is_null());
    assert_eq!(d.call(op, input.clone()).await.unwrap_err().code, Code::Conflict);
    assert!(run.call("skills.read", json!({"name":"check-roles"})).await.is_err());
    let edited = "Open the listing and summarise it. Never send.";
    d.ok("skills.accept", json!({"id":draft["id"],"version":1,"body":edited})).await;
    let mut other = input;
    other["name"] = json!("CHECK--roles");
    other["body"] = json!("Other instructions");
    assert_eq!(d.call(op, other).await.unwrap_err().code, Code::Conflict);
    let saved = d.ok("skills.get", json!({"id":draft["id"]})).await;
    assert_eq!(saved["current"]["body"], edited);
    assert!(saved["proposed"].is_null());
    assert_eq!(d.ok("agents.get", json!({"id":agent})).await["skills"], json!([]));
}
