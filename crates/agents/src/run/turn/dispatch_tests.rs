//! Exercise the worker's prompt writer without starting a process or opening a socket.

use super::*;
use crate::Agents;
use crate::conversation::ConversationKind;
use crate::plan::free::Bar;
use chausar_kernel::testkit;
use chausar_providers::backend::{Backend, Found, Health, SignIn, SignInWay};
use chausar_providers::manage::{ProviderKind, Providers};
use chausar_providers::runtime::{Capabilities, ModelInfo, Runtime};
use chausar_providers::testkit::{Scripted, Tools, request};
use std::sync::atomic::{AtomicUsize, Ordering};

const NATIVE: &str = "fixture_native";
const API: &str = "fixture_api";

struct Adapter(bool);

#[async_trait::async_trait]
impl Runtime for Adapter {
    fn capabilities(&self) -> Capabilities {
        Capabilities { executes: self.0, ..Capabilities::default() }
    }

    fn tracks_native_prompt_dispatch(&self) -> bool {
        self.0
    }

    async fn models(&self) -> Result<Vec<ModelInfo>> {
        Scripted::echo().models().await
    }

    async fn turn(&self, _: TurnRequest, _: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        Ok(Ended { text: "Fixture ready".into(), ..Default::default() })
    }
}

#[async_trait::async_trait]
impl Backend for Adapter {
    async fn check(&self) -> Health {
        let mut health = Health::new(Found::Proven);
        health.models = self.models().await.unwrap();
        health.capabilities = Some(self.capabilities());
        health
    }

    async fn sign_in(&self, _: SignInWay) -> Result<SignIn> {
        Ok(SignIn::Done)
    }
}

async fn fixture() -> (Kernel, Ctx, Agent) {
    let providers = Providers::only(vec![
        (NATIVE, "Fixture program", ProviderKind::Program, Arc::new(Adapter(true))),
        (API, "Fixture model", ProviderKind::Api, Arc::new(Adapter(false))),
    ]);
    let k = testkit::kernel(vec![Box::new(providers), Box::new(Agents)]).await;
    let owner = testkit::owner(&k);
    for id in [NATIVE, API] {
        assert_eq!(owner.call("providers.connect", json!({ "id": id })).await.unwrap()["state"], "ready");
    }
    let made = owner
        .call("agents.create", json!({ "name": "Fixture worker", "autonomy": "autonomous" }))
        .await
        .unwrap();
    let agent = k.db().read(|db| agent::get(db, made["id"].as_str().unwrap())).unwrap();
    (k, owner, agent)
}

fn run(k: &Kernel, a: &Agent, provider: &str) -> Run {
    k.db()
        .write(|tx| {
            let title = "Fixture instructions";
            let ws = &a.workspace_id;
            let chat = conversation::insert(
                tx,
                ws,
                conversation::New {
                    title: title.into(),
                    kind: ConversationKind::Work,
                    agent_ids: std::slice::from_ref(&a.id),
                    about: None,
                    parent: None,
                    origin: "owner".into(),
                },
            )?;
            let mut n = flow::NewRun::new(&chat, &a.id, RunKind::Ask, title, &Actor::Owner).input(
                kind::NEWS,
                None,
                title,
            );
            n.choice.provider_id = Some(provider.into());
            let id = flow::start(tx, ws, n)?;
            tx.advance::<RunMachine>(&id, RunEvent::Start, None)?;
            get(tx, &id)
        })
        .unwrap()
}

