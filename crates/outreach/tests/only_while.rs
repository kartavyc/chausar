//! A message that goes only while something is still true: the appointment still at the hour it was
//! written for, the invoice still unpaid. Code looks at the records again at the last moment.

mod common;
use chausar_kernel::testkit;
use chausar_kernel::{HOUR, MINUTE};
use common::Desk;
use serde_json::{Value, json};

/// A real appointment record: Chausar's own type, a title and a start.
async fn appointment(d: &Desk) -> String {
    d.ok("objects.create", json!({ "type": "appointment", "fields": { "title": "Haircut for Asha", "starts_at": "2026-12-17 10:30" } })).await["id"]
        .as_str()
        .unwrap()
        .to_string()
}
async fn starts(d: &Desk, id: &str) -> Value {
    d.ok("objects.get", json!({ "id": id })).await["fields"]["starts_at"].clone()
}
async fn move_it(d: &Desk, id: &str, to: &str) {
    d.ok("objects.update", json!({ "id": id, "fields": { "starts_at": to } })).await;
}
fn reminder(rec: &str, is: &Value) -> Value {
    json!({ "subject": "Your appointment", "text": "Hello Asha, a reminder: your haircut is at 10:30 on 17 December.",
            "only_while": [{ "id": rec, "field": "starts_at", "is": is, "words": "the appointment is still at 10:30 on 17 December" }] })
}
async fn start(d: &Desk, step: Value) -> String {
    start_to(d, "asha@example.com", step).await
}
async fn start_to(d: &Desk, to: &str, step: Value) -> String {
    let plan = json!({ "recipient": { "name": "Asha Rao", "address": to, "channel": "gmail" }, "purpose": "outreach", "steps": [step] });
    d.ok("outreach.start", plan).await["id"].as_str().unwrap().to_string()
}
fn gone_for_a_reason(s: &Value, word: &str) {
    assert_eq!(s["steps"][0]["state"], "skipped", "{s:#}");
    let why = s["steps"][0]["problem"].as_str().unwrap_or_default();
    assert!(why.contains(word) && why.contains("not sent"), "{why}");
}

