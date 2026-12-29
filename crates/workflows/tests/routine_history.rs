//! What started a routine, how to resume it, and which missed times it covers.
mod common;
use chausar_kernel::{Autonomy, Code, HOUR, MINUTE, testkit};
use common::*;
use serde_json::{Value, json};
use std::sync::atomic::Ordering::SeqCst;

async fn last(b: &Bench, id: &Value, outcome: &str) -> Value {
    let stmt = format!(
        "SELECT outcome FROM routine_log WHERE routine_id='{}' ORDER BY id DESC LIMIT 1",
        id.as_str().unwrap()
    );
    testkit::eventually(outcome, || b.sql(&stmt) == [outcome]).await;
    let history = b.op("routines.history", json!({"id": id})).await;
    let row = b.op("routines.get", json!({"id": id})).await;
    assert_eq!(row["last"], history[0]);
    history[0].clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_clock_correction_during_a_check_rearms_the_same_job_even_across_restart() {
    let b = Bench::new().await;
    let routine = b
        .op(
            "routines.save",
            json!({
                "title":"Stock", "schedule":{"every":"1h"},
                "check":{"op":"shop.clock", "only_if":"changed"},
                "do":{"op":"shop.put","input":{"text":"counted"}}
            }),
        )
        .await;
    let due = routine["next_at"].as_i64().unwrap();
    b.w.correction.store(-10 * MINUTE, SeqCst);
    b.set_clock(due);
    testkit::eventually("waiting again", || {
        b.k.now() == due - 10 * MINUTE
            && b.sql("SELECT state FROM jobs WHERE kind='routines.tick'") == ["queued"]
    })
    .await;
    assert!(b.sql("SELECT id FROM routine_log").is_empty());
    assert!(b.w.done().is_empty());

    let b = Bench { k: crash(&b.k, &b.w).await, w: b.w };
    b.set_clock(due + 3 * HOUR);
    let log = last(&b, &routine["id"], "done").await;
    assert_eq!(log["due_at"], due + 3 * HOUR);
    assert_eq!(log["provenance"]["missed"], 3);
    assert_eq!(log["provenance"]["catch_up"], "once");
    assert_eq!(b.w.done(), ["put counted"]);
    assert_eq!(b.sql("SELECT count(*) FROM routine_log"), ["1"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn rewind_resume_and_edit_cannot_repeat_a_slot_or_relabel_an_old_run() {
    let b = Bench::new().await;
    let mut body = json!({"title":"Inventory", "schedule":{"every":"1h","timezone":"Asia/Kolkata"},
        "do":{"op":"shop.put","input":{"text":"counted"}}});
    let r = b.op("routines.save", body.clone()).await;
    let id = &r["id"];
    b.set_clock(testkit::START + 3 * HOUR + 15 * MINUTE);
    let entry = last(&b, id, "done").await;
    assert_eq!(entry["due_at"], testkit::START + 3 * HOUR);
    assert_eq!(entry["at"], b.k.now());
    assert_eq!(entry["provenance"]["missed"], 3);
    assert_eq!(entry["provenance"]["schedule"], body["schedule"]);
    assert_eq!(entry["provenance"]["by"], "system:routines");
    b.set_clock(testkit::START);
    b.op("routines.pause", json!({"id":id})).await;
    let resumed = b.op("routines.resume", json!({"id":id})).await;
    assert_eq!(resumed["next_at"], testkit::START + 4 * HOUR);
    body["schedule"] = json!({"every":"2h","timezone":"UTC"});
    body["id"] = id.clone();
    let updated = b.op("routines.save", body).await;
    assert_eq!(updated["next_at"], testkit::START + 4 * HOUR);
    let view = b.view(entry["run_id"].as_str().unwrap()).await;
    assert_eq!(view["routine_log"], entry);
    assert_eq!(view["input"]["missed"], 3);
    b.set_clock(testkit::START + 4 * HOUR);
    testkit::eventually("second run", || b.w.done().len() >= 2).await;
    let history = b.op("routines.history", json!({"id":id})).await;
    assert_eq!(history.as_array().unwrap().len(), 2);
    assert_eq!(history[0]["provenance"]["schedule"]["timezone"], "UTC");
    assert_eq!(history[1], entry);
}

#[tokio::test(flavor = "multi_thread")]
async fn late_skip_and_quiet_checks_keep_the_decision_without_starting_work() {
    let b = Bench::new().await;
    let r = b
        .op(
            "routines.save",
            json!({
                "title":"Shelf","schedule":{"every":"1h"},"catch_up":"skip",
                "check":{"op":"shop.clock","look_at":"absent","only_if":"not_empty"},
                "do":{"prompt":"Count boxes"}
            }),
        )
        .await;
    b.w.correction.store(1, SeqCst);
    b.k.clock().advance(3 * HOUR + 10 * MINUTE);
    let missed = last(&b, &r["id"], "missed").await;
    assert_eq!(b.w.correction.swap(0, SeqCst), 1, "skip must not even do the check");
    assert_eq!(missed["provenance"]["missed"], 3);
    assert_eq!(missed["provenance"]["catch_up"], "skip");
    assert_eq!(missed["due_at"], testkit::START + 3 * HOUR);
    b.set_clock(testkit::START + 6 * HOUR);
    let quiet = last(&b, &r["id"], "quiet").await;
    assert_eq!(quiet["provenance"]["missed"], 2);
    assert_eq!(quiet["due_at"], b.k.now());
    assert!(b.w.asked.lock().unwrap().is_empty());
    assert!(b.sql("SELECT id FROM workflow_runs").is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_retried_request_survives_a_restart_and_never_impersonates_the_owner() {
    let b = Bench::new().await;
    let r = b
        .op(
            "routines.save",
            json!({
                "title":"Hand count","schedule":{"every":"1h"},
                "do":{"op":"shop.put","input":{"text":"once"}}
            }),
        )
        .await;
    let input = json!({"id":r["id"],"key":"same-action"});
    let (one, two) =
        tokio::join!(b.op("routines.run_now", input.clone()), b.op("routines.run_now", input.clone()));
    assert_eq!(one["id"], two["id"]);
    let log = last(&b, &r["id"], "done").await;
    assert_eq!(log["source"], "manual");
    assert_eq!(log["provenance"]["by"], "owner");
    assert!(log["provenance"]["schedule"].is_null());
    let b = Bench { k: crash(&b.k, &b.w).await, w: b.w };
    assert_eq!(b.op("routines.run_now", input.clone()).await["id"], one["id"]);
    assert_eq!(b.w.done(), ["put once"]);
    b.w.levels.lock().unwrap().insert("agt_count".into(), Autonomy::Autonomous);
    let agent = testkit::agent(&b.k, "agt_count");
    let mut request = input.clone();
    request["source"] = json!("schedule");
    request["by"] = json!("owner");
    let refused = agent.call("routines.run_now", request).await.unwrap_err();
    assert_eq!(refused.code, Code::InvalidInput);
    assert_eq!(b.sql("SELECT count(*) FROM routine_log"), ["1"]);
    let run = agent.call("routines.run_now", input).await.unwrap();
    assert_ne!(one["id"], run["id"]);
    assert_eq!(run["cause"]["source"], "agent");
    let log = last(&b, &r["id"], "done").await;
    assert_eq!(log["source"], "agent");
    assert_eq!(log["provenance"]["by"], "agent:agt_count");
    assert_eq!(log["provenance"]["caller_run_id"], "run_test");
    assert!(!log.to_string().contains("same-action"));
    // Simulate a previous release that recorded every request as manual.
    b.k.db()
        .write(|tx| Ok(tx.execute("UPDATE routine_log SET provenance=NULL,source='manual'", [])?))
        .unwrap();
    let old = last(&b, &r["id"], "done").await;
    assert_eq!(old["source"], "agent");
    assert_eq!(old["provenance"]["by"], "agent:agt_count");
    assert!(old["provenance"]["schedule"].is_null());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_check_keeps_the_requester_and_recovery_without_a_run() {
    let b = Bench::new().await;
    let r = b
        .op(
            "routines.save",
            json!({
                "title":"Door", "schedule":{"every":"1h"},
                "check":{"op":"shop.door"}, "do":{"prompt":"Review this"}
            }),
        )
        .await;
    b.w.turned.store(true, SeqCst);
    let e = b.owner().call("routines.run_now", json!({"id":r["id"]})).await.unwrap_err();
    let log = last(&b, &r["id"], "failed").await;
    assert_eq!(log["note"], e.message);
    assert_eq!(log["recovery"], "Choose an operation that only reads.");
    assert_eq!(log["provenance"]["by"], "owner");
    assert!(log["run_id"].is_null());
    assert!(b.w.asked.lock().unwrap().is_empty());
    assert!(b.w.done().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_child_question_and_a_failure_lead_back_to_the_same_occurrence() {
    let b = Bench::new().await;
    let ask = json!({"question":"Count the shelf?","choices":[{"id":"yes","label":"Count"}]});
    let workflow = b
        .live(json!({
            "nodes":[
                start(), node("ask","human", ask), tool("put","shop.put",json!({"text":"shelf"})),
                {"id":"read","kind":"tool","config":{"tool":"shop.flaky"},"retry":{"attempts":1}}
            ],
            "edges":lines("start>ask, ask.yes>put, put>read")
        }))
        .await;
    let r = b
        .op("routines.save", json!({"title":"Shelf","schedule":{"every":"1h"},"do":{"workflow_id":workflow}}))
        .await;
    b.w.failures.store(1, SeqCst);
    b.k.clock().advance(HOUR);
    let entry = last(&b, &r["id"], "started").await;
    let root = entry["run_id"].as_str().unwrap();
    let view = b.until(root, &["waiting"]).await;
    let child = view["children"][0]["id"].as_str().unwrap();
    let view = b.until(child, &["waiting"]).await;
    assert_eq!(view["cause"]["source"], "routine");
    assert_eq!(view["routine_log"], entry);
    let row = b.op("routines.get", json!({"id":r["id"]})).await;
    assert_eq!(row["attention_run_id"], child);
    assert_eq!(row["waits"][0]["because"], "Count the shelf?");
    b.op("workflows.answer", json!({"id":row["waits"][0]["step_id"],"choice":"yes"})).await;
    let failed = last(&b, &r["id"], "failed").await;
    assert_eq!(failed["run_id"], root);
    assert!(failed["note"].as_str().unwrap().contains("busy"));
    let next = b.op("routines.run_now", json!({"id":r["id"]})).await;
    b.until(next["id"].as_str().unwrap(), &["waiting"]).await;
    let err = b.owner().call("workflows.run_retry", json!({"id":root})).await.unwrap_err();
    assert_eq!(err.code, Code::Conflict);
    b.op("workflows.run_cancel", json!({"id":next["id"]})).await;
    b.op("workflows.run_retry", json!({"id":root})).await;
    b.until(root, &["done"]).await;
    testkit::eventually("original entry restored", || {
        b.sql("SELECT outcome FROM routine_log ORDER BY id LIMIT 1") == ["done"]
    })
    .await;
    let recovered = b.view(root).await;
    assert_eq!(recovered["routine_log"]["id"], entry["id"]);
    assert!(recovered["routine_log"]["note"].is_null());
    assert_eq!(b.w.done(), ["flaky", "flaky", "put shelf"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_workflow_request_links_to_its_caller_and_removal_keeps_only_history() {
    let b = Bench::new().await;
    let r = b
        .op(
            "routines.save",
            json!({
                "title":"Local count","schedule":{"every":"1h"},"do":{"op":"shop.items"}
            }),
        )
        .await;
    let call = tool("count", "routines.run_now", json!({"id":r["id"]}));
    let flow = b.live(json!({"nodes":[start(),call],"edges":lines("start>count")})).await;
    let caller = b.run(&flow, json!({})).await;
    b.until(&caller, &["done"]).await;
    let entry = last(&b, &r["id"], "done").await;
    assert_eq!(entry["source"], "workflow");
    assert_eq!(entry["provenance"]["by"], format!("workflow:{flow}"));
    assert_eq!(entry["provenance"]["caller_run_id"], caller);
    let detail = b.view(entry["run_id"].as_str().unwrap()).await;
    assert_eq!(detail["routine_log"], entry);
    assert!(detail["cause"]["key"].as_str().unwrap().starts_with("request:"));
    b.op("routines.remove", json!({"id":r["id"]})).await;
    let e = b.owner().call("routines.run_now", json!({"id":r["id"]})).await.unwrap_err();
    assert_eq!(e.code, Code::NotFound);
    assert_eq!(last(&b, &r["id"], "done").await, entry);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_local_script_request_is_labelled_as_one_even_after_edits_and_restarts() {
    let b = Bench::new().await;
    let mut body = json!({"title":"Order count","schedule":{"every":"1h"},"do":{"op":"shop.items"}});
    let saved = b.op("routines.save", body.clone()).await;
    let id = &saved["id"];
    let input = json!({"id":id,"key":"one-press"});
    let script = b.owner().with_local_script();
    let stale = script.call("routines.run_now", json!({"id":id,"expected":"older"})).await.unwrap_err();
    assert_eq!(stale.code, Code::Conflict);
    let forged = json!({"id":id,"script":"request","started_on":"another_server"});
    assert_eq!(b.owner().call("routines.run_now", forged).await.unwrap_err().code, Code::InvalidInput);
    assert!(b.op("routines.history", json!({"id":id})).await.as_array().unwrap().is_empty());

    let run = script.call("routines.run_now", input.clone()).await.unwrap();
    let entry = last(&b, id, "done").await;
    assert_eq!(entry["provenance"]["script"], "request");
    assert_eq!(entry["provenance"]["by"], "owner");
    assert_eq!(entry["started_on"], "this_server");
    body["id"] = id.clone();
    body["title"] = json!("New order count");
    b.op("routines.save", body).await;
    let b = Bench { k: crash(&b.k, &b.w).await, w: b.w };
    assert_eq!(b.op("routines.run_now", input).await["id"], run["id"]);
    assert_eq!(last(&b, id, "done").await, entry);
    let view = b.view(run["id"].as_str().unwrap()).await;
    let page = b.op("workflows.runs", json!({"routine_id":id})).await;
    for row in [&view, &page["runs"][0]] {
        assert_eq!(row["via"], "script_request");
        assert_eq!(row["started_on"], "this_server");
        assert_eq!(row["title"], "Order count");
        assert!(!row.to_string().contains("one-press"));
    }
    let remote = b.owner().with_local_script().with_remote_origin(true);
    let ordinary = remote.call("routines.run_now", json!({"id":id,"key":"agent-call:script"})).await.unwrap();
    assert!(last(&b, id, "done").await["provenance"]["script"].is_null());
    assert!(b.view(ordinary["id"].as_str().unwrap()).await["via"].is_null());
}

#[tokio::test(flavor = "multi_thread")]
async fn legacy_history_needs_a_matching_local_transition_and_never_guesses_after_a_restore() {
    let b = Bench::new().await;
    let routine = b
        .op(
            "routines.save",
            json!({"title":"Packing list","schedule":{"every":"1h"},
        "do":{"op":"shop.items"}}),
        )
        .await;
    let run = b.op("routines.run_now", json!({"id":routine["id"]})).await;
    let id = run["id"].as_str().unwrap();
    last(&b, &routine["id"], "done").await;
    let original = b.sql("SELECT value FROM settings WHERE key='engine.lineage'");
    b.k.db()
        .write(|tx| {
            tx.execute("UPDATE settings SET value='lin_synthetic_restore' WHERE key='engine.lineage'", [])?;
            Ok(())
        })
        .unwrap();
    assert!(b.view(id).await["started_on"].is_null());
    b.k.db()
        .write(|tx| {
            tx.execute("UPDATE settings SET value=? WHERE key='engine.lineage'", [&original[0]])?;
            tx.execute("UPDATE workflow_runs SET cause=json_remove(cause,'$.start_mark') WHERE id=?", [id])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(b.view(id).await["started_on"], "this_server");
    b.k.db()
        .write(|tx| {
            tx.execute("DELETE FROM transitions WHERE entity_id=? AND event='start'", [id])?;
            Ok(())
        })
        .unwrap();
    let view = b.view(id).await;
    assert!(view["started_on"].is_null());
    assert!(view["routine_log"]["started_on"].is_null());
    assert!(b.op("workflows.runs", json!({})).await["runs"][0]["started_on"].is_null());
}
