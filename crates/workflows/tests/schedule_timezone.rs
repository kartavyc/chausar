//! Clock moves are scoped, reviewed edits to future occurrences.
mod common;

use chausar_kernel::{Autonomy, Code, testkit};
use common::*;
use serde_json::{Value, json};

fn time(iso: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(iso).unwrap().timestamp_millis()
}

async fn review(b: &Bench, change: &Value) -> Value {
    b.op("routines.week", json!({"from": b.k.now(), "device_timezone_change": change})).await
        ["timezone_review"]
        .clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_clock_move_needs_the_owner_and_preserves_the_dst_rules() {
    let b = Bench::new().await;
    b.set_clock(time("2026-03-07T14:00:00Z"));
    let r = b
        .op(
            "routines.save",
            json!({
                "title":"Review the press", "do":{"op":"shop.items"}, "catch_up":"skip",
                "schedule":{"at":"2026-03-08T02:30", "timezone":"Europe/Paris"}
            }),
        )
        .await;
    let workflow = b
        .live(json!({
            "nodes":[node("clock","trigger",json!({
                "on":"schedule", "schedule":{"cron":"30 2 * * *", "timezone":"Europe/Paris"},
                "catch_up":"skip"
            })), node("done","end",json!({}))],
            "edges":lines("clock>done")
        }))
        .await;
    let change = json!({"from":"Europe/Paris", "to":"America/New_York"});
    let shown = review(&b, &change).await;
    let schedules = shown["schedules"].as_array().unwrap();
    assert_eq!(schedules.len(), 2);
    for item in schedules {
        assert_eq!(item["before"], time("2026-03-08T01:30:00Z"));
        assert_eq!(item["after"], time("2026-03-08T07:00:00Z"));
    }
    let input = json!({"change":change, "revision":shown["revision"]});
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        b.w.levels.lock().unwrap().insert("agt_reader".into(), level);
        assert!(
            testkit::agent(&b.k, "agt_reader").call("routines.move_timezone", input.clone()).await.is_err()
        );
    }
    assert_eq!(review(&b, &change).await, shown);
    assert_eq!(b.op("routines.move_timezone", input.clone()).await, 2);
    assert_eq!(b.owner().call("routines.move_timezone", input).await.unwrap_err().code, Code::Conflict);
    let saved = b.op("routines.get", json!({"id":r["id"]})).await;
    assert_eq!(saved["schedule"]["at"], r["schedule"]["at"]);
    assert_eq!(saved["schedule"]["timezone"], "America/New_York");
    assert_eq!(saved["catch_up"], "skip");
    assert_eq!(saved["next_at"], time("2026-03-08T07:00:00Z"));
    let saved = b.op("workflows.get", json!({"id":workflow})).await;
    assert_eq!(saved["next_at"], time("2026-03-08T07:00:00Z"));
    assert!(b.sql("SELECT id FROM workflow_runs").is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_one_off_that_has_passed_on_the_new_clock_cannot_be_moved() {
    let b = Bench::new().await;
    b.set_clock(time("2026-11-01T00:00:00Z"));
    let r = b
        .op(
            "routines.save",
            json!({
                "title":"Review the parcel", "do":{"op":"shop.items"},
                "schedule":{"at":"2026-11-01T01:30", "timezone":"America/New_York"}
            }),
        )
        .await;
    let change = json!({"from":"America/New_York", "to":"UTC"});
    let shown = review(&b, &change).await;
    assert_eq!(shown["schedules"][0]["before"], time("2026-11-01T05:30:00Z"));
    assert_eq!(shown["schedules"][0]["after"], time("2026-11-01T01:30:00Z"));
    b.set_clock(time("2026-11-01T02:00:00Z"));
    let input = json!({"change":change, "revision":shown["revision"]});
    assert_eq!(b.owner().call("routines.move_timezone", input).await.unwrap_err().code, Code::Conflict);
    assert_eq!(b.op("routines.get", json!({"id":r["id"]})).await["schedule"], r["schedule"]);
    assert!(b.sql("SELECT id FROM workflow_runs").is_empty());
}
