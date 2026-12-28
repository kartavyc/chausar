//! Real routine jobs and receipt journal. The agent and Telegram are both local fixtures.
mod common;
use chausar_kernel::{
    ById, Code, Ctx, Dispatch, Effect, HOUR, Module, Op, Setup, check_in::RoutineThreads, testkit,
};
use chausar_server::transfer::instance::InstanceAgents;
use chausar_workflows::Workflows;
use common::{Bench, World};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering::SeqCst},
};

#[derive(Default)]
struct Fixture {
    world: Arc<World>,
    replaced: Arc<AtomicBool>,
    unknown: Arc<AtomicBool>,
}

impl Module for Fixture {
    fn name(&self) -> &'static str {
        "reply_fixture"
    }
    fn register(&self, s: &mut Setup) {
        s.provide(Arc::new(InstanceAgents {
            safe: |text| !text.contains("synthetic private field"),
            add_agent: |_, _, _, _| unreachable!(),
            add_skill: |_, _, _| unreachable!(),
        }));
        s.provide(Arc::new(RoutineThreads {
            find: |_, _, _| Ok(Some("dedicated".into())),
            settle: |_, _, _| Ok(false),
            private_input: |db, _, id| {
                let private: bool =
                    db.query_row("SELECT title='Private' FROM workflow_runs WHERE id=?", [id], |r| r.get(0))?;
                Ok(private.then_some("Private input"))
            },
        }));
        let w = self.world.clone();
        s.ops.add(Op::write("agents.ask", "Ask an agent"), move |c: Ctx, i: Value| {
            let w = w.clone();
            async move {
                let id = format!("run_{}", i["key"].as_str().unwrap().replace(':', "_"));
                let mut answer = w.answers.lock().unwrap().pop().unwrap();
                answer["actor"] = json!(c.actor);
                w.runs.lock().unwrap().insert(id.clone(), ("done".into(), answer));
                Ok(json!({"run_id":id,"text":"intermediate work"}))
            }
        });
        let w = self.world.clone();
        s.ops.add(Op::read("runs.get", "Read the completed run"), move |c: Ctx, i: ById| {
            let w = w.clone();
            async move {
                if i.id == "run_test" {
                    return Ok(json!({"id":i.id, "state":"working"}));
                }
                let answer = w.runs.lock().unwrap()[&i.id].1.clone();
                Ok(json!({"id":i.id,"workspace_id":c.workspace()?,"conversation_id":"dedicated",
                    "state":"done","kind":"ask","result":answer["text"],"data":answer["data"],
                    "actor":answer["actor"],"agent_id":"fixture"}))
            }
        });
        let replaced = self.replaced.clone();
        s.ops.add(Op::read("inbox.thread","Read the destination"),move |c:Ctx, i:ById| {
            let changed = replaced.load(SeqCst);
            async move {
                Ok(json!({"thread":{"workspace_id":c.workspace()?,"id":i.id,"channel":"telegram","group_chat":i.id=="group",
                    "state":"open","person_id":"person","connection_id":"bot","external_thread":"42","last_inbound_at":42},
                    "person":{"id":"person","asked_forgotten":false},"messages":[{"text":"private chat history"}],
                    "reply_to":"42","route":if changed {"replacement"} else {"reviewed"}}))
            }
        });
        let replaced = self.replaced.clone();
        s.ops.add(Op::read("connections.get","Read the linked account"),move |c:Ctx, i:ById| {
            let changed = replaced.load(SeqCst);
            async move { Ok(json!({"id":i.id,"workspace_id":c.workspace()?,"connector":"telegram","state":"ready",
                "orphaned":false,"account":{"id":if changed {"another"} else {"original"},"handle":"@garden"}})) }
        });
        let w = self.world.clone();
        let unknown = self.unknown.clone();
        s.ops.add(
            Op::new(Effect::Send, "inbox.send", "Send a synthetic message"),
            move |c: Ctx, i: Value| {
                let w = w.clone();
                let unknown = unknown.load(SeqCst);
                async move {
                    c.external(
                        "inbox.send",
                        i["key"].as_str().unwrap(),
                        "Send a synthetic message",
                        i.clone(),
                        || async {
                            w.done.lock().unwrap().push(i.to_string());
                            if unknown {
                                Dispatch::Unknown("Lost synthetic reply".into())
                            } else {
                                Dispatch::Confirmed(json!({"id":"message"}))
                            }
                        },
                    )
                    .await?;
                    Ok(json!({"message":{"id":"message"},"state":"sent"}))
                }
            },
        );
    }
}

async fn setup() -> (Bench, Arc<AtomicBool>, Arc<AtomicBool>) {
    let fixture = Fixture::default();
    let (w, replaced, unknown) = (fixture.world.clone(), fixture.replaced.clone(), fixture.unknown.clone());
    let k = testkit::kernel(vec![Box::new(Workflows), Box::new(fixture)]).await;
    (Bench { k, w }, replaced, unknown)
}

async fn body(b: &Bench) -> Value {
    let target = b.op("routines.reply_target", json!({"id":"direct"})).await;
    assert!(!target.to_string().contains("history"));
    json!({"title":"Seedlings","schedule":{"every":"1h"},"do":{"prompt":"Count the plants"},
        "telegram_reply":target["destination"]})
}

