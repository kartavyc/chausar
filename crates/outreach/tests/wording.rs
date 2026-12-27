//! What is read is what is sent: a step with a WhatsApp template has the template's own words,
//! filled in by code. And times keep their distance however they were written.

mod common;
use chausar_kernel::testkit::{self, START};
use chausar_kernel::{HOUR, MINUTE};
use common::Desk;
use serde_json::{Value, json};

const TO: &str = "+447700900123";

async fn consent(d: &Desk, to: &str) {
    d.ok("consent.record", json!({ "address": to, "channel": "whatsapp", "purpose": "outreach", "granted": true, "evidence": { "source": "shop form", "text": "Message me on WhatsApp.", "given_by": "person" } })).await;
}
fn plan(to: &str, step: Value) -> Value {
    json!({ "recipient": { "name": "Asha", "address": to, "channel": "whatsapp" }, "purpose": "outreach", "steps": [step] })
}
fn reminder() -> Value {
    json!({ "name": "appointment_reminder", "language": "en", "params": ["Asha", "10:30"] })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_step_with_a_template_reads_what_the_template_says() {
    let d = Desk::new().await;
    consent(&d, TO).await;
    let s = d.ok("outreach.start", plan(TO, json!({ "template": reminder(), "at": START + 3 * HOUR }))).await;
    assert_eq!(s["steps"][0]["text"], "Hello Asha, your appointment is at 10:30.", "{s:#}");
    // The same words written next to it are fine; spacing does not matter.
    let other = "+447700900124";
    consent(&d, other).await;
    d.ok("outreach.start", plan(other, json!({ "template": reminder(), "text": "Hello Asha,  your appointment is at 10:30.", "at": START + 3 * HOUR }))).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn other_words_next_to_a_template_are_refused_so_one_text_is_never_read_and_another_sent() {
    let d = Desk::new().await;
    consent(&d, TO).await;
    let notice = json!({ "name": "final_payment_notice", "language": "en", "params": ["INR 50,000", "https://pay.example/x"] });
    for who in [&d.owner, &testkit::agent(&d.k, "agt_1")] {
        let e = who
            .call("outreach.start", plan(TO, json!({ "text": "Your appointment is at 10:30.", "template": notice, "at": START + 3 * HOUR })))
            .await
            .unwrap_err();
        assert!(e.message.contains("no words of its own") && e.message.contains("INR 50,000"), "{e:?}");
    }
    // Revising: the words of a step with a template cannot be set apart from it either.
    let s = d.ok("outreach.start", plan(TO, json!({ "template": reminder(), "at": START + 3 * HOUR }))).await;
    let id = s["id"].as_str().unwrap();
    let agent = testkit::agent(&d.k, "agt_1");
    let e = agent
        .call(
            "outreach.revise",
            json!({ "id": id, "step": "1", "text": "Your payment of INR 50,000 is due." }),
        )
        .await
        .unwrap_err();
    assert!(e.message.contains("no words of its own"), "{e:?}");
    // Changing the template changes the words, and the yes goes with it.
    agent.call("outreach.revise", json!({ "id": id, "step": "1", "template": notice })).await.unwrap();
    let s = d.get(id).await;
    assert_eq!(
        s["steps"][0]["text"], "Final notice: INR 50,000 is due now. Pay at https://pay.example/x.",
        "{s:#}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_template_nobody_knows_the_wording_of_is_refused_with_the_reason() {
    let d = Desk::new().await;
    consent(&d, TO).await;
    let e = d.err("outreach.start", plan(TO, json!({ "template": { "name": "made_up", "language": "en", "params": [] }, "at": START + 3 * HOUR }))).await;
    assert!(e.message.contains("not an approved template"), "{e:?}");
    let e = d.err("outreach.start", plan(TO, json!({ "template": { "name": "appointment_reminder", "language": "en", "params": ["Asha"] }, "at": START + 3 * HOUR }))).await;
    assert!(e.message.contains("2 value(s)"), "{e:?}");
    // Buttons, links and a header are part of what is read; a picture cannot be shown, so it is refused.
    d.inbox.templates("con_wa", json!([{ "name": "invoice", "language": "en", "status": "APPROVED", "components": [
        { "type": "HEADER", "format": "TEXT", "text": "Invoice" },
        { "type": "BODY", "text": "Hello {{1}}, your invoice is ready." },
        { "type": "FOOTER", "text": "Thank you" },
        { "type": "BUTTONS", "buttons": [{ "type": "URL", "text": "Pay now", "url": "https://pay.example/inv" }] }
    ] }, { "name": "photo", "language": "en", "components": [{ "type": "HEADER", "format": "IMAGE" }, { "type": "BODY", "text": "Look" }] }]));
    let s = d.ok("outreach.start", plan(TO, json!({ "template": { "name": "invoice", "language": "en", "params": ["Asha"] }, "at": START + 3 * HOUR }))).await;
    assert_eq!(
        s["steps"][0]["text"],
        "Invoice\n\nHello Asha, your invoice is ready.\n\nThank you\n\n[Pay now: https://pay.example/inv]",
        "{s:#}"
    );
    let e = d.err("outreach.start", plan("+447700900124", json!({ "template": { "name": "photo", "language": "en", "params": [] }, "at": START + 3 * HOUR }))).await;
    assert!(e.message.contains("image"), "{e:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn if_the_wording_changes_at_whatsapp_after_the_yes_nothing_is_sent() {
    let d = Desk::new().await;
    consent(&d, TO).await;
    let s = d.ok("outreach.start", plan(TO, json!({ "template": reminder(), "at": START + 2 * HOUR }))).await;
    let id = s["id"].as_str().unwrap().to_string();
    d.approve(&id, 1).await;
    d.inbox.templates(
        "con_wa",
        json!([{ "name": "appointment_reminder", "language": "en", "text": "Hello {{1}}, pay {{2}} now." }]),
    );
    d.k.clock().advance(2 * HOUR + MINUTE);
    d.settle_down().await;
    let s = d.get(&id).await;
    assert!(d.inbox.left().is_empty(), "{s:#}");
    assert_eq!(s["steps"][0]["state"], "draft", "the yes is taken back: {s:#}");
    assert!(s["steps"][0]["problem"].as_str().unwrap().contains("changed at WhatsApp"), "{s:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn times_keep_their_distance_when_steps_are_added_or_moved_afterwards() {
    let d = Desk::new().await;
    consent(&d, TO).await;
    let at = START + 3 * HOUR;
    let s = d.ok("outreach.start", plan(TO, json!({ "template": reminder(), "at": at }))).await;
    let id = s["id"].as_str().unwrap().to_string();
    let agent = testkit::agent(&d.k, "agt_1");
    // Five more at the same time, and one half an hour later: each refused, none written.
    for t in [at, at, at + 30 * MINUTE] {
        let e = agent
            .call("outreach.revise", json!({ "id": id, "text": "Hello Asha, again.", "at": t }))
            .await
            .unwrap_err();
        assert!(e.message.contains("an hour apart"), "{e:?}");
    }
    assert_eq!(d.get(&id).await["steps"].as_array().unwrap().len(), 1);
    // An hour later is fine; moving it back onto the first is not.
    agent
        .call("outreach.revise", json!({ "id": id, "text": "Hello Asha, once more.", "at": at + HOUR }))
        .await
        .unwrap();
    let e = agent
        .call("outreach.revise", json!({ "id": id, "step": "2", "at": at + 10 * MINUTE }))
        .await
        .unwrap_err();
    assert!(e.message.contains("an hour apart"), "{e:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_last_look_holds_an_hour_after_the_last_message_to_the_person_whatever_the_plan_says() {
    let d = Desk::new().await;
    consent(&d, TO).await;
    // Two sequences, each fine by itself; the second is timed 20 minutes after the first goes.
    let a = d.ok("outreach.start", plan(TO, json!({ "template": reminder(), "at": START + 2 * HOUR }))).await
        ["id"]
        .as_str()
        .unwrap()
        .to_string();
    let customer =
        d.ok("objects.create", json!({ "type": "customer", "fields": { "name": "Asha Rao" } })).await["id"]
            .clone();
    let about = json!({ "type": "customer", "id": customer });
    let b = d
        .ok(
            "outreach.start",
            json!({ "recipient": { "name": "Asha", "address": TO, "channel": "whatsapp" }, "from": { "connection_id": "con_wa" }, "purpose": "service", "about": about, "basis": about,
                    "steps": [{ "text": "Hello Asha, a second note.", "at": START + 2 * HOUR + 20 * MINUTE }] }),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(a, b);
    d.approve(&a, 1).await;
    d.approve(&b, 1).await;
    d.k.clock().advance(2 * HOUR + MINUTE);
    d.settle_down().await;
    d.k.clock().advance(20 * MINUTE);
    d.settle_down().await;
    assert_eq!(d.inbox.left().len(), 1, "only the first left");
    let s = d.get(&b).await;
    assert_eq!(s["steps"][0]["state"], "skipped", "{s:#}");
    assert!(s["steps"][0]["problem"].as_str().unwrap().contains("less than an hour"), "{s:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_question_shows_the_filled_template_and_a_changed_wording_takes_the_yes_back() {
    let d = Desk::new().await;
    consent(&d, TO).await;
    d.ok("permissions.save", json!({ "policy": { "title": "Ask about writing", "rule": "ask", "scope": { "tools": ["outreach.start"] }, "limits": {}, "enabled": true } })).await;
    let agent = testkit::agent(&d.k, "agt_1");
    let e = agent
        .call("outreach.start", plan(TO, json!({ "template": reminder(), "at": START + 3 * HOUR })))
        .await
        .unwrap_err();
    let yes = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let q = d.ok("approvals.get", json!({ "id": yes })).await.to_string();
    assert!(
        q.contains("Hello Asha, your appointment is at 10:30."),
        "the words that leave are on the screen: {q}"
    );
    assert!(q.contains("appointment_reminder"), "{q}");
    // The wording changes at WhatsApp while the question waits: the yes on the old screen is refused.
    let seen = testkit::seen(&yes);
    d.inbox.templates(
        "con_wa",
        json!([{ "name": "appointment_reminder", "language": "en", "text": "Hello {{1}}, pay {{2}} now." }]),
    );
    let e = d
        .owner
        .call("approvals.answer", json!({ "id": yes, "seen": seen, "approve": true }))
        .await
        .unwrap_err();
    assert!(e.message.to_lowercase().contains("changed"), "{e:?}");
    assert!(d.inbox.left().is_empty());
}
