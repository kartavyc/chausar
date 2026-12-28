//! Native turns that hold their lease after receiving cancellation.

mod common;

use chausar_kernel::approval::{self, ApprovalState};
use chausar_kernel::{Actor, Code, Ctx, Error, Result, testkit};
use chausar_providers::runtime::{Capabilities, Ended, ModelInfo, Runtime, TurnEvent, TurnRequest};
use chausar_providers::testkit::{PROVIDER, Scripted, Step};
use chausar_providers::{ProviderHub, claude};
use common::{Desk, id, text};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

const DEADLINE: Duration = Duration::from_secs(8);
const BEFORE_EXIT: Duration = Duration::from_millis(200);

struct Running {
    run: String,
    cancel: CancellationToken,
    exit: oneshot::Sender<()>,
}

struct Native(mpsc::UnboundedSender<Running>);

#[async_trait::async_trait]
impl Runtime for Native {
    fn capabilities(&self) -> Capabilities {
        Capabilities { executes: true, ..Scripted::echo().capabilities() }
    }

    async fn models(&self) -> Result<Vec<ModelInfo>> {
        Scripted::echo().models().await
    }

    async fn turn(&self, req: TurnRequest, _: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        if req.own_tools {
            let (exit, release) = oneshot::channel();
            let _ = self.0.send(Running { run: req.run_id, cancel: req.cancel.clone(), exit });
            let _ = release.await;
        }
        if req.cancel.is_cancelled() {
            return Err(Error::new(Code::Cancelled, "The sample program stopped."));
        }
        Ok(Ended { text: "Sample answer".into(), ..Default::default() })
    }
}

async fn desk() -> (Desk, mpsc::UnboundedReceiver<Running>) {
    let (started, running) = mpsc::unbounded_channel();
    let brain = Scripted::echo();
    let hub = ProviderHub::empty();
    hub.add(PROVIDER, "Sample writer", brain.clone());
    hub.add(claude::ID, "Sample native program", Arc::new(Native(started)));
    (Desk::on(hub, brain).await, running)
}

async fn agent(owner: &Ctx, name: &str, provider: &str) -> String {
    id(&owner
        .call("agents.create", json!({"name":name,"provider_id":provider,"autonomy":"autonomous"}))
        .await
        .unwrap())
}

async fn start(owner: &Ctx, agent: &str) -> String {
    let chat = owner.call("conversations.create", json!({"agent_ids":[agent]})).await.unwrap();
    text(
        &owner
            .call("messages.send", json!({"conversation_id":id(&chat),"text":"Sample work"}))
            .await
            .unwrap(),
        "run_id",
    )
}

async fn started(running: &mut mpsc::UnboundedReceiver<Running>, run: &str) -> Running {
    let program = timeout(DEADLINE, running.recv()).await.unwrap().unwrap();
    assert_eq!(program.run, run);
    program
}

