//! Real workflow and agent recovery for a Chausar tool whose acknowledgement was lost.
use chausar_agents::{Agents, run};
use chausar_kernel::testkit::{self, eventually};
use chausar_kernel::{Code, Ctx, Dispatch, Effect, Module, Op, Setup};
use chausar_providers::testkit::{Scripted, answer, call, fail, module};
use chausar_workflows::Workflows;
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering::SeqCst},
};

const SEND: &str = "nursery.send";
const ORIGINAL: &str = "Send the spring seedling count to the nursery.";
const CONTEXT: &str = "Seedling count: seventeen.";
const REVIEW: &str = "I checked the nursery log. Summarize the confirmed dispatch.";
const RESULT: &str = "The nursery received the count.";

struct Nursery(Arc<AtomicUsize>);

impl Module for Nursery {
    fn name(&self) -> &'static str {
        "nursery"
    }

    fn register(&self, s: &mut Setup) {
        let sent = self.0.clone();
        s.ops.add(Op::new(Effect::Send, SEND, "Send a count"), move |c: Ctx, input: Value| {
            let sent = sent.clone();
            async move {
                c.external(SEND, "spring-count", "Send the spring count", input, || async move {
                    sent.fetch_add(1, SeqCst);
                    Dispatch::Unknown("The nursery did not acknowledge the dispatch.".into())
                })
                .await
            }
        });
    }
}

async fn op(c: &Ctx, name: &str, input: Value) -> Value {
    c.call(name, input).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

async fn workflow_settled(c: &Ctx, id: &str) -> Value {
    eventually("the workflow reaches a terminal state", || {
        c.read(|db| {
            Ok(db
                .prepare("SELECT 1 FROM workflow_runs WHERE id=? AND state IN ('done','failed')")?
                .exists([id])?)
        })
        .unwrap()
    })
    .await;
    op(c, "workflows.run_get", json!({"id":id})).await
}

#[tokio::test]
async fn retry_requires_review_and_consumes_the_same_finished_agent_run() {
    let model = Scripted::new([
        call(SEND, json!({"seedlings":17})),
        fail(Code::Timeout, "The model turn was interrupted after the tool call."),
    ]);
    model.then([answer(RESULT)]);
    let sent = Arc::new(AtomicUsize::new(0));
    let k = testkit::kernel(vec![
        Box::new(module(model.clone())),
        Box::new(Agents),
        Box::new(Workflows),
        Box::new(Nursery(sent.clone())),
    ])
    .await;
    let c = testkit::owner(&k);
    op(
        &c,
        "permissions.save",
        json!({"policy":{"title":"Send sample counts","rule":"allow","scope":{"tools":[SEND]}}}),
    )
    .await;
    let workflow = op(
        &c,
        "workflows.run",
        json!({"definition":{
            "nodes":[{"id":"start","kind":"trigger","config":{"on":"manual"}},
                {"id":"report","kind":"agent","config":{"prompt":ORIGINAL,"context":CONTEXT}}],
            "edges":[{"from":"start","to":"report"}]
        }}),
    )
    .await;
    let workflow_id = workflow["id"].as_str().unwrap();
    let workflow_input = json!({"id":workflow_id});
    let failed = workflow_settled(&c, workflow_id).await;
    assert_eq!(failed["state"], "failed", "{failed}");
    assert_eq!(failed["error"]["code"], "uncertain", "{failed}");

    let turns = model.seen();
    assert_eq!(turns.len(), 1);
    let initial = &turns[0];
    let child_id = &initial.run_id;
    assert!(initial.text().contains(ORIGINAL) && initial.text().contains(CONTEXT));
    assert_eq!(initial.results[0].as_ref().unwrap_err().code, Code::Uncertain);
    assert_eq!(sent.load(SeqCst), 1);
    let child_input = json!({"id":child_id});
    let child = op(&c, "runs.get", child_input.clone()).await;
    assert_eq!(child["actor"]["run_id"], workflow_id);
    assert_eq!(child["state"], "failed");
    assert_eq!(child["error"]["code"], "uncertain");

    let diagnosis = op(&c, "workflows.diagnose", workflow_input.clone()).await;
    assert_eq!(diagnosis["fixes"][0]["kind"], "answer", "{diagnosis}");
    assert_eq!(diagnosis["fixes"][0]["target"], child_id.as_str());
    let receipts = op(&c, "receipts.list", json!({"state":"uncertain"})).await;
    let receipt = &receipts[0];
    assert_eq!(receipt["run_id"], child_id.as_str());
    assert_eq!(receipt["tool"], SEND);
    op(&c, "receipts.settle", json!({"id":receipt["id"],"happened":true})).await;

    for input in [child_input.clone(), json!({"id":child_id,"note":"  "})] {
        assert_eq!(c.call("runs.resume", input).await.unwrap_err().code, Code::Uncertain);
    }
    let refusal = c.call("workflows.run_retry", workflow_input.clone()).await.unwrap_err();
    assert_eq!(refusal.code, Code::Uncertain);
    assert_eq!(model.seen().len(), 1);
    assert_eq!(sent.load(SeqCst), 1);

    op(&c, "runs.resume", json!({"id":child_id,"note":REVIEW})).await;
    eventually("the original agent run finishes after review", || {
        c.read(|db| Ok(run::get(db, child_id)?.state == run::RunState::Done)).unwrap()
    })
    .await;
    assert_eq!(op(&c, "runs.get", child_input).await["result"], RESULT);
    let recovery = model.last().unwrap();
    assert_eq!(recovery.run_id, *child_id);
    let input = recovery.text();
    assert!(input.contains(REVIEW), "{input}");
    for old in [ORIGINAL, CONTEXT] {
        assert!(!input.contains(old) && !recovery.system.contains(old), "{old} was repeated: {recovery:?}");
        assert!(recovery.history.iter().all(|past| !past.text.contains(old)), "{recovery:?}");
    }

    assert_eq!(op(&c, "workflows.run_get", workflow_input.clone()).await["state"], "failed");
    op(&c, "workflows.run_retry", workflow_input).await;
    let done = workflow_settled(&c, workflow_id).await;
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["output"], json!({"run_id":child_id,"text":RESULT}));
    let children = op(&c, "runs.list", json!({"agent_id":child["agent_id"]})).await;
    assert_eq!(children.as_array().unwrap().len(), 1);
    assert_eq!(children[0]["id"], child_id.as_str());
    assert_eq!(model.seen().len(), 2);
    assert_eq!(sent.load(SeqCst), 1);
    k.shutdown().await;
}
