//! Losing a send acknowledgement after approval must hold the same loop pass for receipt review.

mod common;

use chausar_kernel::{Clock, Code, Ctx, Dispatch, Effect, Kernel, Module, Op, Setup, testkit};
use chausar_workflows::Workflows;
use common::{Send, allow, lines, node, sql, start, step, tool, until};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering::SeqCst},
};

const SEND: &str = "fixture.send";

#[derive(Default)]
struct Delivery {
    calls: AtomicUsize,
    dispatches: AtomicUsize,
}

struct Fixture(Arc<Delivery>);

impl Module for Fixture {
    fn name(&self) -> &'static str {
        "fixture"
    }

    fn register(&self, s: &mut Setup) {
        let delivery = self.0.clone();
        s.ops.add(Op::new(Effect::Send, SEND, "Send a fixture message"), move |c: Ctx, i: Send| {
            let delivery = delivery.clone();
            async move {
                delivery.calls.fetch_add(1, SeqCst);
                let key = i.key.as_deref().expect("the workflow supplies an action key");
                let receipt = c
                    .external(SEND, key, "Send a fixture message", json!(i), || async {
                        if delivery.dispatches.fetch_add(1, SeqCst) == 0 {
                            Dispatch::Unknown("The fixture did not acknowledge the dispatch.".into())
                        } else {
                            Dispatch::Confirmed(json!({"to": i.to}))
                        }
                    })
                    .await?;
                Ok(json!({"receipt": receipt.id}))
            }
        });
    }
}

fn modules(delivery: &Arc<Delivery>) -> Vec<Box<dyn Module>> {
    vec![Box::new(Workflows), Box::new(Fixture(delivery.clone()))]
}

async fn op(k: &Kernel, name: &str, input: Value) -> Value {
    testkit::owner(k).call(name, input).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

async fn holding(k: &Kernel, run: &Value, delivery: &Delivery) -> Value {
    let view = op(k, "workflows.run_get", run.clone()).await;
    assert_eq!(view["state"], "waiting", "{view}");
    let send = step(&view, "send@each:0");
    assert_eq!(send["state"], "waiting", "{send}");
    assert_eq!(send["wait"]["kind"], "receipt", "{send}");
    let receipts = view["receipts"].as_array().unwrap();
    assert_eq!(receipts.len(), 1);
    let receipt = &receipts[0];
    assert_eq!(send["wait"]["key"], format!("receipt:{}", receipt["id"].as_str().unwrap()));
    assert_eq!(receipt["state"], "uncertain");
    assert_eq!(receipt["attempts"], 1);
    assert_eq!(step(&view, "each")["progress"]["started"], 1);
    assert_eq!(step(&view, "each")["progress"]["finished"], 0);
    assert_eq!(
        sql(k, "SELECT count(*) FROM workflow_steps WHERE node_id='fallback' AND state='done'"),
        ["0"]
    );
    let retry = testkit::owner(k).call("workflows.run_retry", run.clone()).await.unwrap_err();
    assert_eq!(retry.code, Code::Conflict);
    assert_eq!(delivery.calls.load(SeqCst), 1);
    assert_eq!(delivery.dispatches.load(SeqCst), 1);
    receipt.clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_uncertain_approved_send_holds_its_pass_across_restart_until_settled() {
    for happened in [true, false] {
        let delivery = Arc::new(Delivery::default());
        let k = testkit::kernel(modules(&delivery)).await;
        let mut send = tool("send", SEND, json!({"to": "{{ item }}"}));
        send["on_error"] = json!("branch");
        let run = op(
            &k,
            "workflows.run",
            json!({"definition": {
                "nodes": [start(), node("each", "each", json!({"items": ["first", "second"]})),
                    send, node("fallback", "transform", json!({"value": "use fallback"}))],
                "edges": lines("start>each, each.item>send, send.error>fallback"),
            }}),
        )
        .await;
        let run_id = run["id"].as_str().unwrap();
        let request = json!({"id": run_id});
        let waiting = until(&k, run_id, &["waiting", "failed"]).await;
        let approval = waiting["waits"][0]["key"].as_str().unwrap().strip_prefix("approval:").unwrap();
        op(&k, "approvals.answer", json!({"id": approval, "seen": testkit::seen(approval), "approve": true}))
            .await;
        testkit::eventually("the workflow subscriber processes the failed approval", || {
            k.db()
                .read(|db| {
                    Ok(db.prepare(
                        "SELECT 1 FROM events e JOIN event_cursors c ON c.name='workflows' AND c.seq>=e.seq
                         WHERE e.topic='approvals' AND e.kind='state' AND e.entity_id=? AND e.data->>'$.to'='failed'",
                    )?.exists([approval])?)
                })
                .unwrap()
        })
        .await;
        let receipt = holding(&k, &request, &delivery).await;

        let home = testkit::power_cut(&k).home(&k).await;
        let k = testkit::open(home, Clock::manual(k.now()), modules(&delivery));
        k.start().await.unwrap();
        assert_eq!(holding(&k, &request, &delivery).await["id"], receipt["id"]);

        allow(&k, &[SEND]);
        op(
            &k,
            "receipts.settle",
            json!({"id": receipt["id"], "attempt": receipt["attempts"], "happened": happened}),
        )
        .await;
        let done = until(&k, run_id, &["done", "failed", "cancelled"]).await;
        assert_eq!(done["state"], "done", "{done}");
        assert_eq!(step(&done, "each")["progress"]["finished"], 2);
        assert_eq!(done["receipts"].as_array().unwrap().len(), 2);
        let settled = op(&k, "receipts.get", json!({"id": receipt["id"]})).await;
        assert_eq!(settled["state"], "confirmed");
        let first_attempts = if happened { 1 } else { 2 };
        assert_eq!(settled["attempts"], first_attempts);
        assert_eq!(delivery.calls.load(SeqCst), 3);
        assert_eq!(delivery.dispatches.load(SeqCst), first_attempts + 1);
        assert_eq!(
            sql(&k, "SELECT count(*) FROM workflow_steps WHERE node_id='fallback' AND state='done'"),
            ["0"]
        );
        k.shutdown().await;
    }
}
