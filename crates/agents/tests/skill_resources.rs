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

#[tokio::test(flavor = "multi_thread")]
async fn a_run_that_discovers_a_skill_cannot_mix_its_steps_with_a_replacement_file() {
    let d = Desk::new(Scripted::echo()).await;
    let skill = install(&d, "proof").await;
    let agent = id(&d.lead().await);
    let chat = d.chat().await;
    let sent = d.say(&chat, "Compare the proof.").await;
    let actor =
        chausar_kernel::Actor::Agent { agent_id: agent.clone(), run_id: common::text(&sent, "run_id") };
    let other = d.agent("Another reader").await;
    let wrong = d.k.ctx(
        chausar_kernel::Actor::Agent { agent_id: other, run_id: common::text(&sent, "run_id") },
        d.owner().workspace().ok(),
    );
    assert!(wrong.call("skills.read", json!({"name":"proof","file":PATH})).await.is_err());
    drop(wrong);
    let reader = d.k.ctx(actor.clone(), d.owner().workspace().ok());
    let steps = reader.call("skills.read", json!({"name":"proof"})).await.unwrap();
    assert_eq!(steps["files"], json!([PATH]));
    let read = json!({"name":"proof","file":PATH});
    assert_eq!(reader.call("skills.read", read.clone()).await.unwrap()["text"], FIRST);
    drop(reader);
    let mut update = pack("proof", SECOND);
    update["id"] = skill["id"].clone();
    update["expected_version"] = json!(1);
    d.ok("skills.save", update).await;

    let d = d.restart().await;
    let reader = d.k.ctx(actor, d.owner().workspace().ok());
    assert_eq!(reader.call("skills.read", read.clone()).await.unwrap_err().code, Code::Conflict);
    assert_eq!(reader.call("skills.get", json!({"id":skill["id"]})).await.unwrap_err().code, Code::Conflict);
    assert!(!reader.call("skills.list", json!({})).await.unwrap().to_string().contains(SECOND));
    assert_eq!(testkit::agent(&d.k, &agent).call("skills.read", read.clone()).await.unwrap()["text"], SECOND);
    d.ok("skills.rollback", json!({"id":skill["id"],"version":1})).await;
    assert_eq!(reader.call("skills.read", read.clone()).await.unwrap()["text"], FIRST);
    d.ok("agents.update", json!({"id":agent,"skills":["@none"]})).await;
    assert!(reader.call("skills.read", read.clone()).await.is_err());
    d.ok("skills.remove", json!({"id":skill["id"]})).await;
    let replacement = install(&d, "proof").await;
    d.ok("agents.update", json!({"id":agent,"skills":[replacement["id"]]})).await;
    assert_eq!(reader.call("skills.read", read).await.unwrap_err().code, Code::Conflict);
}

const SCRIPT: &str = "scripts/example.py";
const SOURCE: &str = "\u{feff}#!/usr/bin/env python3\r\n# समीक्षा का उदाहरण\r\n";
const NEXT_SOURCE: &str = "# Updated example\n";

fn script_input(name: &str, path: &str, text: &str) -> Value {
    json!({
        "skill_md": format!("---\nname: {name}\ndescription: Review an example.\n---\nRead the bundled example."),
        "create_only": true,
        "origin": "skill-file",
        "files": [{"path": path, "text": text}],
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn bundled_script_source_is_read_only_data_for_the_matching_run_and_revision() {
    let d = Desk::new(Scripted::echo()).await;
    let input = script_input("example", SCRIPT, SOURCE);
    let skill = d.ok("skills.save", input.clone()).await;
    let sibling = d.ok("skills.save", script_input("sibling", SCRIPT, NEXT_SOURCE)).await;
    let agent = id(&d.lead().await);
    d.ok("agents.update", json!({"id":agent,"skills":[skill["id"]]})).await;
    let chat = d.chat().await;
    let sent = d.say(&chat, "Look at the example.").await;
    let actor =
        chausar_kernel::Actor::Agent { agent_id: agent.clone(), run_id: common::text(&sent, "run_id") };
    let workspace = d.owner().workspace().unwrap().to_string();
    let read = json!({"name":"example","file":SCRIPT});
    let reader = d.k.ctx(actor.clone(), Some(&workspace));
    assert!(
        !reader.call("skills.get", json!({"id":skill["id"]})).await.unwrap().to_string().contains(SCRIPT)
    );
    assert_eq!(
        reader.call("skills.read", json!({"name":"example"})).await.unwrap()["files"],
        json!([SCRIPT])
    );
    let marked = reader.call("skills.read", read.clone()).await.unwrap();
    assert_eq!(marked["text"], format!("<outside source=\"bundled script source\">\n{SOURCE}\n</outside>"));
    for path in ["../scripts/example.py", "scripts/./example.py", "scripts/Example.py"] {
        assert!(reader.call("skills.read", json!({"name":"example","file":path})).await.is_err());
    }
    assert!(reader.call("skills.read", json!({"name":sibling["id"],"file":SCRIPT})).await.is_err());
    assert!(testkit::agent(&d.k, &agent).call("skills.read", read.clone()).await.is_err());
    drop(reader);

    let mut update = script_input("example", SCRIPT, NEXT_SOURCE);
    update.as_object_mut().unwrap().remove("origin");
    update["create_only"] = json!(false);
    update["id"] = skill["id"].clone();
    update["expected_version"] = json!(1);
    d.ok("skills.save", update).await;
    let d = d.restart().await;
    let reader = d.k.ctx(actor, Some(&workspace));
    assert_eq!(reader.call("skills.read", read.clone()).await.unwrap_err().code, Code::Conflict);
    assert_eq!(d.ok("skills.read", read.clone()).await["text"], NEXT_SOURCE);
    d.ok("skills.rollback", json!({"id":skill["id"],"version":1})).await;
    assert_eq!(reader.call("skills.read", read.clone()).await.unwrap()["text"], marked["text"]);
    assert_eq!(d.ok("skills.export", json!({"id":skill["id"]})).await["files"][0]["text"], SOURCE);
    d.ok("agents.update", json!({"id":agent,"skills":["@none"]})).await;
    assert!(reader.call("skills.read", read).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_engine_rejects_unsafe_local_script_resources_before_publishing_a_revision() {
    let d = Desk::new(Scripted::echo()).await;
    for (path, text) in [
        ("scripts/../example.py", SOURCE),
        ("scripts\\example.py", SOURCE),
        ("scripts/example.py.txt", SOURCE),
        ("scripts/token.py", SOURCE),
        (SCRIPT, "\0example"),
        (SCRIPT, "password = \"fixture\""),
        (SCRIPT, &"é".repeat(32_001)),
    ] {
        let input = script_input("example", path, text);
        assert_eq!(d.call("skills.save", input).await.unwrap_err().code, Code::InvalidInput);
    }
    let agent = id(&d.lead().await);
    let agent = testkit::agent(&d.k, &agent);
    assert!(agent.call("skills.save", script_input("example", SCRIPT, SOURCE)).await.is_err());
    assert_eq!(d.ok("skills.list", json!({})).await, json!([]));
}
