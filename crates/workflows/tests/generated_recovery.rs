//! A remote desk may accept the write and lose the reply. Count every HTTP request,
//! including repeats with the same key. Nothing outside the test machine is contacted.
mod common;

use axum::{Json, Router, body::Body, http::HeaderMap, routing::put};
use chausar_kernel::{Code, MINUTE, testkit};
use common::*;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Desk {
    requests: Mutex<Vec<(String, Value)>>,
    accepted: Mutex<Vec<Value>>,
}

impl Desk {
    async fn listen(self: &Arc<Self>, accept: bool) -> String {
        let desk = self.clone();
        let router = Router::new().route(
            "/orders",
            put(move |headers: HeaderMap, Json(body): Json<Value>| {
                let desk = desk.clone();
                async move {
                    let key = headers["idempotency-key"].to_str().unwrap().to_owned();
                    let body = body["order"].clone();
                    let first = {
                        let mut requests = desk.requests.lock().unwrap();
                        let first = !requests.iter().any(|(_, v)| v == &body);
                        requests.push((key, body.clone()));
                        first
                    };
                    if body == "North B" && first {
                        if accept {
                            desk.accepted.lock().unwrap().push(body);
                        }
                        // Read and record the complete request before breaking the response stream.
                        return Body::from_stream(futures::stream::once(async {
                            Err::<String, _>(std::io::Error::other("lost acknowledgement"))
                        }));
                    }
                    desk.accepted.lock().unwrap().push(body.clone());
                    Body::from(json!({"record": body}).to_string())
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/orders", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await });
        url
    }
}

async fn restart(b: Bench) -> Bench {
    Bench { k: crash(&b.k, &b.w).await, w: b.w }
}

async fn setup() -> Bench {
    let b = Bench::new().await;
    b.op("settings.set", json!({"key":"workflows.http_private_hosts","value":["127.0.0.1"]})).await;
    b
}

async fn approve(b: &Bench, step: &Value) -> Value {
    let id = step["wait"]["key"].as_str().unwrap().strip_prefix("approval:").unwrap();
    let answer = json!({"id":id,"seen":testkit::seen(id),"approve":true});
    b.op("approvals.answer", answer.clone()).await;
    answer
}

async fn generate(b: &Bench, url: &str) -> Value {
    let definition = json!({
        "nodes": [
            node("start", "trigger", json!({"on":"schedule", "schedule":{"every":"10m"}, "skip_if_running":true})),
            node("outer", "each", json!({"items":["North","South"],"concurrency":2})),
            node("inner", "each", json!({"items":["A","B"],"concurrency":2})),
            node("write", "http", json!({"method":"PUT","url":url,"body":{"order":"{{ loops.outer.item }} {{ item }}"}})),
            node("pick", "condition", json!({"expression":"loops.outer.index == 0 and index == 1"})),
            node("shape", "transform", json!({"value":"{{ nodes.write.output.body.record }}"})),
            tool("notify", "shop.send", json!({"to":"reviewer","text":"{{ nodes.shape.output }}"})),
            node("keep", "transform", json!({"value":"{{ nodes.write.output.body.record }}"})),
            node("region", "transform", json!({"value":"{{ nodes.inner.output.results }}"})),
            node("end", "end", json!({"result":"{{ nodes.outer.output.results }}"}))
        ],
        "edges": lines("start>outer, outer.item>inner, inner.item>write, write>pick, pick.yes>shape, shape>notify, pick.no>keep, inner.done>region, outer.done>end")
    });
    b.w.answers.lock().unwrap().push(json!({"text":"","data":{
        "title":"Review orders", "definition":definition.to_string(),
        "explanation":"Log each order and request review for North B.", "questions":[]
    }}));
    let draft = b
        .op("workflows.draft", json!({"prompt":"Log orders by region every ten minutes. Review North B."}))
        .await;
    testkit::eventually("the proposed workflow is ready", || {
        b.sql("SELECT state FROM workflow_drafts") != ["writing"]
    })
    .await;
    let written = b.op("workflows.draft_get", json!({"id":draft["id"]})).await;
    assert_eq!(written["state"], "ready", "{written}");
    assert_eq!(b.sql("SELECT count(*) FROM workflows"), ["0"]);
    assert_eq!(b.sql("SELECT count(*) FROM approvals"), ["0"]);
    written["draft"]["definition"].clone()
}

async fn approve_orders(b: &Bench, run: &str, order: [&str; 4]) -> Value {
    let first = b.until(run, &["waiting", "failed"]).await;
    assert_eq!(first["waits"].as_array().unwrap().len(), 4, "{first}");
    let mut stale = Value::Null;
    for (index, iter) in order.iter().enumerate() {
        let view = b.op("workflows.run_get", json!({"id":run, "iter":iter})).await;
        stale = approve(b, step(&view, &format!("write@{iter}"))).await;
        testkit::eventually("each approved request settles on its own pass", || {
            b.sql("SELECT count(*) FROM workflow_steps WHERE node_id='write' AND (state='done' OR wait_kind='receipt')") == [(index+1).to_string()]
        }).await;
    }
    stale
}

#[tokio::test(flavor = "multi_thread")]
async fn a_generated_batch_keeps_the_confirmed_write_in_its_pass_and_reviews_only_new_work() {
    let b = setup().await;
    let desk = Arc::new(Desk::default());
    let url = desk.listen(true).await;
    let mut definition = generate(&b, &url).await;
    assert!(desk.requests.lock().unwrap().is_empty());
    let wf = b.live(definition.clone()).await;
    let run = b.run(&wf, json!({})).await;
    let stale = approve_orders(
        &b,
        &run,
        ["outer:1/inner:1", "outer:0/inner:0", "outer:1/inner:0", "outer:0/inner:1"],
    )
    .await;
    let target = "write@outer:0/inner:1";
    let waiting = b.view(&run).await;
    let write = step(&waiting, target);
    assert_eq!(write["wait"]["kind"], "receipt");
    assert_eq!(waiting["waits"].as_array().unwrap().len(), 1);
    let receipt = waiting["receipts"].as_array().unwrap().iter().find(|r| r["step"] == target).unwrap();
    assert_eq!(receipt["state"], "uncertain");
    assert_eq!(receipt["attempts"], 1);
    assert_eq!(write["wait"]["key"], format!("receipt:{}", receipt["id"].as_str().unwrap()));
    assert_eq!(desk.requests.lock().unwrap()[3].0, format!("wf:{run}:{target}"));
    assert_eq!(desk.accepted.lock().unwrap().len(), 4);
    let sibling = b.op("workflows.run_get", json!({"id":run, "iter":"outer:1/inner:1"})).await;
    assert_eq!(step(&sibling, "keep@outer:1/inner:1")["output"], "South B");

    let b = restart(b).await;
    assert_eq!(step(&b.view(&run).await, target), write);
    assert_eq!(
        b.owner().call("workflows.run_retry", json!({"id":run})).await.unwrap_err().code,
        Code::Conflict
    );
    assert!(b.owner().call("approvals.answer", stale).await.is_err());
    let decision = json!({"id":receipt["id"],"attempt":1,"happened":true});
    assert!(testkit::agent(&b.k, "other").call("receipts.settle", decision.clone()).await.is_err());
    assert_eq!(b.sql("SELECT count(*) FROM receipts WHERE state='uncertain'"), ["1"]);
    assert_eq!(b.sql("SELECT count(*) FROM approvals"), ["4"]);
    assert!(b.w.done().is_empty());
    b.op("receipts.settle", decision).await;
    let failed = b.until(&run, &["failed", "done"]).await;
    assert_eq!(failed["error"]["node_id"], "shape", "{failed}");
    assert_eq!(failed["error"]["iter"], "outer:0/inner:1");
    assert!(failed["error"]["message"].as_str().unwrap().contains("record"));
    assert_eq!(step(&failed, target)["id"], write["id"]);
    assert_eq!(step(&failed, target)["state"], "done");
    assert_eq!(step(&failed, target)["output"], Value::Null);
    assert_eq!(b.sql("SELECT count(*) FROM approvals"), ["4"]);
    assert_eq!(b.sql("SELECT count(*) FROM receipts WHERE state='confirmed' AND attempts=1"), ["4"]);

    let shape = definition["nodes"].as_array_mut().unwrap().iter_mut().find(|n| n["id"] == "shape").unwrap();
    shape["config"]["value"] = json!("Review {{ loops.outer.item }} {{ item }}");
    let saved = b.op("workflows.save", json!({"id":wf,"definition":definition})).await;
    b.op("workflows.publish", json!({"id":wf,"hash":saved["hash"]})).await;
    let review = b.op("workflows.run_retry_review", json!({"id":run})).await;
    assert_eq!(review["failed_step"], "shape@outer:0/inner:1");
    assert!(review["kept_steps"].as_array().unwrap().contains(&json!(target)));
    let retry = json!({"id":run,"fingerprint":review["fingerprint"]});
    let b = restart(b).await;
    let attempt = b.op("workflows.run_retry_current", retry.clone()).await;
    let next = attempt["id"].as_str().unwrap();
    let pending = b.until(next, &["waiting", "failed", "done"]).await;
    assert_eq!(step(&pending, target)["pinned"], true);
    let sibling = b.op("workflows.run_get", json!({"id":next, "iter":"outer:1/inner:1"})).await;
    assert_eq!(step(&sibling, "keep@outer:1/inner:1")["pinned"], true);
    assert_eq!(step(&sibling, "keep@outer:1/inner:1")["output"], "South B");
    let send = step(&pending, "notify@outer:0/inner:1");
    assert_eq!(send["wait"]["kind"], "approval");
    assert_eq!(send["input"]["input"]["text"], "Review North B");
    assert_eq!(b.sql("SELECT count(*) FROM approvals WHERE state='pending'"), ["1"]);
    let b = restart(b).await;
    assert_eq!(b.op("workflows.run_retry_current", retry).await["id"], next);
    assert_eq!(step(&b.view(next).await, "notify@outer:0/inner:1"), send);
    b.k.clock().advance(10 * MINUTE);
    testkit::eventually("the scheduled occurrence skips the active attempt", || {
        b.sql("SELECT note FROM workflow_fires") == ["an earlier run was still going"]
    })
    .await;
    assert_eq!(b.sql("SELECT count(*) FROM workflow_runs"), ["2"]);
    assert_eq!(b.sql("SELECT count(*) FROM approvals WHERE tool='workflows.http'"), ["4"]);
    assert_eq!(desk.requests.lock().unwrap().len(), 4);
    assert_eq!(*desk.accepted.lock().unwrap(), ["South B", "North A", "South A", "North B"]);
    assert!(b.w.done().is_empty());
    let stop = json!({"id":next});
    b.op("workflows.run_cancel", stop).await;
    assert_eq!(b.sql("SELECT state FROM approvals WHERE tool='shop.send'"), ["withdrawn"]);
    assert!(b.w.done().is_empty());
    b.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_negative_answer_after_sibling_failure_waits_for_explicit_retry_and_fresh_permission() {
    let b = setup().await;
    let desk = Arc::new(Desk::default());
    let url = desk.listen(false).await;
    let mut flaky = tool("check", "shop.flaky", json!({}));
    flaky["retry"] = json!({"attempts":1});
    b.w.failures.store(1, std::sync::atomic::Ordering::SeqCst);
    let wf = b.live(json!({
        "nodes": [start(), node("write","http",json!({"method":"PUT","url":url,"body":{"order":"North B"}})),
            node("hold","wait",json!({"for":"1m"})),flaky],
        "edges": lines("start>write, start>hold, hold>check")
    })).await;
    let run = b.run(&wf, json!({})).await;
    let waiting = b.until(&run, &["waiting"]).await;
    let stale = approve(&b, step(&waiting, "write")).await;
    testkit::eventually("the refused order has no acknowledgement", || {
        b.sql("SELECT wait_kind FROM workflow_steps WHERE node_id='write'") == ["receipt"]
    })
    .await;
    b.k.clock().advance(MINUTE + 1);
    let failed = b.until(&run, &["failed"]).await;
    assert_eq!(failed["error"]["node_id"], "check");
    let receipt = &failed["receipts"][0];
    let b = restart(b).await;
    // Continuing before the check used to reactivate the run. A later negative
    // answer would then be taken as permission to start the retry.
    let early = b.owner().call("workflows.run_retry", json!({"id":run})).await.unwrap_err();
    assert_eq!(early.code, Code::Conflict);
    assert_eq!(b.view(&run).await, failed);
    assert_eq!(failed["waits"].as_array().unwrap().len(), 1);
    assert_eq!(failed["waits"][0]["key"], format!("receipt:{}", receipt["id"].as_str().unwrap()));
    let diagnosis = b.op("workflows.diagnose", json!({"id":run})).await;
    assert_eq!(diagnosis["fixes"], json!([]));
    let history = b.op("workflows.runs", json!({"states":["failed"]})).await;
    assert_eq!(history["runs"][0]["waits"], failed["waits"]);
    assert_eq!(b.op("workflows.list", json!({})).await["workflows"][0]["needs_you"], 1);
    let settle = |attempt| json!({"id":receipt["id"],"attempt":attempt,"happened":false});
    assert!(b.owner().call("receipts.settle", settle(2)).await.is_err());
    b.op("receipts.settle", settle(1)).await;
    testkit::eventually("the receipt was reviewed but the run has not resumed", || {
        b.sql("SELECT state FROM workflow_steps WHERE node_id='write'") == ["stopped"]
    })
    .await;
    assert_eq!(b.sql("SELECT count(*) FROM approvals"), ["1"]);
    assert_eq!(desk.requests.lock().unwrap().len(), 1);
    assert!(desk.accepted.lock().unwrap().is_empty());
    assert_eq!(b.view(&run).await["waits"], json!([]));
    assert_eq!(b.op("workflows.list", json!({})).await["workflows"][0]["needs_you"], 0);
    let diagnosis = b.op("workflows.diagnose", json!({"id":run})).await;
    assert!(diagnosis["fixes"].as_array().unwrap().iter().any(|fix| fix["kind"] == "retry"));

    b.op("workflows.run_retry", json!({"id":run})).await;
    let ask = b.until(&run, &["waiting", "failed", "done"]).await;
    let write = step(&ask, "write");
    assert_eq!(write["id"], step(&waiting, "write")["id"]);
    assert_eq!(write["wait"]["kind"], "approval");
    assert_ne!(write["wait"]["key"], step(&waiting, "write")["wait"]["key"]);
    assert!(b.owner().call("approvals.answer", stale).await.is_err());
    assert_eq!(desk.requests.lock().unwrap().len(), 1);
    approve(&b, write).await;
    let done = b.until(&run, &["done", "failed"]).await;
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["receipts"].as_array().unwrap().len(), 1);
    assert_eq!(done["receipts"][0]["id"], receipt["id"]);
    assert_eq!(done["receipts"][0]["attempts"], 2);
    assert_eq!(step(&done, "write")["output"]["body"]["record"], "North B");
    let requests = desk.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0], requests[1]);
    assert_eq!(*desk.accepted.lock().unwrap(), ["North B"]);
    b.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn confirmation_before_the_interrupted_worker_journals_its_wait_has_no_reply_to_decode() {
    for approved in [false, true] {
        interrupted_worker(approved).await;
    }
}

async fn interrupted_worker(approved: bool) {
    let b = setup().await;
    let desk = Arc::new(Desk::default());
    let url = desk.listen(true).await;
    if !approved {
        // A PUT sends data. Allowing the usual fetch alone must still ask.
        b.op(
            "permissions.save",
            json!({"policy":{"title":"Send to the test desk","rule":"allow",
                "scope":{"tools":["workflows.http"],"effects":["send"],"recipients":["127.0.0.1"]}}}),
        )
        .await;
    }
    let wf = b.live(json!({
        "nodes":[start(),node("write","http",json!({"method":"PUT","url":url,"body":{"order":"North B"}})),
            node("end","end",json!({"result":"filed"}))],
        "edges":lines("start>write, write>end")
    })).await;
    // Keep the worker from recording either its wait or its own journal error.
    // These connection-local triggers disappear with the interrupted process.
    b.k.db()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TEMP TRIGGER interrupt_wait BEFORE UPDATE OF wait_kind ON workflow_steps
                 WHEN NEW.wait_kind='receipt' BEGIN SELECT RAISE(ABORT, 'interrupted wait'); END;
                 CREATE TEMP TRIGGER interrupt_job BEFORE UPDATE OF error ON jobs
                 WHEN OLD.kind='workflows.step' AND NEW.error IS NOT NULL
                 BEGIN SELECT RAISE(ABORT, 'interrupted worker'); END;
                 CREATE TEMP TRIGGER interrupt_approval BEFORE UPDATE OF state ON approvals
                 WHEN NEW.state='failed' BEGIN SELECT RAISE(ABORT, 'interrupted approval'); END;",
            )?;
            Ok(())
        })
        .unwrap();
    let run = b.run(&wf, json!({})).await;
    if approved {
        let waiting = b.until(&run, &["waiting"]).await;
        approve(&b, step(&waiting, "write")).await;
        testkit::eventually("the approval worker was interrupted before saving its result", || {
            b.sql("SELECT state FROM jobs WHERE kind='kernel.approved_call'") == ["failed"]
        })
        .await;
    }
    testkit::eventually("the desk lost the response", || {
        b.sql("SELECT state FROM receipts") == ["uncertain"]
    })
    .await;
    let home = testkit::power_cut(&b.k).home(&b.k).await;
    let k = testkit::open(home, chausar_kernel::Clock::manual(b.k.now()), modules(&b.w, 1));
    let b = Bench { k, w: b.w };
    // Activity can be reviewed independently of the run before the step job is reclaimed.
    let view = b.view(&run).await;
    if approved {
        assert_eq!(step(&view, "write")["wait"]["kind"], "approval");
        assert_eq!(b.sql("SELECT state FROM approvals"), ["approved"]);
    } else {
        assert_eq!(step(&view, "write")["state"], "running");
    }
    b.op("receipts.settle", json!({"id":view["receipts"][0]["id"],"attempt":1,"happened":true})).await;
    b.k.start().await.unwrap();
    b.k.clock().advance(MINUTE);
    let done = b.until(&run, &["done", "failed"]).await;
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["output"], "filed");
    assert_eq!(step(&done, "write")["output"], Value::Null);
    assert_eq!(desk.requests.lock().unwrap().len(), 1);
    assert_eq!(b.sql("SELECT count(*) FROM approvals"), [if approved { "1" } else { "0" }]);
    b.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_parallel_pass_keeps_the_other_pass_receipt_visible_until_checked() {
    let b = setup().await;
    let desk = Arc::new(Desk::default());
    let mut definition = generate(&b, &desk.listen(true).await).await;
    // The owner adds a check to the generated workflow. Only South B fails the check.
    let keep = definition["nodes"].as_array_mut().unwrap().iter_mut().find(|n| n["id"] == "keep").unwrap();
    keep["config"]["value"] = json!(
        "{{ item | money if loops.outer.index == 1 and index == 1 else nodes.write.output.body.record }}"
    );
    let wf = b.live(definition).await;
    let run = b.run(&wf, json!({})).await;
    approve_orders(&b, &run, ["outer:0/inner:1", "outer:0/inner:0", "outer:1/inner:0", "outer:1/inner:1"])
        .await;
    let failed = b.until(&run, &["failed"]).await;
    assert_eq!(failed["error"]["iter"], "outer:1/inner:1");
    assert_eq!(failed["error"]["node_id"], "keep");
    assert_eq!(step(&failed, "write@outer:1/inner:1")["output"]["body"]["record"], "South B");
    let b = restart(b).await;
    let view = b.view(&run).await;
    let receipt = view["receipts"].as_array().unwrap().iter().find(|r| r["state"] == "uncertain").unwrap();
    assert_eq!(receipt["step"], "write@outer:0/inner:1");
    assert_eq!(view["waits"].as_array().unwrap().len(), 1);
    assert_eq!(view["waits"][0]["key"], format!("receipt:{}", receipt["id"].as_str().unwrap()));
    let write = b.op("workflows.step_get", json!({"id":view["waits"][0]["step_id"]})).await;
    assert_eq!(write["input"]["body"]["order"], "North B");
    assert_eq!(
        b.owner().call("workflows.run_retry", json!({"id":run})).await.unwrap_err().code,
        Code::Conflict
    );
    b.op("receipts.settle", json!({"id":receipt["id"],"attempt":1,"happened":true})).await;
    testkit::eventually("all four orders are recorded", || {
        b.sql("SELECT count(*) FROM workflow_steps WHERE node_id='write' AND state='done'") == ["4"]
    })
    .await;
    let settled = b.view(&run).await;
    assert_eq!(settled["state"], "failed");
    assert_eq!(settled["waits"], json!([]));
    assert_eq!(settled["error"], failed["error"]);
    assert_eq!(b.sql("SELECT count(*) FROM receipts WHERE state='confirmed' AND attempts=1"), ["4"]);
    assert_eq!(b.sql("SELECT count(*) FROM approvals"), ["4"]);
    assert_eq!(desk.requests.lock().unwrap().len(), 4);
    b.k.shutdown().await;
}
