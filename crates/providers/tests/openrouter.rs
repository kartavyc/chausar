//! Native OpenRouter requests against a loopback fixture.

mod support;

use chausar_kernel::{Code, Secret};
use chausar_providers::testkit::{Tools, request};
use chausar_providers::{
    ProviderHub,
    backend::Backend,
    models::{Api, Kind},
    runtime::{Effort, Runtime},
};
use serde_json::{Value, json};
use std::sync::Arc;
use support::{api::*, collect};

const KIND: Kind = Kind::OpenRouter;
const MODEL: &str = "acme/large";
const FAST: &str = "acme/large#openrouter-fast";
const ULTRA: &str = "acme/large#openrouter-ultrafast";

async fn server(answers: Vec<Say>) -> Server {
    Server::start(answers)
        .await
        .page("/key", 200, json!({"data":{"limit_remaining": 3}}))
        .page(
            "/models",
            200,
            json!({"data":[
                {"id":MODEL,"supported_parameters":["tools","reasoning"]},
                {"id":"acme/fast-only"},
                {"id":"acme/just-ultra"},
                {"id":"acme/ordinary"}
            ]}),
        )
        .page(
            "/endpoints/zdr",
            200,
            json!({"data":[
                {"model_id":MODEL,"service_tier":"priority"},
                {"model_id":MODEL,"service_tier":"ultrafast"},
                {"model_id":"acme/fast-only","service_tier":"priority"},
                {"model_id":"acme/just-ultra","service_tier":"ultrafast"},
                {"model_id":"other/unlisted","service_tier":"priority"},
                {"model_id":"acme/ordinary","service_tier":"default"},
                {"model_id":"acme/ordinary","service_tier":{}},
                {"service_tier":"priority"}
            ]}),
        )
}

#[tokio::test]
async fn explicit_tiers_use_the_native_model_id_and_provider_reported_cost() {
    let reply = || Say::Stream(speak(KIND, &says("Ready")));
    let tool_step = Say::Stream(speak(KIND, &calls("", &[("c1", "look", "{}")])));
    let s = server(vec![reply(), tool_step, reply(), reply()]).await;
    let api = s.api(KIND).as_official();
    let h = api.check().await;
    assert_eq!(h.models.iter().find(|m| m.is_default).unwrap().id, MODEL);
    let ids = h.models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>();
    assert_eq!(
        ids,
        [
            MODEL,
            "acme/fast-only",
            "acme/just-ultra",
            "acme/ordinary",
            FAST,
            ULTRA,
            "acme/fast-only#openrouter-fast"
        ]
    );
    let dir = tempfile::tempdir().unwrap();
    for (model, reported_cost) in [(None, 100), (Some(FAST), 600), (Some(ULTRA), 100)] {
        let tools = Tools::default().with("look", "Look.", json!({"type":"object"}), |_| Ok(json!("a note")));
        let (mut req, _steer) = request("Hi", dir.path(), Arc::new(tools));
        req.model = model.map(str::to_owned);
        req.effort = Some(Effort::Medium);
        let end = api.turn(req, collect().0).await.unwrap();
        assert_eq!(end.model.as_deref(), Some(MODEL));
        assert_eq!(end.usage.cost_micros, Some(reported_cost));
    }
    let posts = s.bodies();
    for (body, tier) in posts.iter().zip([None, Some("fast"), Some("fast"), Some("ultrafast")]) {
        assert_eq!(body["model"], MODEL);
        assert_eq!(body["reasoning"]["effort"], "medium");
        assert_eq!(body.get("service_tier"), tier.map(Value::from).as_ref());
    }
    assert_eq!(s.count(), 4);
    assert_eq!(posts[2]["messages"].as_array().unwrap().last().unwrap()["role"], "tool");
    let reads = s.asked.lock().unwrap();
    let public = reads.iter().filter(|r| r.path == "/endpoints/zdr").collect::<Vec<_>>();
    assert_eq!(public.len(), 1);
    assert!(public[0].body.is_null());
    assert!(!public[0].headers.contains_key("authorization"));
    assert!(reads.iter().filter(|r| r.path == "/key").all(|r| r.headers.contains_key("authorization")));
}

