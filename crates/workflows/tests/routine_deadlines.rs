//! Only the test shop and scripted answers. No provider, network or wall clock.
mod common;
use chausar_kernel::{
    Autonomy, Code, HOUR, MINUTE,
    testkit::{self, START},
};
use common::*;
use serde_json::{Value, json};
use std::sync::atomic::Ordering::SeqCst;

fn watch(hours: i64) -> Value {
    json!({"title":"Greenhouse","schedule":{"every":"1h"},"ends_at":START+hours*HOUR,
        "do":{"prompt":"Stop when the seedlings are ready."}})
}

async fn history(b: &Bench, id: &Value, outcome: &str) -> Value {
    let q = format!(
        "SELECT outcome FROM routine_log WHERE routine_id='{}' ORDER BY id DESC LIMIT 1",
        id.as_str().unwrap()
    );
    testkit::eventually(outcome, || b.sql(&q) == [outcome]).await;
    b.op("routines.history", json!({"id":id})).await
}

#[tokio::test]
async fn late_restart_counts_only_earlier_slots_and_expires_once_without_looking() {
    let b = Bench::new().await;
    let mut body = watch(4);
    body["check"] = json!({"op":"shop.clock"});
    let r = b.op("routines.save", body).await;
    let id = &r["id"];
    let week = b.op("routines.week", json!({"from":START,"days":1})).await;
    assert_eq!(week["entries"].as_array().unwrap().len(), 3);
    let preview = b.op("routines.schedule_preview", json!({"every":"1h","ends_at":r["ends_at"]})).await;
    assert_eq!(preview["next"].as_array().unwrap().len(), 3);
    let b = Bench { k: crash(&b.k, &b.w).await, w: b.w };
    b.w.correction.store(MINUTE, SeqCst);
    b.set_clock(START + 9 * HOUR);
    let h = history(&b, id, "cutoff").await;
    assert_eq!(h[0]["due_at"], START + 4 * HOUR);
    assert_eq!(h[0]["at"], START + 9 * HOUR);
    assert_eq!(h[1]["outcome"], "missed");
    assert_eq!(h[1]["due_at"], START + 3 * HOUR);
    assert_eq!(h[1]["provenance"]["missed"], 3);
    assert_eq!(b.w.correction.load(SeqCst), MINUTE);
    let b = Bench { k: crash(&b.k, &b.w).await, w: b.w };
    b.set_clock(START + 10 * HOUR);
    for op in ["routines.run_now", "routines.test", "routines.resume"] {
        assert!(b.owner().call(op, json!({"id":id})).await.is_err());
    }
    b.op("routines.finish", json!({"id":id})).await;
    assert_eq!(b.sql("SELECT count(*) FROM events WHERE topic='routines' AND kind='cutoff'"), ["1"]);
    assert_eq!(b.sql("SELECT count(*) FROM routine_log"), ["2"]);
    assert!(b.w.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn exact_boundary_paused_and_crossing_the_deadline_during_a_check() {
    let b = Bench::new().await;
    let mut paused = watch(1);
    paused["paused"] = json!(true);
    let off = b.op("routines.save", paused).await;
    let boundary = b.op("routines.save", watch(1)).await;
    assert!(boundary["next_at"].is_null());
    b.set_clock(START + HOUR);
    history(&b, &off["id"], "cutoff").await;
    history(&b, &boundary["id"], "cutoff").await;
    assert_eq!(b.sql("SELECT count(*) FROM events WHERE topic='routines' AND kind='cutoff'"), ["1"]);
    let mut slow = watch(3);
    slow["check"] = json!({"op":"shop.clock"});
    let r = b.op("routines.save", slow).await;
    b.w.correction.store(HOUR, SeqCst);
    b.set_clock(START + 2 * HOUR);
    history(&b, &r["id"], "cutoff").await;
    assert!(b.w.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn scheduled_success_only_and_a_separate_tool_free_test_leave_no_future_jobs() {
    let b = Bench::new().await;
    let mut body = watch(5);
    body["do"]["conversation_id"] = json!("conv_greenhouse");
    body["check"] = json!({"op":"shop.items","only_if":"changed"});
    let r = b.op("routines.save", body).await;
    let id = &r["id"];
    let result = json!({"text":"Ready","data":{"complete":true}});
    *b.w.answers.lock().unwrap() = vec![result.clone(), result];
    let input = json!({"id":id,"key":"repeat"});
    let run = b.op("routines.test", input.clone()).await;
    let h = history(&b, id, "done").await;
    assert_eq!(h[0]["source"], "test");
    assert_eq!(h[0]["note"], "Ready");
    assert_eq!(b.op("routines.test", input).await["id"], run["id"]);
    let trial = b.w.asked.lock().unwrap()[0].clone();
    assert_eq!(trial["tools"], json!([]));
    assert!(trial["conversation_id"].is_null());
    let row = b.op("routines.get", json!({"id":id})).await;
    assert_eq!(row["next_at"], START + HOUR);
    assert_eq!(row["state"], "active");
    b.set_clock(START + HOUR);
    let h = history(&b, id, "completed").await;
    assert_eq!(h[0]["at"], START + HOUR);
    assert_eq!(h[1]["source"], "schedule");
    let ask = b.w.asked.lock().unwrap()[1].clone();
    assert_eq!(ask["conversation_id"], "conv_greenhouse");
    assert_eq!(ask["output_schema"]["properties"]["complete"]["type"], json!(["boolean", "null"]));
    let b = Bench { k: crash(&b.k, &b.w).await, w: b.w };
    b.set_clock(START + 6 * HOUR);
    assert_eq!(b.op("routines.get", json!({"id":id})).await["state"], "finished");
    assert!(
        b.sql("SELECT id FROM jobs WHERE kind IN ('routines.tick','routines.cutoff') AND state='queued'")
            .is_empty()
    );
    assert_eq!(b.sql("SELECT count(*) FROM events WHERE topic='routines' AND kind='cutoff'"), ["0"]);
    assert_eq!(b.w.asked.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn finish_or_cutoff_stops_an_outstanding_agent_and_does_not_revive_it() {
    for early in [true, false] {
        let b = Bench::new().await;
        let r = b.op("routines.save", watch(3)).await;
        let id = &r["id"];
        b.set_clock(START + HOUR);
        testkit::eventually("waiting agent", || b.sql("SELECT state FROM workflow_runs") == ["waiting"])
            .await;
        if early {
            b.op("routines.finish", json!({"id":id})).await;
        }
        b.set_clock(START + 3 * HOUR);
        history(&b, id, if early { "completed" } else { "cutoff" }).await;
        testkit::eventually("agent stopped", || b.w.done().len() == 1).await;
        assert!(b.w.done()[0].starts_with("stopped "));
        assert_eq!(b.sql("SELECT state FROM workflow_runs"), ["cancelled"]);
        assert_eq!(b.w.asked.lock().unwrap().len(), 1);
    }
}

#[tokio::test]
async fn only_an_owner_with_the_reviewed_revision_can_lift_or_restart_a_deadline() {
    let b = Bench::new().await;
    let mut once = watch(5);
    once["schedule"] = json!({"at":"2027-01-05T12:00"});
    for body in [once.clone(), watch(0)] {
        assert!(b.owner().call("routines.save", body).await.is_err());
    }
    let r = b.op("routines.save", watch(2)).await;
    let id = &r["id"];
    let row = b.op("routines.get", json!({"id":id})).await;
    let mut extension = watch(4);
    extension["id"] = id.clone();
    assert!(b.owner().call("routines.save", extension.clone()).await.is_err());
    extension["expected"] = row["revision"].clone();
    let mut clear = extension.clone();
    clear["ends_at"] = Value::Null;
    once["id"] = id.clone();
    once["expected"] = row["revision"].clone();
    once["ends_at"] = Value::Null;
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        b.w.levels.lock().unwrap().insert("a".into(), level);
        let agent = testkit::agent(&b.k, "a");
        for edit in [&extension, &clear, &once] {
            assert_eq!(agent.call("routines.save", edit.clone()).await.unwrap_err().code, Code::Denied);
        }
        for op in ["routines.finish", "routines.test"] {
            assert!(agent.call(op, json!({"id":id})).await.is_err());
        }
    }
    let extended = b.op("routines.save", extension.clone()).await;
    assert_eq!(extended["next_at"], r["next_at"]);
    assert!(b.owner().call("routines.save", clear.clone()).await.is_err());
    b.op("routines.finish", json!({"id":id})).await;
    let row = b.op("routines.get", json!({"id":id})).await;
    extension["expected"] = row["revision"].clone();
    assert!(b.owner().call("routines.save", extension.clone()).await.is_err());
    extension["ends_at"] = json!(START + 6 * HOUR);
    assert_eq!(b.op("routines.save", extension).await["state"], "active");
    clear["expected"] = b.op("routines.get", json!({"id":id})).await["revision"].clone();
    assert!(b.op("routines.save", clear).await["ends_at"].is_null());
    assert_eq!(b.sql("SELECT count(*) FROM jobs WHERE kind='routines.cutoff' AND state='queued'"), ["0"]);
    assert!(b.owner().call("routines.finish", json!({"id":id})).await.is_err());
}

#[tokio::test]
async fn failed_agent_and_never_started_handoff_survive_a_restart_but_quiet_checks_have_neither() {
    let b = Bench::new().await;
    let wf = b
        .live(json!({"nodes":[start(),
        node("first","agent",json!({"prompt":"Count","answer":[{"id":"count","required":true}]})),
        node("second","agent",json!({"prompt":"Report"}))],"edges":lines("start>first,first>second")}))
        .await;
    let mut body = watch(5);
    body["do"] = json!({"workflow_id":wf});
    body["check"] = json!({"op":"shop.items","look_at":"absent","only_if":"not_empty"});
    let r = b.op("routines.save", body).await;
    let id = &r["id"];
    b.set_clock(START + HOUR);
    assert!(history(&b, id, "quiet").await[0]["handoffs"].is_null());
    *b.w.answers.lock().unwrap() = vec![json!({"text":"unknown"}); 2];
    b.op("routines.run_now", json!({"id":id})).await;
    let h = history(&b, id, "failed").await;
    let steps = &h[0]["handoffs"];
    assert_eq!(steps[0]["reason"], "failed");
    assert_eq!(steps[0]["node_id"], "first");
    assert_eq!(steps[1]["reason"], "earlier_failure");
    assert_eq!(steps[1]["node_id"], "second");
    assert!(steps[1]["note"].is_string());
    let b = Bench { k: crash(&b.k, &b.w).await, w: b.w };
    assert_eq!(history(&b, id, "failed").await[0]["handoffs"], *steps);
}

#[tokio::test]
async fn a_branch_not_taken_is_not_a_failed_agent_or_a_quiet_check() {
    let b = Bench::new().await;
    let wf = b.live(json!({
        "nodes":[start(),tool("stock","shop.items",json!({"count":1})),
            node("plenty","condition",json!({"rules":[{"value":"{{ nodes.stock.output.items | length }}","op":"gt","to":3}]})),
            node("report","agent",json!({"prompt":"Report stock"})),
            node("done","end",json!({"result":"no report"}))],
        "edges":lines("start>stock,stock>plenty,plenty.yes>report,plenty.no>done")
    })).await;
    let mut body = watch(3);
    body["do"] = json!({"workflow_id":wf});
    let row = b.op("routines.save", body).await;
    b.set_clock(START + HOUR);
    let h = history(&b, &row["id"], "done").await;
    assert_eq!(h[0]["handoffs"][0]["reason"], "path_not_taken");
    assert_eq!(h[0]["handoffs"][0]["node_id"], "report");
    assert!(b.w.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_reboot_after_the_deadline_closes_work_before_jobs_can_start() {
    let b = Bench::new().await;
    let row = b.op("routines.save", watch(3)).await;
    let cut = testkit::power_cut(&b.k);
    let home = cut.home(&b.k).await;
    let k = testkit::open(home, chausar_kernel::Clock::manual(START + 4 * HOUR), modules(&b.w, 0));
    k.start().await.unwrap();
    let b = Bench { k, w: b.w };
    assert_eq!(b.op("routines.get", json!({"id":row["id"]})).await["last"]["outcome"], "cutoff");
    assert!(b.w.asked.lock().unwrap().is_empty());
    assert!(b.sql("SELECT id FROM workflow_runs").is_empty());
}

#[tokio::test]
async fn an_ordinary_answer_and_a_manual_run_cannot_signal_completion() {
    let b = Bench::new().await;
    let row = b.op("routines.save", watch(5)).await;
    let id = &row["id"];
    b.w.answers.lock().unwrap().push(json!({"text":"Ready","data":{"complete":true}}));
    b.op("routines.run_now", json!({"id":id})).await;
    history(&b, id, "done").await;
    b.w.answers
        .lock()
        .unwrap()
        .push(json!({"text":"complete","data":{"complete":false,"report":"Nothing new."}}));
    b.set_clock(START + HOUR);
    history(&b, id, "nothing_new").await;
    assert_eq!(b.op("routines.get", json!({"id":id})).await["state"], "active");
}

#[tokio::test]
async fn extension_replaces_the_old_wake_and_keeps_the_original_interval() {
    let b = Bench::new().await;
    let row = b.op("routines.save", watch(1)).await;
    let id = &row["id"];
    let old = b.op("routines.get", json!({"id":id})).await;
    assert!(old["next_at"].is_null());
    b.set_clock(START + 30 * MINUTE);
    let mut longer = watch(3);
    longer["id"] = id.clone();
    longer["expected"] = old["revision"].clone();
    let extended = b.op("routines.save", longer).await;
    assert_eq!(extended["next_at"], START + HOUR);
    assert_ne!(old["hash"], extended["hash"]);
    assert_eq!(
        b.sql("SELECT count(*) FROM events WHERE topic='routines' AND kind='deadline_changed'"),
        ["1"]
    );
    assert!(b.owner().call("routines.finish", json!({"id":id,"expected":old["revision"]})).await.is_err());
    b.w.answers.lock().unwrap().push(json!({"text":"Still waiting","data":{"complete":false}}));
    b.set_clock(START + HOUR);
    let h = history(&b, id, "done").await;
    assert_eq!(h[0]["provenance"]["ends_at"], START + 3 * HOUR);
    assert_eq!(b.op("routines.get", json!({"id":id})).await["state"], "active");
    b.set_clock(START + 3 * HOUR);
    history(&b, id, "cutoff").await;
    assert_eq!(b.w.asked.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn deadline_actions_require_the_owner_in_the_same_workspace_and_cannot_be_replayed() {
    use chausar_kernel::{Actor, Role};
    let b = Bench::new().await;
    let r = b.op("routines.save", watch(3)).await;
    let id = &r["id"];
    let other = b.op("workspaces.create", json!({"name":"Nursery","kind":"business"})).await;
    let outsider = b.k.ctx(Actor::Owner, other["id"].as_str());
    let member = b.owner().with_actor(Actor::Person { device_id: "dev_visitor".into(), role: Role::Member });
    for op in ["routines.finish", "routines.test"] {
        assert!(outsider.call(op, json!({"id":id})).await.is_err());
        assert!(member.call(op, json!({"id":id})).await.is_err());
    }
    for _ in 0..2 {
        b.op("routines.finish", json!({"id":id})).await;
    }
    assert_eq!(b.sql("SELECT count(*) FROM routine_log WHERE outcome='completed'"), ["1"]);
    assert!(b.w.asked.lock().unwrap().is_empty());
}
