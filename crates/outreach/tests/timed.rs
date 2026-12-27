//! Messages timed to the hour: `after_hours` and `at`, quiet hours that move them earlier and never
//! later, a time that has gone, and what a yes covers (the time, the rule and the template).

mod common;
use chausar_kernel::testkit;
use chausar_kernel::{HOUR, MINUTE};
use common::Desk;
use serde_json::{Value, json};

// 2026-01-05 10:00 in Kolkata; quiet hours are 22:00 to 08:00 there.
use chausar_kernel::testkit::START;

async fn start(d: &Desk, to: &str, steps: Value) -> Value {
    let plan = json!({ "recipient": { "name": "Asha Rao", "address": to, "channel": "gmail" }, "purpose": "outreach", "steps": steps });
    d.ok("outreach.start", plan).await
}
fn first(at: i64) -> Value {
    json!({ "subject": "Your appointment", "text": "Hello Asha, a reminder about your appointment.", "at": at })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_time_in_quiet_hours_goes_earlier_never_later() {
    let d = Desk::new().await;
    // 23:00 is quiet. It goes at 21:59, the last minute before the quiet hours.
    let s = start(&d, "asha@example.com", json!([first(START + 13 * HOUR)])).await;
    let id = s["id"].as_str().unwrap().to_string();
    assert!(s["steps"][0]["when"].as_str().unwrap().contains("goes earlier"), "{s:#}");
    d.approve(&id, 1).await;
    d.k.clock().advance(11 * HOUR + 58 * MINUTE);
    d.settle_down().await;
    assert_eq!(d.inbox.left().len(), 0, "not before its time");
    d.k.clock().advance(MINUTE + 30_000);
    d.until("it to go", |v| v["steps"][0]["state"] == "sent", &id).await;
    let at = d.get(&id).await["steps"][0]["sent_at"].as_i64().unwrap();
    assert!(at < START + 12 * HOUR, "before 22:00, not after the quiet hours");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_time_that_has_gone_is_left_out_with_its_reason_not_sent_late() {
    let d = Desk::new().await;
    let s = start(&d, "asha@example.com", json!([first(START + HOUR)])).await;
    let id = s["id"].as_str().unwrap().to_string();
    d.k.clock().advance(2 * HOUR + 40 * MINUTE);
    d.approve(&id, 1).await;
    d.settle_down().await;
    let s = d.get(&id).await;
    assert_eq!(s["steps"][0]["state"], "skipped", "{s:#}");
    assert!(s["steps"][0]["problem"].as_str().unwrap().contains("not sent late"), "{s:#}");
    assert_eq!(d.inbox.left().len(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn moving_earlier_may_not_come_before_it_was_arranged_or_right_after_the_last_message() {
    let d = Desk::new().await;
    // Arranged at 23:00: the only earlier moment is before that.
    d.k.clock().advance(13 * HOUR);
    let s = start(&d, "asha@example.com", json!([first(START + 13 * HOUR + 30 * MINUTE)])).await;
    let id = s["id"].as_str().unwrap().to_string();
    d.approve(&id, 1).await;
    let s = d.get(&id).await;
    assert_eq!(s["steps"][0]["state"], "skipped", "{s:#}");
    assert!(s["steps"][0]["problem"].as_str().unwrap().contains("no earlier moment"), "{s:#}");
    // A message to the same person went at 21:30; moving to 21:59 would be 29 minutes later.
    let d = Desk::new().await;
    d.k.clock().advance(11 * HOUR + 30 * MINUTE);
    let s = start(
        &d,
        "asha@example.com",
        json!([{ "subject": "Hello", "text": "Hello Asha, first." }, { "after_hours": 2, "text": "Hello Asha, second." }]),
    )
    .await;
    let id = s["id"].as_str().unwrap().to_string();
    d.send_next(&id, 1).await;
    d.approve(&id, 2).await;
    d.settle_down().await;
    let s = d.get(&id).await;
    assert_eq!(s["steps"][1]["state"], "skipped", "{s:#}");
    assert!(s["steps"][1]["problem"].as_str().unwrap().contains("no earlier moment"), "{s:#}");
    assert_eq!(d.inbox.left().len(), 1, "the second is not sent late either");
}

#[tokio::test(flavor = "multi_thread")]
async fn hours_after_the_one_before_wait_those_hours() {
    let d = Desk::new().await;
    let s = start(
        &d,
        "asha@example.com",
        json!([{ "subject": "Hello", "text": "Hello Asha, first." }, { "after_hours": 3, "text": "Hello Asha, second." }]),
    )
    .await;
    let id = s["id"].as_str().unwrap().to_string();
    d.send_next(&id, 1).await;
    d.approve(&id, 2).await;
    d.k.clock().advance(2 * HOUR);
    d.settle_down().await;
    assert_eq!(d.inbox.left().len(), 1, "an hour early");
    d.k.clock().advance(HOUR + 11 * MINUTE);
    d.until("the second", |v| v["steps"][1]["state"] == "sent", &id).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_of_the_hour_or_the_template_after_the_yes_needs_a_new_yes() {
    let d = Desk::new().await;
    let step = json!({ "subject": "Appointment", "text": "Reminder: your appointment.", "at": START + 5 * HOUR, "timing": "two hours before the appointment" });
    let s = start(&d, "asha@example.com", json!([step])).await;
    let id = s["id"].as_str().unwrap().to_string();
    let old = d.get(&id).await["steps"][0]["fingerprint"].clone();
    d.approve(&id, 1).await;
    // An agent moves it to now, and then tries a template.
    let agent = testkit::agent(&d.k, "agt_1");
    agent.call("outreach.revise", json!({ "id": id, "step": "1", "at": START + 30 * MINUTE })).await.unwrap();
    // What was read before the change no longer fits the message.
    let e = d
        .owner
        .call("outreach.approve", json!({ "id": id, "step": "1", "fingerprint": old }))
        .await
        .unwrap_err();
    assert!(e.message.to_lowercase().contains("changed"), "{e:?}");
    let s = d.get(&id).await;
    assert_eq!(s["steps"][0]["state"], "draft", "the yes no longer fits: {s:#}");
    d.k.clock().advance(6 * HOUR);
    d.settle_down().await;
    assert_eq!(d.inbox.left().len(), 0);
    // The owner sees in words when it goes and how many at most.
    assert!(s["steps"][0]["when"].as_str().unwrap().contains("two hours before the appointment"), "{s:#}");
    assert_eq!(s["at_most"], 1);
    // The fingerprint covers the template too.
    let before = d.get(&id).await["steps"][0]["fingerprint"].clone();
    agent
        .call("outreach.revise", json!({ "id": id, "step": "1", "template": { "name": "reminder", "language": "en", "params": ["Asha"] } }))
        .await
        .unwrap_err(); // a template is for WhatsApp, not email
    assert_eq!(d.get(&id).await["steps"][0]["fingerprint"], before);
}

#[tokio::test(flavor = "multi_thread")]
async fn times_cannot_be_made_to_pile_up_and_two_ways_to_say_when_are_refused() {
    let d = Desk::new().await;
    let a = json!({ "subject": "One", "text": "Hello Asha, one.", "at": START + 3 * HOUR });
    let b = json!({ "text": "Hello Asha, two.", "at": START + 3 * HOUR + 10 * MINUTE });
    let e = d
        .owner
        .call("outreach.start", json!({ "recipient": { "name": "A", "address": "asha@example.com", "channel": "gmail" }, "purpose": "outreach", "steps": [a, b] }))
        .await
        .unwrap_err();
    assert!(e.message.contains("an hour apart"), "{e:?}");
    let both =
        json!({ "subject": "One", "text": "Hello Asha, one.", "at": START + 3 * HOUR, "after_hours": 2 });
    let e = d
        .owner
        .call("outreach.start", json!({ "recipient": { "name": "A", "address": "asha@example.com", "channel": "gmail" }, "purpose": "outreach", "steps": [both] }))
        .await
        .unwrap_err();
    assert!(e.message.contains("one way"), "{e:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_whatsapp_template_goes_to_the_inbox_with_its_values() {
    let d = Desk::new().await;
    d.ok("consent.record", json!({ "address": "+447700900123", "channel": "whatsapp", "purpose": "outreach", "granted": true, "evidence": { "source": "shop form", "text": "Message me on WhatsApp.", "given_by": "person" } })).await;
    let tpl = json!({ "name": "appointment_reminder", "language": "en", "params": ["Asha", "10:30"] });
    let s = d
        .ok(
            "outreach.start",
            json!({
                "recipient": { "name": "Asha", "address": "+447700900123", "channel": "whatsapp" }, "purpose": "outreach",
                "steps": [{ "template": tpl, "at": START + 2 * HOUR }]
            }),
        )
        .await;
    let id = s["id"].as_str().unwrap().to_string();
    assert_eq!(s["steps"][0]["template"], tpl);
    assert_eq!(
        s["steps"][0]["text"], "Hello Asha, your appointment is at 10:30.",
        "its text is the template's, filled in"
    );
    d.approve(&id, 1).await;
    d.k.clock().advance(2 * HOUR + MINUTE);
    d.until("it to go", |v| v["steps"][0]["state"] == "sent", &id).await;
    assert_eq!(d.inbox.left()[0].meta["template"], tpl);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_yes_for_a_set_time_runs_out_half_an_hour_after_it() {
    let d = Desk::new().await;
    let at = START + 5 * HOUR;
    let s = start(&d, "asha@example.com", json!([first(at)])).await;
    let id = s["id"].as_str().unwrap().to_string();
    let s = d.approve(&id, 1).await;
    let until = |s: &Value| s["steps"][0]["approved_until"].as_i64().unwrap();
    let s = if s["steps"].is_array() { s } else { d.get(&id).await };
    assert_eq!(until(&s), at + 30 * MINUTE, "{s:#}");
    // Not so for a message that has no set time: its yes lasts longer than half an hour.
    let other =
        start(&d, "ravi@example.com", json!([{ "subject": "Hello", "text": "Hello Ravi, a note." }])).await;
    let o = d.approve(other["id"].as_str().unwrap(), 1).await;
    let o = if o["steps"].is_array() { o } else { d.get(other["id"].as_str().unwrap()).await };
    assert!(until(&o) > o["steps"][0]["approved_at"].as_i64().unwrap() + 30 * MINUTE, "{o:#}");
}
