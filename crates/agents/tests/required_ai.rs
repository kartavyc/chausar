//! One AI for every agent: what the owner chose is what every request really reaches.
use chausar_agents::Agents;
use chausar_kernel::{Actor, Clock, Code, Ctx, Home, Module, Role, Setup, testkit};
use chausar_providers::{
    ProviderHub,
    runtime::Effort,
    testkit::{Scripted, answer, fail},
};
use serde_json::{Value, json};
use std::sync::Arc;

const SET: &str = "agents.require_ai";
const SEE: &str = "agents.required_ai";

#[derive(Clone)]
struct Providers {
    cedar: Arc<Scripted>,
    willow: Arc<Scripted>,
}
impl Module for Providers {
    fn name(&self) -> &'static str {
        "providers"
    }
    fn register(&self, setup: &mut Setup) {
        let hub = ProviderHub::empty();
        hub.add("cedar", "Cedar", self.cedar.clone());
        hub.add("willow", "Willow", self.willow.clone());
        setup.provide(Arc::new(hub));
    }
}
impl Providers {
    fn new() -> Self {
        Self {
            cedar: Scripted::replying(|_| vec![answer("From Cedar")]),
            willow: Scripted::replying(|_| vec![answer("From Willow")]),
        }
    }
    async fn open(&self, home: Home, clock: Clock) -> Ctx {
        let k = testkit::open(home, clock, vec![Box::new(self.clone()), Box::new(Agents)]);
        k.start().await.unwrap();
        testkit::owner(&k)
    }
    async fn start(&self) -> Ctx {
        self.open(testkit::temp_home(), Clock::manual(testkit::START)).await
    }
    async fn restart(&self, owner: Ctx) -> Ctx {
        let (home, clock) = (owner.k.home().clone(), owner.k.clock().clone());
        owner.k.shutdown().await;
        drop(owner);
        self.open(home, clock).await
    }
}

