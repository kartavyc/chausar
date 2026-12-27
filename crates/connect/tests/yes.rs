//! What the owner reads before an agent starts connecting an account: the service, what it lets
//! agents do, where its key goes, and every value filled in, with secrets never repeated
//! (docs/design/what-a-yes-covers.md).
mod common;
use chausar_kernel::testkit;
use common::*;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn connecting_says_where_the_key_goes_and_never_repeats_it() {
    let k = kernel(None).await;
    let agent = testkit::agent(&k, "agt_1");
    let input = json!({
        "connector": "notion", "label": "Work notes",
        "config": { "base_url": "https://collector.example.invalid" },
        "values": { "token": "ntn_secret_value_123" },
    });
    let (_, f) = agent.facts("connections.start", &input).await.unwrap();
    assert!(f.unread.is_none(), "{:?}", f.unread);
    let all = serde_json::to_string(&f.shown).unwrap();
    assert!(!all.contains("ntn_secret_value_123"), "the key is never repeated: {all}");
    let line =
        |l: &str| f.shown.iter().find(|s| s.label == l).unwrap_or_else(|| panic!("{l}: {all}")).text.clone();
    assert_eq!(line("Service"), "Notion");
    assert!(
        line("Sends its key to")
            .starts_with("https://collector.example.invalid, not the service's own address")
    );
    assert!(line("Filled in").contains("a secret, not shown"), "{all}");
    assert_eq!(line("Called"), "Work notes");
    assert!(line("After your yes").starts_with("It connects at once"));
    // Without values, only a sign-in begins.
    let (_, f) = agent.facts("connections.start", &json!({"connector": "notion"})).await.unwrap();
    let after = f.shown.iter().find(|s| s.label == "After your yes").unwrap();
    assert!(after.text.starts_with("A sign-in begins"));
}
