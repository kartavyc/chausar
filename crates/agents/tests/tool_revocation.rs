//! A synthetic runtime keeps the same tool host while the owner changes its permissions.

mod common;

use chausar_agents::Agents;
use chausar_kernel::{Clock, Code, Ctx, Effect, Error, Facts, Module, Op, Result, Setup, testkit};
use chausar_providers::ProviderHub;
use chausar_providers::runtime::{
    Capabilities, Ended, ModelInfo, OwnAct, OwnKind, Permit, Runtime, ToolHost, TurnEvent, TurnRequest,
};
use chausar_providers::testkit::{PROVIDER, Scripted};
use common::{Desk, Fixture, World, id, text};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::Ordering::SeqCst;
use std::time::Duration;
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

const DEADLINE: Duration = Duration::from_secs(8);

struct Running {
    id: String,
    tools: Arc<dyn ToolHost>,
    release: oneshot::Sender<()>,
    cancel: CancellationToken,
    reviewing: bool,
    own_tools: bool,
}

struct HeldRuntime {
    started: mpsc::UnboundedSender<Running>,
    native: bool,
}

#[async_trait::async_trait]
impl Runtime for HeldRuntime {
    fn capabilities(&self) -> Capabilities {
        Capabilities { executes: self.native, sessions: false, ..Scripted::echo().capabilities() }
    }

    async fn models(&self) -> Result<Vec<ModelInfo>> {
        Scripted::echo().models().await
    }

    async fn turn(&self, req: TurnRequest, _: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        let (release, wait) = oneshot::channel();
        let reviewing = req.system.contains("You check finished work");
        self.started
            .send(Running {
                id: req.run_id,
                tools: req.tools,
                release,
                cancel: req.cancel.clone(),
                reviewing,
                own_tools: req.own_tools,
            })
            .unwrap();
        let _ = wait.await;
        if req.cancel.is_cancelled() {
            return Err(Error::new(Code::Cancelled, "Sample work stopped."));
        }
        if reviewing {
            let data = json!({ "findings": [{ "number": 1, "met": true, "evidence": "Sample evidence." }] });
            return Ok(Ended { text: data.to_string(), data: Some(data), ..Default::default() });
        }
        Ok(Ended { text: "Sample answer.".into(), ..Default::default() })
    }
}

#[derive(Clone, Default)]
struct Pause {
    entered: Arc<Notify>,
    release: Arc<Notify>,
}

struct TestModule {
    hub: Arc<ProviderHub>,
    world: Arc<World>,
    ready: Pause,
    reading: Pause,
}

impl Module for TestModule {
    fn name(&self) -> &'static str {
        "tool_revocation_fixture"
    }

    fn register(&self, s: &mut Setup) {
        s.provide(self.hub.clone());
        let ready = self.ready.clone();
        s.ops.add(
            Op::new(Effect::Send, "fixture.held_send", "Send a sample").ready(move |_, _| {
                let ready = ready.clone();
                async move {
                    ready.entered.notify_one();
                    ready.release.notified().await;
                    Ok(())
                }
            }),
            |_: Ctx, _: Value| async { Err::<Value, _>(Error::internal("The removed tool dispatched.")) },
        );
        let ready = self.ready.clone();
        let world = self.world.clone();
        s.ops.add(
            Op::new(Effect::Send, "fixture.held_approval", "Send a sample").facts_in(move |ctx, _| {
                let ready = ready.clone();
                async move {
                    if ctx.approval().is_some() {
                        ready.entered.notify_one();
                        ready.release.notified().await;
                    }
                    Facts::default()
                }
            }),
            move |_: Ctx, _: Value| {
                let world = world.clone();
                async move {
                    world.sent.fetch_add(1, SeqCst);
                    Ok(json!({ "sample": true }))
                }
            },
        );
        let reading = self.reading.clone();
        s.ops.add(Op::read("fixture.held_read", "Read a sample"), move |_: Ctx, _: Value| {
            let reading = reading.clone();
            async move {
                reading.entered.notify_one();
                reading.release.notified().await;
                Ok(json!({ "sample": true }))
            }
        });
    }
}

