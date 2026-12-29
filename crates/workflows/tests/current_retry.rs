//! A published-settings retry is a separate, owner-reviewed attempt in the real kernel.

mod common;
use chausar_kernel::{Actor, Autonomy, Code, testkit};
use common::*;
use serde_json::{Value, json};

async fn publish(b: &Bench, id: &str, definition: Value) -> Value {
    let saved = b.op("workflows.save", json!({"id": id, "definition": definition})).await;
    b.op("workflows.publish", json!({"id": id, "version": saved["version"]})).await
}

async fn approve(b: &Bench, run: &Value) -> Value {
    let key = run["waits"][0]["key"].as_str().unwrap();
    let id = key.strip_prefix("approval:").unwrap();
    b.op("approvals.answer", json!({"id": id, "seen": testkit::seen(id), "approve": true})).await
}

fn finish(failed: bool) -> Value {
    node("end", "end", json!({"failed": failed, "result": "fixed"}))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reviewed_attempt_reuses_the_send_and_requests_its_own_approval() {
    let b = Bench::new().await;
    let def = |text: &str, message: &str| {
        json!({
            "inputs": [{"id": "who", "label": "Who", "required": true}],
            "nodes": [start(),
                tool("first", "shop.send", json!({"to": "{{ trigger.who }}", "text": "first"})),
                node("shape", "transform", json!({"value": text})),
                tool("second", "shop.send", json!({"to": "{{ trigger.who }}", "text": message})),
                node("end", "end", json!({"result": {
                    "saved": "{{ nodes.first.output.id }}", "value": "{{ nodes.shape.output }}"
                }}))],
            "edges": lines("start>first, first>shape, shape>second, second>end")
        })
    };
    let id = b.live(def("{{ trigger.who | money }}", "old")).await;
    let original = b.run(&id, json!({"who": "asha"})).await;
    let first = b.until(&original, &["waiting"]).await;
    approve(&b, &first).await;
    let previous = b.until(&original, &["failed"]).await;
    assert_eq!(previous["error"]["node_id"], "shape");
    assert_eq!(b.w.done(), ["send asha first"]);

    let v2 = publish(&b, &id, def("second version", "updated")).await;
    let review = b.op("workflows.run_retry_review", json!({"id": original})).await;
    assert_eq!(review["status"], "ready");
    assert_eq!(review["version"], v2["version"]);
    assert_eq!(review["kept_steps"], json!(["first"]));
    assert_eq!(b.view(&original).await, previous);

    let v3 = publish(&b, &id, def("third version", "approved separately")).await;
    let request = |r: &Value| json!({"id": original, "fingerprint": r["fingerprint"]});
    let e = b.owner().call("workflows.run_retry_current", request(&review)).await.unwrap_err();
    assert_eq!(e.code, Code::Conflict);
    assert_eq!(b.sql("SELECT count(*) FROM workflow_runs"), ["1"]);

    let fresh = b.op("workflows.run_retry_review", json!({"id": original})).await;
    // An unpublished edit cannot silently replace the version in the review.
    b.op("workflows.save", json!({"id": id, "definition": def("draft", "draft")})).await;
    let next = b.op("workflows.run_retry_current", request(&fresh)).await;
    let attempt = next["id"].as_str().unwrap();
    assert_ne!(attempt, original);
    assert_eq!(next["version"], v3["version"]);
    assert_eq!(next["input"], previous["input"]);
    assert_eq!(next["options"]["retry_of"], original);
    let new_wait = b.until(attempt, &["waiting"]).await;
    assert_eq!(new_wait["via"], "retry");
    assert_eq!(new_wait["started_on"], "this_server");
    assert_eq!(b.op("workflows.runs", json!({"workflow_id":id})).await["runs"][0]["via"], "retry");
    assert_ne!(new_wait["waits"][0]["key"], first["waits"][0]["key"]);
    assert_eq!(step(&new_wait, "first")["pinned"], true);
    assert_eq!(step(&new_wait, "first")["output"], step(&previous, "first")["output"]);
    assert_eq!(b.w.done(), ["send asha first"]);
    assert_eq!(b.view(&original).await, previous);
    assert_eq!(b.op("workflows.run_retry_current", request(&fresh)).await["id"], attempt);
    let e = b.owner().call("workflows.run_retry", json!({"id": original})).await.unwrap_err();
    assert_eq!(e.code, Code::Conflict);
    let reopened = b.op("workflows.run_retry_review", json!({"id": original})).await;
    assert_eq!(reopened, json!({"status": "started", "run_id": attempt}));
    let why = b.op("workflows.diagnose", json!({"id": original})).await;
    assert_eq!(why["fixes"][0]["target"], attempt);

    approve(&b, &new_wait).await;
    let done = b.until(attempt, &["done"]).await;
    assert_eq!(done["output"], json!({"saved": "msg-asha", "value": "third version"}));
    assert_eq!(b.w.done(), ["send asha approved separately", "send asha first"]);
    assert_eq!(done["receipts"].as_array().unwrap().len(), 1);
    assert_eq!(b.view(&original).await, previous);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tool_with_failed_input_preparation_can_use_the_fix() {
    let b = Bench::new().await;
    let def = |text: &str| {
        json!({
            "inputs": [{"id": "who", "label": "Who", "required": true}],
            "nodes": [start(), tool("send", "shop.send", json!({"to": "{{ trigger.who }}", "text": text}))],
            "edges": lines("start>send"),
        })
    };
    let id = b.live(def("{{ trigger.who | money }}")).await;
    let old = b.run(&id, json!({"who": "asha"})).await;
    let failed = b.until(&old, &["failed"]).await;
    assert!(step(&failed, "send")["input"].is_null());
    assert!(b.w.done().is_empty());

    publish(&b, &id, def("fixed message")).await;
    let review = b.op("workflows.run_retry_review", json!({"id": old})).await;
    let request = json!({"id": old, "fingerprint": review["fingerprint"]});
    let (left, right) = tokio::join!(
        b.op("workflows.run_retry_current", request.clone()),
        b.op("workflows.run_retry_current", request),
    );
    assert_eq!(left["id"], right["id"]);
    assert_eq!(b.sql("SELECT count(*) FROM workflow_runs"), ["2"]);
    let id = left["id"].as_str().unwrap();
    let waiting = b.until(id, &["waiting"]).await;
    assert!(b.w.done().is_empty());
    approve(&b, &waiting).await;
    b.until(id, &["done"]).await;
    assert_eq!(b.w.done(), ["send asha fixed message"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn prior_answers_and_attempted_tools_cannot_be_replayed_with_new_settings() {
    let b = Bench::new().await;
    let def = |failed: bool| {
        json!({
            "nodes": [start(), node("check", "human", json!({"question": "Approve this version?"})), finish(failed)],
            "edges": lines("start>check, check>end")
        })
    };
    let id = b.live(def(true)).await;
    let answered = b.run(&id, json!({})).await;
    b.until(&answered, &["waiting"]).await;
    let q = b.op("workflows.questions", json!({"run_id": answered})).await;
    b.op("workflows.answer", json!({"id": q[0]["id"], "note": "I reviewed the old version"})).await;
    b.until(&answered, &["failed"]).await;
    publish(&b, &id, def(false)).await;
    let e = b.owner().call("workflows.run_retry_review", json!({"id": answered})).await.unwrap_err();
    assert_eq!(e.message, "A person already answered a question in this run.");

    let attempt =
        |name: &str| json!({"nodes": [start(), tool("tool", name, json!({}))], "edges": lines("start>tool")});
    let id = b.live(attempt("shop.broken")).await;
    let old = b.run(&id, json!({})).await;
    b.until(&old, &["failed"]).await;
    publish(&b, &id, attempt("shop.items")).await;
    let e = b.owner().call("workflows.run_retry_review", json!({"id": old})).await.unwrap_err();
    assert_eq!(e.code, Code::Conflict);
    assert_eq!(b.sql("SELECT count(*) FROM workflow_runs"), ["2"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_owner_in_the_run_workspace_can_review_and_start() {
    let b = Bench::new().await;
    let def = |failed| json!({"nodes": [start(), finish(failed)], "edges": lines("start>end")});
    let id = b.live(def(true)).await;
    let old = b.run(&id, json!({})).await;
    b.until(&old, &["failed"]).await;
    publish(&b, &id, def(false)).await;
    let given = json!({"id": old});
    let review = b.op("workflows.run_retry_review", given.clone()).await;
    let confirmation = json!({"id": old, "fingerprint": review["fingerprint"]});
    let other = b.op("workspaces.create", json!({"name": "Other workspace", "kind": "business"})).await;
    let elsewhere = b.k.ctx(Actor::Owner, other["id"].as_str());
    let agent = testkit::agent(&b.k, "agt_x");
    for (op, input) in [("workflows.run_retry_review", given), ("workflows.run_retry_current", confirmation)]
    {
        for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
            b.w.levels.lock().unwrap().insert("agt_x".into(), level);
            assert_eq!(agent.call(op, input.clone()).await.unwrap_err().code, Code::Denied);
        }
        assert_eq!(elsewhere.call(op, input).await.unwrap_err().code, Code::NotFound);
    }
    assert_eq!(b.sql("SELECT count(*) FROM workflow_runs"), ["1"]);
}
