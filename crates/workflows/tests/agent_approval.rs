//! Approved background questions feed their eventual answer into condition loops.

mod common;

use chausar_kernel::{MINUTE, NewEvent, testkit};
use common::*;
use serde_json::{Value, json};

async fn repeat(b: &Bench, kind: &str) -> String {
    b.op(
        "permissions.save",
        json!({"policy": {"title": "Review questions", "rule": "ask", "scope": {"tools": ["agents.ask"]}}}),
    )
    .await;
    b.live(json!({
        "nodes": [start(),
            node("repeat", "each", json!({
                "until": {"rules": [{"value": "{{ item.text }}", "op": "eq", "to": "ready"}]},
                "max": 3,
            })),
            node("check", kind, json!({"prompt": "Check sample {{ index }}"})),
            node("end", "end", json!({"result": "{{ nodes.repeat.output }}"})),
        ],
        "edges": lines("start>repeat, repeat.item>check, repeat.done>end"),
    }))
    .await
}

async fn approve(b: &Bench, request: &str) {
    b.op("approvals.answer", json!({"id": request, "approve": true, "seen": testkit::seen(request)})).await;
}

async fn agent_wait(b: &Bench, run: &str) -> String {
    let waiting = b.until(run, &["waiting", "done", "failed"]).await;
    assert_eq!(waiting["waits"][0]["kind"], "agent", "{waiting}");
    waiting["waits"][0]["key"].as_str().unwrap().strip_prefix("agent_run:").unwrap().to_string()
}

fn answer(b: &Bench, id: &str, text: &str) -> i64 {
    b.w.runs.lock().unwrap().insert(id.into(), ("done".into(), json!({"text": text})));
    let ws = testkit::first_workspace(&b.k);
    b.k.db().write(|tx| tx.emit(NewEvent::new(&ws, "runs", "state", id, json!({"to": "done"})))).unwrap()
}

async fn interrupt_wait(b: &Bench, workflow: &str) -> String {
    // Interrupt the workflow worker, including its attempt to record a failed job.
    // The independent approval worker can still save the owner's yes and start the run.
    let interrupted = std::sync::Arc::new(tokio::sync::Notify::new());
    let cut = interrupted.clone();
    b.k.db()
        .write(|tx| {
            tx.create_scalar_function(
                "worker_interrupted",
                0,
                rusqlite::functions::FunctionFlags::SQLITE_UTF8,
                move |_| {
                    cut.notify_one();
                    Ok(0)
                },
            )?;
            tx.execute_batch(
                "CREATE TEMP TRIGGER interrupt_approval_wait BEFORE UPDATE OF wait_kind ON workflow_steps
                 WHEN NEW.wait_kind='approval' BEGIN SELECT RAISE(ABORT, 'interrupted journal'); END;
                 CREATE TEMP TRIGGER interrupt_worker BEFORE UPDATE OF error ON jobs
                 WHEN OLD.kind='workflows.step' AND NEW.error IS NOT NULL
                   AND EXISTS (SELECT 1 FROM workflow_steps WHERE job_id=OLD.id AND node_id='check'
                               AND state='running')
                 BEGIN SELECT worker_interrupted(); SELECT RAISE(ABORT, 'worker interrupted'); END;",
            )?;
            Ok(())
        })
        .unwrap();
    let run = b.run(workflow, json!({})).await;
    tokio::time::timeout(std::time::Duration::from_secs(10), interrupted.notified())
        .await
        .expect("the workflow worker was interrupted");
    run
}

