//! Three local scripted API accounts. The one with the most room is
//! deliberately not on the owner's list. No credentials or network.
use chausar_agents::{
    Agents,
    run::{self, RunState},
};
use chausar_kernel::{Clock, Code, Ctx, Result, testkit};
use chausar_providers::{
    backend::{Backend, Found, Health, SignIn, SignInWay},
    manage::{ProviderKind, Providers},
    models::Kind,
    runtime::{Capabilities, Effort, Ended, ModelInfo, Runtime, TurnEvent, TurnRequest, Usage},
    testkit::{MODEL, Scripted, Step, answer, fail, say},
};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::{Notify, mpsc};

#[derive(Default)]
struct Gate {
    ready: Notify,
    release: Notify,
}

struct Api(Arc<Scripted>, u16, Option<Arc<Gate>>);

#[async_trait::async_trait]
impl Runtime for Api {
    fn capabilities(&self) -> Capabilities {
        self.0.capabilities()
    }
    async fn models(&self) -> Result<Vec<ModelInfo>> {
        self.0.models().await
    }
    async fn turn(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        if let Some(check) = &req.prompt_guard {
            if let Some(gate) = &self.2 {
                // Like the HTTP adapter, announce setup before checking at the wire.
                events.send(TurnEvent::Started { session: None, model: req.model.clone() }).await.unwrap();
                events.send(TurnEvent::Usage(Usage::default())).await.unwrap();
                gate.ready.notify_one();
                gate.release.notified().await;
            }
            check()?;
        }
        self.0.turn(req, events).await
    }
}

#[async_trait::async_trait]
impl Backend for Api {
    fn quota_service(&self) -> Option<Kind> {
        Some(Kind::OpenAi)
    }
    fn fallback_quota(&self, _: &str, model: &str) -> Option<(Kind, u16)> {
        (model == MODEL).then_some((Kind::OpenAi, self.1))
    }
    async fn check(&self) -> Health {
        Health { models: self.models().await.unwrap(), ..Health::new(Found::Proven) }
    }
    async fn sign_in(&self, _: SignInWay) -> Result<SignIn> {
        Ok(SignIn::Done)
    }
}

fn accounts([main, second, third]: &[Arc<Scripted>; 3], gate: Option<Arc<Gate>>) -> Providers {
    Providers::only(vec![
        ("main", "Main", ProviderKind::Api, Arc::new(Api(main.clone(), 1200, None))),
        ("second", "Second", ProviderKind::Api, Arc::new(Api(second.clone(), 8800, gate))),
        ("third", "Third", ProviderKind::Api, Arc::new(Api(third.clone(), 9800, None))),
    ])
}

