//! Retry an original set of loop passes using the published fix and the real engine journal.

mod common;
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Code, Ctx, Dispatch, Effect, MINUTE, Module, Op, Setup, testkit};
use common::*;
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering::SeqCst},
};
use tokio::sync::{Barrier, Semaphore};

async fn publish(b: &Bench, wf: &str, definition: Value) {
    let saved = b.op("workflows.save", json!({"id": wf, "definition": definition})).await;
    b.op("workflows.publish", json!({"id": wf, "version": saved["version"]})).await;
}

async fn step_reaches(b: &Bench, run: &str, node: &str, iter: &str, state: &str) -> Value {
    testkit::eventually(&format!("{node}@{iter} to be {state}"), || {
        b.k.db()
            .read(|db| {
                Ok(db
                    .prepare_cached(
                        "SELECT 1 FROM workflow_steps WHERE run_id=? AND node_id=? AND iter=? AND state=?",
                    )?
                    .exists(params![run, node, iter, state])?)
            })
            .unwrap()
    })
    .await;
    let view = b.op("workflows.run_get", json!({"id": run, "iter": iter})).await;
    let tag = if iter.is_empty() { node.to_owned() } else { format!("{node}@{iter}") };
    step(&view, &tag).clone()
}

async fn approve(b: &Bench, step: &Value) -> String {
    let id = step["wait"]["key"].as_str().unwrap().strip_prefix("approval:").unwrap();
    b.op("approvals.answer", json!({"id": id, "seen": testkit::seen(id), "approve": true})).await;
    id.to_owned()
}

async fn race_retry(b: &Bench, request: &Value, stale: Value) -> Value {
    let barrier = Arc::new(Barrier::new(3));
    let submit = |input| {
        let owner = b.owner();
        let barrier = barrier.clone();
        tokio::spawn(async move {
            barrier.wait().await;
            owner.call("workflows.run_retry_current", input).await
        })
    };
    let (first, second, stale) =
        tokio::join!(submit(request.clone()), submit(request.clone()), submit(stale));
    let first = first.unwrap().unwrap();
    assert_eq!(second.unwrap().unwrap()["id"], first["id"]);
    assert_eq!(stale.unwrap().unwrap_err().code, Code::Conflict);
    first
}

