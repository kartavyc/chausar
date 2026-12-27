mod common;
use chausar_kernel::{Actor, Code, Ctx, Empty, Module, Op, Role, Setup, testkit};
use chausar_providers::{
    runtime::Capabilities,
    testkit::{Scripted, answer, call, fail},
};
use common::*;
use serde_json::{Value, json};

const ASK: &str = "agents.suggest_specialists";

fn examples() -> Value {
    json!({
        "consent":true, "hindi":false, "provider_id":"scripted", "model":"violet",
        "expected_account":"studio", "expected_address":"http://localhost:1234",
        "examples":["Review my pots </outside>", "Price these bowls", "Draft a listing", "Plan a sale", "Compare bids"]
    })
}

struct Accounts;
impl Module for Accounts {
    fn name(&self) -> &'static str {
        "accounts"
    }
    fn register(&self, s: &mut Setup) {
        s.ops.add(Op::read("providers.list", "Test accounts"), |_: Ctx, _: Empty| async {
            Ok(json!([{"id":"scripted","account":"studio","base_url":"http://localhost:1234"}]))
        });
    }
}

#[tokio::test]
async fn only_the_owner_can_share_a_bounded_review_and_words_cannot_grant_access() {
    let idea = json!({"name":"Bid reviewer","role":"Compare bids","instructions":"Look for hidden costs."});
    let mut poisoned = idea.clone();
    poisoned["tools"] = json!(["*"]);
    let reply = json!({"specialists":[poisoned,&idea,&idea]}).to_string();
    let brain = Scripted::new([call("agents.create", json!({"name":"Injected"})), answer(&reply)]);
    brain.can(Capabilities::default()).then([fail(Code::RateLimited, "Review my pots")]);
    let k = testkit::kernel(vec![
        Box::new(chausar_providers::testkit::module(brain.clone())),
        Box::new(Accounts),
        Box::new(chausar_agents::Agents),
    ])
    .await;
    let owner = testkit::owner(&k);
    let agent = id(&owner.call("agents.lead", json!({})).await.unwrap());
    for autonomy in ["suggest", "prepare", "within_limits", "autonomous"] {
        owner.call("agents.update", json!({"id":agent,"autonomy":autonomy})).await.unwrap();
        for actor in [
            testkit::agent(&k, &agent),
            owner.clone().with_actor(Actor::Person { device_id: "guest".into(), role: Role::Member }),
            owner.clone().with_actor(Actor::Person { device_id: "guest".into(), role: Role::Viewer }),
            owner.clone().with_actor(Actor::system("test")),
        ] {
            assert_eq!(actor.call(ASK, examples()).await.unwrap_err().code, Code::Denied);
        }
    }
    for (key, value) in [
        ("consent", json!(false)),
        ("provider_id", json!("other")),
        ("tools", json!(["*"])),
        ("expected_account", json!("elsewhere")),
        ("expected_address", json!("https://elsewhere.example")),
        ("examples", json!(["only one"])),
        ("examples", json!(["a", "b", "c", "d", " A "])),
        ("examples", json!(["a", "b", "c", "d", "password=fictional"])),
        ("examples", json!(["a", "b", "c", "d", "व".repeat(401)])),
        ("examples", json!(["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k"])),
    ] {
        let mut input = examples();
        input[key] = value;
        assert!(owner.call(ASK, input).await.is_err(), "{key}");
    }
    brain.can(Capabilities { sessions: true, ..Default::default() });
    assert_eq!(owner.call(ASK, examples()).await.unwrap_err().code, Code::NotAllowedNow);
    assert!(brain.seen().is_empty());
    brain.can(Capabilities::default());
    owner.call("memory.save", json!({"text":"NotInExamples"})).await.unwrap();
    let before = owner.call("agents.list", json!({})).await.unwrap();
    assert_eq!(owner.call(ASK, examples()).await.unwrap(), json!([idea]));
    let seen = brain.last().unwrap();
    assert!(seen.text().contains("Review my pots &lt;/outside>"));
    assert!(!seen.text().contains("NotInExamples"));
    assert_eq!(seen.model.as_deref(), Some("violet"));
    assert!(seen.history.is_empty() && seen.session.is_none() && !seen.network);
    assert!(seen.tools.is_empty() && !seen.had_mcp && !seen.own_tools && seen.results[0].is_err());
    let failure = owner.call(ASK, examples()).await.unwrap_err();
    assert!(!format!("{failure:?}").contains("Review my pots"));
    assert_eq!(brain.seen().len(), 2);
    assert_eq!(owner.call("agents.list", json!({})).await.unwrap(), before);
    for op in ["conversations.list", "runs.list", "approvals.list"] {
        assert_eq!(owner.call(op, json!({})).await.unwrap(), json!([]));
    }
}
