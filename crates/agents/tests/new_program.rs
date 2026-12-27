//! A chat agent looking for an AI program installed a moment ago. Both providers are synthetic.
use chausar_agents::Agents;
use chausar_kernel::testkit::{self, eventually, kernel, owner};
use chausar_kernel::{Actor, Code, Role};
use chausar_providers::backend::{Backend, Found, Health};
use chausar_providers::manage::{ProviderKind, Providers};
use chausar_providers::testkit::{Account, Scripted, answer, call};
use serde_json::json;
use std::sync::Arc;

const REQUEST: &str = "Look again for New AI. I just installed it.";
const MODELS: &str = "List the available AI programs.";

#[tokio::test]
async fn a_chat_agent_can_recheck_the_program_the_owner_asks_for() {
    let brain = Scripted::replying(|seen| {
        if seen.text().contains(REQUEST) {
            vec![
                call("tools.search", json!({"query":"providers.recheck"})),
                call("providers.recheck", json!({"id":"new"})),
                answer("I found New AI."),
            ]
        } else if seen.text().contains(MODELS) {
            vec![call("providers.list", json!({})), answer("I listed the AI programs.")]
        } else {
            vec![answer("ready")]
        }
    });
    let chat = Account::new(brain.clone(), Health::new(Found::Proven));
    let new = Account::new(Scripted::new([]), Health::new(Found::NotInstalled));
    let providers = Providers::only(vec![
        ("chat", "Chat AI", ProviderKind::Program, chat as Arc<dyn Backend>),
        ("new", "New AI", ProviderKind::Program, new.clone() as Arc<dyn Backend>),
    ]);
    let k = kernel(vec![Box::new(providers), Box::new(Agents)]).await;
    eventually("the first look", || {
        k.db()
            .read(|c| {
                Ok(c.query_row("SELECT COUNT(*) FROM providers WHERE glanced_at IS NULL", [], |r| {
                    r.get::<_, i64>(0)
                })?)
            })
            .unwrap()
            == 0
    })
    .await;
    let c = owner(&k);
    c.call("providers.connect", json!({"id":"chat"})).await.unwrap();
    let lead = c.call("agents.lead", json!({})).await.unwrap();
    let id = lead["id"].as_str().unwrap();
    let asking = testkit::agent(&k, id);

    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        c.call("agents.update", json!({"id":id,"autonomy":level})).await.unwrap();
        assert_eq!(
            asking
                .call("providers.recheck", json!({"id":"new","command":"/some/program"}))
                .await
                .unwrap_err()
                .code,
            Code::InvalidInput
        );
        assert_eq!(asking.call("providers.recheck", json!({"id":"/some/program"})).await.unwrap(), json!([]));
        assert_eq!(
            asking.call("providers.detect", json!({"id":"new"})).await.unwrap_err().code,
            Code::Denied
        );
        assert_eq!(
            asking.call("providers.connect", json!({"id":"new"})).await.unwrap_err().code,
            Code::Denied
        );
    }
    let policy = c
        .call(
            "permissions.save",
            json!({"policy":{
                "title":"Keep discovery off", "rule":"deny", "scope":{"tools":["providers.recheck"]}
            }}),
        )
        .await
        .unwrap();
    new.becomes(Health::new(Found::Unproven));
    assert_eq!(asking.call("providers.recheck", json!({"id":"new"})).await.unwrap_err().code, Code::Denied);
    let listed = asking.call("providers.list", json!({})).await.unwrap();
    assert!(listed.as_array().unwrap().iter().any(|p| p["id"] == "new" && p["state"] == "not_installed"));
    assert_eq!(new.glances(), 1);
    c.call("permissions.remove", json!({"id":policy["id"]})).await.unwrap();

    let policy = c
        .call(
            "permissions.save",
            json!({"policy":{
                "title":"Ask before looking", "rule":"ask", "scope":{"tools":["providers.recheck"]}
            }}),
        )
        .await
        .unwrap();
    asking.call("providers.list", json!({})).await.unwrap();
    assert_eq!(new.glances(), 1);
    assert_eq!(c.call("approvals.list", json!({})).await.unwrap(), json!([]));
    c.call("permissions.remove", json!({"id":policy["id"]})).await.unwrap();

    c.call("agents.update", json!({"id":id,"tools":["providers.list"]})).await.unwrap();
    let conversation = c.call("conversations.create", json!({"agent_ids":[id]})).await.unwrap();
    c.call("messages.send", json!({"conversation_id":conversation["id"], "text":MODELS})).await.unwrap();
    eventually("the restricted list result", || brain.seen().iter().any(|seen| seen.results.len() == 1))
        .await;
    let seen = brain.seen().into_iter().find(|seen| seen.results.len() == 1).unwrap();
    let listed = seen.results[0].as_ref().unwrap().as_str().unwrap();
    assert!(listed.contains("not_installed"), "{listed}");
    assert_eq!(new.glances(), 1);
    c.call("agents.update", json!({"id":id,"tools":[]})).await.unwrap();

    let conversation = c.call("conversations.create", json!({"agent_ids":[id]})).await.unwrap();
    c.call("messages.send", json!({"conversation_id":conversation["id"], "text":REQUEST})).await.unwrap();
    eventually("the chat tool results", || brain.seen().iter().any(|seen| seen.results.len() == 2)).await;
    let seen = brain.seen().into_iter().find(|seen| seen.results.len() == 2).unwrap();
    let hits = seen.results[0].as_ref().unwrap().as_array().unwrap();
    assert!(hits.iter().any(|tool| tool["name"] == "providers.recheck"));
    let result = seen.results[1].as_ref().unwrap().as_str().unwrap();
    assert!(result.contains("present"), "{result}");
    let listed = asking.call("providers.list", json!({})).await.unwrap();
    let found = listed.as_array().unwrap().iter().find(|p| p["id"] == "new").unwrap();
    assert_eq!(found["state"], "off");
    assert_eq!(found["connected"], false);
    assert_eq!(new.glances(), 2);
    assert_eq!(new.checks(), 0);
    k.shutdown().await;
}

