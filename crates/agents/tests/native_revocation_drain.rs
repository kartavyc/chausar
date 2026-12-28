//! Native turns that hold their lease after receiving cancellation.

mod common;

use chausar_agents::plan::free::Free;
use chausar_agents::run::live::Live;
use chausar_kernel::approval::{self, ApprovalState};
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Error, Result, testkit};
use chausar_providers::runtime::{Capabilities, Ended, ModelInfo, Runtime, TurnEvent, TurnRequest};
use chausar_providers::testkit::{PROVIDER, Scripted, Step};
use chausar_providers::{ProviderHub, claude};
use common::{Desk, id, text};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::Ordering::SeqCst;
use std::time::Duration;
use tokio::sync::{OwnedSemaphorePermit, mpsc, oneshot};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

const DEADLINE: Duration = Duration::from_secs(8);
const BEFORE_EXIT: Duration = Duration::from_millis(200);

struct Running {
    run: String,
    system: String,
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
            let _ = self.0.send(Running {
                run: req.run_id,
                system: req.system,
                cancel: req.cancel.clone(),
                exit,
            });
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

async fn hold_turns(d: &Desk) -> OwnedSemaphorePermit {
    let permits = d.k.ext::<Live>().unwrap().permits.clone();
    let available = permits.available_permits().try_into().unwrap();
    assert!(available > 0);
    permits.acquire_many_owned(available).await.unwrap()
}

async fn task_by(d: &Desk, owner: &Ctx, author: &str) -> Value {
    d.brain.then([Step::Hang]);
    let source = start(owner, author).await;
    testkit::eventually("task writer is running", || d.brain.seen().iter().any(|turn| turn.run_id == source))
        .await;
    let writer =
        d.k.ctx(Actor::Agent { agent_id: author.into(), run_id: source }, Some(owner.workspace().unwrap()));
    let task = writer.call("tasks.create", json!({"title":"Sample task"})).await.unwrap();
    assert!(task["agent_id"].is_null());
    task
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
async fn autonomy_demotion_fences_and_drains_a_lease_before_the_turn_opens() {
    let (d, mut running) = desk().await;
    let owner = d.owner();
    let worker = agent(&owner, "Pre-open worker", claude::ID).await;
    let blocked = hold_turns(&d).await;
    let run = start(&owner, &worker).await;
    assert_eq!(d.until(&run, "working").await["turn"], 0);
    // Hold an actual lease at the boundary between Free::take and opening the turn.
    let mut lease = Free::take(&d.k, &worker, &run).await.unwrap().unwrap();

    let mut lowering = tokio::spawn({
        let worker = worker.clone();
        async move { owner.call("agents.update", json!({"id":worker,"autonomy":"prepare"})).await }
    });
    let failed = timeout(DEADLINE, d.until(&run, "failed")).await.unwrap();
    assert_eq!(failed["turn"], 0);
    assert_eq!(failed["error"]["code"], "cancelled");
    timeout(DEADLINE, lease.over()).await.unwrap();
    assert!(timeout(BEFORE_EXIT, &mut lowering).await.is_err());
    drop(lease);
    assert_eq!(timeout(DEADLINE, lowering).await.unwrap().unwrap().unwrap()["autonomy"], "prepare");
    drop(blocked);
    let live = d.k.ext::<Live>().unwrap();
    testkit::eventually("revoked work leaves the driver", || !live.driving().contains(&run)).await;
    assert!(matches!(running.try_recv(), Err(mpsc::error::TryRecvError::Empty)));
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_queued_parentless_task_needs_send_approval_after_its_author_moves_to_prepare() {
    let (d, mut running) = desk().await;
    let owner = d.owner();
    let author = agent(&owner, "Task author", PROVIDER).await;
    let worker = agent(&owner, "Task worker", claude::ID).await;
    let task = task_by(&d, &owner, &author).await;
    let blocked = hold_turns(&d).await;
    let task = d.ok("tasks.delegate", json!({"id":task["id"],"agent":worker})).await;
    let run = text(&task, "run_id");
    let queued = d.until(&run, "working").await;
    assert_eq!(queued["turn"], 0);
    assert_eq!(queued["autonomy"], "autonomous");
    assert!(queued["parent_run_id"].is_null());

    d.ok("agents.update", json!({"id":author,"autonomy":"prepare"})).await;
    drop(blocked);
    let program = started(&mut running, &run).await;
    assert!(program.system.contains("Anything that leaves it, such as sending"));
    let worker = d.k.ctx(Actor::Agent { agent_id: worker, run_id: run }, Some(owner.workspace().unwrap()));
    assert_eq!(worker.autonomy().unwrap(), Autonomy::Prepare);
    let e = worker.call("fixture.send", json!({"to":"Sample recipient"})).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    assert_eq!(d.world.sent.load(SeqCst), 0);
    program.exit.send(()).unwrap();
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn downgrading_the_author_drains_a_parentless_task_in_its_own_workspace() {
    let (d, mut running) = desk().await;
    let owner = d.owner();
    let author = agent(&owner, "Task writer", PROVIDER).await;
    let worker = agent(&owner, "Task worker", claude::ID).await;
    let task = task_by(&d, &owner, &author).await;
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
    let other_worker = d.k.ctx(Actor::Agent { agent_id: peer, run_id: unrelated.clone() }, Some(&workspace));
    assert_eq!(other_worker.autonomy().unwrap(), Autonomy::Autonomous);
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

#[tokio::test(flavor = "multi_thread")]
async fn deleting_a_task_author_waits_for_the_native_worker_and_requires_review() {
    let (d, mut running) = desk().await;
    let owner = d.owner();
    let author = agent(&owner, "Task author", PROVIDER).await;
    let worker = agent(&owner, "Task worker", claude::ID).await;
    let task = task_by(&d, &owner, &author).await;
    let old = d.ok("agents.remove_preview", json!({"id":author})).await;
    let task = d.ok("tasks.delegate", json!({"id":task["id"],"agent":worker})).await;
    let run = text(&task, "run_id");
    let program = started(&mut running, &run).await;
    let task_run = d.run(&run).await;
    assert!(task_run["parent_run_id"].is_null());
    assert_eq!(task_run["agent_id"], worker);
    assert_eq!(task_run["autonomy"], "autonomous");

    d.clock.advance(1);
    let other_ws = id(&d.ok("workspaces.create", json!({"name":"Separate shop","kind":"business"})).await);
    let other = d.k.ctx(Actor::Owner, Some(&other_ws));
    let peer = agent(&other, "Separate worker", claude::ID).await;
    let unrelated = start(&other, &peer).await;
    let other_program = started(&mut running, &unrelated).await;
    d.k.db()
        .write(|tx| {
            assert!(tx
                .prepare("SELECT 1 FROM runs, json_each(runs.hands) h WHERE runs.id=? AND h.value=?")?
                .exists([&run, &author])?);
            tx.execute(
                "UPDATE runs SET hands=json_insert(hands,'$[#]',?,'$[#]','agt_historical_fixture') WHERE id=?",
                [&author, &unrelated],
            )?;
            Ok(())
        })
        .unwrap();

    let stale = d.call("agents.remove", json!({"id":author,"reviewed":old["revision"]})).await.unwrap_err();
    assert_eq!(stale.code, Code::Conflict);
    assert!(!program.cancel.is_cancelled());
    let preview = d.ok("agents.remove_preview", json!({"id":author})).await;
    assert!(
        preview["shown"]
            .as_array()
            .unwrap()
            .iter()
            .any(|line| { line["label"] == "Work stopped" && line["text"] == task_run["title"] })
    );
    let input = json!({"id":author,"reviewed":preview["revision"]});
    let mut removing = tokio::spawn({
        let owner = owner.clone();
        let input = input.clone();
        async move { owner.call("agents.remove", input).await }
    });
    timeout(DEADLINE, program.cancel.cancelled()).await.unwrap();
    let ended = d.until(&run, "failed").await;
    assert_eq!(ended["error"]["code"], "uncertain");
    let mut retry = tokio::spawn({
        let owner = owner.clone();
        async move { owner.call("agents.remove", input).await }
    });
    assert!(timeout(BEFORE_EXIT, &mut removing).await.is_err());
    assert!(timeout(BEFORE_EXIT, &mut retry).await.is_err());
    assert!(!other_program.cancel.is_cancelled());
    let separate = d.k.ctx(Actor::Agent { agent_id: peer, run_id: unrelated }, Some(&other_ws));
    assert_eq!(separate.autonomy().unwrap(), Autonomy::Autonomous);
    program.exit.send(()).unwrap();
    for removal in [removing, retry] {
        assert_eq!(timeout(DEADLINE, removal).await.unwrap().unwrap().unwrap()["ok"], true);
    }
    other_program.exit.send(()).unwrap();

    let worker =
        d.k.ctx(Actor::Agent { agent_id: worker, run_id: run.clone() }, Some(owner.workspace().unwrap()));
    assert_eq!(worker.autonomy().unwrap(), Autonomy::Suggest);
    let denied = d.call("runs.resume", json!({"id":run})).await.unwrap_err();
    assert_eq!(denied.code, Code::Uncertain);
    d.ok("runs.resume", json!({"id":run,"note":"I reviewed what happened. Summarize what remains."})).await;
    tokio::select! {
        next = running.recv() => panic!("unexpected native lease: {}", next.unwrap().run),
        _ = d.until(&run, "done") => {}
    }
    d.k.shutdown().await;
}
