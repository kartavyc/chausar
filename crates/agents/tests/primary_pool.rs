//! Three local scripted API accounts. The one with the most room is
//! deliberately not on the owner's list. No credentials or network.
use chausar_agents::{
    Agents,
    run::{self, RunState},
};
use chausar_kernel::{Result, testkit};
use chausar_providers::{
    backend::{Backend, Found, Health, SignIn, SignInWay},
    manage::{ProviderKind, Providers},
    models::Kind,
    runtime::{Capabilities, Effort, Ended, ModelInfo, Runtime, TurnEvent, TurnRequest, Usage},
    testkit::{MODEL, Scripted, answer},
};
use serde_json::json;
use std::sync::Arc;
use tokio::sync::mpsc;

struct Api(Arc<Scripted>, u16);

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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_reviewed_login_is_billed_and_the_budget_still_stops_dispatch() {
    let brain = || Scripted::replying(|_| vec![answer("Done")]);
    let (main, second, third) = (brain(), brain(), brain());
    second.uses(Usage { cost_micros: Some(239), input_tokens: 16, output_tokens: 10, ..Default::default() });
    let providers = Providers::only(vec![
        ("main", "Main", ProviderKind::Api, Arc::new(Api(main.clone(), 1200))),
        ("second", "Second", ProviderKind::Api, Arc::new(Api(second.clone(), 8800))),
        ("third", "Third", ProviderKind::Api, Arc::new(Api(third.clone(), 9800))),
    ]);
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
    k.shutdown().await;
}
