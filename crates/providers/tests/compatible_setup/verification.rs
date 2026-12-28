use super::*;
use std::time::Instant;

#[tokio::test]
async fn selected_model_check_preserves_catalogue_errors_without_sending_a_prompt() {
    let server = Server::start(vec![]).await;
    let k = testkit::kernel(vec![Box::new(Providers::known(&[]))]).await;
    for (path, status, complaint, code) in [
        ("auth", 401, "Invalid API key", Code::AuthRequired),
        ("billing", 402, "Insufficient credits", Code::BudgetExceeded),
        ("billing-envelope", 200, "Insufficient credits", Code::BudgetExceeded),
        ("busy", 429, "Rate limit reached", Code::RateLimited),
        ("down", 503, "Unavailable", Code::Unavailable),
    ] {
        let server = server.clone().page(
            &format!("/{path}/models"),
            status,
            json!({"error":{"message":format!("{complaint}: {ECHO}: {A_KEY}")}}),
        );
        let error = op(
            &k,
            "providers.add",
            json!({"name":"Fixture", "base_url":format!("{}/{path}", server.url), "key":A_KEY, "test_model":"selected"}),
        )
        .await
        .unwrap_err();
        assert_eq!(error.code, code);
        assert!(error.detail.as_deref().unwrap().contains("custom server response omitted"));
        let rendered = format!("{error:?}");
        assert!(!rendered.contains(A_KEY) && !rendered.contains(ECHO));
    }
    assert_eq!(server.count(), 0);
    assert_eq!(op(&k, "providers.list", json!({})).await.unwrap(), json!([]));
    assert_no_echo_in_diagnostics(&k);
    k.shutdown().await;
}

#[tokio::test]
async fn selected_model_must_answer_and_failed_setup_preserves_the_usual_model() {
    let server = Server::start(vec![
        ready("older-model"),
        Say::Fail(403, vec![], json!({"error":{"message":format!("Invalid API key: {A_KEY}: {ECHO}")}})),
        Say::Stream(sse(&[json!({"error":{"code":402,"message":format!("{ECHO}: {A_KEY}")}})])),
        Say::Fail(400, vec![], json!({"error":{"message":format!("Unsupported model: {ECHO}: {A_KEY}")}})),
        Say::Stream("data: [DONE]\n\n".into()),
        Say::Stream(speak(Kind::Compatible, &says(" \t")).replace("acme/large", "selected")),
        ready("selected"),
    ])
    .await
    .page("/v1/models", 200, json!({"data":[{"id":"older-model"},{"id":"selected"}]}));
    let k = testkit::kernel(vec![Box::new(Providers::known(&[]))]).await;
    let add = |name, key, model| json!({"name":name,"key":key,"base_url":format!("{}/v1", server.url),"test_model":model,"use_as_first_default":true});
    let usual = op(&k, "providers.add", add("Usual", B_KEY, "older-model")).await.unwrap();
    let before = op(&k, "providers.choices", json!({})).await.unwrap();
    for (index, code) in
        [Code::AuthRequired, Code::BudgetExceeded, Code::NotFound, Code::Unavailable, Code::Unavailable]
            .into_iter()
            .enumerate()
    {
        let error = op(&k, "providers.add", add("Candidate", A_KEY, "selected")).await.unwrap_err();
        assert_eq!(error.code, code);
        if code == Code::Unavailable {
            assert_eq!(error.message, "It answered, but with nothing in it.");
            assert_eq!(error.data.unwrap()["reason"], "empty_answer");
        } else {
            let rendered = format!("{error:?}");
            assert!(!rendered.contains(A_KEY) && !rendered.contains(ECHO));
        }
        assert_eq!(server.count(), index + 2);
        assert_eq!(op(&k, "providers.choices", json!({})).await.unwrap(), before);
        let providers = op(&k, "providers.list", json!({})).await.unwrap();
        assert_eq!(providers.as_array().unwrap().len(), 1);
        assert_eq!(providers[0]["id"], usual["id"]);
        assert_eq!(providers[0]["state"], "ready");
    }
    let connected = op(&k, "providers.add", add("Candidate", A_KEY, "selected")).await.unwrap();
    assert_eq!(connected["state"], "ready");
    assert_eq!(op(&k, "providers.choices", json!({})).await.unwrap(), before);
    assert_eq!(server.count(), 7);
    assert!(server.bodies().iter().skip(1).all(|body| body["model"] == "selected"));
    assert_no_echo_in_diagnostics(&k);
    k.shutdown().await;
}