fn prompt(k: &Kernel, a: &Agent, writable: bool) -> (Run, DispatchGuard) {
    let run = run(k, a, NATIVE);
    let hub = k.ext::<ProviderHub>().unwrap();
    let provider = hub.resolve(k, &run.workspace_id, &run.choice).unwrap();
    let ctx = k.ctx(Actor::Agent { agent_id: a.id.clone(), run_id: run.id.clone() }, Some(&run.workspace_id));
    let opened = k.db().write(|tx| open(&ctx, tx, &run, &provider, Session::default())).unwrap().unwrap();
    let run = opened.run;
    let tools = Arc::new(TurnTools {
        host: Tools::none(),
        private_reply: Arc::default(),
        guard_native: true,
        chat_scope: false,
        calls: Semaphore::new(Semaphore::MAX_PERMITS),
        native_replies: Mutex::default(),
        ctx: ctx.clone(),
        run: run.clone(),
        provider,
        cancel: ctx.cancel.clone(),
        native_ceiling: crate::toolbox::unrestricted(&opened.agent.profile.tools),
    });
    let (mut req, _) = request("Fixture instructions", k.home().root(), tools);
    req.own_tools = writable;
    (run, req.prompt_dispatch_guard().unwrap())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_revoked_provider_cannot_receive_a_queued_prompt() {
    let (k, owner, a) = fixture().await;
    let (run, send) = prompt(&k, &a, true);
    owner.call("providers.disconnect", json!({ "id": NATIVE })).await.unwrap();
    let error = send(&mut || panic!("a revoked provider received the prompt")).unwrap_err();
    assert_eq!(error.code, Code::Cancelled);
    assert!(!k.db().write(|tx| native::may_have_acted(tx, &run)).unwrap());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_tool_edit_refuses_a_writable_prompt_already_waiting_on_the_pipe() {
    let (k, owner, a) = fixture().await;
    let (run, send) = prompt(&k, &a, true);
    owner.call("agents.update", json!({ "id": a.id, "tools": ["files.read"] })).await.unwrap();
    assert_eq!(
        send(&mut || panic!("a writable prompt reached a restricted program")).unwrap_err().code,
        Code::Cancelled
    );
    assert!(!k.db().write(|tx| native::may_have_acted(tx, &run)).unwrap());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn each_pipe_poll_rechecks_the_contributors_and_worker_turn() {
    let (k, owner, a) = fixture().await;
    let author = owner
        .call("agents.create", json!({ "name": "Fixture author", "autonomy": "autonomous" }))
        .await
        .unwrap();
    let author = author["id"].as_str().unwrap();
    let (run, send) = prompt(&k, &a, true);
    k.db()
        .write(|tx| {
            tx.execute("UPDATE runs SET hands=json_insert(hands,'$[#]',?) WHERE id=?", [author, &run.id])?;
            Ok(())
        })
        .unwrap();
    let polls = AtomicUsize::new(0);
    send(&mut || {
        polls.fetch_add(1, Ordering::Relaxed);
    })
    .unwrap();
    // Change the profile without signalling the worker to exercise the check in the pipe writer.
    k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE agents SET profile=json_set(profile,'$.autonomy','prepare') WHERE id=?",
                [author],
            )?;
            Ok(())
        })
        .unwrap();
    assert_eq!(send(&mut || panic!("the lowered autonomy was missed")).unwrap_err().code, Code::Cancelled);
    assert_eq!(polls.load(Ordering::Relaxed), 1);

    let (run, send) = {
        assert!(k.db().write(|tx| native::may_have_acted(tx, &run)).unwrap());
        prompt(&k, &a, false)
    };
    k.db()
        .write(|tx| {
            tx.execute("UPDATE runs SET turn=turn+1 WHERE id=?", [&run.id])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(send(&mut || panic!("a stale turn received the prompt")).unwrap_err().code, Code::Cancelled);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_writable_prompt_with_no_tool_events_still_leaves_evidence_for_account_removal() {
    let (k, owner, a) = fixture().await;
    let (run, send) = prompt(&k, &a, true);
    send(&mut || {}).unwrap();
    send(&mut || {}).unwrap();
    assert_eq!(owner.call("runs.calls", json!({ "id": run.id })).await.unwrap(), json!([]));
    owner.call("providers.disconnect", json!({ "id": NATIVE })).await.unwrap();

    let failed = k
        .db()
        .write(|tx| native::fail_if_dispatched(tx, &run, Some(NATIVE)))
        .unwrap()
        .expect("recorded dispatch stops a blind retry");
    assert_eq!(failed.state, RunState::Failed);
    assert_eq!(failed.error.unwrap().code, Code::Uncertain);
    assert_eq!(owner.call("runs.resume", json!({ "id": run.id })).await.unwrap_err().code, Code::Uncertain);
    let events = k.db().events_after(0, 10_000).unwrap();
    let for_run = |event: &&chausar_kernel::Event| event.entity_id == run.id;
    let dispatches = events.iter().filter(for_run).filter(|e| e.kind == "native_prompt_dispatching").count();
    assert_eq!(dispatches, 1);
    let removed = events.iter().filter(for_run).find(|e| e.kind == "account_removed").unwrap();
    assert_eq!(removed.data, json!({ "turn": run.turn, "provider_id": NATIVE, "calls": 0, "acted": true }));
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_api_attempt_can_reach_opening_while_native_admission_is_barred() {
    let (k, _, a) = fixture().await;
    let bar = Bar::reserve(&k, &a.id).unwrap();
    let live = k.ext::<Live>().unwrap();
    let stop = CancellationToken::new();
    stop.cancel(); // Exit at the opening boundary before any tool transport is set up.
    let api = run(&k, &a, API);
    let native = run(&k, &a, NATIVE);
    let api_attempt = take(&k, &live, api, &stop);
    let native_attempt = take(&k, &live, native, &stop);
    tokio::pin!(api_attempt, native_attempt);
    assert!(matches!(futures::poll!(&mut api_attempt), std::task::Poll::Ready(Ok(()))));
    assert!(futures::poll!(&mut native_attempt).is_pending());
    drop(bar);
    k.shutdown().await;
}