#[tokio::test]
async fn unconfirmed_or_ineligible_tiers_fail_before_sending_a_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let s = server(vec![]).await;
    let unauthenticated =
        Api::new("openrouter", "OpenRouter", KIND, &s.url, Arc::new(|| Ok(None))).unwrap().as_official();
    assert!(unauthenticated.check().await.models.is_empty());
    let moved = s.api(KIND);
    assert!(moved.models().await.unwrap().iter().all(|m| !m.id.contains('#')));
    assert!(s.asked.lock().unwrap().iter().all(|r| r.path != "/endpoints/zdr"));

    let native = s.api(KIND).as_official();
    let unavailable = server(vec![Say::Stream(speak(KIND, &says("Ready")))]).await.page(
        "/endpoints/zdr",
        503,
        json!({"error":"try later"}),
    );
    let missing = unavailable.api(KIND).as_official();
    assert!(missing.check().await.models.iter().all(|m| !m.id.contains('#')));
    for (api, selected) in [
        (&moved, FAST),
        (&native, "acme/fast-only#openrouter-ultrafast"),
        (&native, "acme/large#openrouter-faster"),
        (&native, "other/unlisted#openrouter-fast"),
        (&missing, FAST),
    ] {
        let (mut req, _steer) = request("Private prompt", dir.path(), Tools::none());
        req.model = Some(selected.into());
        let error = api.turn(req, collect().0).await.unwrap_err();
        assert_eq!(error.code, Code::InvalidInput);
        assert!(!ProviderHub::worth_falling_back(&error));
    }
    assert_eq!(s.count() + unavailable.count(), 0);
    let (req, _steer) = request("Hi", dir.path(), Tools::none());
    assert_eq!(missing.turn(req, collect().0).await.unwrap().text, "Ready");
    assert!(unavailable.bodies()[0].get("service_tier").is_none());
}

#[tokio::test]
async fn rejecting_a_requested_tier_does_not_retry_at_standard_speed() {
    let dir = tempfile::tempdir().unwrap();
    let s = server(vec![Say::Fail(
        400,
        vec![],
        json!({"error":{"code":400,"message":"The selected service_tier is unavailable for this model"}}),
    )])
    .await;
    let (mut req, _steer) = request("Hi", dir.path(), Tools::none());
    req.model = Some(ULTRA.into());
    let error = s.api(KIND).as_official().turn(req, collect().0).await.unwrap_err();
    assert_eq!(error.code, Code::InvalidInput);
    assert_eq!(s.count(), 1);
    assert_eq!(s.bodies()[0]["service_tier"], "ultrafast");
}

#[tokio::test]
async fn openrouter_spend_errors_give_the_right_recovery_and_stop() {
    let dir = tempfile::tempdir().unwrap();
    let key_error = json!({"error":{"code":402,"message":format!("Can only afford more tokens with {KEY}"),"metadata":{"limit_source":"openrouter_key_limit"}}});
    let cases = [
        (Say::Fail(402, vec![], key_error), "openrouter_key_limit", "Check the key limit"),
        (
            Say::Fail(403, vec![], json!({"error":{"message":"API key credit limit reached"}})),
            "openrouter_key_limit",
            "Check the key limit",
        ),
        (
            Say::Stream(sse(&[
                json!({"error":{"code":402,"message":"OpenRouter in-flight spending budget"}}),
            ])),
            "openrouter_in_flight_budget",
            "Wait for the other requests",
        ),
        (
            Say::Stream(sse(&[json!({"error":{"code":402,"message":"Request failed"}})])),
            "openrouter_credit_limit",
            "Check the saved key",
        ),
    ];
    for (answer, reason, recovery) in cases {
        let s = server(vec![answer]).await;
        let native =
            Api::new("named-account", "Studio", KIND, &s.url, Arc::new(|| Ok(Some(Secret::new(KEY)))))
                .unwrap()
                .as_official();
        let (mut req, _steer) = request("Hi", dir.path(), Tools::none());
        req.model = Some(FAST.into());
        let error = native.turn(req, collect().0).await.unwrap_err();
        assert_eq!(error.code, Code::BudgetExceeded);
        assert_eq!(error.data.as_ref().unwrap(), &json!({"provider":"named-account","reason":reason}));
        assert!(error.recovery.as_deref().unwrap().starts_with(recovery));
        assert!(!format!("{error:?}").contains(KEY));
        assert!(!ProviderHub::worth_falling_back(&error));
        assert_eq!(s.count(), 1);
        assert_eq!(s.bodies()[0]["service_tier"], "fast");
    }
}
