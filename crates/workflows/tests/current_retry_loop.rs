//! The same node can have delivered work in several passes of the original run.

mod common;
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Code, policy, testkit};
use common::*;
use serde_json::{Value, json};

fn definition(value: &str) -> Value {
    json!({
        "nodes": [
            start(),
            node("each", "each", json!({"items": ["asha", "ravi", "mia"]})),
            tool("send", "shop.send", json!({
                "to": "{{ item }}", "text": "acknowledgement", "key": "{{ run.id }}:{{ index }}"
            })),
            node("pick", "condition", json!({"rules": [{"value": "{{ index }}", "op": "eq", "to": 1}]})),
            node("shape", "transform", json!({"value": value})),
            tool("note", "shop.note", json!({"text": "{{ nodes.shape.output }}"})),
            node("keep", "transform", json!({"value": "{{ nodes.send.output.id }}"})),
            node("end", "end", json!({"result": "{{ nodes.each.output.results }}"}))
        ],
        "edges": lines("start>each, each.item>send, send>pick, pick.yes>shape, shape>note, pick.no>keep, each.done>end")
    })
}

async fn publish(b: &Bench, id: &str, definition: Value) {
    let saved = b.op("workflows.save", json!({"id": id, "definition": definition})).await;
    b.op("workflows.publish", json!({"id": id, "version": saved["version"]})).await;
}