async fn setup(gate: Option<Arc<Gate>>) -> (Ctx, Value, [Arc<Scripted>; 3]) {
    let brain = || Scripted::replying(|_| vec![answer("Done")]);
    let (main, second, third) = (brain(), brain(), brain());
    second.uses(Usage { cost_micros: Some(239), input_tokens: 16, output_tokens: 10, ..Default::default() });
    let brains = [main, second, third];
    let providers = accounts(&brains, gate);
    let k = testkit::kernel(vec![Box::new(providers), Box::new(Agents)]).await;
    let c = testkit::owner(&k);
    for id in ["main", "second", "third"] {
        assert_eq!(c.call("providers.connect", json!({"id":id})).await.unwrap()["state"], "ready");
    }
    c.call("providers.set_default", json!({"id":"main","model":MODEL,"effort":"high"})).await.unwrap();
    let id = c.call("agents.lead", json!({})).await.unwrap()["id"].clone();
    let seen = c.call("agents.ai_pool", json!({"id":id})).await.unwrap();
    let picks = &seen["logins"];
    assert_eq!(picks.as_array().unwrap().len(), 3, "{seen}");
    c.call(
        "agents.set_ai_pool",
        json!({"id":id,"revision":seen["revision"],
        "reviewed":[picks[0]["revision"],picks[1]["revision"]]}),
    )
    .await
    .unwrap();

    (c, id, brains)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_reviewed_login_is_billed_and_the_budget_still_stops_dispatch() {
    let (c, id, [main, second, third]) = setup(None).await;
    for expected in [RunState::Done, RunState::OverBudget] {
        if expected == RunState::OverBudget {
            c.call("agents.update", json!({"id":id,"budget":{"cost_micros":0}})).await.unwrap();
        }
        let chat = c.call("conversations.create", json!({"agent_ids":[id]})).await.unwrap();
        let sent =
            c.call("messages.send", json!({"conversation_id":chat["id"],"text":"New work"})).await.unwrap();
        let run = sent["run_id"].as_str().unwrap();
        let read = || c.read(|db| run::get(db, run)).unwrap();
        testkit::eventually("reply or budget stop", || !read().state.is_open()).await;
        let r = read();
        assert_eq!(r.state, expected, "{r:?}");
        if expected == RunState::Done {
            assert_eq!(r.choice.provider_id.as_deref(), Some("second"));
            assert_eq!(r.used.cost_micros, 239);
            assert_eq!(r.used.cost_complete, Some(true));
            assert_eq!(second.last().unwrap().effort, Some(Effort::High));
            assert!(second.last().unwrap().session.is_none());
            let correct = c.read(|db| Ok(db.prepare_cached(
                "SELECT 1 FROM usage_records WHERE run_id=? AND provider_id='second' AND model=? AND cost_micros=239")?
                .exists([run, MODEL])?)).unwrap();
            assert!(correct);
        } else {
            assert_eq!(r.turn, 0);
            assert_eq!(r.used.cost_micros, 0);
        }
    }
    assert_eq!((main.seen().len(), second.seen().len(), third.seen().len()), (1, 2, 1));
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn queued_openings_cannot_inherit_a_withdrawn_login_or_switch_to_its_replacement() {
    for disable in [true, false] {
        let gate = Arc::new(Gate::default());
        let (c, id, brains) = setup(Some(gate.clone())).await;
        let chat = c.call("conversations.create", json!({"agent_ids":[id]})).await.unwrap()["id"].clone();
        let send =
            |text: &str| c.call("messages.send", json!({"conversation_id":chat,"text":text,"mode":"queue"}));
        assert!(send("First").await.unwrap()["run_id"].is_string());
        tokio::time::timeout(std::time::Duration::from_secs(10), gate.ready.notified()).await.unwrap();
        let (a, b) = tokio::join!(send("Second"), send("Third"));
        for sent in [a, b] {
            assert_eq!(sent.unwrap()["delivery"], "queued");
        }
        let seen = c.call("agents.ai_pool", json!({"id":id})).await.unwrap();
        let picks = &seen["logins"];
        let reviewed = if disable { json!([]) } else { json!([picks[0]["revision"], picks[2]["revision"]]) };
        c.call("agents.set_ai_pool", json!({"id":id,"revision":seen["revision"],"reviewed":reviewed}))
            .await
            .unwrap();
        gate.release.notify_one();
        testkit::eventually("all three runs refused on the same login", || {
            c.read(|db| {
                Ok(db.query_row(
                    "SELECT count(*)=3 AND sum(turn)=1 FROM runs WHERE conversation_id=? AND state='failed'
                     AND choice->>'$.provider_id'='second'",
                    [chat.as_str().unwrap()],
                    |r| r.get::<_, bool>(0),
                )?)
            })
            .unwrap()
        })
        .await;
        assert_eq!(brains.map(|s| s.seen().len()), [1, 1, 1], "only the setup probes");
        c.k.shutdown().await;
    }
}

async fn request(c: &Ctx, chat: &Value, text: &str) -> String {
    c.call("messages.send", json!({"conversation_id":chat, "text":text})).await.unwrap()["run_id"]
        .as_str()
        .unwrap()
        .to_owned()
}

async fn settled(c: &Ctx, run: &str) -> run::Run {
    let current = || c.read(|db| run::get(db, run)).unwrap();
    testkit::eventually("settled opening", || !current().state.is_open()).await;
    current()
}

async fn disable(c: &Ctx, id: &Value) {
    let seen = c.call("agents.ai_pool", json!({"id":id})).await.unwrap();
    c.call("agents.set_ai_pool", json!({"id":id,"revision":seen["revision"],"reviewed":[]})).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_power_cut_after_started_neither_replays_nor_establishes_the_login() {
    let (c, id, brains) = setup(None).await;
    let chat = c.call("conversations.create", json!({"agent_ids":[id]})).await.unwrap()["id"].clone();
    brains[1].then([Step::Hang]);
    let first = request(&c, &chat, "First").await;
    testkit::eventually("an open session before any answer", || {
        c.read(|db| {
            Ok(db
                .prepare_cached(
                    "SELECT 1 FROM agent_sessions WHERE conversation_id=? AND session IS NOT NULL",
                )?
                .exists([chat.as_str().unwrap()])?)
        })
        .unwrap()
    })
    .await;
    let home = testkit::power_cut(&c.k).home(&c.k).await;
    let k = testkit::open(
        home,
        Clock::manual(testkit::START),
        vec![Box::new(accounts(&brains, None)), Box::new(Agents)],
    );
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    let lost = settled(&c, &first).await;
    assert_eq!(lost.error.unwrap().code, Code::Uncertain);
    disable(&c, &id).await;
    let next = settled(&c, &request(&c, &chat, "Next").await).await;
    assert_eq!(next.state, RunState::Failed, "{next:?}");
    assert_eq!(next.turn, 0);
    assert_eq!(brains.map(|s| s.seen().len()), [1, 2, 1]);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_partial_answer_establishes_the_login_without_resending_a_lost_request() {
    let (c, id, brains) = setup(None).await;
    let chat = c.call("conversations.create", json!({"agent_ids":[id]})).await.unwrap()["id"].clone();
    brains[1].then([say("First part"), fail(Code::Unavailable, "Connection lost.")]);
    let first = settled(&c, &request(&c, &chat, "First").await).await;
    assert_eq!(first.error.unwrap().code, Code::Uncertain);
    disable(&c, &id).await;
    // The outage also changed provider health. A separate scripted probe
    // restores readiness without re-enabling the pool or retrying the chat.
    assert_eq!(c.call("providers.test", json!({"id":"second"})).await.unwrap()["ok"], true);
    let next = settled(&c, &request(&c, &chat, "Next").await).await;
    assert_eq!(next.state, RunState::Done, "{next:?}");
    assert_eq!(next.choice.provider_id.as_deref(), Some("second"));
    assert_eq!(brains[1].seen().iter().filter(|s| s.run_id == first.id).count(), 1);
    assert_eq!(brains.map(|s| s.seen().len()), [1, 4, 1]);
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn older_choices_need_a_successful_run_on_the_same_revision() {
    let (c, id, brains) = setup(None).await;
    let chat = c.call("conversations.create", json!({"agent_ids":[id]})).await.unwrap()["id"].clone();
    let done = settled(&c, &request(&c, &chat, "First").await).await;
    assert_eq!(done.state, RunState::Done);
    let empty = c.call("conversations.create", json!({"agent_ids":[id]})).await.unwrap()["id"].clone();
    disable(&c, &id).await;
    c.write(|tx| {
        // The candidate stored only the choice and revision, even on failure.
        tx.execute(
            "UPDATE conversations SET ai_choice=json_remove(ai_choice,'$.pool_accepted') WHERE id=?",
            [chat.as_str().unwrap()],
        )?;
        tx.execute(
            "UPDATE conversations SET ai_choice=(SELECT ai_choice FROM conversations WHERE id=?) WHERE id=?",
            [chat.as_str().unwrap(), empty.as_str().unwrap()],
        )?;
        Ok(())
    })
    .unwrap();
    let next = settled(&c, &request(&c, &chat, "Next").await).await;
    assert_eq!(next.state, RunState::Done, "{next:?}");
    let blocked = settled(&c, &request(&c, &empty, "Other chat").await).await;
    assert_eq!(blocked.state, RunState::Failed);
    assert_eq!(brains.map(|s| s.seen().len()), [1, 3, 1]);
    c.k.shutdown().await;
}
