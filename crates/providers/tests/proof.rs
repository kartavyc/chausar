//! An accepted key is not proof. What `providers.connect` and `providers.test` say about a service
//! that takes the key and then does not answer, on a local server in OpenAI's wire format.

mod support;

use chausar_kernel::Kernel;
use chausar_kernel::testkit::{START, kernel};
use chausar_providers::manage::Providers;
use chausar_providers::models::Kind;
use serde_json::{Value, json};
use support::api::{KEY, Say, Server, says, speak};
use support::desk::{one, op, settled};

/// An OpenAI whose key is accepted and whose models are listed, and that answers like this.
async fn openai(answers: Vec<Say>) -> (Kernel, Server) {
    let s = Server::start(answers).await;
    let models =
        ["gpt-6.2-sol", "gpt-6.2-luna"].map(|id| json!({ "id": id, "object": "model", "created": 3 }));
    s.clone().page("/models", 200, json!({ "data": models }));
    let k = kernel(vec![Box::new(Providers::known(&["openai"]))]).await;
    settled(&k).await;
    (k, s)
}
fn no(status: u16, code: &str, message: &str) -> Say {
    Say::Fail(status, vec![], json!({ "error": { "code": code, "type": code, "message": message } }))
}
fn yes() -> Say {
    Say::Stream(speak(Kind::OpenAi, &says("ready")))
}
async fn add_key(k: &Kernel, s: &Server) -> Value {
    op(k, "providers.connect", json!({ "id": "openai", "key": KEY, "base_url": s.url })).await.unwrap()
}

#[tokio::test]
async fn an_accepted_key_without_credit_is_not_ready() {
    let broke = || no(429, "insufficient_quota", "You exceeded your current quota, please check your plan.");
    let (k, s) = openai(vec![broke(), broke(), yes()]).await;
    let p = add_key(&k, &s).await;
    assert_eq!(
        (&p["state"], &p["connected"], &p["answered_at"]),
        (&json!("unhealthy"), &json!(true), &Value::Null)
    );
    assert_eq!(p["reason"], "Your OpenAI account is out of credit or over its spending limit.");
    assert_eq!(
        (&p["fix"]["kind"], &p["fix"]["label"]),
        (&json!("test"), &json!("Add credit, then test OpenAI again"))
    );
    assert_eq!(s.count(), 1, "asked once");

    // The key is still accepted and the models are still listed. That changes nothing.
    op(&k, "providers.detect", json!({})).await.unwrap();
    assert_eq!((&one(&k, "openai").await["state"], s.count()), (&json!("unhealthy"), 1));
    assert!(op(&k, "providers.set_default", json!({ "id": "openai" })).await.is_err());

    let t = op(&k, "providers.test", json!({ "id": "openai" })).await.unwrap();
    assert_eq!(
        (&t["ok"], t["message"].as_str().unwrap()),
        (
            &json!(false),
            "Your OpenAI account is out of credit or over its spending limit. Add credit, then test OpenAI again."
        )
    );
    let p = op(&k, "providers.connect", json!({ "id": "openai" })).await.unwrap(); // credit was added
    assert_eq!(
        (&p["state"], &p["answered_at"], &p["reason"]),
        (&json!("ready"), &json!(START), &Value::Null)
    );
    assert_eq!(s.count(), 3);
    k.shutdown().await;
}

#[tokio::test]
async fn a_connection_closed_halfway_is_not_an_answer() {
    let whole = speak(Kind::OpenAi, &says("ready"));
    let half = whole[..whole.find("event: response.completed").unwrap()].to_string();
    assert!(half.contains("ready"), "the word itself arrives, the end does not");
    let (k, s) = openai(vec![Say::Cut(half.clone()), Say::Cut(half), yes()]).await;
    let p = add_key(&k, &s).await;
    assert_eq!((&p["state"], &p["answered_at"]), (&json!("unhealthy"), &Value::Null));
    assert_eq!(p["reason"], "The connection to OpenAI closed before the answer was complete.");
    assert_eq!((&p["fix"]["kind"], &p["fix"]["label"]), (&json!("test"), &json!("Test OpenAI again")));
    assert_eq!(s.count(), 1, "a test is not repeated by itself, because it may cost something");
    let t = op(&k, "providers.test", json!({ "id": "openai" })).await.unwrap();
    assert_eq!((&t["ok"], s.count()), (&json!(false), 2));
    let t = op(&k, "providers.test", json!({ "id": "openai" })).await.unwrap();
    assert_eq!((&t["ok"], &t["provider"]["state"]), (&json!(true), &json!("ready")));
    k.shutdown().await;
}

