use chausar_kernel::testkit::{first_workspace, kernel};
use chausar_kernel::{Code, Error};
use chausar_providers::runtime::*;
use chausar_providers::testkit::*;
use chausar_providers::{Choice, ProviderHub};
use serde_json::json;
use std::sync::Arc;
use tokio::sync::mpsc;

#[tokio::test]
async fn follows_the_script_through_the_hub() {
    let brain = Scripted::new([
        say("Looking now."),
        call("crm.count", json!({"of": "leads"})),
        call("crm.nope", json!({})),
        answer("Two leads."),
    ]);
    brain.then([fail(Code::RateLimited, "Busy.")]);
    let k = kernel(vec![Box::new(module(brain.clone()))]).await;
    let hub = k.ext::<ProviderHub>().unwrap();
    let r = hub.resolve(&k, &first_workspace(&k), &Choice::default()).unwrap();
    assert_eq!(r.provider_id, PROVIDER);

    let tools = Arc::new(
        Tools::default()
            .with("crm.count", "Count", json!({"type":"object"}), |i| Ok(json!({"of": i["of"], "n": 2}))),
    );
    let (tx, mut rx) = mpsc::channel(64);
    let (req, _steer) = request("How many leads?", std::path::Path::new("."), tools.clone());
    let end = r.runtime.turn(req, tx).await.unwrap();
    assert_eq!(end.text, "Two leads.");
    let mut kinds = vec![];
    let mut streamed = String::new();
    while let Some(e) = rx.recv().await {
        if let TurnEvent::TextDelta { text, .. } = &e {
            streamed += text;
        }
        kinds.push(serde_json::to_value(&e).unwrap()["type"].as_str().unwrap().to_string());
    }
    assert_eq!(streamed, "Looking now.Two leads.");
    assert_eq!(kinds.first().unwrap(), "started");
    assert_eq!(kinds.iter().filter(|k| *k == "tool_ended").count(), 2);
    let seen = brain.last().unwrap();
    assert_eq!(seen.results[0].as_ref().unwrap()["n"], 2);
    assert_eq!(seen.results[1].as_ref().unwrap_err().code, Code::NotFound);
    assert_eq!(seen.text(), "How many leads?");

    let (tx, _rx) = mpsc::channel(64);
    let (req, _steer) = request("Again", std::path::Path::new("."), tools);
    assert_eq!(r.runtime.turn(req, tx).await.unwrap_err().code, Code::RateLimited);
}

#[tokio::test]
async fn can_be_steered_and_stopped() {
    let brain = Scripted::new([Step::AwaitSteer, answer("Changed course.")]);
    brain.then([Step::Hang]);
    let (tx, _rx) = mpsc::channel(64);
    let (req, steer) = request("Go", std::path::Path::new("."), Tools::none());
    steer.send(vec![Input::Text { text: "Other way".into() }]).await.unwrap();
    brain.turn(req, tx.clone()).await.unwrap();
    assert!(matches!(&brain.last().unwrap().steered[0], Input::Text { text } if text == "Other way"));

    let (req, _steer) = request("Go", std::path::Path::new("."), Tools::none());
    let cancel = req.cancel.clone();
    let turn = tokio::spawn({
        let b = brain.clone();
        async move { b.turn(req, tx).await }
    });
    cancel.cancel();
    let e: Error = turn.await.unwrap().unwrap_err();
    assert_eq!(e.code, Code::Cancelled);
}
