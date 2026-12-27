//! An owner can teach from finished work without making their conversation a skill.
mod common;
use chausar_kernel::{Actor, Code, MINUTE, Role, testkit::eventually};
use chausar_providers::testkit::{Scripted, Step, answer, call, data};
use common::*;
use serde_json::{Value, json};
use std::time::Duration;

async fn finish(d: &Desk, conv: &str, words: &str) -> String {
    let run = text(&d.say(conv, words).await, "run_id");
    d.until(&run, "done").await;
    run
}

async fn level(d: &Desk, expected: &str, level: &str) {
    d.ok("skills.set_learning", json!({"expected":expected,"level":level})).await;
}

async fn original(d: &Desk) -> Value {
    d.ok("skills.save",json!({
        "skill_md":"---\nname: label-orders\ndescription: Prepare orders\nlicense: private\n---\nSeal the tray.",
        "files":[{"path":"order.txt","text":"Count the trays"}]
    })).await
}

#[tokio::test(flavor = "multi_thread")]
async fn only_an_owner_can_teach_the_reviewed_revision_and_no_reply_or_permission_is_copied() {
    let d = Desk::new(Scripted::echo()).await;
    let c = d.chat().await;
    let prior = original(&d).await;
    let actor = d.lead().await;
    let run = finish(&d, &c, "Private example about a customer").await;
    let hints = d.ok("skills.lessons", json!({"id":c})).await;
    let update = json!({"conversation_id":c,"message_id":hints[0]["message_id"],"rule":"Check the date.",
        "target":{"kind":"update","id":prior["id"],"version":1}});
    for who in [
        Actor::Person { device_id: "member".into(), role: Role::Member },
        Actor::Agent { agent_id: id(&actor), run_id: run },
    ] {
        let ctx = d.k.ctx(who, d.owner().workspace().ok());
        assert!(ctx.call("skills.teach", update.clone()).await.is_err());
        assert!(ctx.call("skills.lessons", json!({"id":c})).await.is_err());
        assert!(
            ctx.call("skills.set_learning", json!({"expected":"suggest","level":"manual"})).await.is_err()
        );
    }
    let mut other = update.clone();
    other["conversation_id"] = json!(d.chat().await);
    assert!(d.call("skills.teach", other).await.is_err());
    for rule in ["{{name}}", "password: invented-only"] {
        let mut bad = update.clone();
        bad["rule"] = json!(rule);
        assert!(d.call("skills.teach", bad).await.is_err());
    }
    level(&d, "suggest", "off").await;
    assert!(d.call("skills.teach", update.clone()).await.is_err());
    assert_eq!(d.ok("skills.lessons", json!({"id":c})).await, json!([]));
    assert!(d.call("skills.set_learning", json!({"expected":"suggest","level":"manual"})).await.is_err());
    level(&d, "off", "manual").await;
    let saved = d.ok("skills.teach", update.clone()).await;
    assert_eq!(saved["current"]["body"], "Seal the tray.\n\nCheck the date.");
    assert_eq!(saved["current"]["meta"]["license"], "private");
    assert_eq!(saved["current"]["files"], prior["current"]["files"]);
    assert_eq!(saved["current"]["runs"], json!([]));
    assert!(!saved.to_string().contains("Private example"));
    assert_eq!(d.call("skills.teach", update).await.unwrap_err().code, Code::Conflict);
    let back = d.ok("skills.rollback", json!({"id":saved["id"],"version":1})).await;
    assert_eq!(back["current"]["body"], "Seal the tray.");
    let same = d.lead().await;
    for key in ["tools", "skills", "autonomy"] {
        assert_eq!(same[key], actor[key]);
    }
    assert_eq!(d.brain.seen().len(), 1);
}