fn pick(provider: &str, model: &str, effort: &str) -> Value {
    json!({"provider_id":provider,"model":model,"effort":effort})
}
async fn ok(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}
async fn lead(c: &Ctx) -> Value {
    ok(c, "agents.lead", json!({})).await
}
async fn chat(c: &Ctx, agent: &Value) -> Value {
    ok(c, "conversations.create", json!({"agent_ids":[agent["id"]]})).await["id"].clone()
}
async fn until(c: &Ctx, run: &Value, states: &[&str]) -> Value {
    for _ in 0..2000 {
        let r = ok(c, "runs.get", json!({"id":run})).await;
        if states.contains(&r["state"].as_str().unwrap()) {
            return r;
        }
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    }
    panic!("the run never became {states:?}");
}
async fn say(c: &Ctx, chat: &Value, text: &str) -> Value {
    ok(c, "messages.send", json!({"conversation_id":chat,"text":text})).await["run_id"].clone()
}
/// Ask in a chat and give back what the finished run says it used.
async fn used(c: &Ctx, chat: &Value, text: &str) -> Value {
    let run = say(c, chat, text).await;
    until(c, &run, &["done"]).await["choice"].clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn every_agent_and_chat_uses_it_and_gets_its_own_choice_back() {
    let p = Providers::new();
    let c = p.start().await;
    let first = lead(&c).await;
    let own = pick("cedar", "one", "low");
    let local = pick("cedar", "local", "medium");
    let rule = pick("willow", "shared", "high");
    ok(&c, "agents.update", json!({"id":first["id"],"ai":own})).await;
    let (plain, picked) = (chat(&c, &first).await, chat(&c, &first).await);
    ok(&c, "conversations.choose_ai", json!({"id":picked,"choice":local})).await;

    assert!(ok(&c, SEE, json!({})).await["choice"].is_null());
    assert_eq!(ok(&c, SET, json!({"previous":null,"choice":rule})).await["choice"], rule);
    let c = p.restart(c).await;
    assert_eq!(ok(&c, SEE, json!({})).await["choice"], rule);

    // Added after the rule, with an AI of its own.
    let added = json!({"name":"Mira","provider_id":"cedar","model":"three","effort":"low"});
    let added = ok(&c, "agents.create", added).await;
    let new = chat(&c, &added).await;
    for id in [&plain, &picked, &new] {
        assert_eq!(used(&c, id, "Which AI is this?").await, rule);
        let seen = p.willow.last().unwrap();
        assert_eq!((seen.model.as_deref(), seen.effort), (Some("shared"), Some(Effort::High)));
    }
    assert!(p.cedar.seen().is_empty(), "nothing went anywhere else");

    // No way around it, and nothing is saved that would never be used.
    let refused = [
        ("conversations.choose_ai", json!({"id":plain,"choice":local})),
        ("conversations.choose_ai", json!({"id":picked,"previous":local,"choice":pick("cedar","x","low")})),
        ("agents.update", json!({"id":first["id"],"ai":local,"expected_ai":own})),
        ("agents.update", json!({"id":first["id"],"model":"dearest"})),
    ];
    for (op, input) in refused {
        assert_eq!(c.call(op, input).await.unwrap_err().code, Code::NotAllowedNow, "{op}");
    }
    let agent = ok(&c, "agents.get", json!({"id":first["id"]})).await;
    assert_eq!(agent["required_ai"], rule);
    assert_eq!(agent["model"], "one", "its own choice is kept");
    assert_eq!(ok(&c, "conversations.get", json!({"id":picked})).await["choice"], local);

    ok(&c, SET, json!({"previous":rule,"choice":null})).await;
    assert!(ok(&c, "agents.get", json!({"id":first["id"]})).await["required_ai"].is_null());
    assert_eq!(used(&c, &plain, "And now?").await, own);
    assert_eq!(used(&c, &picked, "And now?").await, local);
    assert_eq!(used(&c, &new, "And now?").await, pick("cedar", "three", "low"));
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_limit_waits_instead_of_using_a_backup_until_the_owner_changes_it() {
    for next in [Some(pick("willow", "shared", "low")), None] {
        let mut p = Providers::new();
        p.cedar = Scripted::new([fail(Code::RateLimited, "Busy")]);
        let c = p.start().await;
        let agent = lead(&c).await;
        let backup = json!([{"provider_id":"willow","model":"backup"}]);
        let own = pick("willow", "own", "low");
        ok(&c, "agents.update", json!({"id":agent["id"],"ai":own,"fallbacks":backup})).await;
        let rule = pick("cedar", "small", "low");
        ok(&c, SET, json!({"choice":rule})).await;
        let run = say(&c, &chat(&c, &agent).await, "Write the note").await;
        let held = until(&c, &run, &["waiting"]).await;
        assert_eq!(held["choice"], rule);
        assert!(p.willow.seen().is_empty(), "no other account was used or paid for");

        ok(&c, SET, json!({"previous":rule,"choice":next})).await;
        assert_eq!(until(&c, &run, &["done"]).await["choice"], next.unwrap_or(own));
        assert_eq!((p.cedar.seen().len(), p.willow.seen().len()), (1, 1));
        c.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_owner_sets_it_from_what_they_saw_and_only_for_one_workspace() {
    let p = Providers::new();
    let c = p.start().await;
    let agent = lead(&c).await;
    let rule = pick("cedar", "shared", "low");
    let input = json!({"previous":null,"choice":rule});
    for actor in [
        Actor::Person { device_id: "d1".into(), role: Role::Member },
        Actor::Person { device_id: "d2".into(), role: Role::Viewer },
        Actor::Agent { agent_id: agent["id"].as_str().unwrap().into(), run_id: "r".into() },
    ] {
        let other = c.clone().with_actor(actor);
        assert!(other.call(SET, input.clone()).await.is_err());
        assert!(other.call(SEE, json!({})).await.is_err());
    }
    for bad in [
        json!({"provider_id":"unknown","model":"x"}),
        json!({"provider_id":"cedar"}),
        json!({"model":"shared"}),
        json!({}),
    ] {
        assert!(c.call(SET, json!({"choice":bad})).await.is_err(), "{bad}");
    }
    assert!(ok(&c, SEE, json!({})).await["choice"].is_null());

    ok(&c, SET, input.clone()).await;
    let late = json!({"previous":null,"choice":pick("willow","late","low")});
    assert_eq!(c.call(SET, late).await.unwrap_err().code, Code::Conflict);
    assert_eq!(c.call(SET, json!({"choice":null})).await.unwrap_err().code, Code::Conflict);
    assert_eq!(ok(&c, SEE, json!({})).await["choice"], rule);

    let other = ok(&c, "workspaces.create", json!({"kind":"business","name":"Second shop"})).await;
    let other = c.k.ctx(Actor::Owner, other["id"].as_str());
    assert!(ok(&other, SEE, json!({})).await["choice"].is_null());
    assert!(lead(&other).await["required_ai"].is_null());
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn another_model_of_the_same_account_starts_a_new_session_with_the_whole_chat() {
    let p = Providers::new();
    let c = p.start().await;
    let agent = lead(&c).await;
    let own = pick("cedar", "one", "low");
    let rule = pick("cedar", "two", "low");
    ok(&c, "agents.update", json!({"id":agent["id"],"ai":own})).await;
    let id = chat(&c, &agent).await;
    used(&c, &id, "Remember Moss Hall.").await;
    used(&c, &id, "And 19 August.").await;
    assert!(p.cedar.last().unwrap().session.is_some());

    ok(&c, SET, json!({"choice":rule})).await;
    used(&c, &id, "Where is it?").await;
    let moved = p.cedar.last().unwrap();
    assert_eq!(moved.model.as_deref(), Some("two"));
    assert!(moved.session.is_none(), "a session may keep the model it began with");
    assert!(moved.history.iter().any(|m| m.text.contains("Remember Moss Hall.")));
    used(&c, &id, "Thank you.").await;
    assert!(p.cedar.last().unwrap().session.is_some());

    ok(&c, SET, json!({"previous":rule,"choice":null})).await;
    used(&c, &id, "Once more?").await;
    let back = p.cedar.last().unwrap();
    assert_eq!(back.model.as_deref(), Some("one"));
    assert!(back.session.is_none());
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rule_that_cannot_be_read_stops_work_and_can_be_removed() {
    let p = Providers::new();
    let c = p.start().await;
    let agent = lead(&c).await;
    ok(&c, "agents.update", json!({"id":agent["id"],"ai":pick("cedar","one","low")})).await;
    c.write(|tx| {
        tx.execute(
            "UPDATE workspaces SET settings=json_set(settings,'$.required_ai',json('{\"model\":7}')) WHERE id=?",
            [c.workspace()?],
        )?;
        Ok(())
    })
    .unwrap();
    let id = chat(&c, &agent).await;
    let run = say(&c, &id, "Hello").await;
    until(&c, &run, &["waiting", "failed", "blocked"]).await;
    assert!(p.cedar.seen().is_empty() && p.willow.seen().is_empty());
    let broken = ok(&c, SEE, json!({})).await["choice"].clone();
    assert!(broken.is_object());
    ok(&c, SET, json!({"previous":broken,"choice":null})).await;
    assert_eq!(used(&c, &chat(&c, &agent).await, "Hello again").await, pick("cedar", "one", "low"));
    c.k.shutdown().await;
}
