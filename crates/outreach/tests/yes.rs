//! What the owner reads before an agent records that someone agreed: who, to what, on which
//! channel, their words whole and where they said them (docs/design/what-a-yes-covers.md).
use chausar_business::Business;
use chausar_kernel::testkit;
use chausar_outreach::Outreach;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn an_agreement_shows_who_to_what_and_their_words_whole() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Outreach)]).await;
    let agent = testkit::agent(&k, "agt_1");
    let words = format!("Yes, send me your newsletter. {}", "I read every line. ".repeat(20));
    let input = json!({
        "address": "asha@example.com", "purpose": "newsletter", "granted": true,
        "evidence": { "source": "form:contact-page", "text": words, "given_by": "person" },
    });
    let (_, f) = agent.facts("consent.record", &input).await.unwrap();
    assert!(f.unread.is_none(), "{:?}", f.unread);
    let l = |label: &str| {
        f.shown.iter().find(|s| s.label == label).unwrap_or_else(|| panic!("{label}: {:?}", f.shown)).clone()
    };
    assert_eq!(l("Who").text, "asha@example.com");
    assert_eq!(l("They").text, "Agreed");
    assert_eq!(l("To").text, "newsletter");
    assert_eq!(l("Their words").text, words);
    assert!(l("Their words").written, "the words are the agent's to vouch for");
    assert_eq!(l("Where they said it").text, "form:contact-page");
    assert_eq!(l("Said by").text, "The person themselves");
    assert!(l("After your yes").text.starts_with("Messages for this purpose may be sent"));
}