#[tokio::test]
async fn why_a_test_failed_and_what_to_do() {
    let cases = [
        (
            no(401, "invalid_api_key", "Incorrect API key"),
            "needs_sign_in",
            "OpenAI refused the key.",
            "enter_key",
        ),
        (
            no(
                404,
                "model_not_found",
                "The model `gpt-6.2-sol` does not exist or you do not have access to it.",
            ),
            "unhealthy",
            "The model \"gpt-6.2-sol\" is not available on your OpenAI account.",
            "choose_model",
        ),
        (no(503, "server_error", "Overloaded"), "unhealthy", "OpenAI is not answering right now.", "test"),
        (
            no(429, "rate_limit_exceeded", "Slow down"),
            "unhealthy",
            "OpenAI has reached its limit for now.",
            "test",
        ),
    ];
    for (answer, state, reason, fix) in cases {
        let (k, s) = openai(vec![answer, yes()]).await;
        let p = add_key(&k, &s).await;
        assert_eq!(
            (&p["state"], &p["reason"], &p["fix"]["kind"]),
            (&json!(state), &json!(reason), &json!(fix))
        );
        assert_eq!((&p["answered_at"], s.count()), (&Value::Null, 1), "{reason}");
        if fix == "enter_key" {
            assert!(p["fix"]["url"].as_str().unwrap().contains("openai.com"));
        }
        // Another model, or another try, and it is ready.
        let t = op(&k, "providers.test", json!({ "id": "openai", "model": "gpt-6.2-luna" })).await.unwrap();
        assert_eq!(
            (&t["provider"]["state"], s.bodies()[1]["model"].as_str()),
            (&json!("ready"), Some("gpt-6.2-luna"))
        );
        k.shutdown().await;
    }
}

#[tokio::test]
async fn no_connection_is_said_as_it_is() {
    let (k, s) = openai(vec![yes()]).await;
    add_key(&k, &s).await;
    // Nobody listens here, and the address is not on this network, so it is not "start the program".
    let offline = json!({ "id": "openai", "key": KEY, "base_url": "https://nobody.invalid/v1" });
    let p = op(&k, "providers.connect", offline).await.unwrap();
    assert_eq!(
        (&p["state"], &p["answered_at"]),
        (&json!("unhealthy"), &Value::Null),
        "another address, another proof"
    );
    // Which of the two depends on the computer that runs this test.
    let told = (p["reason"].as_str().unwrap(), p["fix"]["label"].as_str().unwrap());
    let cut_off = "This computer is not connected to the internet, so OpenAI could not be reached.";
    assert!(
        told == ("OpenAI could not be reached.", "Check your internet connection, then check again")
            || told == (cut_off, "Connect to the internet, then check again"),
        "{told:?}"
    );

    // An online service is never "not running". A program of the owner's own is.
    let nobody = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let near = format!("http://{nobody}/v1");
    let there = json!({ "id": "openai", "key": KEY, "base_url": near });
    let p = op(&k, "providers.connect", there).await.unwrap();
    assert_eq!(p["reason"], "OpenAI could not be reached at the address you gave.");
    assert_eq!(p["fix"]["label"], "Check the address, then check again");
    let own = json!({ "name": "My server", "base_url": near });
    let p = op(&k, "providers.add", own).await.unwrap();
    assert_eq!(p["reason"], "My server is not running.");
    k.shutdown().await;
}

#[tokio::test]
async fn a_new_key_has_to_answer_for_itself() {
    let broke = no(429, "insufficient_quota", "You exceeded your current quota");
    let (k, s) = openai(vec![yes(), broke]).await;
    assert_eq!(add_key(&k, &s).await["state"], "ready");
    let p = op(&k, "providers.connect", json!({ "id": "openai", "key": "another-test-key" })).await.unwrap();
    assert_eq!((&p["state"], &p["answered_at"], s.count()), (&json!("unhealthy"), &Value::Null, 2));
    k.shutdown().await;
}
