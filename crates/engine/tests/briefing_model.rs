//! The real ask operation is present even on an engine with no connected AI.
use chausar_agents::Agents;
use chausar_business::Business;
use chausar_kernel::{Ctx, testkit};
use chausar_providers::backend::{Found, Health};
use chausar_providers::manage::{ProviderKind, Providers};
use chausar_providers::runtime::Runtime;
use chausar_providers::testkit::{Account, MODEL, Scripted, answer};
use serde_json::{Value, json};

async fn call(c: &Ctx, name: &str, input: Value) -> Value {
    c.call(name, input).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

async fn invoice(c: &Ctx) -> Value {
    let customer =
        call(c, "objects.create", json!({"type":"customer","fields":{"name":"Neem Bakery"}})).await;
    let invoice = call(
        c,
        "money.invoice_create",
        json!({
            "customer":customer["id"], "lines":[{"description":"Boxes","unit_minor":295_000}]
        }),
    )
    .await;
    call(c, "money.invoice_issue", json!({"id":invoice["id"],"issue_date":"2025-12-29"})).await;
    invoice["id"].clone()
}

#[tokio::test]
async fn reading_without_a_model_never_starts_a_run() {
    let k =
        testkit::kernel(vec![Box::new(Providers::only(vec![])), Box::new(Agents), Box::new(Business)]).await;
    let c = testkit::owner(&k);
    let id = invoice(&c).await;
    let receipts = call(&c, "receipts.list", json!({})).await;
    let payment = call(&c, "money.payment_record", json!({"invoice":id,"amount_minor":100_000})).await;
    for _ in 0..2 {
        for op in ["briefings.home", "briefings.today", "briefings.end_of_day"] {
            let b = call(&c, op, json!({})).await;
            assert_eq!(b["received"]["INR"]["minor"], 100_000);
            assert_eq!(b["received"]["INR"]["ids"], json!([payment["id"]]));
            assert_eq!(b["outstanding"]["INR"]["minor"], 195_000);
            assert!(b["lines"].as_array().unwrap().contains(&json!("₹1,000 received today.")));
            if op != "briefings.end_of_day" {
                assert_eq!(b["due"]["INR"]["minor"], 195_000);
                assert_eq!(b["due"]["INR"]["ids"], json!([id]));
            }
            assert!(b["summary"].is_null());
        }
    }
    assert_eq!(call(&c, "runs.list", json!({})).await, json!([]));
    assert_eq!(call(&c, "receipts.list", json!({})).await, receipts);
    k.shutdown().await;
}

#[tokio::test]
async fn only_the_selected_account_can_shorten_changed_facts() {
    use chausar_kernel::{Actor, Autonomy, Reach};

    let usual = Scripted::replying(|_| vec![answer("₹1,000 received.")]);
    let chosen = Scripted::replying(|_| vec![answer("₹2,950 due today.")]);
    let mut health = Health::new(Found::Proven);
    health.models = chosen.models().await.unwrap();
    let account = Account::new(chosen.clone(), health.clone());
    let providers = Providers::only(vec![
        ("usual", "Usual", ProviderKind::Program, Account::new(usual.clone(), health.clone())),
        ("chosen", "Chosen", ProviderKind::Program, account.clone()),
    ]);
    let k = testkit::kernel(vec![Box::new(providers), Box::new(Agents), Box::new(Business)]).await;
    let c = testkit::owner(&k);
    for id in ["usual", "chosen"] {
        assert_eq!(call(&c, "providers.connect", json!({"id":id})).await["state"], "ready");
    }
    call(&c, "providers.set_default", json!({"id":"usual","model":MODEL})).await;
    let lead = call(&c, "agents.lead", json!({})).await;
    call(
        &c,
        "agents.update",
        json!({"id":lead["id"],"ai":{"provider_id":"chosen","model":MODEL},"budget":{"turns":2}}),
    )
    .await;
    let id = invoice(&c).await;
    let receipts = call(&c, "receipts.list", json!({})).await;
    let before = (usual.seen().len(), chosen.seen().len());
    let read_only = c.clone().with_actor(Actor::Workflow {
        workflow_id: "daily".into(),
        run_id: "view".into(),
        step: None,
        reach: Some(Reach {
            autonomy: Autonomy::Suggest,
            agents: vec![],
            tools: Some(vec!["briefings.today".into()]),
            author: None,
        }),
    });
    assert!(call(&read_only, "briefings.today", json!({})).await["summary"].is_null());
    assert!(call(&c, "briefings.home", json!({})).await["summary"].is_null());
    assert_eq!(call(&c, "runs.list", json!({})).await, json!([]));
    for _ in 0..2 {
        assert_eq!(call(&c, "briefings.today", json!({})).await["summary"], "₹2,950 due today.");
    }
    let turn = chosen.last().unwrap();
    assert!(turn.tools.is_empty() && !turn.own_tools);
    assert!(turn.text().contains("<outside source=\"context\">"));
    let run = call(&c, "runs.get", json!({"id":turn.run_id})).await;
    assert_eq!(run["budget"]["turns"], 2);
    assert_eq!(run["state"], "done");

    // A cached note remains valid for identical facts. A change needs a fresh, usable account.
    call(&c, "providers.disconnect", json!({"id":"chosen"})).await;
    assert_eq!(call(&c, "briefings.today", json!({})).await["summary"], "₹2,950 due today.");
    call(&c, "money.payment_record", json!({"invoice":id,"amount_minor":100_000})).await;
    for op in ["briefings.today", "briefings.end_of_day"] {
        assert!(call(&c, op, json!({})).await["summary"].is_null());
    }
    assert_eq!((usual.seen().len(), chosen.seen().len()), (before.0, before.1 + 1));
    health.models[0].id = "replacement".into();
    account.becomes(health);
    assert_eq!(call(&c, "providers.connect", json!({"id":"chosen"})).await["state"], "ready");
    assert!(call(&c, "briefings.today", json!({})).await["summary"].is_null());
    assert_eq!(call(&c, "runs.list", json!({})).await.as_array().unwrap().len(), 1);
    // The same default can take over only after the owner names it as a backup.
    call(&c, "providers.disconnect", json!({"id":"chosen"})).await;
    call(&c, "providers.set_fallback", json!({"providers":[{"id":"usual","model":MODEL}]})).await;
    call(&c, "agents.update", json!({"id":lead["id"],"wait_for_ai":true})).await;
    assert!(call(&c, "briefings.today", json!({})).await["summary"].is_null());
    assert_eq!(call(&c, "runs.list", json!({})).await.as_array().unwrap().len(), 1);
    call(&c, "agents.update", json!({"id":lead["id"],"wait_for_ai":false})).await;
    assert_eq!(call(&c, "briefings.today", json!({})).await["summary"], "₹1,000 received.");
    assert_eq!(usual.seen().len(), before.0 + 1);
    assert_eq!(call(&c, "receipts.list", json!({})).await, receipts);
    k.shutdown().await;
}

#[tokio::test]
async fn a_required_account_needs_access_even_when_the_default_is_ready() {
    let usual = Scripted::replying(|_| vec![answer("₹1,000 received.")]);
    let required = Scripted::replying(|_| vec![answer("Received ₹1,000.")]);
    let mut health = Health::new(Found::Proven);
    health.models = usual.models().await.unwrap();
    let providers = Providers::only(vec![
        ("usual", "Usual", ProviderKind::Program, Account::new(usual.clone(), health.clone())),
        (
            "studio",
            "Studio",
            ProviderKind::Program,
            Account::beyond(required.clone(), health, Some("Test program"), None),
        ),
    ]);
    let k = testkit::kernel(vec![Box::new(providers), Box::new(Agents), Box::new(Business)]).await;
    let ws =
        call(&testkit::owner(&k), "workspaces.create", json!({"kind":"business","name":"Neem Bakery"})).await;
    let c = k.ctx(chausar_kernel::Actor::Owner, ws["id"].as_str());
    for id in ["usual", "studio"] {
        call(&c, "providers.connect", json!({"id":id})).await;
    }
    call(&c, "providers.set_default", json!({"id":"usual","model":MODEL})).await;
    call(&c, "providers.set_fallback", json!({"providers":[{"id":"usual","model":MODEL}]})).await;
    let access = |allowed: bool| call(&c, "providers.allow_work", json!({"id":"studio","allowed":allowed}));
    access(true).await;
    call(&c, "agents.require_ai", json!({"previous":null,"choice":{"provider_id":"studio","model":MODEL}}))
        .await;
    access(false).await;
    let id = invoice(&c).await;
    call(&c, "money.payment_record", json!({"invoice":id,"amount_minor":100_000})).await;
    let before = (usual.seen().len(), required.seen().len());
    assert!(call(&c, "briefings.end_of_day", json!({})).await["summary"].is_null());
    assert_eq!(call(&c, "runs.list", json!({})).await, json!([]));
    access(true).await;
    assert_eq!(call(&c, "briefings.end_of_day", json!({})).await["summary"], "Received ₹1,000.");
    assert_eq!((usual.seen().len(), required.seen().len()), (before.0, before.1 + 1));
    k.shutdown().await;
}

#[tokio::test]
async fn an_implicit_default_must_be_healthy_and_have_capacity() {
    let brain = Scripted::replying(|_| vec![answer("₹2,950 due today.")]);
    let mut health = Health::new(Found::Proven);
    health.models = brain.models().await.unwrap();
    let account = Account::new(brain.clone(), health.clone());
    let providers = Providers::only(vec![("studio", "Studio", ProviderKind::Program, account.clone())]);
    let k = testkit::kernel(vec![Box::new(providers), Box::new(Agents), Box::new(Business)]).await;
    let c = testkit::owner(&k);
    let studio = json!({"id":"studio"});
    assert_eq!(call(&c, "providers.connect", studio.clone()).await["state"], "ready");
    invoice(&c).await;
    let before = brain.seen().len();

    let mut full = health.clone();
    full.limits.push(chausar_providers::backend::Limit {
        name: "Daily".into(),
        used_percent: 100.0,
        window_minutes: Some(1440),
        resets_at: Some(k.now() + chausar_kernel::HOUR),
        credits_available: None,
    });
    for status in [full, Health::new(Found::Broken)] {
        account.becomes(status);
        call(&c, "providers.detect", studio.clone()).await;
        let checks = account.checks();
        assert!(call(&c, "briefings.today", json!({})).await["summary"].is_null());
        assert_eq!(account.checks(), checks, "a briefing never probes the account");
        assert_eq!(brain.seen().len(), before);
        assert_eq!(call(&c, "runs.list", json!({})).await, json!([]));
    }
    account.becomes(health);
    assert_eq!(call(&c, "providers.detect", studio).await[0]["state"], "ready");
    assert_eq!(call(&c, "briefings.today", json!({})).await["summary"], "₹2,950 due today.");
    assert_eq!(brain.seen().len(), before + 1);
    k.shutdown().await;
}