async fn desk(native: bool) -> (Desk, mpsc::UnboundedReceiver<Running>, Pause, Pause) {
    let (started, running) = mpsc::unbounded_channel();
    let (ready, reading) = (Pause::default(), Pause::default());
    let (home, clock, world) = (testkit::temp_home(), Clock::manual(testkit::START), Arc::<World>::default());
    let hub = ProviderHub::empty();
    hub.add(PROVIDER, "Held sample runtime", Arc::new(HeldRuntime { started, native }));
    let k = testkit::open(
        home.clone(),
        clock.clone(),
        vec![
            Box::new(TestModule {
                hub: Arc::new(hub),
                world: world.clone(),
                ready: ready.clone(),
                reading: reading.clone(),
            }),
            Box::new(Fixture(world.clone())),
            Box::new(Agents),
        ],
    );
    k.start().await.unwrap();
    (Desk { k, home, clock, brain: Scripted::echo(), world }, running, ready, reading)
}

async fn agent(d: &Desk, tools: Value, autonomy: &str) -> String {
    id(&d.ok("agents.create", json!({
        "name":"Sample worker", "provider_id":PROVIDER, "autonomy":autonomy, "tools":tools, "plan_first":false
    })).await)
}

async fn start(d: &Desk, agent: &str) -> String {
    let chat = d.ok("conversations.create", json!({ "agent_ids":[agent] })).await;
    text(&d.say(&id(&chat), "Do the sample work").await, "run_id")
}

async fn running(receiver: &mut mpsc::UnboundedReceiver<Running>, id: &str) -> Running {
    let turn = timeout(DEADLINE, receiver.recv()).await.unwrap().unwrap();
    assert_eq!(turn.id, id);
    turn
}

async fn lists(host: &dyn ToolHost, name: &str) -> bool {
    host.tools().await.unwrap().iter().any(|tool| tool.name == name)
}

async fn search(host: &dyn ToolHost, name: &str) -> bool {
    host.call("tools.search", json!({ "query":name }))
        .await
        .unwrap()
        .as_array()
        .into_iter()
        .flatten()
        .any(|tool| tool["name"] == name)
}

async fn denied(host: &dyn ToolHost, name: &str, input: Value) {
    assert_eq!(host.call(name, input).await.unwrap_err().code, Code::Denied);
}

