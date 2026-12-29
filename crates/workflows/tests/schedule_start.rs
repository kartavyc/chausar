//! Manual and automatic starts share a clock but do not consume one another's occurrences.
mod common;
use chausar_kernel::{Code, HOUR, testkit};
use common::*;
use serde_json::{Value, json};

fn scheduled(skip: Option<bool>) -> Value {
    let mut config = json!({"on":"schedule","schedule":{"every":"2h","timezone":"America/New_York"}});
    if let Some(v) = skip {
        config["skip_if_running"] = json!(v);
    }
    json!({
        "nodes":[node("clock","trigger",config),
            node("proof","human",json!({"question":"Ready?", "choices":[{"id":"yes","label":"Ready"}]})),
            node("done","end",json!({}))],
        "edges":lines("clock>proof, proof.yes>done")
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn manual_schedule_uses_this_time_and_keeps_the_next_automatic_occurrence() {
    let b = Bench::new().await;
    let id = b.live(scheduled(Some(true))).await;
    let first = b.op("workflows.get", json!({"id":id})).await;
    let example = json!({"scheduled_for":"example", "started_at":"stale", "missed": 14, "reference":"desk"});
    let live = b.op("workflows.run", json!({"id":id,"expected_hash":first["hash"],"input":example})).await;
    let data = &live["input"];
    assert_eq!(data["timezone"], "America/New_York");
    assert_eq!(data["started_at"], "2026-01-04T23:30:00-05:00");
    assert_eq!(data["scheduled_for"], data["started_at"]);
    assert_eq!(data["started_at_utc"], "2026-01-05T04:30:00+00:00");
    assert_eq!(data["scheduled_for_utc"], data["started_at_utc"]);
    assert_eq!(data["missed"], 0);
    assert_eq!(data["reference"], "desk");
    let trial = b.op("workflows.run", json!({"id":id,"dry_run":true,"input":example})).await;
    assert_eq!(trial["input"], example);
    assert_eq!(b.op("workflows.get", json!({"id":id})).await["next_at"], first["next_at"]);
    assert!(b.sql("SELECT key FROM workflow_fires").is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn skipped_while_waiting_is_visible_and_the_next_time_can_still_run() {
    let b = Bench::new().await;
    // Individual calendar rows are shown for up to four occurrences per day.
    let mut def = scheduled(Some(true));
    def["nodes"][0]["config"]["schedule"]["every"] = json!("6h");
    let id = b.live(def).await;
    let run = b.run(&id, json!({})).await;
    b.until(&run, &["waiting"]).await;
    b.k.clock().advance(6 * HOUR);
    testkit::eventually("skipped trigger", || {
        b.sql("SELECT note FROM workflow_fires") == ["an earlier run was still going"]
    })
    .await;
    let query = json!({"workflow_id":id,"include_skips":true});
    let history = b.op("workflows.runs", query).await;
    assert_eq!(history["runs"].as_array().unwrap().len(), 1);
    assert_eq!(history["skipped"], json!([{"at":testkit::START+6*HOUR,"reason":"busy"}]));
    let week = b.op("routines.week", json!({"from":testkit::START,"days":1})).await;
    assert_eq!(week["entries"][0]["outcome"], "skipped");
    assert!(b.op("workflows.runs", json!({"include_skips":true})).await["skipped"].is_null());
    assert!(b.op("workflows.runs",json!({"workflow_id":id,"include_skips":true, "states":["done"]})).await["skipped"].is_null());
    b.op("workflows.run_cancel", json!({"id":run})).await;
    b.until(&run, &["cancelled"]).await;
    b.k.clock().advance(6 * HOUR);
    testkit::eventually("next automatic start", || b.sql("SELECT id FROM workflow_runs").len() == 2).await;
    assert_eq!(b.sql("SELECT count(*) FROM workflow_fires WHERE run_id IS NOT NULL"), ["1"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn previous_definitions_keep_their_behavior_and_edits_do_not_fire_or_reset_timers() {
    let b = Bench::new().await;
    let id = b.live(scheduled(None)).await;
    let first = b.op("workflows.get", json!({"id":id})).await;
    assert!(first["definition"]["nodes"][0]["config"].get("skip_if_running").is_none());
    let run = b.run(&id, json!({})).await;
    b.until(&run, &["waiting"]).await;
    b.k.clock().advance(2 * HOUR);
    testkit::eventually("old overlap rules", || b.sql("SELECT id FROM workflow_runs").len() == 2).await;
    let next = b.op("workflows.get", json!({"id":id})).await["next_at"].clone();
    b.k.clock().advance(HOUR);
    b.op("workflows.save", json!({"id":id,"definition":scheduled(Some(true))})).await;
    b.op("workflows.publish", json!({"id":id})).await;
    assert_eq!(next, b.op("workflows.get", json!({"id":id})).await["next_at"]);
    let stale =
        b.owner().call("workflows.run", json!({"id":id,"expected_hash":first["hash"]})).await.unwrap_err();
    assert_eq!(stale.code, Code::Conflict);
    assert_eq!(b.sql("SELECT count(*) FROM workflow_runs"), ["2"]);
    b.k.clock().advance(HOUR);
    testkit::eventually("new overlap policy", || {
        b.sql("SELECT note FROM workflow_fires WHERE run_id IS NULL") == ["an earlier run was still going"]
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn trial_does_not_block_the_real_timer_and_a_late_skip_has_a_reason() {
    let b = Bench::new().await;
    let mut def = scheduled(Some(true));
    def["nodes"][0]["config"]["catch_up"] = json!("skip");
    let id = b.live(def).await;
    let trial = b.op("workflows.run", json!({"id":id,"dry_run":true})).await;
    b.k.clock().advance(3 * HOUR);
    testkit::eventually("late skip", || b.sql("SELECT note FROM workflow_fires") == ["late"]).await;
    let history = b.op("workflows.runs", json!({"workflow_id":id,"include_skips":true})).await;
    assert_eq!(history["skipped"][0]["reason"], "late");
    assert_eq!(history["runs"], json!([]));
    b.k.clock().advance(HOUR);
    testkit::eventually("trial allowed the real start", || {
        b.sql("SELECT count(*) FROM workflow_runs WHERE mode='live'") == ["1"]
    })
    .await;
    assert_eq!(trial["mode"], "dry");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_workflow_tick_claimed_early_waits_again_and_republishing_keeps_the_next_one() {
    let b = Bench::new().await;
    let id = b.live(scheduled(Some(false))).await;
    let due = testkit::START + 2 * HOUR;
    // Simulate a worker waking before the instant in the tick's payload.
    // Leave the real trigger, payload and deduplication key alone.
    b.k.db()
        .write(|tx| Ok(tx.execute("UPDATE jobs SET run_at=? WHERE kind='workflows.tick'", [tx.now])?))
        .unwrap();
    b.k.clock().advance(1);
    testkit::eventually("same workflow tick rearmed", || {
        b.sql("SELECT run_at FROM jobs WHERE kind='workflows.tick' AND state='queued'") == [due.to_string()]
    })
    .await;
    assert!(b.sql("SELECT key FROM workflow_fires").is_empty());
    b.set_clock(due);
    testkit::eventually("one run", || b.sql("SELECT count(*) FROM workflow_runs") == ["1"]).await;
    b.set_clock(testkit::START);
    b.op("workflows.save", json!({"id":id,"definition":scheduled(Some(true))})).await;
    b.op("workflows.publish", json!({"id":id})).await;
    let next = b.op("workflows.get", json!({"id":id})).await;
    assert_eq!(next["next_at"], due + 2 * HOUR);
    assert_eq!(b.sql("SELECT key FROM workflow_fires"), [format!("at:{due}")]);
}

#[tokio::test]
async fn a_one_off_that_passed_during_review_does_not_replace_the_running_schedule() {
    let b = Bench::new().await;
    let id = b.live(scheduled(Some(true))).await;
    let active = b.op("workflows.get", json!({"id":id})).await;
    let mut def = scheduled(Some(true));
    def["nodes"][0]["config"]["schedule"] = json!({"at":"2026-01-05T10:30","timezone":"Asia/Kolkata"});
    let draft = b.op("workflows.save", json!({"id":id,"definition":def})).await;
    b.k.clock().advance(HOUR);
    let error = b.owner().call("workflows.publish", json!({"id":id,"hash":draft["hash"]})).await.unwrap_err();
    assert_eq!(error.code, Code::InvalidInput);
    assert_eq!(error.recovery.as_deref(), Some("Choose a later one."));
    let still_active = b.op("workflows.get", json!({"id":id})).await;
    assert_eq!(still_active["live_version"], active["live_version"]);
    assert_eq!(still_active["next_at"], active["next_at"]);
    assert!(b.sql("SELECT id FROM workflow_runs").is_empty());
}

#[tokio::test]
async fn preview_save_and_validation_agree_on_unusable_schedules() {
    let b = Bench::new().await;
    for schedule in
        [json!({"at":i64::MAX.to_string()}), json!({"cron":format!("0 9 * * *{}", " ".repeat(256))})]
    {
        for (op, input) in [
            ("routines.schedule_preview", schedule.clone()),
            ("routines.save", json!({"title":"Clock","schedule":schedule,"do":{"op":"shop.items"}})),
        ] {
            assert_eq!(b.owner().call(op, input).await.unwrap_err().code, Code::InvalidInput);
        }
        let mut def = scheduled(None);
        def["nodes"][0]["config"]["schedule"] = schedule;
        let valid = b.op("workflows.validate", json!({"definition":def})).await;
        assert_eq!(valid["ok"], false);
        assert_eq!(valid["problems"][0]["code"], "bad_schedule");
    }
    assert!(b.sql("SELECT id FROM routines").is_empty());
    let exact = b.op("routines.schedule_preview", json!({"every":"90s"})).await;
    assert_eq!(exact["words"], "Every 90 seconds");
    assert_eq!(exact["next"][0], b.k.now() + 90_000);
}

#[tokio::test(flavor = "multi_thread")]
async fn coincident_workflow_times_start_once_and_keep_the_next_time_after_restart() {
    let b = Bench::new().await;
    let mut def = scheduled(Some(true));
    // Monday at 10 in Kolkata. Both expressions match at 11, only one at noon.
    let schedule = json!({"crons":["0 11 * * 1-5","0 11,12 * * *"],"timezone":"Asia/Kolkata"});
    def["nodes"][0]["config"]["schedule"] = schedule.clone();
    let preview = b.op("routines.schedule_preview", schedule).await;
    let first = testkit::START + HOUR;
    assert_eq!(preview["next"][0], first);
    assert_eq!(preview["next"][1], first + HOUR);
    let id = b.live(def).await;
    b.set_clock(first);
    testkit::eventually("one waiting run", || {
        b.sql("SELECT count(*) FROM workflow_runs WHERE state='waiting'") == ["1"]
    })
    .await;
    let b = Bench { k: crash(&b.k, &b.w).await, w: b.w.clone() };
    assert_eq!(b.op("workflows.get", json!({"id":id})).await["next_at"], first + HOUR);
    b.k.clock().advance(HOUR);
    testkit::eventually("only noon skipped", || b.sql("SELECT count(*) FROM workflow_fires") == ["2"]).await;
    let history = b.op("workflows.runs", json!({"workflow_id": id,"include_skips":true})).await;
    assert_eq!(history["runs"].as_array().unwrap().len(), 1);
    assert_eq!(history["skipped"], json!([{"at":first+HOUR,"reason":"busy"}]));
    b.k.shutdown().await;
}