async fn occur(b: &Bench, body: Value, answer: Value, scheduled: bool) -> Value {
    let r = b.op("routines.save", body).await;
    b.w.answers.lock().unwrap().push(answer);
    if scheduled {
        b.set_clock(r["next_at"].as_i64().unwrap());
    } else {
        b.op("routines.run_now", json!({"id":r["id"]})).await;
    }
    let q = format!(
        "SELECT outcome FROM routine_log WHERE routine_id='{}' AND outcome<>'started'",
        r["id"].as_str().unwrap()
    );
    testkit::eventually("routine settled", || !b.sql(&q).is_empty()).await;
    let row = b.op("routines.get", json!({"id":r["id"]})).await;
    json!({"run_id":row["last"]["run_id"],"expected":row["revision"]})
}

#[tokio::test]
async fn only_the_reviewed_report_leaves_and_replaying_it_uses_one_receipt() {
    let (b, _, _) = setup().await;
    let mut saved = body(&b).await;
    saved["ends_at"] = json!(b.k.now() + 3 * HOUR);
    let request = occur(
        &b,
        saved,
        json!({"text":"unstructured working notes","data":{"complete":false,"report":"Six plants"}}),
        true,
    )
    .await;
    let review = b.op("routines.review_reply", request.clone()).await;
    assert_eq!(review["text"], "Six plants");
    assert!(!review.to_string().contains("notes"));
    assert!(b.w.done().is_empty());
    let mut changed = review.clone();
    changed["text"] = json!("different");
    assert!(b.owner().call("routines.send_reply", changed).await.is_err());
    assert!(testkit::agent(&b.k, "visitor").call("routines.send_reply", review.clone()).await.is_err());
    for _ in 0..2 {
        assert_eq!(b.op("routines.send_reply", review.clone()).await["state"], "sent");
    }
    let sent = b.w.done();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        serde_json::from_str::<Value>(&sent[0]).unwrap(),
        json!({
            "from":{"connection_id":"bot","account_id":"original"},"thread_id":"direct","route":"reviewed",
            "text":"Six plants","key":format!("routine-reply:{}",request["run_id"].as_str().unwrap())
        })
    );
}

#[tokio::test]
async fn a_pause_or_replaced_account_invalidates_an_open_review() {
    let (b, replaced, _) = setup().await;
    let mut saved = body(&b).await;
    saved["do"]["conversation_id"] = json!("existing-chat");
    assert!(b.owner().call("routines.save", saved).await.is_err());
    assert!(b.owner().call("routines.reply_target", json!({"id":"group"})).await.is_err());
    let request = occur(&b, body(&b).await, json!({"text":"Final words"}), false).await;
    let review = b.op("routines.review_reply", request.clone()).await;
    assert!(b.owner().with_remote_origin(true).call("routines.review_reply", request).await.is_err());
    assert!(b.owner().with_local_script().call("routines.send_reply", review.clone()).await.is_err());
    replaced.store(true, SeqCst);
    assert!(b.owner().call("routines.send_reply", review.clone()).await.is_err());
    replaced.store(false, SeqCst);
    let id = &b.sql("SELECT id FROM routines")[0];
    b.op("routines.pause", json!({"id":id})).await;
    assert!(b.owner().call("routines.send_reply", review).await.is_err());
    assert!(b.w.done().is_empty());
}

#[tokio::test]
async fn silence_failure_private_input_and_no_opt_in_never_offer_a_message() {
    let (b, _, _) = setup().await;
    for (title, answer) in [
        ("Silent", json!({"text":"[SILENT]"})),
        ("No response", json!({"text":"NO_RESPONSE"})),
        ("No change", json!({"text":"[[no-update]]"})),
        ("Quiet", json!({"text":"notes","data":{"routine_outcome":"quiet"}})),
        ("Failed", json!({"text":"notes","data":{"routine_outcome":"failed","reason":"not ready"}})),
        ("Private", json!({"text":"kept here"})),
        ("Sensitive", json!({"text":"synthetic private field"})),
        ("Code", json!({"text":"Your OTP is synthetic"})),
        ("Local", json!({"text":"kept here"})),
    ] {
        let mut saved = body(&b).await;
        saved["title"] = json!(title);
        if title == "Local" {
            saved["telegram_reply"] = Value::Null;
        }
        let request = occur(&b, saved, answer, false).await;
        assert!(request["run_id"].is_string());
        assert!(b.owner().call("routines.review_reply", request).await.is_err(), "{title}");
    }
    assert!(b.w.done().is_empty());
}

#[tokio::test]
async fn an_unknown_result_never_redispatches() {
    let (b, _, unknown) = setup().await;
    let request = occur(&b, body(&b).await, json!({"text":"Six plants"}), false).await;
    let review = b.op("routines.review_reply", request).await;
    unknown.store(true, SeqCst);
    for _ in 0..2 {
        assert_eq!(
            b.owner().call("routines.send_reply", review.clone()).await.unwrap_err().code,
            Code::Uncertain
        );
    }
    assert_eq!(b.w.done().len(), 1);
}
