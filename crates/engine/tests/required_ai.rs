//! One AI for every agent, with managed accounts and a real routine.
use chausar_kernel::{Actor, Ctx, HOUR, testkit};
use chausar_providers::backend::{Found, Health};
use chausar_providers::manage::{ProviderKind, Providers};
use chausar_providers::runtime::{Effort, ModelInfo};
use chausar_providers::testkit::{Account, Scripted, answer};
use serde_json::{Value, json};

fn health(model: &str) -> Health {
    let mut h = Health::new(Found::Proven);
    h.models.push(ModelInfo {
        id: model.into(),
        name: model.into(),
        description: None,
        hosted: None,
        context_window: None,
        max_output: None,
        efforts: vec![Effort::Low, Effort::High],
        is_default: true,
        capabilities: Default::default(),
    });
    h
}
async fn call(c: &Ctx, name: &str, input: Value) -> Value {
    c.call(name, input).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

#[tokio::test]
async fn it_must_be_a_listed_model_this_workspace_may_use_and_a_routine_follows_it() {
    let usual = Scripted::replying(|_| vec![answer("Usual reply")]);
    let other = Scripted::replying(|_| vec![answer("Studio reply")]);
    let account = Account::beyond(other.clone(), health("notes"), Some("A test program"), None);
    let mut modules = chausar_engine::modules();
    let p = modules.iter_mut().find(|m| m.name() == "providers").unwrap();
    *p = Box::new(Providers::only(vec![
        ("usual", "Everyday", ProviderKind::Program, Account::new(usual.clone(), health("daily"))),
        ("studio", "Studio", ProviderKind::Program, account),
    ]));
    let k = testkit::kernel(modules).await;
    let ws = call(&testkit::owner(&k), "workspaces.create", json!({"name":"Garden","kind":"business"})).await;
    let c = k.ctx(Actor::Owner, ws["id"].as_str());
    for id in ["usual", "studio"] {
        assert_eq!(call(&c, "providers.connect", json!({"id":id})).await["state"], "ready");
    }
    call(&c, "providers.set_default", json!({"id":"usual","model":"daily"})).await;

    let rule = json!({"provider_id":"studio","model":"notes","effort":"low"});
    let set = |choice: Value| c.call("agents.require_ai", json!({"previous":null,"choice":choice}));
    // This account is not allowed for business work yet.
    assert!(set(rule.clone()).await.is_err());
    call(&c, "providers.allow_work", json!({"id":"studio","allowed":true})).await;
    assert!(set(json!({"provider_id":"studio","model":"unlisted"})).await.is_err());
    assert!(set(json!({"provider_id":"studio","model":"notes","effort":"max"})).await.is_err());

    let agent = call(
        &c,
        "agents.create",
        json!({"name":"Mira","provider_id":"usual","model":"daily","effort":"high",
            "autonomy":"suggest","tools":["objects.query"],"skills":["@none"]}),
    )
    .await;
    let own = json!({"provider_id":"usual","model":"daily","effort":"high"});
    let routine = json!({"title":"Daily review","schedule":{"cron":"0 11 * * *","timezone":"Asia/Kolkata"},
        "quiet":true,"catch_up":"skip",
        "do":{"agent_id":agent["id"],"prompt":"Review open work","choice":own}});
    let routine = call(&c, "routines.save", routine).await;
    call(&c, "agents.require_ai", json!({"previous":null,"choice":rule})).await;
    let before = (usual.seen().len(), other.seen().len());
    k.clock().advance(HOUR);
    testkit::eventually("the routine to reach the shared AI", || other.seen().len() > before.1).await;
    let seen = other.last().unwrap();
    assert_eq!((seen.model.as_deref(), seen.effort), (Some("notes"), Some(Effort::Low)));
    assert_eq!(usual.seen().len(), before.0, "the routine's own account was not used");
    let kept = call(&c, "routines.get", json!({"id":routine["id"]})).await;
    assert_eq!(kept["do"]["choice"], own);
    k.shutdown().await;
}
