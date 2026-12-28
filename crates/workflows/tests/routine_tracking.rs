//! The scheduler, not a manual start or a model, owns the per-item baseline.
mod common;
use chausar_kernel::{Code, HOUR, testkit};
use common::Bench;
use serde_json::{Value, json};
use std::sync::atomic::Ordering::SeqCst;

fn routine() -> Value {
    json!({"title":"Reconnect","schedule":{"every":"1h"},
           "check":{"op":"connectors.list","look_at":"connectors","track":["id","connected"],
                    "only_if":"matches","where":[{"field":"connected","op":"is_true"}]},
           "do":{"prompt":"Report a new connection."}})
}

async fn tick(b: &Bench, connected: bool, outcomes: &[&str]) {
    b.w.signed_in.store(connected, SeqCst);
    b.k.clock().advance(HOUR);
    testkit::eventually("scheduled item check", || {
        b.sql("SELECT outcome FROM routine_log WHERE source='schedule' ORDER BY id") == outcomes
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn learns_quietly_and_tracks_the_return_to_a_matching_value() {
    let b = Bench::new().await;
    b.w.signed_in.store(true, SeqCst);
    let r = b.op("routines.save", routine()).await;
    assert_eq!(r["check"]["track"], json!(["id", "connected"]));
    assert_eq!(b.sql("SELECT seen IS NULL FROM routines"), ["1"]);
    tick(&b, true, &["quiet"]).await;
    let first = b.sql("SELECT seen FROM routines");
    assert!(!first[0].contains("mailer"));
    tick(&b, false, &["quiet", "quiet"]).await;
    let second = b.sql("SELECT seen FROM routines");
    assert_ne!(first, second);
    assert!(b.w.asked.lock().unwrap().is_empty());

    *b.w.answers.lock().unwrap() = vec![json!({"text":"Connected."}); 2];
    b.w.signed_in.store(true, SeqCst);
    b.op("routines.run_now", json!({"id":r["id"]})).await;
    testkit::eventually("manual run finished", || {
        b.sql("SELECT outcome FROM routine_log WHERE source='manual'") == ["done"]
    })
    .await;
    assert_eq!(b.sql("SELECT seen FROM routines"), second);
    tick(&b, true, &["quiet", "quiet", "done"]).await;
    tick(&b, true, &["quiet", "quiet", "done", "quiet"]).await;
    assert_eq!(b.w.asked.lock().unwrap().len(), 2);
    assert_eq!(b.sql("SELECT seen FROM routines"), first);

    let mut edit = routine();
    edit["id"] = r["id"].clone();
    edit["check"]["track"] = json!(["id"]);
    b.op("routines.save", edit).await;
    assert_eq!(b.sql("SELECT seen IS NULL FROM routines"), ["1"]);
    tick(&b, true, &["quiet", "quiet", "done", "quiet", "quiet"]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn tracking_rejects_invalid_fields_and_incompatible_checks() {
    let b = Bench::new().await;
    for check in [
        json!({"op":"shop.items","track":[""]}),
        json!({"op":"shop.items","track":["name","name"]}),
        json!({"op":"shop.items","track":["name","n..value"]}),
        json!({"op":"shop.items","track":["name"],"only_if":"not_empty"}),
        json!({"op":"shop.items","track":["name"],"script":{"path":"a.js"}}),
    ] {
        let mut body = routine();
        body["check"] = check;
        assert_eq!(b.owner().call("routines.save", body).await.unwrap_err().code, Code::InvalidInput);
    }
    assert_eq!(b.sql("SELECT count(*) FROM routines"), ["0"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_read_permission_cannot_act_and_recovery_learns_again() {
    let b = Bench::new().await;
    let mut body = routine();
    body["check"] = json!({"op":"shop.door","track":["id"]});
    b.op("routines.save", body).await;
    tick(&b, false, &["quiet"]).await;
    b.w.turned.store(true, SeqCst);
    tick(&b, false, &["quiet", "failed"]).await;
    assert_eq!(b.sql("SELECT seen IS NULL FROM routines"), ["1"]);
    b.w.turned.store(false, SeqCst);
    tick(&b, false, &["quiet", "failed", "quiet"]).await;
    assert_eq!(b.sql("SELECT state || ' ' || failures FROM routines"), ["active 0"]);
    assert!(b.w.done().is_empty() && b.w.asked.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owner_sees_the_identity_fields_and_conditions_before_agreeing() {
    let b = Bench::new().await;
    let agent = testkit::agent(&b.k, "agt_check");
    let err = agent.call("routines.save", routine()).await.unwrap_err();
    assert_eq!(err.code, Code::ApprovalRequired);
    let facts = &b.sql("SELECT facts FROM approvals")[0];
    let facts: Value = serde_json::from_str(facts).unwrap();
    let shown =
        facts["shown"].as_array().unwrap().iter().find(|line| line["label"] == "Tracked items").unwrap();
    let words = shown["text"].as_str().unwrap();
    for detail in ["connectors", "id", "connected", "is_true"] {
        assert!(words.contains(detail), "{words}");
    }
    assert!(b.sql("SELECT id FROM routines").is_empty());
}
