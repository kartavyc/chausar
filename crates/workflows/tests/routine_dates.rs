//! Real scheduled jobs, workflow runs and policy. The calendar reader is entirely local.
mod common;
use chausar_kernel::{Actor, Autonomy, Code, Ctx, DAY, Effect, Facts, Module, Op, Setup, testkit};
use common::*;
use serde_json::{Value, json};
use std::sync::{Arc, atomic::Ordering::SeqCst};

struct Calendar(Arc<World>);
impl Module for Calendar {
    fn name(&self) -> &'static str {
        "calendar_fixture"
    }
    fn register(&self, s: &mut Setup) {
        let w = self.0.clone();
        let read = Op::read("fixture.calendar", "Look up dates").facts(|v| Facts {
            account: v["account"].as_str().map(str::to_owned),
            effect: (v["day"] == "2026-01-07").then_some(Effect::Send),
            ..Default::default()
        });
        s.ops.add(read, move |ctx: Ctx, input: Value| {
            let w = w.clone();
            async move {
                assert!(matches!(ctx.actor, Actor::Workflow { .. }));
                w.asked.lock().unwrap().push(input.clone());
                ctx.k.clock().advance(w.correction.swap(0, SeqCst));
                Ok(input)
            }
        });
        s.ops.add(Op::new(Effect::Fetch, "fixture.fetch", "Look for items"), |_: Ctx, _: Count| async move {
            Err::<Value, _>(chausar_kernel::Error::internal("no fetch during validation"))
        });
    }
}

