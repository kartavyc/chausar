//! Synthetic clock, local fixture operations and real workflow jobs.
mod common;

use chausar_kernel::{
    Autonomy, Clock, Code, HOUR, MINUTE, NewJob,
    testkit::{self, START},
};
use common::*;
use serde_json::{Value, json};
use std::sync::{Arc, atomic::Ordering::SeqCst};

// Keep admissions in flight, independently of how fast the test machine is.
fn before_workers() -> Bench {
    let w = Arc::new(World::default());
    let k = testkit::open(testkit::temp_home(), Clock::manual(START), modules(&w, 0));
    Bench { k, w }
}

fn count() -> Value {
    json!({"title":"Inventory", "schedule":{"every":"1h"},
        "check":{"op":"shop.clock"}, "do":{"prompt":"Count the boxes"}})
}

async fn conflict(b: &Bench, input: Value) {
    assert_eq!(b.owner().call("routines.run_now", input).await.unwrap_err().code, Code::Conflict);
}

#[tokio::test]
async fn repeated_presses_return_one_live_occurrence_and_never_repeat_its_check() {
    let b = before_workers();
    let mut edit = count();
    let r = b.op("routines.save", edit.clone()).await;
    let id = &r["id"];
    let row = b.op("routines.get", json!({"id":id})).await;
    let press = json!({"id":id,"expected":row["revision"]});
    let (first, second) =
        tokio::join!(b.op("routines.run_now", press.clone()), b.op("routines.run_now", press.clone()));
    assert_eq!(first["id"], second["id"]);
    b.w.correction.store(MINUTE, SeqCst);
    assert_eq!(b.op("routines.run_now", press.clone()).await["id"], first["id"]);
    // A new delivery key has its own meaning, and a test is a separate kind of work.
    conflict(&b, json!({"id":id,"key":"different"})).await;
    assert_eq!(b.owner().call("routines.test", press.clone()).await.unwrap_err().code, Code::Conflict);
    assert_eq!(b.w.correction.swap(0, SeqCst), MINUTE);
    let current = b.op("routines.get", json!({"id":id})).await;
    assert_eq!(current["run_id"], first["id"]);
    assert_eq!(current["run_revision"], row["revision"]);
    assert_eq!(current["next_at"], r["next_at"]);
    b.w.levels.lock().unwrap().insert("agt_counter".into(), Autonomy::Autonomous);
    let other = testkit::agent(&b.k, "agt_counter");
    assert_eq!(other.call("routines.run_now", press.clone()).await.unwrap_err().code, Code::Conflict);

    edit["id"] = id.clone();
    edit["do"]["prompt"] = json!("Count the labels instead");
    b.op("routines.save", edit).await;
    let edited = b.op("routines.get", json!({"id":id})).await;
    assert_ne!(edited["revision"], edited["run_revision"]);
    assert_eq!(edited["run_revision"], row["revision"]);
    conflict(&b, press).await;
    conflict(&b, json!({"id":id,"expected":edited["revision"]})).await;
    assert_eq!(b.sql("SELECT count(*) FROM routine_log"), ["1"]);
    assert_eq!(b.sql("SELECT count(*) FROM workflow_runs"), ["1"]);
}

