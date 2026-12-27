mod common;
use chausar_kernel::Code;
use common::*;
use serde_json::json;
#[tokio::test(flavor = "multi_thread")]
async fn browser_lessons_cannot_interpolate_or_be_created_twice() {
    let b = Bench::new().await;
    let owner = b.owner();
    let input = json!({"title":"Check roles","origin":"browser-lesson:one","definition":{
   "nodes":[{"id":"start","kind":"trigger"},{"id":"review","kind":"agent","config":{"prompt":"Check the listing"}},{"id":"end","kind":"end"}],
   "edges":[{"from":"start","to":"review"},{"from":"review","to":"end"}]}});
    let mut untrusted = input.clone();
    untrusted["definition"]["nodes"][1]["config"]["prompt"] = json!("Use {{ trigger.email }}");
    assert!(owner.call("workflows.save", untrusted).await.is_err());
    let draft = b.op("workflows.save", input.clone()).await;
    assert_eq!(draft["state"], "draft");
    assert_eq!(owner.call("workflows.save", input.clone()).await.unwrap_err().code, Code::Conflict);
    let mut retry = input;
    retry["title"] = json!("Other");
    assert_eq!(owner.call("workflows.save", retry).await.unwrap_err().code, Code::Conflict);
    let current = b.op("workflows.get", json!({"id":draft["id"]})).await;
    assert_eq!(current["title"], "Check roles");
    assert_eq!(current["version"], 1);
}
