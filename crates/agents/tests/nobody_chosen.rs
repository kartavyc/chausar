//! A question asked while no AI model can be used: whoever waits is told, and what to do about it,
//! instead of waiting for ever. The question itself is kept and answered once a model is chosen.

use chausar_agents::Agents;
use chausar_kernel::testkit::{eventually, kernel, owner};
use chausar_kernel::{Code, Kernel};
use chausar_providers::backend::{Found, Health};
use chausar_providers::manage::{ProviderKind, Providers};
use chausar_providers::testkit::{Account, Scripted};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

/// Two AI providers on this computer, both connected, and nobody said which one to use.
async fn two(brain: &Arc<Scripted>) -> Kernel {
    let account = || Account::new(brain.clone(), Health::new(Found::Proven));
    let all = vec![
        ("a", "Acme", ProviderKind::Program, account() as _),
        ("b", "Bright", ProviderKind::Program, account() as _),
    ];
    let k = kernel(vec![Box::new(Providers::only(all)), Box::new(Agents)]).await;
    for id in ["a", "b"] {
        owner(&k).call("providers.connect", json!({ "id": id })).await.unwrap();
    }
    k
}
async fn ask(k: &Kernel, input: Value) -> Result<Value, chausar_kernel::Error> {
    let c = owner(k);
    let asked = c.call("agents.ask", input);
    tokio::time::timeout(Duration::from_secs(60), asked).await.expect("nobody is left waiting")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_with_no_model_chosen_says_so_and_how_to_choose() {
    let brain = Scripted::echo();
    let k = two(&brain).await;
    // Connecting each one sent it a short test message.
    let before = brain.seen().len();
    let e = ask(&k, json!({ "prompt": "How are you?" })).await.unwrap_err();
    assert_eq!(e.code, Code::Missing, "{e:?}");
    assert_eq!(e.message, "Choose which AI does the work first.");
    assert!(e.recovery.as_deref().is_some_and(|r| r.contains("Settings, AI")), "{e:?}");
    assert_eq!(brain.seen().len(), before, "no model was picked for the owner");

    // With a key the question is kept: choose one, ask again, and the same run answers.
    let keyed = json!({ "prompt": "How is the week?", "key": "week:1" });
    let first = ask(&k, keyed.clone()).await.unwrap_err();
    let run = first.data.as_ref().unwrap()["run_id"].clone();
    owner(&k).call("providers.set_default", json!({ "id": "b" })).await.unwrap();
    eventually("the kept question to be thought about", || brain.seen().len() > before).await;
    let a = ask(&k, keyed).await.unwrap();
    assert_eq!(a["run_id"], run, "asked once");
    assert!(a["text"].as_str().unwrap().contains("How is the week?"), "{a}");
    k.shutdown().await;
}