async fn calendar() -> Bench {
    let w = Arc::new(World::default());
    let mut all = modules(&w, 0);
    all.push(Box::new(Calendar(w.clone())));
    Bench { k: testkit::kernel(all).await, w }
}
fn time(s: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(s).unwrap().timestamp_millis()
}
fn watch() -> Value {
    json!({"title":"Delivery dates", "schedule":{"cron":"30 23 * * *","timezone":"America/New_York"},
        "check":{"op":"fixture.calendar","input":{"day":"{{today}}"},"relative_dates":["/day"]},
        "do":{"op":"shop.items"}})
}
async fn completed(b: &Bench, n: usize) -> Value {
    testkit::eventually("completed calendar reads", || {
        b.sql("SELECT id FROM routine_log WHERE outcome='done'").len() == n
    })
    .await;
    let run = b.sql("SELECT run_id FROM routine_log ORDER BY id DESC LIMIT 1");
    b.view(&run[0]).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn missed_midnight_uses_the_latest_due_date_and_the_next_tick_reads_again() {
    let b = calendar().await;
    b.set_clock(time("2028-02-27T23:45:00-05:00"));
    let mut body = watch();
    let input = json!({"day":"{{today}}","a/b~":[{"until":"{{today+2d}}"},"{{today-007d}}",true,42,null],
        "literal":"{{today}}","text":"due {{today}}","{{today}}":"{{tomorrow}}","code":"{{ 2 * 3 }}"});
    body["check"]["input"] = input.clone();
    body["check"]["relative_dates"] = json!(["/day", "/a~1b~0/0/until", "/a~1b~0/1"]);
    let r = b.op("routines.save", body.clone()).await;
    assert_eq!(b.w.asked.lock().unwrap()[0]["day"], "2028-02-28");
    assert_eq!(r["check"]["input"], input);
    // Two due times passed. The engine wakes on March 1, long after the Feb 29 slot.
    b.set_clock(time("2028-03-01T01:00:00-05:00"));
    let view = completed(&b, 1).await;
    let mut expected = input;
    expected["day"] = json!("2028-02-29");
    expected["a/b~"][0]["until"] = json!("2028-03-02");
    expected["a/b~"][1] = json!("2028-02-22");
    assert_eq!(view["input"]["check"], expected);
    assert_eq!(view["routine_log"]["due_at"], time("2028-02-29T23:30:00-05:00"));
    b.set_clock(time("2028-03-01T23:30:00-05:00"));
    assert_eq!(completed(&b, 2).await["input"]["check"]["day"], "2028-03-01");
    let row = b.op("routines.get", json!({"id":r["id"]})).await;
    assert_eq!(row["hash"], r["hash"]);
    assert_eq!(row["check"], r["check"]);
    assert!(row["reads"].to_string().contains("America/New_York"));
    assert!(row["reads"].to_string().contains("/a~1b~0/0/until"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn previews_use_calendar_arithmetic_and_never_call_the_check() {
    let b = calendar().await;
    for (at, zone, want) in [
        ("2026-03-08T04:30:00Z", "America/New_York", ["2026-03-07", "2026-03-08", "2026-03-06"]),
        ("2026-11-01T04:30:00Z", "America/New_York", ["2026-11-01", "2026-11-02", "2026-10-31"]),
        ("2026-12-31T19:00:00Z", "Asia/Kolkata", ["2027-01-01", "2027-01-02", "2026-12-31"]),
    ] {
        let result = b
            .op(
                "routines.schedule_preview",
                json!({"at":at,"timezone":zone,"date_markers":["{{today}}","{{today+1d}}","{{today-1d}}"]}),
            )
            .await;
        assert_eq!(result["dates"], json!(want));
    }
    assert!(b.w.asked.lock().unwrap().is_empty());
    assert!(b.sql("SELECT id FROM routines").is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_read_crossing_a_new_slot_cannot_supply_yesterdays_answer() {
    let b = calendar().await;
    let r = b.op("routines.save", watch()).await;
    b.w.correction.store(DAY, SeqCst);
    b.set_clock(r["next_at"].as_i64().unwrap());
    let view = completed(&b, 1).await;
    assert_eq!(view["input"]["check"]["day"], "2026-01-06");
    assert_eq!(b.w.asked.lock().unwrap().len(), 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_manual_request_and_its_continuation_keep_the_original_read() {
    let b = calendar().await;
    b.set_clock(time("2026-12-31T18:29:00Z"));
    let mut body = watch();
    body["paused"] = json!(true);
    body["schedule"] = json!({"every":"1h"});
    body["do"] = json!({"op":"shop.broken"});
    let r = b.op("routines.save", body).await;
    let key = json!({"id":r["id"],"key":"first"});
    let first = b.op("routines.run_now", key.clone()).await;
    assert_eq!(first["input"]["check"]["day"], "2026-12-31");
    let id = first["id"].as_str().unwrap();
    b.until(id, &["failed"]).await;
    b.k.clock().advance(DAY);
    let same = b.op("routines.run_now", key).await;
    assert_eq!(same["id"], id);
    b.op("workflows.run_retry", json!({"id":id})).await;
    assert_eq!(b.until(id, &["failed"]).await["input"], first["input"]);
    assert_eq!(b.w.asked.lock().unwrap().len(), 2);
    let fresh = b.op("routines.run_now", json!({"id":r["id"],"key":"next"})).await;
    assert_eq!(fresh["input"]["check"]["day"], "2027-01-01");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn invalid_bindings_fail_closed_and_unselected_markers_stay_literal() {
    let b = calendar().await;
    for v in [
        json!(2),
        json!(null),
        json!({}),
        json!(["{{today}}"]),
        json!(" {{today}}"),
        json!("{{today+1000d}}"),
        json!("{{today+-2d}}"),
        json!("{{today+1.5d}}"),
        json!("{{today+1h}}"),
        json!("{{today}}\n"),
        json!("{{trigger.check}}"),
    ] {
        let mut body = watch();
        body["check"]["input"]["day"] = v;
        assert_eq!(b.owner().call("routines.save", body).await.unwrap_err().code, Code::InvalidInput);
    }
    for paths in [
        json!("/day"),
        json!(["day"]),
        json!(["/unknown"]),
        json!(["/day", "/day"]),
        json!(["/a/b/c/d/e/f/g/h/i"]),
        json!(["/bad~2"]),
    ] {
        let mut body = watch();
        body["check"]["relative_dates"] = paths;
        body["check"]["input"]["bad~2"] = json!("{{today}}");
        body["check"]["input"]["a"] = json!({"b":{"c":{"d":{"e":{"f":{"g":{"h":{"i":"{{today}}"}}}}}}}});
        assert!(b.owner().call("routines.save", body).await.is_err());
    }
    for invalid in [
        json!({"op":"fixture.calendar","input":{"account":"{{today}}"},"relative_dates":["/account"]}),
        json!({"op":"fixture.calendar","input":{"day":"{{today}}"},"relative_date":["/day"]}),
        json!({"op":"fixture.fetch","input":{"count":"{{today}}"},"relative_dates":["/count"]}),
        json!({"query":[],"relative_dates":["/day"]}),
        json!({"query":{},"op":"fixture.calendar"}),
        json!({"query":{"day":"{{today}}"},"input":{"day":"{{today}}"},"relative_dates":["/day"]}),
        json!({"op":"tools.call","input":{"day":"{{today}}"},"relative_dates":["/day"]}),
    ] {
        let mut body = watch();
        body["check"] = invalid;
        assert!(b.owner().call("routines.save", body).await.is_err());
    }
    assert!(b.w.asked.lock().unwrap().is_empty());
    let mut body = watch();
    body["check"].as_object_mut().unwrap().remove("relative_dates");
    let plain = b.op("routines.save", body).await;
    assert_eq!(b.w.asked.lock().unwrap()[0]["day"], "{{today}}");
    assert!(plain["check"].get("relative_dates").is_none());
    let mut changed = watch();
    changed["id"] = plain["id"].clone();
    let edited = b.op("routines.save", changed).await;
    assert_ne!(plain["hash"], edited["hash"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn resolved_effect_is_checked_every_time_even_for_owner_authored_work() {
    let b = calendar().await;
    let mut body = watch();
    body["schedule"] = json!({"cron":"0 12 * * *","timezone":"UTC"});
    let r = b.op("routines.save", body).await;
    b.set_clock(time("2026-01-07T12:00:00Z"));
    testkit::eventually("unsafe read refused", || b.sql("SELECT outcome FROM routine_log") == ["failed"])
        .await;
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        b.w.levels.lock().unwrap().insert("agt_reader".into(), level);
        let agent = testkit::agent(&b.k, "agt_reader");
        assert!(agent.call("routines.run_now", json!({"id":r["id"]})).await.is_err());
    }
    assert!(b.sql("SELECT id FROM workflow_runs").is_empty());
    assert_eq!(b.w.asked.lock().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn preview_and_validation_keep_the_reviewed_interval_and_workspace_clock() {
    let b = calendar().await;
    let mut body = watch();
    body["schedule"] = json!({"every":"12h"});
    let r = b.op("routines.save", body.clone()).await;
    b.k.clock().advance(10 * chausar_kernel::HOUR);
    let preview = b
        .op(
            "routines.schedule_preview",
            json!({"every":"12h","routine_id":r["id"],"date_markers":["{{today}}"]}),
        )
        .await;
    assert_eq!(preview["next"][0], r["next_at"]);
    assert_eq!(preview["dates"][0], "2026-01-05");
    assert_eq!(b.w.asked.lock().unwrap().len(), 1);
    body["id"] = r["id"].clone();
    b.op("routines.save", body).await;
    assert_eq!(b.w.asked.lock().unwrap()[1]["day"], "2026-01-05");
    let ws = testkit::first_workspace(&b.k);
    b.op("workspaces.update", json!({"id":ws,"timezone":"Asia/Tokyo"})).await;
    b.set_clock(r["next_at"].as_i64().unwrap());
    let reading = completed(&b, 1).await;
    assert_eq!(reading["input"]["check"]["day"], "2026-01-06");
    assert_eq!(reading["routine_log"]["provenance"]["schedule"]["timezone"], "Asia/Tokyo");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn approval_covers_the_marker_path_and_zone_and_cannot_follow_an_edit() {
    let b = calendar().await;
    let mut body = watch();
    body["paused"] = json!(true);
    let r = b.op("routines.save", body.clone()).await;
    let agent = testkit::agent(&b.k, "agt_planner");
    let request = json!({"id":r["id"],"hash":r["hash"]});
    let (_, facts) = agent.facts("routines.resume", &request).await.unwrap();
    let line = facts.shown.iter().find(|v| v.label == "Dates in the check").unwrap();
    for word in ["/day", "{{today}}", "America/New_York"] {
        assert!(line.text.contains(word));
    }
    let err = agent.call("routines.resume", request).await.unwrap_err();
    assert_eq!(err.code, Code::ApprovalRequired);
    let data = err.data.unwrap();
    let id = data["approval_id"].as_str().unwrap();
    body["id"] = r["id"].clone();
    body["check"]["input"]["day"] = json!("{{today-1d}}");
    let edited = b.op("routines.save", body).await;
    assert_ne!(edited["hash"], r["hash"]);
    let err = b
        .owner()
        .call("approvals.answer", json!({"id":id,"seen":testkit::seen(id),"approve":true}))
        .await
        .unwrap_err();
    assert_eq!(err.code, Code::Conflict);
    assert_eq!(b.sql("SELECT state FROM routines"), ["paused"]);
}
