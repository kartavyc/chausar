//! What the owner reads before saying yes to a change of limits, a rule or a purpose: from what to
//! what, and whether it lets more go out, first (docs/design/what-a-yes-covers.md, finding 56).

mod common;
use chausar_kernel::{Code, testkit};
use common::Desk;
use serde_json::{Value, json};

/// The agent asks; what the owner would read, as one string, and the question's id.
async fn asked(d: &Desk, op: &str, input: Value) -> (String, String) {
    let agent = testkit::agent(&d.k, "agt_1");
    let e = agent.call(op, input).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{op}: {e:?}");
    let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let facts = d.ok("approvals.get", json!({ "id": id })).await["facts"].clone();
    let shown = facts["shown"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            format!(
                "{}: {} [{}]",
                s["label"].as_str().unwrap(),
                s["text"].as_str().unwrap(),
                s["before"].as_str().unwrap_or("")
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    (id, shown)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_of_limits_says_from_what_to_what_and_whether_it_lets_more_go() {
    let d = Desk::new().await;
    d.ok("outreach.limits_save", json!({ "daily": 100, "quiet_from": "21:00", "quiet_to": "09:00" })).await;
    // Wider: no daily limit, shorter quiet hours, one more working day.
    let (id, shown) = asked(&d, "outreach.limits_save", json!({ "clear": ["daily"], "quiet_from": "22:00", "quiet_to": "08:00", "working_days": [1, 2, 3, 4, 5, 6] })).await;
    assert!(shown.starts_with("Lets through more?: Yes."), "{shown}");
    for part in [
        "The daily limit rises or goes",
        "Quiet hours get shorter",
        "More days count as working days",
        "Messages a day, in all: No limit [100 messages a day]",
        "Working days: Monday, Tuesday, Wednesday, Thursday, Friday, Saturday",
    ] {
        assert!(shown.contains(part), "{part}\n{shown}");
    }
    // The yes is to this: the limit moves again after the question, and the yes is refused.
    d.ok("outreach.limits_save", json!({ "daily": 5 })).await;
    let e = d
        .owner
        .call("approvals.answer", json!({ "id": id, "seen": testkit::seen(&id), "approve": true }))
        .await
        .unwrap_err();
    assert!(e.message.to_lowercase().contains("changed"), "{e:?}");
    // Narrower says so, and an empty change says nothing changes.
    let (_, narrow) = asked(&d, "outreach.limits_save", json!({ "daily": 3 })).await;
    assert!(narrow.starts_with("Lets through more?: No."), "{narrow}");
    let (_, none) = asked(&d, "outreach.limits_save", json!({})).await;
    assert!(none.contains("Changes: Nothing"), "{none}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rule_says_what_it_does_and_whether_it_stops_less_than_before() {
    let d = Desk::new().await;
    let r = d.ok("outreach.rule_save", json!({ "name": "No discount codes", "action": "block", "code": "discount", "words": ["discount code"] })).await;
    // A new rule that allows what a built-in check stops.
    let (_, shown) = asked(&d, "outreach.rule_save", json!({ "name": "Bank details are fine", "action": "allow", "code": "bank_details", "words": ["bank account"] })).await;
    assert!(shown.starts_with("Lets through more?: Yes."), "{shown}");
    assert!(shown.contains("A new rule is added") && shown.contains("would stop"), "{shown}");
    // An existing rule switched off.
    let (_, off) = asked(&d, "outreach.rule_save", json!({ "id": r["id"], "name": "No discount codes", "action": "block", "code": "discount", "words": ["discount code"], "enabled": false })).await;
    assert!(off.contains("It stops less than it does now") && off.contains("Switched: Off [On]"), "{off}");
    // A stricter one does not widen.
    let (_, more) = asked(&d, "outreach.rule_save", json!({ "id": r["id"], "name": "No discount codes", "action": "block", "code": "discount", "words": ["discount code", "coupon"] })).await;
    assert!(more.starts_with("Lets through more?: No."), "{more}");
    // A rule that is not there is refused before anyone is asked.
    let e = testkit::agent(&d.k, "agt_1")
        .call(
            "outreach.rule_save",
            json!({ "id": "rul_nothing", "name": "x", "action": "block", "code": "x", "words": ["x"] }),
        )
        .await
        .unwrap_err();
    assert_ne!(e.code, Code::ApprovalRequired, "{e:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_purpose_says_what_may_go_without_asking_to_whom_how_many_and_when() {
    let d = Desk::new().await;
    // "sales" is built in: needs agreement on phones, unasked, our timing. Make it need nothing.
    let (_, shown) = asked(&d, "outreach.purpose_save", json!({ "name": "sales", "title": "Selling to someone new", "consent": "never", "unasked": false, "our_timing": false })).await;
    assert!(shown.starts_with("Purpose: sales"), "{shown}");
    for part in [
        "Lets through more?: Yes.",
        "Less agreement is asked for first",
        "the one-first-message limit no longer applies",
        "Quiet hours and days off no longer apply",
        "Without asking first: No agreement is needed first [Their agreement is needed first on phones and chats, not by email]",
        "To whom, and how many: People you already have business with",
        "When: When they are waiting for it",
    ] {
        assert!(shown.contains(part), "{part}\n{shown}");
    }
    // A purpose that asks for more does not widen.
    let (_, tight) = asked(
        &d,
        "outreach.purpose_save",
        json!({ "name": "sales", "title": "Selling to someone new", "consent": "always", "unasked": true }),
    )
    .await;
    assert!(tight.contains("Lets through more?: No."), "{tight}");
    // A name that is taken is refused before anyone is asked.
    let e = testkit::agent(&d.k, "agt_1")
        .call(
            "outreach.purpose_save",
            json!({ "name": "messages", "title": "x", "consent": "always", "unasked": true }),
        )
        .await
        .unwrap_err();
    assert_ne!(e.code, Code::ApprovalRequired, "{e:?}");
}