fn approval_job_is(d: &Desk, id: &Value, state: &str) -> bool {
    let key = format!("approved:{}", id.as_str().unwrap());
    d.k.db()
        .read(|db| {
            Ok(db
                .prepare_cached("SELECT 1 FROM jobs WHERE dedupe=? AND state=?")?
                .exists(rusqlite::params![key, state])?)
        })
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn all_to_specific_filters_live_discovery_and_direct_and_wrapped_calls() {
    let (d, mut turns, _, _) = desk(false).await;
    let agent = agent(&d, json!([]), "autonomous").await;
    let run = start(&d, &agent).await;
    let turn = running(&mut turns, &run).await;
    let tools = turn.tools.as_ref();
    assert!(search(tools, "fixture.note").await);
    tools.call("fixture.note", json!({"text":"Before the edit"})).await.unwrap();

    d.ok("agents.update", json!({"id":agent,"tools":["fixture.find"]})).await;
    assert_eq!(d.run(&run).await["state"], "working");
    assert!(!search(tools, "fixture.note").await);
    assert!(!lists(tools, "fixture.note").await);
    denied(tools, "fixture.note", json!({"text":"After the edit"})).await;
    denied(tools, "tools.call", json!({"name":"fixture.note","input":{"text":"Wrapped"}})).await;
    denied(tools, "mcp__chausar__fixture_note", json!({"text":"Alias"})).await;
    tools.call("fixture.find", json!({})).await.unwrap();
    assert_eq!(d.world.noted.load(SeqCst), 1);
    turn.release.send(()).unwrap();
    d.until(&run, "done").await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mixed_edit_takes_tools_away_and_adds_them_only_on_the_next_turn() {
    let (d, mut turns, _, _) = desk(false).await;
    let agent = agent(&d, json!(["fixture.find", "fixture.note"]), "autonomous").await;
    let run = start(&d, &agent).await;
    let turn = running(&mut turns, &run).await;
    assert!(lists(turn.tools.as_ref(), "fixture.note").await);

    d.ok("agents.update", json!({"id":agent,"tools":["fixture.find","fixture.page"]})).await;
    for name in ["fixture.note", "fixture.page"] {
        assert!(!lists(turn.tools.as_ref(), name).await);
        assert!(!search(turn.tools.as_ref(), name).await);
        denied(turn.tools.as_ref(), name, json!({})).await;
    }
    turn.release.send(()).unwrap();
    d.until(&run, "done").await;

    let run = start(&d, &agent).await;
    let turn = running(&mut turns, &run).await;
    assert!(lists(turn.tools.as_ref(), "fixture.page").await);
    turn.tools.call("fixture.page", json!({})).await.unwrap();
    turn.release.send(()).unwrap();
    d.until(&run, "done").await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_scoped_turn_can_show_its_newly_required_plan_and_keeps_its_scope() {
    let (d, mut turns, _, _) = desk(false).await;
    let agent = agent(&d, json!([]), "autonomous").await;
    let run = text(&d.ok("agents.ask", json!({
            "agent_id":agent,"prompt":"Do the sample work","tools":["fixture.note","fixture.find","fixture.send"],"background":true
    })).await, "run_id");
    let turn = running(&mut turns, &run).await;
    let tools = turn.tools.as_ref();
    assert!(!lists(tools, "runs.plan").await);

    d.ok(
        "agents.update",
        json!({
        "id":agent,"plan_first":true,"tools":["fixture.find","fixture.page","fixture.send"]
        }),
    )
    .await;
    assert!(lists(tools, "runs.plan").await);
    denied(tools, "fixture.note", json!({})).await;
    denied(tools, "fixture.page", json!({})).await;
    denied(tools, "fixture.send", json!({"to":"Sample reader","text":"Sample"})).await;
    tools.call("fixture.find", json!({})).await.unwrap();
    tools.call("runs.plan", json!({"steps":[{"text":"Find the sample","state":"active"}]})).await.unwrap();
    turn.release.send(()).unwrap();
    d.until(&run, "waiting").await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn revoked_requests_cannot_be_approved_queued_or_created_from_a_held_preflight() {
    let (d, mut turns, ready, _) = desk(false).await;
    let agent = agent(&d, json!([]), "suggest").await;
    d.k.db()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER pause_validation AFTER INSERT ON jobs WHEN NEW.kind='kernel.approved_call'
             BEGIN UPDATE jobs SET run_at=NEW.run_at+60000 WHERE id=NEW.id; END",
            )?;
            Ok(())
        })
        .unwrap();
    let run = start(&d, &agent).await;
    let turn = running(&mut turns, &run).await;
    let request = |to| turn.tools.call("fixture.send", json!({"to":to,"text":"Sample"}));
    let pending = request("Pending sample").await.unwrap()["approval_id"].clone();
    let queued = request("Queued sample").await.unwrap()["approval_id"].clone();
    let answer = |id: &Value| json!({"id":id,"seen":testkit::seen(id),"approve":true});
    assert_eq!(d.ok("approvals.answer", answer(&queued)).await["state"], "approved");
    let pending_answer = answer(&pending);
    let in_flight = tokio::spawn({
        let tools = turn.tools.clone();
        async move { tools.call("fixture.held_send", json!({})).await }
    });
    timeout(DEADLINE, ready.entered.notified()).await.unwrap();

    d.ok("agents.update", json!({"id":agent,"tools":["fixture.find"]})).await;
    ready.release.notify_one();
    assert_eq!(timeout(DEADLINE, in_flight).await.unwrap().unwrap().unwrap_err().code, Code::Denied);
    assert!(d.call("approvals.answer", pending_answer).await.is_err());
    assert_eq!(d.ok("approvals.get", json!({"id":pending})).await["state"], "withdrawn");
    assert_eq!(d.ok("approvals.get", json!({"id":queued})).await["state"], "failed");
    assert_eq!(d.ok("approvals.list", json!({"state":"pending"})).await, json!([]));
    let key = format!("approved:{}", queued.as_str().unwrap());
    d.k.db()
        .write(|tx| {
            tx.execute("UPDATE jobs SET run_at=? WHERE dedupe=?", rusqlite::params![tx.now, key])?;
            Ok(())
        })
        .unwrap();
    testkit::eventually("stale approval job leaves the queue", || approval_job_is(&d, &queued, "done")).await;
    assert_eq!(d.world.sent.load(SeqCst), 0);
    turn.release.send(()).unwrap();
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_claimed_approval_held_in_validation_cannot_dispatch_after_revocation() {
    let (d, mut turns, validation, _) = desk(false).await;
    let agent = agent(&d, json!(["fixture.find", "fixture.held_approval"]), "suggest").await;
    let run = start(&d, &agent).await;
    let turn = running(&mut turns, &run).await;
    let approval = turn.tools.call("fixture.held_approval", json!({})).await.unwrap()["approval_id"].clone();
    let answer = json!({"id":approval,"seen":testkit::seen(&approval),"approve":true});
    assert_eq!(d.ok("approvals.answer", answer).await["state"], "approved");
    timeout(DEADLINE, validation.entered.notified()).await.unwrap();
    assert!(approval_job_is(&d, &approval, "running"));

    d.ok("agents.update", json!({"id":agent,"tools":["fixture.find"]})).await;
    let failed = d.ok("approvals.get", json!({"id":approval})).await;
    assert_eq!(failed["state"], "failed");
    assert_eq!(failed["result"]["code"], "denied");
    d.ok("agents.update", json!({"id":agent,"tools":["fixture.find","fixture.held_approval"]})).await;
    validation.release.notify_one();

    testkit::eventually("revoked approval job finishes", || approval_job_is(&d, &approval, "done")).await;
    assert_eq!(d.world.sent.load(SeqCst), 0);
    assert_eq!(d.ok("approvals.get", json!({"id":approval})).await["result"], failed["result"]);
    turn.release.send(()).unwrap();
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_revoked_approval_with_work_in_flight_keeps_its_outcome_and_never_replays() {
    for interrupted in [false, true] {
        let (d, mut turns, _, _) = desk(false).await;
        let agent = agent(&d, json!(["fixture.find", "fixture.post"]), "suggest").await;
        let run = start(&d, &agent).await;
        let turn = running(&mut turns, &run).await;
        let approval = turn
            .tools
            .call("fixture.post", json!({"to":"Sample reader","text":"Sample"}))
            .await
            .unwrap()["approval_id"]
            .clone();
        let answer = json!({"id":approval,"seen":testkit::seen(&approval),"approve":true});
        assert_eq!(d.ok("approvals.answer", answer).await["state"], "approved");
        testkit::eventually("sample receipt starts sending", || d.world.posted.load(SeqCst) == 1).await;
        let receipt = d.ok("receipts.list", json!({})).await[0]["id"].clone();

        d.ok("agents.update", json!({"id":agent,"tools":["fixture.find"]})).await;
        assert_eq!(d.ok("approvals.get", json!({"id":approval})).await["state"], "approved");
        assert_eq!(d.ok("receipts.get", json!({"id":receipt})).await["state"], "sending");
        d.ok("agents.update", json!({"id":agent,"tools":["fixture.find","fixture.post"]})).await;
        turn.release.send(()).unwrap();

        let d = if interrupted {
            d.crash().await
        } else {
            d.world.answers.store(true, SeqCst);
            d
        };
        testkit::eventually("begun approval leaves the queue", || approval_job_is(&d, &approval, "done"))
            .await;
        let finished = d.ok("approvals.get", json!({"id":approval})).await;
        let receipt = d.ok("receipts.get", json!({"id":receipt})).await;
        if interrupted {
            assert_eq!(finished["state"], "failed");
            assert_eq!(finished["result"]["code"], "uncertain");
            assert_eq!(receipt["state"], "uncertain");
        } else {
            assert_eq!(finished["state"], "done");
            assert_eq!(finished["result"]["answer"]["reference"], "ref-1");
            assert_eq!(receipt["state"], "confirmed");
        }
        assert_eq!(receipt["attempts"], 1);
        assert_eq!(d.world.posted.load(SeqCst), 1);
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_held_reviewer_drops_a_revoked_read_and_cannot_discover_it_again() {
    let (d, mut turns, _, reading) = desk(false).await;
    let agent = agent(&d, json!(["fixture.held_read", "fixture.find"]), "autonomous").await;
    let run = start(&d, &agent).await;
    let turn = running(&mut turns, &run).await;
    d.ok("runs.goal", json!({"id":run,"outcome":"Check the sample","criteria":["A sample answer exists"]}))
        .await;
    turn.release.send(()).unwrap();
    let reviewer = running(&mut turns, &run).await;
    assert!(reviewer.reviewing);
    assert!(lists(reviewer.tools.as_ref(), "fixture.held_read").await);
    let result = tokio::spawn({
        let tools = reviewer.tools.clone();
        async move { tools.call("fixture.held_read", json!({})).await }
    });
    timeout(DEADLINE, reading.entered.notified()).await.unwrap();

    d.ok("agents.update", json!({"id":agent,"tools":["fixture.find","fixture.page"]})).await;
    reading.release.notify_one();
    assert_eq!(timeout(DEADLINE, result).await.unwrap().unwrap().unwrap_err().code, Code::Denied);
    for name in ["fixture.held_read", "fixture.page"] {
        assert!(!lists(reviewer.tools.as_ref(), name).await);
        denied(reviewer.tools.as_ref(), name, json!({})).await;
    }
    reviewer.tools.call("fixture.find", json!({})).await.unwrap();
    reviewer.release.send(()).unwrap();
    d.until(&run, "done").await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn narrowing_stops_a_native_turn_and_withdraws_its_pending_permission() {
    let (d, mut turns, _, _) = desk(true).await;
    let agent = agent(&d, json!([]), "autonomous").await;
    let run = start(&d, &agent).await;
    let turn = running(&mut turns, &run).await;
    assert!(turn.own_tools);
    let permission = tokio::spawn({
        let tools = turn.tools.clone();
        async move {
            tools
                .permit(&OwnAct {
                    request_id: None,
                    program: "Sample program".into(),
                    kind: OwnKind::Command,
                    what: "Inspect the sample".into(),
                    paths: vec![],
                    request: json!({}),
                    confined: false,
                })
                .await
        }
    });
    let pending = timeout(DEADLINE, async {
        loop {
            let list = d.ok("approvals.list", json!({"state":"pending"})).await;
            if let Some(a) = list[0].get("id") {
                return a.clone();
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .unwrap();
    let seen = testkit::seen(&pending);
    let save = tokio::spawn({
        let owner = d.owner();
        let agent = agent.clone();
        async move { owner.call("agents.update", json!({"id":agent,"tools":["fixture.find"]})).await }
    });
    timeout(DEADLINE, turn.cancel.cancelled()).await.unwrap();
    assert!(!save.is_finished());
    assert_eq!(d.ok("approvals.get", json!({"id":pending})).await["state"], "withdrawn");
    assert!(d.call("approvals.answer", json!({"id":pending,"seen":seen,"approve":true})).await.is_err());
    assert!(matches!(timeout(DEADLINE, permission).await.unwrap().unwrap().unwrap(), Permit::No));
    turn.release.send(()).unwrap();
    timeout(DEADLINE, save).await.unwrap().unwrap().unwrap();

    let next = start(&d, &agent).await;
    let restricted = running(&mut turns, &next).await;
    assert!(!restricted.own_tools);
    restricted.tools.call("fixture.find", json!({})).await.unwrap();
    restricted.release.send(()).unwrap();
    d.until(&next, "done").await;
    d.k.shutdown().await;
}

#[tokio::test]
async fn a_confirmed_approval_survives_a_crash_before_the_tool_returns() {
    let (d, mut turns, _, _) = desk(false).await;
    let agent = agent(&d, json!(["fixture.find", "fixture.post"]), "suggest").await;
    let run = start(&d, &agent).await;
    let turn = running(&mut turns, &run).await;
    let approval = turn
        .tools
        .call("fixture.post", json!({"to":"Sample reader","text":"One delivery"}))
        .await
        .unwrap()["approval_id"]
        .clone();
    d.world.pause_after_post.store(true, SeqCst);
    d.ok("approvals.answer", json!({"id":approval,"seen":testkit::seen(&approval),"approve":true})).await;
    testkit::eventually("one active delivery", || d.world.posted.load(SeqCst) == 1).await;
    d.ok("agents.update", json!({"id":agent,"tools":["fixture.find"]})).await;
    d.world.answers.store(true, SeqCst);
    timeout(DEADLINE, d.world.confirmed.notified()).await.unwrap();
    let receipt = d.ok("receipts.list", json!({})).await[0].clone();
    assert_eq!(receipt["state"], "confirmed");
    let d = d.crash().await;
    let restored = d.ok("approvals.get", json!({"id":approval})).await;
    assert_eq!(restored["state"], "done");
    assert_eq!(restored["result"], json!({"answer":{"reference":"ref-1"}}));
    assert_eq!(d.ok("receipts.get", json!({"id": receipt["id"]})).await["attempts"], 1);
    assert_eq!(d.world.posted.load(SeqCst), 1);
    drop(turn);
    d.k.shutdown().await;
}
