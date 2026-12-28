//! One durable schedule, independent wall times and at most one run per instant.
mod common;

use chausar_kernel::{
    Code, DAY, HOUR, MINUTE,
    testkit::{self, START},
};
use chausar_workflows::schedule::Schedule;
use common::*;
use serde_json::{Value, json};

fn time(iso: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(iso).unwrap().timestamp_millis()
}

fn times() -> Value {
    // START is Monday at 10:00 in Kolkata. Two expressions cover Monday noon.
    json!({"crons":["30 16 * * *","0 12 * * 1-5","0 12 * * 1"],"timezone":"Asia/Kolkata"})
}

#[test]
fn legacy_forms_keep_their_serialization_and_a_list_checks_every_entry() {
    for old in [json!({"cron":"0 12 * * *"}), json!({"every":"2h"}), json!({"at":"2026-03-01T09:00"})] {
        let schedule: Schedule = serde_json::from_value(old.clone()).unwrap();
        schedule.check("UTC", START).unwrap();
        assert_eq!(serde_json::to_value(schedule).unwrap(), old);
        let mut mixed = old;
        mixed["crons"] = times()["crons"].clone();
        assert!(serde_json::from_value::<Schedule>(mixed).unwrap().check("UTC", START).is_err());
    }
    for invalid in [
        json!([]),
        json!(vec!["0 9 * * *"; 9]),
        json!(["0 9 * * *", " "]),
        json!(["0 9 * * *", "@once"]),
        json!(["0 9 * * *", "0 0 31 2 *"]),
        json!(["0 9 * * *", "*/2 * * * * *"]),
        json!([format!("0 12 * * *{}", " ".repeat(256))]),
    ] {
        let s: Schedule = serde_json::from_value(json!({"crons":invalid})).unwrap();
        assert!(s.check("UTC", START).is_err(), "{invalid}");
    }
    let s: Schedule = serde_json::from_value(json!({"crons":vec!["0 12 * * *"; 8]})).unwrap();
    s.check("Asia/Kolkata", START).unwrap();
    assert_eq!(s.between("Asia/Kolkata", START, START, START + DAY, 8).unwrap(), (vec![START + 2 * HOUR], 1));
}

