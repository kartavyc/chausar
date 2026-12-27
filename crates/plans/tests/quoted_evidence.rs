//! A person may quote a row or document without claiming those facts about themselves.
mod common;
use common::*;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn a_selected_quote_is_no_evidence_but_the_authors_explicit_statement_still_is() {
    let d = Desk::new().await;
    let chat = d.chat().await;
    let prompt = "Check this profile.\n\n> I work in Pune\n> I have a car\n> I speak Thai\n\nI work in Pune and I speak Hindi.";
    let learned = d
        .one(
            &chat,
            prompt,
            "profile.learn",
            json!({"facts":[
                {"kind":"asset","text":"Has a car","quote":"I have a car"},
                {"kind":"skill","text":"Speaks Thai","quote":"I speak Thai"},
                {"kind":"skill","text":"Speaks Hindi","quote":"I speak Hindi"},
                {"kind":"experience","text":"Works in Pune","quote":"I work in Pune"}
            ]}),
        )
        .await
        .unwrap();
    let facts = list(&learned, "facts");
    let fact = |text: &str| facts.iter().find(|f| f["text"] == text).unwrap();
    for text in ["Has a car", "Speaks Thai"] {
        assert_eq!(fact(text)["origin"]["why"], "not_their_words", "{learned:#}");
    }
    let flat = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
    assert_eq!(fact("Works in Pune")["origin"]["from"], flat.rfind("I work in Pune").unwrap());
    for text in ["Speaks Hindi", "Works in Pune"] {
        assert_eq!(fact(text)["origin"]["kind"], "message", "{learned:#}");
    }
}