#[tokio::test]
async fn an_authorized_agent_edit_checks_only_the_named_programs() {
    let account = || Account::new(Scripted::new([]), Health::new(Found::NotInstalled));
    let (primary, backup, other) = (account(), account(), account());
    let providers = Providers::only(vec![
        ("primary", "Primary AI", ProviderKind::Program, primary.clone() as Arc<dyn Backend>),
        ("backup", "Backup AI", ProviderKind::Program, backup.clone() as Arc<dyn Backend>),
        ("other", "Other AI", ProviderKind::Program, other.clone() as Arc<dyn Backend>),
    ]);
    let k = kernel(vec![Box::new(providers), Box::new(Agents)]).await;
    eventually("the first look", || primary.glances() == 1 && backup.glances() == 1 && other.glances() == 1)
        .await;
    let c = owner(&k);
    let lead = c.call("agents.lead", json!({})).await.unwrap();
    for provider in [&primary, &backup, &other] {
        provider.becomes(Health::new(Found::Unproven));
    }
    let edit = json!({"id":lead["id"], "provider_id":"primary", "fallbacks":[{"provider_id":"backup"}]});
    let agent = testkit::agent(&k, lead["id"].as_str().unwrap());
    assert_eq!(agent.call("agents.update", edit.clone()).await.unwrap_err().code, Code::ApprovalRequired);
    assert_eq!((primary.glances(), backup.glances(), other.glances()), (1, 1, 1));

    c.call("agents.update", edit).await.unwrap();
    let listed = c.without_optional_fetches().call("providers.list", json!({})).await.unwrap();
    let state =
        |id: &str| listed.as_array().unwrap().iter().find(|p| p["id"] == id).unwrap()["state"].clone();
    assert_eq!(
        (state("primary"), state("backup"), state("other")),
        (json!("off"), json!("off"), json!("not_installed"))
    );
    assert_eq!((primary.glances(), backup.glances(), other.glances()), (2, 2, 1));
    assert_eq!((primary.checks(), backup.checks(), other.checks()), (0, 0, 0));
    k.shutdown().await;
}

#[tokio::test]
async fn model_requests_find_installed_programs_without_using_them() {
    let brain = Scripted::new([]);
    let chat_ai = Account::new(brain.clone(), Health::new(Found::NotInstalled));
    let agent_ai = Account::new(brain.clone(), Health::new(Found::NotInstalled));
    let providers = Providers::only(vec![
        ("chat-ai", "Chat AI", ProviderKind::Program, chat_ai.clone() as Arc<dyn Backend>),
        ("agent-ai", "Agent AI", ProviderKind::Program, agent_ai.clone() as Arc<dyn Backend>),
    ]);
    let k = kernel(vec![Box::new(providers), Box::new(Agents)]).await;
    eventually("the first look", || chat_ai.glances() == 1 && agent_ai.glances() == 1).await;
    let c = owner(&k);
    let lead = c.call("agents.lead", json!({})).await.unwrap();
    let chat = c.call("conversations.create", json!({"agent_ids":[lead["id"]]})).await.unwrap();
    let get_chat = json!({"id":chat["id"]});
    let defaults = c.call("providers.choices", json!({})).await.unwrap();
    chat_ai.becomes(Health::new(Found::Unproven));
    agent_ai.becomes(Health::new(Found::Unproven));

    let choice = json!({"id":chat["id"],"choice":{"provider_id":"chat-ai"}});
    let member = c.clone().with_actor(Actor::Person { device_id: "member".into(), role: Role::Member });
    assert_eq!(member.call("conversations.choose_ai", choice.clone()).await.unwrap_err().code, Code::Denied);
    let mut stale = choice.clone();
    stale["previous"] = json!({"provider_id":"other"});
    assert_eq!(c.call("conversations.choose_ai", stale).await.unwrap_err().code, Code::Conflict);
    assert_eq!((chat_ai.glances(), agent_ai.glances()), (1, 1));

    assert_eq!(c.call("conversations.choose_ai", choice).await.unwrap_err().code, Code::Missing);
    assert_eq!((chat_ai.glances(), agent_ai.glances()), (2, 1));
    let edit = json!({"id":lead["id"],"ai":{"provider_id":"agent-ai"}});
    assert_eq!(c.call("agents.update", edit).await.unwrap_err().code, Code::Missing);
    assert_eq!((chat_ai.glances(), agent_ai.glances()), (2, 2));

    let listed = c.clone().without_optional_fetches().call("providers.list", json!({})).await.unwrap();
    for p in listed.as_array().unwrap() {
        assert_eq!(p["state"], "off");
        assert_eq!(p["connected"], false);
        assert!(p["answered_at"].is_null());
    }
    assert!(c.call("conversations.get", get_chat).await.unwrap()["choice"].is_null());
    assert_eq!(
        c.call("agents.get", json!({"id":lead["id"]})).await.unwrap()["provider_id"],
        lead["provider_id"]
    );
    assert_eq!(c.call("providers.choices", json!({})).await.unwrap(), defaults);
    assert_eq!((chat_ai.checks(), agent_ai.checks()), (0, 0));
    assert!(brain.seen().is_empty());
    k.shutdown().await;
}