async fn failed_loop(b: &Bench) -> (String, String, Value) {
    b.allow(&["shop.send"]);
    let wf = b.live(definition("{{ item | money }}")).await;
    let old = b.run(&wf, json!({})).await;
    let failed = b.until(&old, &["failed"]).await;
    assert_eq!(failed["error"]["node_id"], "shape");
    assert_eq!(failed["error"]["iter"], "each:1");
    assert_eq!(b.w.done(), ["send asha acknowledgement", "send ravi acknowledgement"]);
    (wf, old, failed)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reviewed_retry_keeps_closed_and_open_pass_results_and_asks_before_new_work() {
    let b = Bench::new().await;
    let ws = testkit::first_workspace(&b.k);
    b.k.db()
        .write(|tx| {
            let p = serde_json::from_value(
                json!({"title": "Review notes", "rule": "ask", "scope": {"tools": ["shop.note"]}}),
            )?;
            policy::save(tx, &ws, None, p, "owner")
        })
        .unwrap();
    let (wf, old, failed) = failed_loop(&b).await;
    publish(&b, &wf, definition("checked {{ item }}")).await;
    let review = b.op("workflows.run_retry_review", json!({"id": old})).await;
    assert_eq!(review["status"], "ready");
    assert_eq!(review["failed_step"], "shape@each:1");
    let carried = review["kept_steps"].as_array().unwrap();
    for tag in ["send@each:0", "pick@each:0", "keep@each:0", "send@each:1", "pick@each:1"] {
        assert!(carried.contains(&json!(tag)), "{review}");
    }
    assert_eq!(carried.len(), 5);
    assert_eq!(b.sql("SELECT count(*) FROM workflow_runs"), ["1"]);

    let request = json!({"id": old, "fingerprint": review["fingerprint"]});
    let error = b
        .owner()
        .call("workflows.run_retry_current", json!({"id": old, "fingerprint": "other"}))
        .await
        .unwrap_err();
    assert_eq!(error.code, Code::Conflict);
    let next = b.op("workflows.run_retry_current", request.clone()).await;
    let id = next["id"].as_str().unwrap();
    assert_ne!(id, old);
    let waiting = b.until(id, &["waiting"]).await;
    let each = step(&waiting, "each");
    assert_eq!(each["progress"], json!({"started": 2, "finished": 1, "failed": 0, "total": 3}));
    let rounds = b.op("workflows.run_rounds", json!({"id": each["id"]})).await;
    assert_eq!(rounds[0]["done"], true);
    assert_eq!(rounds[1]["done"], false);
    assert_eq!(step(&waiting, "send@each:1")["pinned"], true);
    let prior = b.op("workflows.run_get", json!({"id": id, "iter": "each:0"})).await;
    assert_eq!(step(&prior, "send@each:0")["output"], json!({"id": "msg-asha"}));
    assert_eq!(step(&prior, "shape@each:0")["state"], "skipped");
    assert_eq!(b.w.done(), ["send asha acknowledgement", "send ravi acknowledgement"]);
    assert_eq!(b.op("workflows.run_retry_current", request).await["id"], id);

    let approval = waiting["waits"][0]["key"].as_str().unwrap().strip_prefix("approval:").unwrap();
    b.op("approvals.answer", json!({"id": approval, "seen": testkit::seen(approval), "approve": true})).await;
    let done = b.until(id, &["done"]).await;
    assert_eq!(done["output"], json!(["msg-asha", {"id": "checked ravi"}, "msg-mia"]));
    assert_eq!(done["receipts"].as_array().unwrap().len(), 1);
    assert_eq!(done["receipts"][0]["step"], "send@each:2");
    assert_eq!(
        b.w.done(),
        [
            "note checked ravi",
            "send asha acknowledgement",
            "send mia acknowledgement",
            "send ravi acknowledgement"
        ]
    );
    assert_eq!(b.view(&old).await, failed);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_repeat_until_loop_keeps_the_previous_result_and_stopping_condition() {
    let b = Bench::new().await;
    let def = |value: &str| {
        json!({
            "nodes": [
                start(),
                node("each", "each", json!({
                    "max": 6, "until": {"rules": [{"value": "{{ item }}", "op": "gte", "to": 3}]}
                })),
                node("bump", "transform", json!({"value": "{{ (item | default(0)) + 1 }}"})),
                node("pick", "condition", json!({"rules": [{"value": "{{ index }}", "op": "eq", "to": 1}]})),
                node("shape", "transform", json!({"value": value})),
                node("keep", "transform", json!({"value": "{{ nodes.bump.output }}"}))
            ],
            "edges": lines("start>each, each.item>bump, bump>pick, pick.yes>shape, pick.no>keep")
        })
    };
    let wf = b.live(def("{{ trigger.who | money }}")).await;
    let old = b.run(&wf, json!({"who": "asha"})).await;
    let failed = b.until(&old, &["failed"]).await;
    assert_eq!(failed["error"]["iter"], "each:1");
    publish(&b, &wf, def("{{ nodes.bump.output }}")).await;
    let review = b.op("workflows.run_retry_review", json!({"id": old})).await;
    let run =
        b.op("workflows.run_retry_current", json!({"id": old, "fingerprint": review["fingerprint"]})).await;
    let done = b.until(run["id"].as_str().unwrap(), &["done"]).await;
    assert_eq!(output(&done, "each")["results"], json!([1, 2, 3]));
    assert_eq!(output(&done, "each")["count"], 3);
    assert_eq!(output(&done, "each")["met"], true);
}

#[tokio::test(flavor = "multi_thread")]
async fn review_cannot_survive_a_different_plan_or_unsettled_receipt() {
    let b = Bench::new().await;
    let (wf, old, _) = failed_loop(&b).await;
    let fixed = definition("checked {{ item }}");
    publish(&b, &wf, fixed.clone()).await;
    let review = b.op("workflows.run_retry_review", json!({"id": old})).await;
    let request = json!({"id": old, "fingerprint": review["fingerprint"]});

    let mut different = fixed.clone();
    different["nodes"][1]["config"]["items"] = json!(["ravi", "asha"]);
    publish(&b, &wf, different).await;
    assert_eq!(
        b.owner().call("workflows.run_retry_current", request).await.unwrap_err().code,
        Code::Conflict
    );
    assert_eq!(
        b.owner().call("workflows.run_retry_review", json!({"id": old})).await.unwrap_err().code,
        Code::Conflict
    );
    let mut different = fixed.clone();
    different["nodes"][2]["config"]["input"]["text"] = json!("another message");
    publish(&b, &wf, different).await;
    assert_eq!(
        b.owner().call("workflows.run_retry_review", json!({"id": old})).await.unwrap_err().code,
        Code::Conflict
    );

    publish(&b, &wf, definition("review {{ item }}")).await;
    let stale = json!({"id": old, "fingerprint": review["fingerprint"]});
    let error = b.owner().call("workflows.run_retry_current", stale).await.unwrap_err();
    assert_eq!(error.message, "The workflow or earlier run changed during review.");
    let review = b.op("workflows.run_retry_review", json!({"id": old})).await;
    let ws = testkit::first_workspace(&b.k);
    b.k.db().write(|tx| {
        tx.execute(
            "INSERT INTO receipts(id,workspace_id,tool,key,summary,request,state,attempts,run_id,step,created_at,updated_at)
             VALUES('rcp_fixture',?1,'shop.send','fixture','Synthetic mail','{}','uncertain',1,?2,'send@each:1',?3,?3)",
            params![ws, old, tx.now],
        )?;
        Ok(())
    }).unwrap();
    let error = b
        .owner()
        .call("workflows.run_retry_current", json!({"id": old, "fingerprint": review["fingerprint"]}))
        .await
        .unwrap_err();
    assert_eq!(error.message, "Work from the earlier run still needs to settle.");
    assert_eq!(b.sql("SELECT count(*) FROM workflow_runs"), ["1"]);
    assert_eq!(b.w.done(), ["send asha acknowledgement", "send ravi acknowledgement"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_failed_step_and_open_pass_have_to_agree() {
    let b = Bench::new().await;
    let (wf, old, _) = failed_loop(&b).await;
    publish(&b, &wf, definition("checked {{ item }}")).await;
    b.k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE workflow_runs SET error=json_set(error,'$.iter','each:0') WHERE id=?",
                [&old],
            )?;
            Ok(())
        })
        .unwrap();
    assert_eq!(
        b.owner().call("workflows.run_retry_review", json!({"id": old})).await.unwrap_err().code,
        Code::Conflict
    );
    assert_eq!(b.sql("SELECT count(*) FROM workflow_runs"), ["1"]);
}
