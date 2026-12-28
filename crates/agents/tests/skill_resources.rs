//! Pack resources are copies in the owning skill revision, even at identical paths.
mod common;

use chausar_kernel::{Code, testkit};
use chausar_providers::testkit::Scripted;
use common::{Desk, id};
use serde_json::{Value, json};

const PATH: &str = "shared/proof.webp";
// Two synthetic one-pixel lossless WebPs of the same length.
const FIRST: &str = "data:image/webp;base64,UklGRhgAAABXRUJQVlA4TAwAAAAvAAAAAChHPwvV/wA=";
const SECOND: &str = "data:image/webp;base64,UklGRhgAAABXRUJQVlA4TAwAAAAvAAAAAKh5K4rb/wA=";

fn pack(name: &str, image: &str) -> Value {
    json!({
        "skill_md": format!("---\nname: {name}\ndescription: Check a proof.\n---\nCompare ![proof]({PATH})."),
        "files": [{"path":PATH,"text":image}]
    })
}

async fn install(d: &Desk, name: &str) -> Value {
    let mut input = pack(name, FIRST);
    input["create_only"] = json!(true);
    input["origin"] = json!("skill-file");
    d.ok("skills.save", input).await
}

#[tokio::test(flavor = "multi_thread")]
async fn updating_one_copy_then_restoring_it_leaves_its_sibling_and_agent_access_alone() {
    let d = Desk::new(Scripted::echo()).await;
    let first = install(&d, "proof").await;
    let other = install(&d, "print").await;
    let reviewer = d.ok("agents.create", json!({"name":"Reviewer","skills":[first["id"]]})).await;
    let mut update = pack("proof", SECOND);
    update["expected_version"] = json!(1);
    update["id"] = other["id"].clone();
    assert_eq!(d.call("skills.save", update.clone()).await.unwrap_err().code, Code::Conflict);
    update["id"] = first["id"].clone();
    let saved = d.ok("skills.save", update.clone()).await;
    assert_eq!(saved["current"]["version"], 2);
    assert_eq!(saved["origin"], "skill-file");
    assert_eq!(d.call("skills.save", update).await.unwrap_err().code, Code::Conflict);

    let d = d.restart().await;
    let reader = testkit::agent(&d.k, &id(&reviewer));
    let read = json!({"name":"proof","file":PATH});
    assert_eq!(reader.call("skills.read", read.clone()).await.unwrap()["text"], SECOND);
    assert!(reader.call("skills.read", json!({"name":"print","file":PATH})).await.is_err());
    let export = d.ok("skills.export", json!({"id":first["id"]})).await;
    assert_eq!(export["files"], saved["current"]["files"]);
    let back = d.ok("skills.rollback", json!({"id":first["id"],"version":1})).await;
    assert_eq!(back["current"], first["current"]);
    assert_eq!(reader.call("skills.read", read).await.unwrap()["text"], FIRST);
    let unchanged = d.ok("skills.get", json!({"id":other["id"]})).await;
    assert_eq!(unchanged["current"], other["current"]);
    assert!(d.brain.seen().is_empty());
}