#[tokio::test]
async fn tests_pauses_and_stale_history_never_identify_a_matching_active_press() {
    let b = before_workers();
    let r = b.op("routines.save", count()).await;
    let input = json!({"id":r["id"]});
    let test = b.op("routines.test", input.clone()).await;
    conflict(&b, input.clone()).await;
    b.op("workflows.run_cancel", json!({"id":test["id"]})).await;
    let run = b.op("routines.run_now", input.clone()).await;
    assert_ne!(run["id"], test["id"]);
    b.op("routines.pause", input.clone()).await;
    conflict(&b, input.clone()).await;
    b.op("workflows.run_cancel", json!({"id":run["id"]})).await;
    let row = b.op("routines.get", input).await;
    assert_eq!(row["last"]["outcome"], "started", "the end jobs have not run");
    assert!(row["run_id"].is_null() && row["run_revision"].is_null());
    assert_eq!(row["state"], "paused");
    assert_eq!(b.sql("SELECT count(*) FROM workflow_runs"), ["2"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_waiting_timer_survives_recovery_and_explains_one_skip_for_the_whole_outage() {
    let b = Bench::new().await;
    let ask = json!({"question":"Count the shelf?","choices":[{"id":"yes","label":"Count"}]});
    let workflow = b
        .live(json!({
            "nodes":[start(),node("ask","human",ask),tool("put","shop.put",json!({"text":"done"}))],
            "edges":lines("start>ask, ask.yes>put")
        }))
        .await;
    let mut edit = count();
    edit["do"] = json!({"workflow_id":workflow});
    let r = b.op("routines.save", edit.clone()).await;
    let id = &r["id"];
    b.set_clock(START + HOUR);
    testkit::eventually("first timer", || !b.sql("SELECT run_id FROM routine_log").is_empty()).await;
    let root = &b.sql("SELECT run_id FROM routine_log")[0];
    b.until(root, &["waiting"]).await;
    let b = Bench { k: crash(&b.k, &b.w).await, w: b.w };
    b.w.correction.store(MINUTE, SeqCst);
    b.set_clock(START + 5 * HOUR + 20 * MINUTE);
    testkit::eventually("one skipped timer", || {
        b.sql("SELECT outcome FROM routine_log WHERE outcome='skipped'") == ["skipped"]
    })
    .await;
    let row = b.op("routines.get", json!({"id":id})).await;
    let skipped = &row["last"];
    assert_eq!(row["run_id"], root.as_str());
    assert_eq!(row["next_at"], START + 6 * HOUR);
    assert_eq!(skipped["provenance"]["missed"], 4);
    assert_eq!(skipped["provenance"]["overlap_run_id"], root.as_str());
    assert!(skipped["run_id"].is_null() && skipped["provenance"]["late_by_minutes"].is_null());
    conflict(&b, json!({"id":id})).await;
    assert_eq!(b.w.correction.swap(0, SeqCst), MINUTE);

    // Changing the work does not convert an old timer into an equivalent one.
    edit["id"] = id.clone();
    edit["do"] = json!({"op":"shop.items"});
    b.op("routines.save", edit).await;
    b.set_clock(START + 6 * HOUR);
    testkit::eventually("next skip", || b.sql("SELECT count(*) FROM routine_log") == ["3"]).await;
    let row = b.op("routines.get", json!({"id":id})).await;
    assert_eq!(row["last"]["outcome"], "skipped");
    assert!(row["last"]["provenance"]["overlap_run_id"].is_null());
    assert_eq!(b.sql("SELECT count(*) FROM workflow_runs WHERE routine_id IS NOT NULL"), ["1"]);
    assert!(b.w.done().is_empty());
    b.op("workflows.run_cancel", json!({"id":root})).await;
    b.set_clock(START + 7 * HOUR);
    testkit::eventually("next timer can run", || {
        b.sql("SELECT outcome FROM routine_log ORDER BY id DESC LIMIT 1") == ["done"]
    })
    .await;
}

#[tokio::test]
async fn only_the_current_scheduler_job_can_consume_the_slot_at_restart() {
    let b = before_workers();
    let r = b
        .op(
            "routines.save",
            json!({"title":"Shelves", "schedule":{"every":"1h"},
        "check":{"op":"shop.flaky","only_if":"not_empty"}, "do":{"op":"shop.put","input":{"text":"counted"}}}),
        )
        .await;
    b.w.done.lock().unwrap().clear(); // The editor validated the read.
    let ws = testkit::first_workspace(&b.k);
    b.k.db()
        .write(|tx| {
            let payload = json!({"id":r["id"],"at":r["next_at"]});
            // A stale delivery has the same payload, but no claim on the live slot.
            tx.enqueue(NewJob::new(&ws, "routines.tick", payload).priority(10))?;
            Ok(())
        })
        .unwrap();
    b.set_clock(START + 4 * HOUR + 15 * MINUTE);
    b.k.start().await.unwrap();
    testkit::eventually("one catch-up", || b.sql("SELECT outcome FROM routine_log") == ["done"]).await;
    let row = b.op("routines.get", json!({"id":r["id"]})).await;
    assert_eq!(row["last"]["due_at"], START + 4 * HOUR);
    assert_eq!(row["last"]["provenance"]["late_by_minutes"], 15);
    assert_eq!(row["last"]["provenance"]["missed"], 4);
    assert_eq!(row["next_at"], START + 5 * HOUR);
    assert_eq!(b.w.done(), ["flaky", "put counted"]);
    b.set_clock(START + 9 * HOUR + 14 * MINUTE);
    testkit::eventually("second catch-up", || b.sql("SELECT count(*) FROM routine_log") == ["2"]).await;
    let row = b.op("routines.get", json!({"id":r["id"]})).await;
    assert!(row["last"]["run_id"].is_string());
    assert_eq!(row["last"]["due_at"], START + 9 * HOUR);
    assert!(row["last"]["provenance"]["late_by_minutes"].is_null());
}

#[tokio::test]
async fn a_duplicate_delivery_cannot_replace_a_cancelled_tick() {
    let b = before_workers();
    let r = b.op("routines.save", count()).await;
    let job = b.sql("SELECT id FROM jobs WHERE kind='routines.tick'").remove(0);
    b.op("jobs.cancel", json!({"id":job})).await;
    let ws = testkit::first_workspace(&b.k);
    let duplicate = b
        .k
        .db()
        .write(|tx| tx.enqueue(NewJob::new(&ws, "routines.tick", json!({"id":r["id"],"at":r["next_at"]}))))
        .unwrap();
    b.w.correction.store(MINUTE, SeqCst);
    b.set_clock(START + HOUR);
    b.k.start().await.unwrap();
    testkit::eventually("discard the stale wake", || {
        b.sql("SELECT id FROM jobs WHERE kind='routines.tick' AND state='done'") == [duplicate.as_str()]
    })
    .await;
    assert_eq!(b.w.correction.load(SeqCst), MINUTE);
    assert!(b.sql("SELECT id FROM workflow_runs").is_empty());
    assert!(b.sql("SELECT id FROM routine_log").is_empty());
}