#[tokio::test(flavor = "multi_thread")]
async fn restart_reuses_the_approved_model_run_and_exits_on_its_answer() {
    let b = Bench::new().await;
    let workflow = repeat(&b, "model").await;
    let run = interrupt_wait(&b, &workflow).await;
    assert_eq!(b.sql("SELECT state FROM approvals WHERE tool='agents.ask'"), ["pending"]);
    assert_eq!(b.sql("SELECT state FROM workflow_steps WHERE node_id='check'"), ["running"]);
    assert!(b.w.asked.lock().unwrap().is_empty());
    let request = b.sql("SELECT id FROM approvals WHERE tool='agents.ask'").remove(0);
    approve(&b, &request).await;
    testkit::eventually("the approved background run", || {
        b.sql("SELECT state FROM approvals WHERE tool='agents.ask'") == ["done"]
    })
    .await;
    let first = b.w.runs.lock().unwrap().keys().next().unwrap().to_string();

    let k = crash(&b.k, &b.w).await;
    let b = Bench { k, w: b.w };
    b.k.clock().advance(MINUTE);
    assert_eq!(agent_wait(&b, &run).await, first);
    assert_eq!(b.sql("SELECT count(*) FROM approvals WHERE tool='agents.ask'"), ["1"]);
    assert_eq!(b.w.asked.lock().unwrap()[0]["tools"], json!([]));
    answer(&b, &first, "try again");

    testkit::eventually("an approval for the second pass", || {
        b.sql("SELECT count(*) FROM workflow_steps WHERE wait_kind='approval' AND iter='repeat:1'") == ["1"]
    })
    .await;
    let waiting = b.until(&run, &["waiting"]).await;
    let key = waiting["waits"][0]["key"].as_str().unwrap();
    approve(&b, key.strip_prefix("approval:").unwrap()).await;
    testkit::eventually("the second background run", || {
        b.sql("SELECT count(*) FROM workflow_steps WHERE wait_kind='agent' AND iter='repeat:1'") == ["1"]
    })
    .await;
    let second = agent_wait(&b, &run).await;
    assert_ne!(second, first);
    answer(&b, &second, "ready");

    let finished = b.until(&run, &["done", "failed"]).await;
    assert_eq!(finished["state"], "done", "{finished}");
    assert_eq!(
        finished["output"],
        json!({
            "count": 2, "failed": 0, "met": true,
            "last": {"run_id": second, "text": "ready"},
            "results": [{"run_id": first, "text": "try again"}, {"run_id": second, "text": "ready"}],
        })
    );
    assert_eq!(finished["cost_micros"], 3000);
    assert_eq!(b.w.asked.lock().unwrap().len(), 2);
    assert_eq!(b.sql("SELECT count(*) FROM approvals WHERE tool='agents.ask' AND state='done'"), ["2"]);
    b.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_an_approved_agent_stops_the_loop_even_if_its_result_arrives_late() {
    let b = Bench::new().await;
    let run = b.run(&repeat(&b, "agent").await, json!({})).await;
    let waiting = b.until(&run, &["waiting"]).await;
    let key = waiting["waits"][0]["key"].as_str().unwrap();
    approve(&b, key.strip_prefix("approval:").unwrap()).await;
    testkit::eventually("the approved agent is linked to its step", || {
        b.sql("SELECT count(*) FROM workflow_steps WHERE wait_kind='agent'") == ["1"]
    })
    .await;
    let agent = agent_wait(&b, &run).await;
    assert_eq!(b.w.asked.lock().unwrap()[0]["tools"], json!(["*"]));
    b.op("workflows.run_cancel", json!({"id": run})).await;
    testkit::eventually("the original agent is stopped", || {
        b.sql("SELECT state FROM jobs WHERE kind='workflows.stop_agent'") == ["done"]
    })
    .await;

    let k = crash(&b.k, &b.w).await;
    let b = Bench { k, w: b.w };
    let late = answer(&b, &agent, "try again");
    testkit::eventually("the workflow has received the late result", || {
        b.sql(&format!("SELECT seq >= {late} FROM event_cursors WHERE name='workflows'")) == ["1"]
    })
    .await;
    let stopped = b.view(&run).await;
    assert_eq!(stopped["state"], "cancelled", "{stopped}");
    assert_eq!(stopped["output"], Value::Null);
    assert_eq!(
        b.sql("SELECT node_id || '@' || iter FROM workflow_steps WHERE state='stopped' ORDER BY rowid"),
        ["repeat@", "check@repeat:0"]
    );
    assert_eq!(b.sql("SELECT count(*) FROM workflow_rounds"), ["1"]);
    assert_eq!(b.w.asked.lock().unwrap().len(), 1);
    assert_eq!(b.w.done(), [format!("stopped {agent}")]);
    b.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn cancellation_survives_an_approval_result_recorded_after_restart() {
    let b = Bench::new().await;
    let run = b.run(&repeat(&b, "agent").await, json!({})).await;
    let waiting = b.until(&run, &["waiting"]).await;
    let key = waiting["waits"][0]["key"].as_str().unwrap();
    b.k.db()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TEMP TRIGGER interrupt_approval_result BEFORE UPDATE OF state ON approvals
             WHEN NEW.state='done' BEGIN SELECT RAISE(ABORT, 'interrupted approval'); END;",
            )?;
            Ok(())
        })
        .unwrap();
    approve(&b, key.strip_prefix("approval:").unwrap()).await;
    testkit::eventually("the approval's background work starts before the result is recorded", || {
        b.sql("SELECT state FROM jobs WHERE kind='kernel.approved_call'") == ["failed"]
    })
    .await;
    let agent = b.w.runs.lock().unwrap().keys().next().unwrap().to_string();
    assert_eq!(b.sql("SELECT state FROM approvals WHERE tool='agents.ask'"), ["approved"]);
    b.op("workflows.run_cancel", json!({"id": run})).await;

    let k = crash(&b.k, &b.w).await;
    let b = Bench { k, w: b.w };
    testkit::eventually("the recovered approval's agent is stopped", || {
        b.sql("SELECT state FROM jobs WHERE kind='workflows.stop_agent'") == ["done"]
    })
    .await;
    assert_eq!(b.sql("SELECT state FROM approvals WHERE tool='agents.ask'"), ["done"]);
    assert_eq!(b.view(&run).await["state"], "cancelled");
    assert_eq!(b.sql("SELECT count(*) FROM workflow_rounds"), ["1"]);
    assert_eq!(b.w.asked.lock().unwrap().len(), 1);
    assert_eq!(b.w.done(), [format!("stopped {agent}")]);
    b.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn interrupted_tool_review_keeps_the_decision_even_for_a_read_and_a_completed_sibling() {
    for decision in ["done", "declined", "expired"] {
        let approve_it = decision == "done";
        let b = Bench::new().await;
        b.op(
            "permissions.save",
            json!({"policy":{
                "title":"Review the lookup","rule":"ask","scope":{"tools":["shop.flaky"]}
            }}),
        )
        .await;
        let mut check = tool("check", "shop.flaky", json!({}));
        check["timeout_secs"] = json!(90);
        let workflow = b
            .live(json!({
                "nodes":[start(),tool("note","shop.note",json!({"text":"kept"})), check],
                "edges":lines("start>note, note>check"),
            }))
            .await;
        let run = interrupt_wait(&b, &workflow).await;
        let request = b.sql("SELECT id FROM approvals WHERE tool='shop.flaky'").remove(0);
        if decision == "expired" {
            b.k.clock().advance(90 * chausar_kernel::SECOND);
        } else {
            b.op(
                "approvals.answer",
                json!({"id":request,"seen":testkit::seen(&request),"approve":approve_it}),
            )
            .await;
        }
        testkit::eventually("decision saved", || {
            b.sql("SELECT state FROM approvals WHERE tool='shop.flaky'") == [decision]
        })
        .await;
        let k = crash(&b.k, &b.w).await;
        let b = Bench { k, w: b.w };
        b.k.clock().advance(MINUTE);
        let after = b.until(&run, &["done", "failed", "waiting"]).await;
        assert_eq!(after["state"], if approve_it { "done" } else { "failed" }, "{after}");
        assert_eq!(b.sql("SELECT count(*) FROM approvals"), ["1"]);
        assert_eq!(b.sql("SELECT text FROM shop_notes"), ["kept"]);
        if approve_it {
            assert_eq!(b.w.done(), ["flaky", "note kept"]);
        } else {
            assert_eq!(after["error"]["code"], "denied");
            assert_eq!(b.w.done(), ["note kept"]);
            b.op("workflows.run_retry", json!({"id":run})).await;
            // An explicit retry may ask after a decline. An expired owner review
            // stays closed for this same actor and input, even after a restart.
            let retried = b.until(&run, &["waiting", "failed", "done"]).await;
            if decision == "expired" {
                assert_eq!(retried["state"], "failed");
                assert_eq!(retried["error"]["code"], "denied");
                assert_eq!(b.sql("SELECT state FROM approvals"), ["expired"]);
            } else {
                assert_eq!(retried["state"], "waiting");
                assert_eq!(b.sql("SELECT count(*) FROM approvals WHERE state='pending'"), ["1"]);
            }
            assert_eq!(b.w.done(), ["note kept"]);
        }
        b.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_before_the_wait_is_recorded_withdraws_only_the_interrupted_request() {
    let b = Bench::new().await;
    let workflow = b
        .live(json!({"nodes":[start(),tool("check","shop.send",json!({"to":"sample"}))],
        "edges":lines("start>check")}))
        .await;
    let other = b.run(&workflow, json!({})).await;
    b.until(&other, &["waiting"]).await;
    let run = interrupt_wait(&b, &workflow).await;
    b.op("workflows.run_cancel", json!({"id":run})).await;
    assert_eq!(b.sql("SELECT actor->>'$.run_id' FROM approvals WHERE state='pending'"), [other]);
    assert_eq!(b.sql("SELECT actor->>'$.run_id' FROM approvals WHERE state='withdrawn'"), [run]);
    assert!(b.w.done().is_empty());
    b.k.shutdown().await;
}