fn nested(value: &str) -> Value {
    json!({
        "nodes": [
            start(),
            node("outer", "each", json!({"items": ["north", "south", "east"], "concurrency": 2})),
            node("inner", "each", json!({"items": ["alpha", "beta"], "concurrency": 2})),
            tool("send", "shop.send", json!({"to": "{{ loops.outer.item }}-{{ item }}", "text": "ack"})),
            node("fix", "condition", json!({"expression": "loops.outer.index == 1 and index == 0"})),
            node("shape", "transform", json!({"value": value})),
            tool("follow_up", "shop.send", json!({"to": "reviewer", "text": "{{ nodes.shape.output }}"})),
            node("hold", "condition", json!({"expression": "loops.outer.index == 2 and index == 0"})),
            node("wait", "wait", json!({"for": "1m"})),
            node("keep", "transform", json!({"value": "{{ nodes.send.output.id }}"})),
            node("batch", "transform", json!({"value": "{{ nodes.inner.output.results }}"})),
            node("end", "end", json!({"result": "{{ nodes.outer.output.results }}"})),
        ],
        "edges": lines("start>outer, outer.item>inner, inner.item>send, send>fix, fix.yes>shape, shape>follow_up, fix.no>hold, hold.yes>wait, hold.no>keep, wait>keep, inner.done>batch, outer.done>end")
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_nested_passes_keep_their_results_and_review_new_work_after_restart() {
    let b = Bench::new().await;
    let wf = b.live(nested("{{ item | money }}")).await;
    let old = b.run(&wf, json!({})).await;
    // Let the first batch finish and the other batches settle their higher-numbered passes first.
    for iter in
        ["outer:0/inner:0", "outer:0/inner:1", "outer:1/inner:1", "outer:2/inner:1", "outer:2/inner:0"]
    {
        let send = step_reaches(&b, &old, "send", iter, "waiting").await;
        approve(&b, &send).await;
        step_reaches(&b, &old, "send", iter, "done").await;
    }
    let original_wait = step_reaches(&b, &old, "wait", "outer:2/inner:0", "waiting").await;
    let deadline = original_wait["wait"]["until"].as_i64().unwrap();
    let send = step_reaches(&b, &old, "send", "outer:1/inner:0", "waiting").await;
    let attention = b.view(&old).await;
    assert_eq!(attention["waits"][0]["step_id"], send["id"]);
    assert_eq!(step(&attention, "send@outer:1/inner:0")["id"], send["id"]);
    approve(&b, &send).await;
    let failed = b.until(&old, &["failed"]).await;
    assert_eq!(failed["error"]["node_id"], "shape");
    assert_eq!(failed["error"]["iter"], "outer:1/inner:0");
    assert_eq!(step(&failed, "shape@outer:1/inner:0")["state"], "failed");
    for (tag, n) in [("outer", 1), ("inner@outer:1", 0)] {
        let rounds = b.op("workflows.run_rounds", json!({"id":step(&failed,tag)["id"]})).await;
        assert_eq!(rounds[n]["error"]["message"], failed["error"]["message"]);
        assert_eq!(rounds[n]["done"], false);
    }
    let sibling = b.op("workflows.run_get", json!({"id":old,"iter":"outer:1/inner:1"})).await;
    assert_eq!(step(&sibling, "keep@outer:1/inner:1")["state"], "done");
    assert_eq!(failed["receipts"].as_array().unwrap().len(), 6);
    assert_eq!(b.w.done().len(), 6);

    publish(&b, &wf, nested("first fix {{ item }}")).await;
    let superseded = b.op("workflows.run_retry_review", json!({"id": old})).await;
    publish(&b, &wf, nested("review {{ loops.outer.item }} {{ item }}")).await;
    let review = b.op("workflows.run_retry_review", json!({"id": old})).await;
    assert_eq!(review["failed_step"], "shape@outer:1/inner:0");
    let kept = review["kept_steps"].as_array().unwrap();
    for tag in ["inner@outer:0", "send@outer:1/inner:0", "keep@outer:1/inner:1", "keep@outer:2/inner:1"] {
        assert!(kept.contains(&json!(tag)), "{review}");
    }
    let request = json!({"id": old, "fingerprint": review["fingerprint"]});
    let stale = json!({"id": old, "fingerprint": superseded["fingerprint"]});

    b.set_clock(deadline - MINUTE / 2);
    let b = Bench { k: crash(&b.k, &b.w).await, w: b.w.clone() };
    let run = race_retry(&b, &request, stale).await;
    let id = run["id"].as_str().unwrap();
    assert_ne!(id, old);
    assert_eq!(run["version"], review["version"]);
    assert_eq!(b.sql("SELECT count(*) FROM workflow_runs"), ["2"]);
    let follow_up = step_reaches(&b, id, "follow_up", "outer:1/inner:0", "waiting").await;
    let wait = step_reaches(&b, id, "wait", "outer:2/inner:0", "waiting").await;
    assert_eq!(wait["wait"]["until"], deadline);
    assert_eq!(b.w.done().len(), 6);
    let first = b.op("workflows.run_get", json!({"id": id, "iter": "outer:0/inner:0"})).await;
    let inner = step(&first, "inner@outer:0");
    assert_eq!(inner["pinned"], true);
    let rounds = b.op("workflows.run_rounds", json!({"id": inner["id"]})).await;
    assert!(rounds.as_array().is_some_and(|r| r.len() == 2 && r.iter().all(|p| p["done"] == true)));
    let south = b.op("workflows.run_get", json!({"id": id, "iter": "outer:1/inner:1"})).await;
    assert_eq!(step(&south, "send@outer:1/inner:1")["pinned"], true);
    let rounds = b.op("workflows.run_rounds", json!({"id": step(&south, "inner@outer:1")["id"]})).await;
    assert_eq!(rounds[0]["done"], false);
    assert_eq!(rounds[1]["done"], true);

    let b = Bench { k: crash(&b.k, &b.w).await, w: b.w.clone() };
    assert_eq!(b.op("workflows.run_retry_current", request.clone()).await["id"], id);
    let after_restart = step_reaches(&b, id, "follow_up", "outer:1/inner:0", "waiting").await;
    assert_eq!(after_restart["wait"]["key"], follow_up["wait"]["key"]);
    assert_eq!(step(&b.view(id).await, "follow_up@outer:1/inner:0")["id"], follow_up["id"]);
    assert_eq!(b.view(&old).await, failed);
    assert_eq!(b.w.done().len(), 6);
    approve(&b, &after_restart).await;
    let sent = step_reaches(&b, id, "follow_up", "outer:1/inner:0", "done").await;
    let receipts = b.view(id).await["receipts"].clone();
    assert_eq!(receipts[0]["state"], "confirmed");
    assert_eq!(b.w.done().len(), 7);

    let b = Bench { k: crash(&b.k, &b.w).await, w: b.w.clone() };
    assert_eq!(b.op("workflows.run_retry_current", request).await["id"], id);
    assert_eq!(step_reaches(&b, id, "follow_up", "outer:1/inner:0", "done").await, sent);
    assert_eq!(b.view(id).await["receipts"], receipts);
    assert_eq!(b.w.done().len(), 7);
    b.set_clock(deadline + 1);
    let done = b.until(id, &["done", "failed"]).await;
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(
        done["output"],
        json!([
            ["msg-north-alpha", "msg-north-beta"],
            [{"id": "msg-reviewer"}, "msg-south-beta"],
            ["msg-east-alpha", "msg-east-beta"]
        ])
    );
    assert_eq!(done["receipts"].as_array().unwrap().len(), 1);
    assert_eq!(done["receipts"][0]["step"], "follow_up@outer:1/inner:0");
    assert_eq!(
        b.w.done(),
        [
            "send east-alpha ack",
            "send east-beta ack",
            "send north-alpha ack",
            "send north-beta ack",
            "send reviewer review south alpha",
            "send south-alpha ack",
            "send south-beta ack"
        ]
    );
    assert_eq!(b.sql("SELECT count(*) FROM workflow_runs"), ["2"]);
    assert_eq!(b.sql("SELECT count(*) FROM receipts WHERE state='confirmed'"), ["7"]);
    assert_eq!(b.sql("SELECT count(*) FROM approvals WHERE tool='shop.send'"), ["7"]);
    assert_eq!(b.view(&old).await, failed);
    b.k.shutdown().await;
}

struct GatedSend {
    calls: AtomicUsize,
    release: Semaphore,
}

struct Fixture(Arc<GatedSend>);

impl Module for Fixture {
    fn name(&self) -> &'static str {
        "gated_send"
    }

    fn register(&self, setup: &mut Setup) {
        let gate = self.0.clone();
        setup.ops.add(
            Op::new(Effect::Send, "fixture.send", "Send a test item"),
            move |ctx: Ctx, input: Send| {
                let gate = gate.clone();
                async move {
                    let key = input.key.as_deref().unwrap();
                    let receipt = ctx
                        .external("fixture.send", key, "Send a test item", json!(input), || async {
                            gate.calls.fetch_add(1, SeqCst);
                            gate.release.acquire().await.unwrap().forget();
                            Dispatch::Confirmed(json!({"value": "sent once"}))
                        })
                        .await?;
                    Ok(receipt.response.unwrap())
                }
            },
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approved_sibling_finishes_after_failure_and_its_result_carries_forward() {
    let gate = Arc::new(GatedSend { calls: AtomicUsize::new(0), release: Semaphore::new(0) });
    let w = Arc::new(World::default());
    let mut modules = modules(&w, 0);
    modules.push(Box::new(Fixture(gate.clone())));
    let b = Bench { k: testkit::kernel(modules).await, w };
    let definition = |value: &str| {
        json!({
            "nodes": [start(),
                node("each", "each", json!({"items": ["keep", "fix"], "concurrency": 2})),
                node("pick", "condition", json!({"expression": "index == 0"})),
                tool("send", "fixture.send", json!({"to": "fixture"})),
                node("wait", "wait", json!({"for": "1m"})),
                node("shape", "transform", json!({"value": value})),
            ],
            "edges": lines("start>each, each.item>pick, pick.yes>send, pick.no>wait, wait>shape"),
        })
    };
    let wf = b.live(definition("{{ item | money }}")).await;
    let old = b.run(&wf, json!({})).await;
    let sending = step_reaches(&b, &old, "send", "each:0", "waiting").await;
    approve(&b, &sending).await;
    testkit::eventually("the approved fixture reaches dispatch", || gate.calls.load(SeqCst) == 1).await;
    b.set_clock(b.k.now() + MINUTE + 1);
    let failed = b.until(&old, &["failed"]).await;
    assert_eq!(failed["error"]["iter"], "each:1");
    assert_eq!(failed["receipts"][0]["state"], "sending");
    // The dispatch has reached the service, but there is no receipt wait yet.
    let early = b.owner().call("workflows.run_retry", json!({"id":old})).await.unwrap_err();
    assert_eq!(early.code, Code::Conflict);
    assert_eq!(b.view(&old).await, failed);
    publish(&b, &wf, definition("fixed")).await;
    let error = b.owner().call("workflows.run_retry_review", json!({"id": old})).await.unwrap_err();
    assert_eq!(error.code, Code::Conflict);
    assert_eq!(error.message, "Work from the earlier run still needs to settle.");
    assert_eq!(b.sql("SELECT count(*) FROM workflow_runs"), ["1"]);

    gate.release.add_permits(1);
    step_reaches(&b, &old, "send", "each:0", "done").await;
    let review = b.op("workflows.run_retry_review", json!({"id": old})).await;
    assert!(review["kept_steps"].as_array().unwrap().contains(&json!("send@each:0")));
    let run =
        b.op("workflows.run_retry_current", json!({"id": old, "fingerprint": review["fingerprint"]})).await;
    let done = b.until(run["id"].as_str().unwrap(), &["done", "failed"]).await;
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(output(&done, "each")["results"], json!([{"value": "sent once"}, "fixed"]));
    assert_eq!(gate.calls.load(SeqCst), 1);
    assert_eq!(b.sql("SELECT state FROM receipts"), ["confirmed"]);
    b.k.shutdown().await;
}
