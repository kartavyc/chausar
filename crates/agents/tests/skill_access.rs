//! Removing a final skill must not broaden an agent's access, including across transfers.
mod common;
use chausar_kernel::{Code, testkit};
use chausar_providers::testkit::Scripted;
use common::*;
use serde_json::{Value, json};

async fn skill(d: &Desk, name: &str) -> String {
    id(&d
        .ok("skills.save", json!({"name":name,"description":"A procedure","body":"Internal checklist."}))
        .await)
}

#[tokio::test(flavor = "multi_thread")]
async fn off_survives_last_removal_duplicate_restart_and_transfer() {
    let d = Desk::new(Scripted::echo()).await;
    let own = skill(&d, "one").await;
    let other = skill(&d, "two").await;
    let a = d.agent("One only").await;
    let original = d.ok("agents.get", json!({"id":a})).await;
    assert_eq!(original["skills"], json!([]));
    d.ok("agents.update", json!({"id":a,"skills":[own],"expected_skills":[]})).await;
    let err =
        d.call("agents.update", json!({"id":a,"skills":[other],"expected_skills":[]})).await.unwrap_err();
    assert_eq!(err.code, Code::Conflict);
    for ids in [json!([own, "@none"]), json!(["@none", "@none"])] {
        assert!(d.call("agents.update", json!({"id":a,"skills":ids})).await.is_err());
    }
    d.ok("skills.remove", json!({"id":own})).await;
    let d = d.restart().await;
    let off = json!(["@none"]);
    let saved = d.ok("agents.get", json!({"id":a})).await;
    assert_eq!(saved["skills"], off);
    let copy = d.ok("agents.duplicate", json!({"id":a})).await;
    assert_eq!(copy["skills"], off);
    let bundle = d.ok("agents.export", json!({"ids":[a]})).await;
    assert_eq!(bundle["format"], "chausar.agents/2");
    assert_eq!(bundle["agents"][0]["skills"], off);
    let imported = d.ok("agents.import", json!({"bundle":bundle})).await;
    assert_eq!(imported["agents"][0]["skills"], off);
    let mut old = bundle;
    old["format"] = json!("chausar.agents/1");
    assert!(d.call("agents.import", json!({"bundle":old})).await.is_err());
    old["agents"][0]["skills"] = json!(["nonexistent"]);
    assert!(d.call("agents.import", json!({"bundle":old})).await.is_err());
    let enabled = d.ok("agents.update", json!({"id":a,"skills":[],"expected_skills":off})).await;
    assert_eq!(enabled["skills"], json!([]));
    let legacy = d.ok("agents.export", json!({"ids":[a]})).await;
    assert_eq!(legacy["format"], "chausar.agents/1");
    let restored = d.ok("agents.import", json!({"bundle":legacy})).await;
    assert_eq!(restored["agents"][0]["skills"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn skills_are_checked_for_all_read_paths_at_every_level() {
    let d = Desk::new(Scripted::echo()).await;
    let one = skill(&d, "ordinary").await;
    let pb=d.ok("skills.save",json!({"name":"special","description":"A procedure","origin":"playbook:test","body":"Only assigned agents see this."})).await;
    let pb = id(&pb);
    d.ok("skills.accept", json!({"id":pb,"version":1})).await;
    let a = d.agent("Reviewer").await;
    let b = d.ok("agents.create", json!({"name":"Another","skills":[one]})).await;
    let reader = testkit::agent(&d.k, &a);
    let visible = reader.call("skills.list", json!({})).await.unwrap();
    assert_eq!(visible.as_array().unwrap().len(), 1);
    assert_eq!(visible[0]["id"], one);
    assert!(reader.call("skills.read", json!({"name":"special"})).await.is_err());
    d.ok("agents.update", json!({"id":a,"skills":[pb]})).await;
    assert!(reader.call("skills.read", json!({"name":"special"})).await.is_ok());
    assert!(reader.call("skills.read", json!({"name":"ordinary"})).await.is_err());
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        d.ok("agents.update", json!({"id":a,"skills":["@none"],"autonomy":level})).await;
        assert_eq!(reader.call("skills.list", json!({})).await.unwrap(), json!([]));
        for (op, input) in [
            ("skills.get", json!({"id":one})),
            ("skills.read", json!({"name":"special"})),
            ("skills.read", json!({"name":"ordinary"})),
            ("agents.export", json!({"ids":[b["id"]]})),
        ] {
            let e = reader.call(op, input).await.unwrap_err();
            assert_eq!(e.code, Code::Denied, "{level} {op}: {e:?}");
        }
        if let Ok(saved) = reader
            .call(
                "skills.save",
                json!({"name":"ordinary","description":"Another procedure","body":"Proposed."}),
            )
            .await
        {
            assert!(saved["current"].is_null());
            assert!(!saved.to_string().contains("Internal checklist."));
        }
        assert_eq!(
            reader.call("agents.update", json!({"id":a,"skills":[]})).await.unwrap_err().code,
            Code::ApprovalRequired
        );
        assert_eq!(d.ok("agents.get", json!({"id":a})).await["skills"], json!(["@none"]));
    }
    let current: Value = d.ok("skills.get", json!({"id":one})).await;
    assert_eq!(current["current"]["body"], "Internal checklist.");
}