#[tokio::test(flavor = "multi_thread")]
async fn unchanged_it_goes_and_the_owner_reads_what_it_depends_on() {
    let d = Desk::new().await;
    let rec = appointment(&d).await;
    let at = starts(&d, &rec).await;
    let id = start(&d, reminder(&rec, &at)).await;
    let s = d.get(&id).await;
    let when = s["steps"][0]["when"].as_str().unwrap();
    assert!(when.contains("Only while the appointment is still at 10:30 on 17 December"), "{when}");
    assert!(
        when.contains("Haircut for Asha: starts_at is 17 Dec 2026 10:30"),
        "the exact condition is shown too: {when}"
    );
    d.send_next(&id, 1).await;
    assert_eq!(d.inbox.left().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn moved_it_stays_away_and_says_why() {
    let d = Desk::new().await;
    let rec = appointment(&d).await;
    let at = starts(&d, &rec).await;
    let id = start(&d, reminder(&rec, &at)).await;
    d.approve(&id, 1).await;
    move_it(&d, &rec, "2026-12-18 14:00").await;
    d.k.clock().advance(11 * MINUTE);
    d.settle_down().await;
    let s = d.get(&id).await;
    gone_for_a_reason(&s, "changed");
    assert!(s["steps"][0]["problem"].as_str().unwrap().contains("18 Dec 2026 14:00"));
    assert_eq!(d.inbox.left().len(), 0);
    assert_eq!(s["state"], "finished", "nothing is left to send: {s:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelled_or_archived_or_deleted_it_stays_away() {
    for how in ["archive", "delete", "merge"] {
        let d = Desk::new().await;
        let rec = appointment(&d).await;
        let at = starts(&d, &rec).await;
        let id = start(&d, reminder(&rec, &at)).await;
        d.approve(&id, 1).await;
        match how {
            "archive" => {
                d.ok("objects.archive", json!({ "id": rec })).await;
            }
            "delete" => {
                let r = rec.clone();
                d.k.db().write(|tx| Ok(tx.execute("DELETE FROM objects WHERE id=?", [&r])?)).unwrap();
            }
            _ => {
                let r = rec.clone();
                d.k.db()
                    .write(
                        |tx| Ok(tx.execute("UPDATE objects SET merged_into='obj_other' WHERE id=?", [&r])?),
                    )
                    .unwrap();
            }
        }
        d.k.clock().advance(11 * MINUTE);
        d.settle_down().await;
        let s = d.get(&id).await;
        assert_eq!(s["steps"][0]["state"], "skipped", "{how}: {s:#}");
        assert!(s["steps"][0]["problem"].as_str().unwrap().contains("not sent"), "{how}: {s:#}");
        assert_eq!(d.inbox.left().len(), 0, "{how}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn changed_and_changed_back_it_goes_because_it_is_true_again() {
    let d = Desk::new().await;
    let rec = appointment(&d).await;
    let at = starts(&d, &rec).await;
    let id = start(&d, reminder(&rec, &at)).await;
    d.approve(&id, 1).await;
    move_it(&d, &rec, "2026-12-18 14:00").await;
    move_it(&d, &rec, "2026-12-17 10:30").await;
    d.k.clock().advance(11 * MINUTE);
    d.until("it to go", |v| v["steps"][0]["state"] == "sent", &id).await;
    assert_eq!(d.inbox.left().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_between_the_last_look_and_the_send_stops_it_at_the_inbox() {
    let d = Desk::new().await;
    let rec = appointment(&d).await;
    let at = starts(&d, &rec).await;
    let id = start(&d, reminder(&rec, &at)).await;
    // Our last look passes; then, as the inbox is about to ask, the appointment moves.
    let (k, r) = (d.k.clone(), rec.clone());
    d.inbox.before_asking(move || {
        k.db()
            .write(|tx| {
                Ok(tx
                    .execute("UPDATE objects SET fields=json_set(fields,'$.starts_at',1) WHERE id=?", [&r])?)
            })
            .unwrap();
    });
    d.approve(&id, 1).await;
    d.k.clock().advance(11 * MINUTE);
    d.settle_down().await;
    let s = d.get(&id).await;
    gone_for_a_reason(&s, "changed");
    assert_eq!(d.inbox.left().len(), 0, "the inbox refused it");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_cannot_make_up_a_condition_or_change_one_after_the_yes() {
    let d = Desk::new().await;
    let rec = appointment(&d).await;
    let at = starts(&d, &rec).await;
    let agent = testkit::agent(&d.k, "agt_1");
    let plan = |step: Value| json!({ "recipient": { "name": "Asha Rao", "address": "asha@example.com", "channel": "gmail" }, "purpose": "outreach", "steps": [step] });
    // A value the record does not hold, a record that is not there, a field nobody has.
    for step in [reminder(&rec, &json!(1)), reminder("obj_nothing", &at), {
        let mut s = reminder(&rec, &json!("x"));
        s["only_while"][0]["field"] = json!("colour");
        s
    }] {
        let e = agent.call("outreach.start", plan(step)).await.unwrap_err();
        assert_eq!(e.code, chausar_kernel::Code::InvalidInput, "{e:?}");
    }
    // Written truthfully, approved, then the condition taken away: the yes no longer fits.
    let id = start(&d, reminder(&rec, &at)).await;
    let old = d.get(&id).await["steps"][0]["fingerprint"].clone();
    d.approve(&id, 1).await;
    agent.call("outreach.revise", json!({ "id": id, "step": "1", "only_while": [] })).await.unwrap();
    let s = d.get(&id).await;
    assert_eq!(s["steps"][0]["state"], "draft", "{s:#}");
    assert_ne!(s["steps"][0]["fingerprint"], old);
    let e = d
        .owner
        .call("outreach.approve", json!({ "id": id, "step": "1", "fingerprint": old }))
        .await
        .unwrap_err();
    assert!(e.message.to_lowercase().contains("changed"), "{e:?}");
    // Moving the record to a value of the agent's own makes nothing go: the message stays away.
    let id = start_to(&d, "ravi@example.com", reminder(&rec, &at)).await;
    d.approve(&id, 1).await;
    agent
        .call("objects.update", json!({ "id": rec, "fields": { "starts_at": "2026-12-17 10:31" } }))
        .await
        .ok();
    d.k.clock().advance(HOUR);
    d.settle_down().await;
    assert!(d.inbox.left().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_condition_on_the_state_a_cancelled_appointment_is_left_out() {
    let d = Desk::new().await;
    let rec = appointment(&d).await;
    let state = d.ok("objects.get", json!({ "id": rec })).await["state"].clone();
    assert_eq!(state, "scheduled");
    let mut step = reminder(&rec, &starts(&d, &rec).await);
    step["only_while"] = json!([{ "id": rec, "field": "state", "is": "scheduled", "words": "the appointment is still booked" }]);
    let id = start(&d, step).await;
    d.approve(&id, 1).await;
    d.ok("objects.move", json!({ "id": rec, "event": "cancel" })).await;
    d.k.clock().advance(11 * MINUTE);
    d.settle_down().await;
    let s = d.get(&id).await;
    gone_for_a_reason(&s, "cancelled");
    assert!(d.inbox.left().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn already_untrue_when_the_owner_says_yes_it_is_left_out_at_once_with_the_reason() {
    let d = Desk::new().await;
    let rec = appointment(&d).await;
    let at = starts(&d, &rec).await;
    let id = start(&d, reminder(&rec, &at)).await;
    let fingerprint = d.get(&id).await["steps"][0]["fingerprint"].clone();
    move_it(&d, &rec, "2026-12-18 14:00").await;
    d.ok("outreach.approve", json!({ "id": id, "step": "1", "fingerprint": fingerprint })).await;
    // No waiting: nothing was ever going to be sent, and the owner sees it now.
    let s = d.get(&id).await;
    gone_for_a_reason(&s, "changed");
    assert!(d.inbox.left().is_empty());
}