#[tokio::test]
async fn selected_model_check_times_out_after_headers_and_keeps_the_receipt_uncertain() {
    let accepted = sse(&[json!({"model":"selected","choices":[{"delta":{"role":"assistant"}}]})]);
    let server = Server::start(vec![Say::Hang(accepted)]).await.page(
        "/v1/models",
        200,
        json!({"data":[{"id":"selected"}]}),
    );
    let k = testkit::kernel(vec![Box::new(Providers::known(&[]))]).await;
    let start = Instant::now();
    let error = tokio::time::timeout(
        Duration::from_secs(25),
        op(
            &k,
            "providers.add",
            json!({"name":"Fixture","base_url":format!("{}/v1",server.url),"key":A_KEY,"test_model":"selected"}),
        ),
    )
    .await
    .expect("the model check should have timed out and cleaned up")
    .unwrap_err();
    assert!(start.elapsed() >= Duration::from_secs(14));
    assert_eq!(error.code, Code::Uncertain);
    assert_eq!(error.message, "It did not answer in time.");
    let data = error.data.unwrap();
    assert_eq!(data["reason"], "timeout");
    let receipt =
        k.db().read(|db| chausar_kernel::external::get(db, data["receipt_id"].as_str().unwrap())).unwrap();
    assert_eq!(receipt.state, chausar_kernel::external::ReceiptState::Uncertain);
    assert_eq!(receipt.attempts, 1);
    assert_eq!(server.count(), 1);
    assert_eq!(op(&k, "providers.list", json!({})).await.unwrap(), json!([]));
    assert_no_echo_in_diagnostics(&k);
    k.shutdown().await;
}

#[tokio::test]
async fn an_empty_answer_to_a_manual_replacement_preserves_the_good_route_and_key() {
    let server = Server::start(vec![
        ready("older-model"),
        Say::Stream(speak(Kind::Compatible, &says(""))),
        ready("older-model"),
    ])
    .await;
    let k = testkit::kernel(vec![Box::new(Providers::known(&[]))]).await;
    let saved = op(
        &k,
        "providers.add",
        json!({"name":"Manual","base_url":format!("{}/v1",server.url),"key":B_KEY,"manual_model":"older-model"}),
    )
    .await
    .unwrap();
    let id = saved["id"].as_str().unwrap();
    let choices = op(&k, "providers.set_default", json!({"id":id,"model":"older-model"})).await.unwrap();
    let error = op(&k, "providers.connect", json!({"id":id,"key":A_KEY,"manual_model":"candidate"}))
        .await
        .unwrap_err();
    assert_eq!(error.code, Code::Unavailable);
    assert_eq!(error.data.unwrap()["reason"], "empty_answer");
    let provider = one(&k, id).await;
    assert_eq!(provider["state"], "ready");
    assert_eq!(provider["manual_model"], "older-model");
    assert_eq!(op(&k, "providers.choices", json!({})).await.unwrap(), choices);
    assert_eq!(op(&k, "providers.test", json!({"id":id})).await.unwrap()["ok"], true);
    let seen = server.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 3);
    assert_eq!(seen[1].body["model"], "candidate");
    assert_eq!(seen[1].headers["authorization"], format!("Bearer {A_KEY}"));
    assert_eq!(seen[2].body["model"], "older-model");
    assert_eq!(seen[2].headers["authorization"], format!("Bearer {B_KEY}"));
    assert!(server.asked.lock().unwrap().is_empty());
    assert_no_echo_in_diagnostics(&k);
    k.shutdown().await;
}