#[test]
fn simultaneous_times_merge_across_clock_changes_and_long_sleeps() {
    let s: Schedule = serde_json::from_value(json!({
        "crons":["30 1 * * *","30 2 * * *","0 3 * * *"], "timezone":"America/New_York"
    }))
    .unwrap();
    for (day, expected) in
        [("2026-03-08", vec!["06:30", "07:00"]), ("2026-11-01", vec!["05:30", "07:30", "08:00"])]
    {
        let start = time(&format!("{day}T04:00:00Z"));
        let end = start + 5 * HOUR;
        let want: Vec<_> = expected.iter().map(|h| time(&format!("{day}T{h}:00Z"))).collect();
        let (slots, count) = s.between("UTC", start, start, end, 5).unwrap();
        assert_eq!(count, want.len());
        assert_eq!(slots, want);
        let mut t = start;
        for slot in slots {
            assert_eq!(s.next("UTC", start, t).unwrap(), Some(slot));
            t = slot;
        }
    }
    let busy: Schedule =
        serde_json::from_value(json!({"crons":["*/2 * * * *","1-59/2 * * * *","0 0 * * *"]})).unwrap();
    let last = START + 15_000 * MINUTE;
    assert_eq!(
        busy.between("UTC", START, START, last + 400, 3).unwrap(),
        (vec![last - 2 * MINUTE, last - MINUTE, last], 10_000)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_preview_calendar_and_restarted_tick_agree_on_the_same_slots() {
    let b = Bench::new().await;
    let noon = START + 2 * HOUR;
    let afternoon = START + 6 * HOUR + 30 * MINUTE;
    let preview = b.op("routines.schedule_preview", times()).await;
    assert_eq!(preview["next"], json!([noon, afternoon, noon + DAY, afternoon + DAY, noon + 2 * DAY]));
    let words = "Every day at 16:30 · Weekdays at 12:00 · Monday at 12:00";
    assert_eq!(preview["words"], words);
    let saved = b
        .op(
            "routines.save",
            json!({
                "title":"Stock", "schedule":times(), "ends_at":noon + DAY,
                "do":{"op":"shop.put","input":{"text":"counted"}}
            }),
        )
        .await;
    assert_eq!(saved["next_at"], noon);
    let row = b.op("routines.get", json!({"id":saved["id"]})).await;
    assert_eq!(row["reads"][0], format!("{words} (Asia/Kolkata)."));
    let week = b.op("routines.week", json!({"from":START})).await;
    assert_eq!(week["entries"].as_array().unwrap().len(), 2);
    assert_eq!(week["entries"][0]["at"], noon);
    assert_eq!(week["entries"][1]["at"], afternoon);

    let feed = b.k.ext::<chausar_server::RoutineCalendar>().unwrap();
    let ws = testkit::first_workspace(&b.k);
    let calendar = b.k.db().read(|db| (feed.0)(db, &ws, START)).unwrap();
    let dates: Vec<_> = calendar.lines().filter_map(|line| line.strip_prefix("DTSTART:")).collect();
    assert_eq!(dates, ["20260105T063000Z", "20260105T110000Z"]);
    assert!(b.w.done().is_empty());

    let b = Bench { k: crash(&b.k, &b.w).await, w: b.w };
    b.set_clock(afternoon);
    testkit::eventually("one catch-up", || b.sql("SELECT outcome FROM routine_log") == ["done"]).await;
    let history = b.op("routines.history", json!({"id":saved["id"]})).await;
    assert_eq!(history[0]["due_at"], afternoon);
    assert_eq!(history[0]["provenance"]["schedule"], times());
    assert_eq!(history[0]["provenance"]["missed"], 1);
    assert_eq!(b.w.done(), ["put counted"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_later_expression_changes_the_review_even_if_the_next_run_is_unchanged() {
    let b = Bench::new().await;
    let mut input = json!({"title":"Stock","schedule":times(),"do":{"op":"shop.items"},"paused":true});
    let saved = b.op("routines.save", input.clone()).await;
    input["id"] = saved["id"].clone();
    input["schedule"]["crons"][0] = json!("0 0 31 2 *");
    assert!(b.owner().call("routines.save", input.clone()).await.is_err());
    assert_eq!(b.op("routines.get", json!({"id":saved["id"]})).await["schedule"], times());
    input["schedule"]["crons"][0] = json!("0 17 * * *");
    let changed = b.op("routines.save", input).await;
    assert_ne!(changed["hash"], saved["hash"]);
    let stale =
        b.owner().call("routines.resume", json!({"id":saved["id"],"hash":saved["hash"]})).await.unwrap_err();
    assert_eq!(stale.code, Code::Conflict);
    assert!(b.sql("SELECT id FROM routine_log").is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn moving_one_workflow_clock_keeps_all_the_times_and_makes_up_each_instant_once() {
    let b = Bench::new().await;
    let id = b
        .live(json!({
            "nodes":[node("clock","trigger",json!({"on":"schedule","schedule":times(),"catch_up":"each"})),
                     node("end","end",json!({}))], "edges":lines("clock>end")
        }))
        .await;
    let change = json!({"from":"Asia/Kolkata","to":"UTC"});
    let week = b.op("routines.week", json!({"from":START,"device_timezone_change":change})).await;
    let review = &week["timezone_review"];
    let noon = time("2026-01-05T12:00:00Z");
    let afternoon = time("2026-01-05T16:30:00Z");
    assert_eq!(review["schedules"][0]["before"], START + 2 * HOUR);
    assert_eq!(review["schedules"][0]["after"], noon);
    assert_eq!(
        b.op("routines.move_timezone", json!({"change":change,"revision":review["revision"]})).await,
        1
    );
    let workflow = b.op("workflows.get", json!({"id":id})).await;
    assert_eq!(workflow["next_at"], noon);
    assert_eq!(workflow["definition"]["nodes"][0]["config"]["schedule"]["crons"], times()["crons"]);
    b.set_clock(afternoon + MINUTE);
    testkit::eventually("both starts", || b.sql("SELECT id FROM workflow_runs").len() == 2).await;
    assert_eq!(
        b.sql("SELECT key FROM workflow_fires ORDER BY key"),
        [format!("at:{noon}"), format!("at:{afternoon}")]
    );
}
