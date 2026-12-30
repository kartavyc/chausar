//! The real agent and workflow both have retry paths. A skipped turn must close both.
use chausar_agents::Agents;
use chausar_kernel::testkit::{self, START, eventually};
use chausar_kernel::{Code, Ctx, Empty, Error, MINUTE, Module, Op, Setup};
use chausar_providers::testkit::{Scripted, Step, answer, call, module};
use chausar_workflows::Workflows;
use serde_json::{Value, json};
use std::sync::Arc;

struct Nursery;
impl Module for Nursery {
    fn name(&self) -> &'static str {
        "nursery"
    }

    fn register(&self, s: &mut Setup) {
        s.ops.add(Op::write("nursery.count", "Record a count"), |c: Ctx, _: Empty| async move {
            c.write(|tx| {
                tx.emit(chausar_kernel::NewEvent::new(
                    c.workspace()?,
                    "nursery",
                    "counted",
                    "seedlings",
                    json!({}),
                ))
            })?;
            Ok(true)
        });
    }
}

async fn schedule(model: &Arc<Scripted>, policy: &str) -> (Ctx, Value) {
    let k = testkit::kernel(vec![
        Box::new(module(model.clone())),
        Box::new(Agents),
        Box::new(Workflows),
        Box::new(Nursery),
    ])
    .await;
    let c = testkit::owner(&k);
    let agent = c.call("agents.lead", json!({})).await.unwrap();
    c.call("agents.update", json!({"id":agent["id"],"autonomy":"autonomous"})).await.unwrap();
    let r = c
        .call(
            "routines.save",
            json!({
                "title":"Plant count","schedule":{"every":"1m"},"limit_policy":policy,
                "do":{"prompt":"Count the seedlings."}
            }),
        )
        .await
        .unwrap();
    (c, json!({"id":r["id"]}))
}

const RESET: i64 = START + MINUTE + MINUTE / 2;

fn limited() -> Step {
    Step::Fail(
        Error::new(Code::RateLimited, "Limit reached.").data(json!({"provider":"orchard","retry_at":RESET})),
    )
}

async fn settled(c: &Ctx, expected: &str) {
    eventually("scheduled outcome", || {
        c.read(|db| {
            Ok(db
                .prepare("SELECT 1 WHERE (SELECT outcome FROM routine_log ORDER BY id DESC LIMIT 1)=?")?
                .exists([expected])?)
        })
        .unwrap()
    })
    .await;
}

#[tokio::test]
async fn skip_releases_the_agent_and_only_the_next_scheduled_turn_runs() {
    let model = Scripted::new([limited()]);
    model.then([answer("Seven seedlings.")]);
    let (c, input) = schedule(&model, "skip").await;
    c.k.clock().advance(MINUTE);
    settled(&c, "failed").await;
    let row = c.call("routines.get", input.clone()).await.unwrap();
    assert_eq!(row["state"], "active");
    assert_eq!(row["next_at"], START + 2 * MINUTE);
    assert!(row["run_id"].is_null());
    assert_eq!(model.seen().len(), 1);
    c.k.clock().advance(MINUTE);
    settled(&c, "done").await;
    let logs = c.call("routines.history", input).await.unwrap();
    assert_eq!(logs.as_array().unwrap().len(), 2);
    assert_ne!(logs[0]["run_id"], logs[1]["run_id"]);
    assert_eq!(model.seen().len(), 2);
    assert_ne!(model.seen()[0].run_id, model.seen()[1].run_id);
    c.k.shutdown().await;
}

#[tokio::test]
async fn wait_resumes_the_same_turn_and_a_trial_ignores_skip() {
    for trial in [false, true] {
        let model = Scripted::new([limited()]);
        model.then([answer("Seven seedlings.")]);
        let (c, input) = schedule(&model, if trial { "skip" } else { "wait" }).await;
        if trial {
            c.call("routines.pause", input.clone()).await.unwrap();
            c.call("routines.test", input.clone()).await.unwrap();
        } else {
            c.k.clock().advance(MINUTE);
        }
        eventually("agent parked", || {
            c.read(|db| Ok(db.prepare("SELECT 1 FROM runs WHERE state='waiting'")?.exists([])?)).unwrap()
        })
        .await;
        let work = model.seen()[0].run_id.clone();
        c.k.clock().advance(RESET - c.k.now());
        eventually("same run finished", || {
            c.read(|db| Ok(db.prepare("SELECT 1 FROM runs WHERE id=? AND state='done'")?.exists([&work])?))
                .unwrap()
        })
        .await;
        assert_eq!(model.seen().len(), 2);
        assert_eq!(model.seen()[1].run_id, work);
        if trial {
            let row = c.call("routines.get", input).await.unwrap();
            assert!(row["next_at"].is_null());
            assert_eq!(row["state"], "paused");
        }
        c.k.shutdown().await;
    }
}

#[tokio::test]
async fn a_limit_after_tool_activity_still_needs_review() {
    let model = Scripted::new([call("nursery.count", json!({})), limited()]);
    let (c, input) = schedule(&model, "skip").await;
    c.k.clock().advance(MINUTE);
    settled(&c, "failed").await;
    let row = c.call("routines.get", input).await.unwrap();
    let run = json!({"id":row["last"]["run_id"]});
    assert_eq!(c.call("workflows.run_retry", run).await.unwrap_err().code, Code::Uncertain);
    let writes: i64 = c
        .read(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM events WHERE topic='nursery' AND kind='counted'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(writes, 1);
    assert_eq!(model.seen().len(), 1);
    c.k.shutdown().await;
}
