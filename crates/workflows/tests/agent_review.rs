//! A child that lost its acknowledgement must stay bound to its original workflow step.

mod common;

use chausar_kernel::{Code, Ctx, NewEvent, testkit};
use common::*;
use serde_json::{Value, json};
use std::sync::atomic::Ordering::SeqCst;

async fn blocked(owner: &Ctx, workflow: &str, agent: &str) {
    let diagnosis = owner.call("workflows.diagnose", json!({"id":workflow})).await.unwrap();
    let fixes = diagnosis["fixes"].as_array().unwrap();
    assert_eq!(fixes.len(), 1, "{diagnosis}");
    assert_eq!(fixes[0]["kind"], "answer");
    assert_eq!(fixes[0]["target"], agent);
    assert!(fixes[0]["text"].as_str().unwrap().contains("add a note"));

    let refused = owner.call("workflows.run_retry", json!({"id":workflow})).await.unwrap_err();
    assert_eq!(refused.code, Code::Uncertain);
    assert!(refused.recovery.unwrap().contains("add a note"));
}

fn agent_state(b: &Bench, id: &str, state: &str, result: Value) {
    b.w.runs.lock().unwrap().insert(id.into(), (state.into(), result));
    let ws = testkit::first_workspace(&b.k);
    b.k.db().write(|tx| tx.emit(NewEvent::new(&ws, "runs", "state", id, json!({"to":state})))).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn workflow_retry_waits_for_review_and_uses_the_original_agent_result() {
    for nested in [false, true] {
        let b = Bench::new().await;
        b.w.agent_actions.store(true, SeqCst);
        let worker = b
            .live(json!({
                "nodes": [start(), node("agent", "agent", json!({"prompt":"Do the sample action"}))],
                "edges": lines("start>agent"),
            }))
            .await;
        let id = if nested {
            b.live(json!({
                "nodes": [start(), node("agent", "workflow", json!({"workflow_id":worker}))],
                "edges": lines("start>agent"),
            }))
            .await
        } else {
            worker
        };
        let workflow = b.run(&id, json!({})).await;
        b.until(&workflow, &["waiting"]).await;
        testkit::eventually("the workflow step has recorded the agent wait", || {
            b.sql("SELECT count(*) FROM workflow_steps WHERE wait_kind='agent'") == ["1"]
        })
        .await;
        let agent = b.w.runs.lock().unwrap().keys().next().unwrap().to_string();
        assert_eq!(b.w.done(), ["agent action"]);
        agent_state(
            &b,
            &agent,
            "failed",
            json!({"error":{"code":"uncertain","message":"An approved tool may have run."}}),
        );
        let failed = b.until(&workflow, &["failed"]).await;
        assert_eq!(failed["error"]["code"], "uncertain");
        blocked(&b.owner(), &workflow, &agent).await;
        assert_eq!(b.w.done(), ["agent action"]);

        let k = crash(&b.k, &b.w).await;
        let b = Bench { k, w: b.w };
        blocked(&b.owner(), &workflow, &agent).await;
        assert_eq!(b.w.done(), ["agent action"]);
        let no_note = b.owner().call("runs.resume", json!({"id":agent,"note":"  "})).await.unwrap_err();
        assert_eq!(no_note.code, Code::Uncertain);
        b.op("runs.resume", json!({"id":agent,"note":"I checked the action. Report what already happened."}))
            .await;
        blocked(&b.owner(), &workflow, &agent).await;

        agent_state(&b, &agent, "done", json!({"text":"The sample action was confirmed."}));
        let diagnosis = b.op("workflows.diagnose", json!({"id":workflow})).await;
        assert!(diagnosis["fixes"].as_array().unwrap().iter().any(|f| f["kind"] == "retry"));
        b.op("workflows.run_retry", json!({"id":workflow})).await;
        let done = b.until(&workflow, &["done"]).await;
        assert_eq!(done["output"], json!({"run_id":agent,"text":"The sample action was confirmed."}));
        assert_eq!(b.w.asked.lock().unwrap().len(), 1);
        assert_eq!(b.w.done(), ["agent action"]);
        if !nested {
            assert_eq!(done["cost_micros"], 1500);
        }
        b.k.shutdown().await;
    }
}
