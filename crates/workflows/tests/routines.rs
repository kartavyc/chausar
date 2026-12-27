//! Routines: looking first, failing quietly, and the owner's calendar.

mod common;
use chausar_kernel::{HOUR, testkit};
use common::*;
use serde_json::{Value, json};

async fn log(b: &Bench, id: &Value) -> Vec<String> {
    let h = b.op("routines.history", json!({"id": id, "days": 365})).await;
    h.as_array().unwrap().iter().rev().map(|l| l["outcome"].as_str().unwrap().to_string()).collect()
}
async fn outcomes(b: &Bench, id: &Value, want: &[&str]) {
    let start = std::time::Instant::now();
    loop {
        let have = log(b, id).await;
        if have == want {
            return;
        }
        assert!(
            start.elapsed().as_secs() < 5,
            "{have:?} is not {want:?}: {:?}",
            b.sql("SELECT coalesce(note,'') FROM routine_log")
        );
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_quiet_check_wakes_no_model() {
    let b = Bench::new().await;
    let r = b
        .op("routines.save", json!({"title": "Watch", "schedule": {"every": "1h"}, "check": {"op": "shop.items", "look_at": "items", "only_if": "changed"}, "do": {"prompt": "Tell me what changed"}}))
        .await;
    assert_eq!(r["state"], "active");
    assert_eq!(r["next_at"], testkit::START + HOUR);
    *b.w.answers.lock().unwrap() = vec![json!({"text": "Nothing new."})];
    b.k.clock().advance(HOUR + 1);
    // The first look is new, so it works. The agent had nothing to say.
    outcomes(&b, &r["id"], &["nothing_new"]).await;
    assert_eq!(b.w.asked.lock().unwrap().len(), 1);
    let asked = b.w.asked.lock().unwrap()[0].clone();
    assert_eq!(asked["context"][0]["name"], "item 0", "it gets what the check found");
    b.k.clock().advance(HOUR);
    outcomes(&b, &r["id"], &["nothing_new", "quiet"]).await;
    assert_eq!(b.w.asked.lock().unwrap().len(), 1, "no model for nothing");
    b.op("routines.pause", json!({"id": r["id"]})).await;
    b.k.clock().advance(5 * HOUR);
    tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
    assert_eq!(log(&b, &r["id"]).await.len(), 2);
    let r = b.op("routines.resume", json!({"id": r["id"]})).await;
    assert_eq!(r["next_at"], b.k.now() + HOUR, "it counts from now");
}

#[tokio::test(flavor = "multi_thread")]
async fn trouble_is_told_once_and_then_it_slows_down() {
    let b = Bench::new().await;
    let r = b
        .op(
            "routines.save",
            json!({"title": "Broken", "schedule": {"every": "5m"}, "do": {"op": "shop.broken"}}),
        )
        .await;
    let mut gaps = vec![];
    for n in 1..=5 {
        let next = b.op("routines.get", json!({"id": r["id"]})).await["next_at"].as_i64().unwrap();
        gaps.push((next - b.k.now()) / 60_000);
        b.set_clock(next + 1);
        outcomes(&b, &r["id"], &vec!["failed"; n]).await;
    }
    assert_eq!(gaps[..2], [5, 4], "{gaps:?}");
    assert!(gaps.windows(2).skip(1).all(|g| g[1] > g[0]), "further and further apart: {gaps:?}");
    assert_eq!(b.sql("SELECT count(*) FROM events WHERE topic='routines' AND kind='trouble'"), ["1"]);
    let now = b.op("routines.get", json!({"id": r["id"]})).await;
    assert_eq!((now["state"].as_str(), now["failures"].as_i64()), (Some("failing"), Some(5)));
    assert_eq!(now["last"]["note"], "This can never work.");
    // Mended, it goes back to its own rhythm.
    b.op(
        "routines.save",
        json!({"id": r["id"], "title": "Fine", "schedule": {"every": "5m"}, "do": {"op": "shop.items"}}),
    )
    .await;
    b.op("routines.run_now", json!({"id": r["id"]})).await;
    testkit::eventually("it recovers", || b.sql("SELECT state||' '||failures FROM routines") == ["active 0"])
        .await;
    let next = b.op("routines.get", json!({"id": r["id"]})).await["next_at"].as_i64().unwrap();
    assert!(next - b.k.now() <= 5 * 60_000);
}

#[tokio::test(flavor = "multi_thread")]
async fn once_means_once() {
    let b = Bench::new().await;
    let r = b.op("routines.save", json!({"title": "Remind", "schedule": {"at": "2026-01-05T15:00"}, "do": {"op": "shop.put", "input": {"text": "now"}}})).await;
    b.k.clock().advance(5 * HOUR + 1);
    outcomes(&b, &r["id"], &["done"]).await;
    assert_eq!(b.op("routines.get", json!({"id": r["id"]})).await["state"], "finished");
    assert_eq!(b.w.done(), ["put now"]);
    let e = b
        .owner()
        .call(
            "routines.save",
            json!({"title": "Late", "schedule": {"at": "2025-01-05T15:00"}, "do": {"op": "shop.items"}}),
        )
        .await
        .unwrap_err();
    assert!(e.message.contains("passed"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_standing_rule_is_the_owners_to_make() {
    let b = Bench::new().await;
    let a = testkit::agent(&b.k, "a");
    let body = json!({"title": "Mine", "schedule": {"every": "1d"}, "do": {"op": "shop.items"}});
    assert_eq!(
        a.call("routines.save", body.clone()).await.unwrap_err().code,
        chausar_kernel::Code::ApprovalRequired
    );
    let mut off = body;
    off["paused"] = json!(true);
    let r = a.call("routines.save", off).await.unwrap();
    assert_eq!((r["state"].as_str(), r["next_at"].as_i64()), (Some("paused"), None));
    assert_eq!(
        a.call("routines.resume", json!({"id": r["id"], "hash": r["hash"]})).await.unwrap_err().code,
        chausar_kernel::Code::ApprovalRequired
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_week_shows_what_was_and_what_comes() {
    let b = Bench::new().await;
    let r = b
        .op(
            "routines.save",
            json!({"title": "Daily", "schedule": {"cron": "0 12 * * *"}, "do": {"op": "shop.items"}}),
        )
        .await;
    b.k.clock().advance(3 * HOUR);
    outcomes(&b, &r["id"], &["done"]).await;
    let w = b.op("routines.week", json!({"from": testkit::START - 10 * HOUR, "days": 7})).await;
    let text = w.to_string();
    assert!(text.contains("done"), "{text}");
    assert_eq!(text.matches("Daily").count(), 7, "{text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_look_that_cannot_work_is_refused_when_saving() {
    let b = Bench::new().await;
    let e = b
        .owner()
        .call("routines.save", json!({"title": "Watch", "schedule": {"every": "1h"}, "check": {"op": "shop.broken", "only_if": "changed"}, "do": {"prompt": "Tell me"}}))
        .await
        .unwrap_err();
    assert!(!e.message.is_empty());
    assert_eq!(b.sql("SELECT count(*) FROM routines"), ["0"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn two_check_in_windows_do_not_create_two_daily_runs_or_restart_paused_work() {
    let b = Bench::new().await;
    let mut input = json!({"title":"Morning","only_if_new":true,"schedule":{"cron":"10 0 * * 1-5", "timezone":"Asia/Kolkata"},"do":{"prompt":"Review overdue work"},"catch_up":"skip","quiet":true});
    let first = b.owner();
    let second = b.owner();
    let (one, two) =
        tokio::join!(first.call("routines.save", input.clone()), second.call("routines.save", input.clone()));
    assert_ne!(one.is_ok(), two.is_ok());
    let saved = one.or(two).unwrap();
    let preview = b.op("routines.schedule_preview", input["schedule"].clone()).await;
    assert_eq!(saved["next_at"], preview["next"][0]);
    assert_eq!(saved["next_at"].as_i64().unwrap() % (24 * HOUR), 18 * HOUR + 40 * 60_000);
    assert_eq!(b.op("routines.list", json!({})).await.as_array().unwrap().len(), 1);
    let id = &saved["id"];
    b.op("routines.pause", json!({"id":id})).await;
    input["title"] = json!("New title");
    let e = b.owner().call("routines.save", input.clone()).await.unwrap_err();
    assert_eq!(e.message, "This routine is already on the list.");
    assert_eq!(b.op("routines.get", json!({"id":id})).await["state"], "paused");
    b.op("routines.remove", json!({"id":id})).await;
    assert_ne!(b.op("routines.save", input).await["id"], *id);
}

#[tokio::test(flavor = "multi_thread")]
async fn calendar_keeps_local_midnights_through_short_and_long_weeks() {
    let b = Bench::new().await;
    for clock in ["0 0 * * *", "59 23 * * *"] {
        b.op("routines.save",json!({"title":clock,"schedule":{"cron":clock,"timezone":"America/New_York"},"do":{"op":"shop.items"}})).await;
    }
    for (monday, hours) in [("2026-03-02T00:00:00-05:00", 167), ("2026-10-26T00:00:00-04:00", 169)] {
        let start = chrono::DateTime::parse_from_rfc3339(monday).unwrap().timestamp_millis();
        let week = b
            .op("routines.week", json!({"from":start+4*24*HOUR,"calendar_timezone":"America/New_York"}))
            .await;
        let entries = week["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 14, "{week}");
        assert_eq!(entries.first().unwrap()["at"], start);
        assert_eq!(entries.last().unwrap()["at"], start + hours * HOUR - 60_000);
    }
    for bad in [
        json!({"from":i64::MAX}),
        json!({"from":i64::MIN,"calendar_timezone":"UTC"}),
        json!({"from":testkit::START,"calendar_timezone":"nowhere"}),
    ] {
        assert!(b.owner().call("routines.week", bad).await.is_err());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn scheduled_workflow_changes_from_planned_to_one_real_run_at_its_due_time() {
    let b = Bench::new().await;
    let id=b.live(json!({"nodes":[node("clock","trigger",json!({"on":"schedule","schedule":{"cron":"0 12 * * *"}})),node("end","end",json!({}))],"edges":lines("clock>end")})).await;
    let query = json!({"from":testkit::START,"calendar_timezone":"Asia/Kolkata"});
    let before = b.op("routines.week", query.clone()).await;
    let first = &before["entries"][0];
    assert_eq!(first["workflow_id"], id);
    assert!(first["trigger_id"].is_string() && first["outcome"].is_null());
    b.k.clock().advance(2 * HOUR);
    testkit::eventually("clock workflow completed", || b.sql("SELECT state FROM workflow_runs") == ["done"])
        .await;
    let after = b.op("routines.week", query).await;
    assert_eq!(after["entries"].as_array().unwrap().len(), 7, "{after}");
    assert_eq!(after["entries"][0]["trigger_id"], first["trigger_id"]);
    assert_eq!(after["entries"][0]["at"], first["at"]);
    assert_eq!(after["entries"][0]["outcome"], "done");
    assert!(after["entries"][0]["run_id"].is_string());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_past_busy_day_counts_more_than_four_hundred_without_loading_every_row() {
    let b = Bench::new().await;
    let r = b
        .op(
            "routines.save",
            json!({"title":"Busy","paused":true,"schedule":{"every":"1m"},"do":{"op":"shop.items"}}),
        )
        .await;
    b.k.db()
        .write(|tx| {
            tx.execute(
                "WITH RECURSIVE times(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM times WHERE i<701)
            INSERT INTO routine_log(routine_id,due_at,at,outcome,source)
            SELECT ?1,?2-i*60000,?2-i*60000,'done','schedule' FROM times",
                chausar_kernel::rusqlite::params![r["id"].as_str().unwrap(), testkit::START],
            )?;
            Ok(())
        })
        .unwrap();
    let busy = b.op("routines.week", json!({"from":testkit::START-24*HOUR,"days":1})).await;
    assert_eq!(busy["frequent"][0]["times"], 701);
    assert_eq!(busy["entries"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_editor_must_reread_after_a_rename_or_pause_even_with_the_same_body_and_clock() {
    let b = Bench::new().await;
    let mut body =
        json!({"title":"Daily plan","schedule":{"every":"1h"},"do":{"prompt":"Review the backlog"}});
    let saved = b.op("routines.save", body.clone()).await;
    let id = &saved["id"];
    let get = json!({"id":id});
    let first = b.op("routines.get", get.clone()).await;
    assert!(first["revision"].is_string());
    let stale = json!({"id":id,"expected":first["revision"]});
    body["id"] = id.clone();
    body["title"] = json!("Team plan");
    body["expected"] = first["revision"].clone();
    b.op("routines.save", body.clone()).await;
    let second = b.op("routines.get", get.clone()).await;
    assert_eq!(second["hash"], first["hash"]);
    assert_ne!(second["revision"], first["revision"]);
    body["title"] = json!("Unreviewed");
    for (name, input) in [
        ("routines.save", body.clone()),
        ("routines.pause", stale.clone()),
        ("routines.remove", stale.clone()),
        ("routines.run_now", stale.clone()),
    ] {
        let e = b.owner().call(name, input).await.unwrap_err();
        assert_eq!(e.message, "It was changed since you looked at it.");
    }
    let seen = json!({"id":id, "expected":second["revision"], "hash":second["hash"]});
    b.op("routines.pause", json!({"id":id, "expected":second["revision"]})).await;
    b.owner().call("routines.resume", seen).await.unwrap_err();
    let third = b.op("routines.get", get).await;
    assert_eq!(third["state"], "paused");
    assert_eq!(third["title"], "Team plan");
    assert!(b.w.asked.lock().unwrap().is_empty());
    b.op("routines.remove", json!({"id":id,"expected":third["revision"]})).await;
}