fn scripted() -> std::sync::Arc<Scripted> {
    Scripted::replying(|s| {
        if s.system.contains("You look back at finished work") {
            return vec![
                Step::Pause(Duration::from_millis(350)),
                data(json!({
                    "memories":[{"kind":"fact","text":"Delivery uses a receipt.","subject":null,"quote":null}],
                    "skill":{"name":"label-orders","description":"Replace the whole procedure","body":"Check the date.","why":"Daily work."}
                })),
            ];
        }
        let note = |step| call("fixture.note", json!({"text":format!("private tool input {step}")}));
        vec![
            call("skills.read", json!({"name":"label-orders"})),
            note(1),
            note(2),
            note(3),
            note(4),
            answer("Ready."),
        ]
    })
}

async fn wait_review(d: &Desk) {
    eventually("background review to begin", || {
        d.brain.seen().iter().any(|s| s.system.contains("You look back at finished work"))
    })
    .await;
}
async fn settle(d: &Desk) {
    eventually("background review to finish", || {
        let pending = d.k.db().read(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM jobs WHERE kind='agents.learn' AND state IN ('queued','running','waiting') AND error IS NULL",
                [], |r|r.get::<_,u32>(0),
            )?)
        }).unwrap();
        pending == 0
    }).await;
    let failure =
        d.k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT group_concat(error) FROM jobs WHERE kind='agents.learn' AND state!='done'",
                    [],
                    |r| r.get::<_, Option<String>>(0),
                )?)
            })
            .unwrap();
    assert_eq!(failure, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_owner_turns_reviewed_while_on_can_teach_and_the_old_file_and_metadata_survive() {
    let d = Desk::new(scripted()).await;
    let agent = d.review_agent().await;
    d.allow_reviews(&agent, 10, false).await;
    let old = original(&d).await;
    let c = d.chat().await;
    finish(&d, &c, "Private old turn before disabling").await;
    level(&d, "suggest", "manual").await;
    d.clock.advance(11 * MINUTE);
    settle(&d).await;
    finish(&d, &c, "Private old turn while disabled").await;
    assert!(!d.brain.seen().iter().any(|s| s.system.contains("You look back at finished work")));
    level(&d, "manual", "suggest").await;
    let run = finish(&d, &c, "Pack the delivery").await;
    d.clock.advance(11 * MINUTE);
    wait_review(&d).await;
    let prompt = d.brain.last().unwrap().text();
    assert!(!prompt.contains("Private old turn") && !prompt.contains("private tool input"));
    settle(&d).await;
    let updated = d.ok("skills.get", json!({"id":old["id"]})).await;
    assert_eq!(updated["current"]["version"], 1);
    let p = &updated["proposed"];
    assert_eq!(p["runs"], json!([run]));
    assert_eq!(p["files"], old["current"]["files"]);
    assert_eq!(p["meta"], old["current"]["meta"]);
    assert_eq!(p["body"], "Seal the tray.\n\nCheck the date.");
    let hints = d.ok("skills.lessons", json!({"id":c})).await;
    let m = &hints.as_array().unwrap().iter().find(|h| h["proposed"] == json!([old["id"]])).unwrap()["message_id"];
    let req = json!({"conversation_id":c,"message_id":m,"rule":"New change","target":{"kind":"update","id":old["id"],"version":1}});
    assert_eq!(d.call("skills.teach", req).await.unwrap_err().code, Code::Conflict);
    assert_eq!(d.ok("skills.get", json!({"id":old["id"]})).await["proposed"], *p);
}

#[tokio::test(flavor = "multi_thread")]
async fn switching_off_during_review_invalidates_the_answer_even_after_reenabling() {
    let d = Desk::new(scripted()).await;
    let agent = d.review_agent().await;
    d.allow_reviews(&agent, 10, false).await;
    let old = original(&d).await;
    let c = d.chat().await;
    finish(&d, &c, "Pack the delivery").await;
    d.clock.advance(11 * MINUTE);
    wait_review(&d).await;
    level(&d, "suggest", "off").await;
    level(&d, "off", "suggest").await;
    settle(&d).await;
    let skill = d.ok("skills.get", json!({"id":old["id"]})).await;
    assert!(skill["proposed"].is_null());
    assert!(d.ok("memory.list", json!({})).await.as_array().unwrap().is_empty());
}