async fn concurrent_changes(through_approval: bool) {
    let (d, mut running) = desk().await;
    let owner = d.owner();
    let target = agent(&owner, "Sample worker", claude::ID).await;
    let run = start(&owner, &target).await;
    let program = started(&mut running, &run).await;
    let first = tokio::spawn({
        let owner = owner.clone();
        let target = target.clone();
        async move { owner.call("agents.update", json!({"id":target,"autonomy":"prepare"})).await }
    });
    timeout(DEADLINE, program.cancel.cancelled()).await.unwrap();
    d.until(&run, "failed").await;
    assert!(!first.is_finished());

    let mut second = tokio::spawn({
        let owner = owner.clone();
        let target = target.clone();
        let k = d.k.clone();
        let brain = d.brain.clone();
        async move {
            if !through_approval {
                return owner.call("agents.update", json!({"id":target,"autonomy":"suggest"})).await;
            }
            let author = agent(&owner, "Profile proposer", PROVIDER).await;
            brain.then([Step::Hang]);
            let source = start(&owner, &author).await;
            testkit::eventually("profile proposal source is running", || {
                brain.seen().iter().any(|turn| turn.run_id == source)
            })
            .await;
            let proposer = k.ctx(Actor::Agent { agent_id: author, run_id: source }, Some(owner.workspace()?));
            let e = proposer
                .call("agents.propose_profile", json!({"id":target,"changes":{"autonomy":"suggest"}}))
                .await
                .unwrap_err();
            assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
            let card = e.data.unwrap()["approval_id"].clone();
            owner
                .call("approvals.answer", json!({"id":card,"seen":testkit::seen(&card),"approve":true}))
                .await?;
            let approval_id = card.as_str().unwrap();
            testkit::eventually("profile approval finished", || {
                k.db().read(|db| approval::get(db, approval_id)).unwrap().state != ApprovalState::Approved
            })
            .await;
            owner.call("approvals.get", json!({"id":card})).await
        }
    });
    testkit::eventually("second profile change committed", || {
        d.k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT profile->>'$.autonomy' FROM agents WHERE id=?",
                    [&target],
                    |row| row.get::<_, String>(0),
                )?)
            })
            .unwrap()
            == "suggest"
    })
    .await;
    assert!(
        timeout(BEFORE_EXIT, &mut second).await.is_err(),
        "the second change returned while the program was still alive"
    );
    assert!(!first.is_finished());
    program.exit.send(()).unwrap();
    assert_eq!(timeout(DEADLINE, first).await.unwrap().unwrap().unwrap()["autonomy"], "prepare");
    let result = timeout(DEADLINE, second).await.unwrap().unwrap().unwrap();
    if through_approval {
        assert_eq!(result["state"], "done", "{result:#}");
    } else {
        assert_eq!(result["autonomy"], "suggest");
    }
    let revocations =
        d.k.db()
            .events_after(0, 10_000)
            .unwrap()
            .into_iter()
            .filter(|e| e.topic == "runs" && e.kind == "native_tools_revoked" && e.entity_id == run)
            .count();
    assert_eq!(revocations, 1);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_downgrade_waits_for_the_first_program_to_exit() {
    concurrent_changes(false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approved_downgrade_stays_open_until_the_prior_program_exits() {
    concurrent_changes(true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn downgrading_the_author_drains_a_parentless_task_in_its_own_workspace() {
    let (d, mut running) = desk().await;
    let owner = d.owner();
    let author = agent(&owner, "Task writer", PROVIDER).await;
    let worker = agent(&owner, "Task worker", claude::ID).await;
    d.brain.then([Step::Hang]);
    let source = start(&owner, &author).await;
    testkit::eventually("task writer is running", || d.brain.seen().iter().any(|turn| turn.run_id == source))
        .await;
    let writer =
        d.k.ctx(Actor::Agent { agent_id: author.clone(), run_id: source }, Some(owner.workspace().unwrap()));
    let task = writer.call("tasks.create", json!({"title":"Sample task"})).await.unwrap();
    assert!(task["agent_id"].is_null());
    let task = d.ok("tasks.delegate", json!({"id":task["id"],"agent":worker})).await;
    let run = text(&task, "run_id");
    let task_turn = started(&mut running, &run).await;
    assert!(d.run(&run).await["parent_run_id"].is_null());
    assert!(
        d.k.db()
            .read(|db| {
                Ok(db
                    .prepare("SELECT 1 FROM runs, json_each(runs.hands) h WHERE runs.id=? AND h.value=?")?
                    .exists([&run, &author])?)
            })
            .unwrap()
    );

    d.clock.advance(1);
    let workspace = id(&d.ok("workspaces.create", json!({"name":"Separate shop","kind":"business"})).await);
    let other = d.k.ctx(Actor::Owner, Some(&workspace));
    let peer = agent(&other, "Task worker", claude::ID).await;
    let unrelated = start(&other, &peer).await;
    let other_turn = started(&mut running, &unrelated).await;
    // An imported or stale foreign author reference must not pull a different workspace into the drain.
    d.k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE runs SET hands=json_insert(hands,'$[#]',?) WHERE id=?",
                [&author, &unrelated],
            )?;
            Ok(())
        })
        .unwrap();

    let lowering =
        tokio::spawn(
            async move { owner.call("agents.update", json!({"id":author,"autonomy":"suggest"})).await },
        );
    timeout(DEADLINE, task_turn.cancel.cancelled()).await.unwrap();
    d.until(&run, "failed").await;
    assert!(!lowering.is_finished());
    task_turn.exit.send(()).unwrap();
    assert_eq!(timeout(DEADLINE, lowering).await.unwrap().unwrap().unwrap()["autonomy"], "suggest");
    assert!(!other_turn.cancel.is_cancelled());
    assert_eq!(other.call("runs.get", json!({"id":unrelated})).await.unwrap()["state"], "working");
    other_turn.exit.send(()).unwrap();
    d.ok("runs.resume", json!({"id":run,"note":"I reviewed the sample. Summarize what remains."})).await;
    tokio::select! {
        next = running.recv() => panic!("unexpected native lease: {}", next.unwrap().run),
        _ = d.until(&run, "done") => {}
    }
    testkit::eventually("the other workspace finishes independently", || {
        d.k.db().read(|db| chausar_agents::run::get(db, &unrelated)).unwrap().state
            == chausar_agents::run::RunState::Done
    })
    .await;
    d.k.shutdown().await;
}
