//! Sending: approval, timing, crashes, and who may do what.

mod common;
use chausar_kernel::testkit::{self, START};
use chausar_kernel::{Actor, Code, DAY, HOUR, MINUTE, Role};
use common::{Desk, Mode, connection};
use serde_json::{Value, json};

fn codes(v: &Value) -> Vec<String> {
    v["blocks"].as_array().into_iter().flatten().map(|b| b["code"].as_str().unwrap().to_string()).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn three_approved_messages_go_out_once_each_days_apart() {
    let d = Desk::new().await;
    let id = d.start("asha@example.com").await;
    let s = d.get(&id).await;
    assert_eq!(
        (s["state"].as_str(), s["sender"].as_str()),
        (Some("needs_approval"), Some("desk@studio.example"))
    );
    d.settle_down().await;
    assert!(d.inbox.left().is_empty(), "nothing leaves without approval");
    let s = d.send_next(&id, 1).await;
    assert_eq!(s["state"], "needs_approval", "the second one needs its own approval");
    assert_eq!(s["steps"][0]["sent_at"].as_i64().unwrap() - START, 10 * MINUTE + 1, "after the undo time");
    d.send_next(&id, 2).await;
    let s = d.send_next(&id, 3).await;
    assert_eq!(s["state"], "finished");
    let left = d.inbox.left();
    assert_eq!(left.len(), 3);
    assert!(
        left.iter().all(|m| m.to == "asha@example.com" && m.from == "con_mail" && m.thread == left[0].thread)
    );
    assert!(left[1].at - left[0].at >= 2 * DAY && left[2].at - left[1].at >= 2 * DAY);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_person_approves_whatever_a_policy_says() {
    let d = Desk::new().await;
    d.ok("permissions.save", json!({ "policy": { "title": "Anything goes", "scope": { "tools": ["outreach.*", "suppression.*"] }, "rule": "allow" } })).await;
    let id = d.start("asha@example.com").await;
    let fp = d.get(&id).await["steps"][0]["fingerprint"].clone();
    let approve = json!({ "id": id, "step": "1", "fingerprint": fp });
    d.ok("suppression.add", json!({ "value": "leave@example.com", "reason": "asked" })).await;
    d.ok("outreach.hold_all", json!({ "reason": "a check" })).await;
    let who = [
        Actor::Agent { agent_id: "agt_1".into(), run_id: "run_1".into() },
        Actor::Workflow { workflow_id: "wfl_1".into(), run_id: "run_1".into(), step: None, reach: None },
        Actor::system("anything"),
        Actor::Person { device_id: "dev_1".into(), role: Role::Viewer },
    ];
    for a in who {
        let c = d.k.ctx(a.clone(), Some(&d.ws));
        for (op, i) in [
            ("outreach.approve", approve.clone()),
            ("outreach.approve_many", json!({ "messages": [approve] })),
            ("outreach.resume", json!({ "id": id })),
            ("outreach.settle", json!({ "id": id, "step": "1", "sent": false })),
            ("outreach.switch_on", json!({})),
            ("suppression.remove", json!({ "value": "leave@example.com", "reason": "x" })),
        ] {
            let e = c.call(op, i).await.expect_err(op);
            assert_eq!(e.code, Code::Denied, "{a:?} {op}: {e:?}");
        }
    }
    assert_eq!(d.get(&id).await["state"], "needs_approval");
    assert_eq!(d.ok("outreach.health", json!({})).await["breaker"]["state"], "open");
    let member = d.k.ctx(Actor::Person { device_id: "dev_2".into(), role: Role::Member }, Some(&d.ws));
    assert_eq!(
        member
            .call("suppression.remove", json!({ "value": "leave@example.com", "reason": "x" }))
            .await
            .unwrap_err()
            .code,
        Code::Denied,
        "the owner alone"
    );
    member
        .call("outreach.approve", approve)
        .await
        .expect("someone who works alongside the owner may approve");
}

#[tokio::test(flavor = "multi_thread")]
async fn editing_after_approval_voids_it_and_an_old_fingerprint_is_useless() {
    let d = Desk::new().await;
    let id = d.start("asha@example.com").await;
    let old = d.get(&id).await["steps"][0]["fingerprint"].clone();
    d.approve(&id, 1).await;
    let agent = testkit::agent(&d.k, "agt_1");
    let s = agent
        .call(
            "outreach.revise",
            json!({ "id": id, "step": "1", "text": "Hello Asha, something quite different." }),
        )
        .await
        .unwrap();
    assert_eq!(
        (s["state"].as_str(), s["steps"][0]["state"].as_str()),
        (Some("needs_approval"), Some("draft"))
    );
    assert_eq!(
        d.err("outreach.approve", json!({ "id": id, "step": "1", "fingerprint": old })).await.code,
        Code::Conflict
    );
    d.k.clock().advance(HOUR);
    d.settle_down().await;
    assert!(d.inbox.left().is_empty());
    d.send_next(&id, 1).await;
    assert_eq!(d.inbox.left()[0].text, "Hello Asha, something quite different.");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_whole_sequence_is_approved_at_once_and_any_edit_voids_all_of_it() {
    let d = Desk::new().await;
    let mut plan = d.plan("asha@example.com");
    plan["approval"] = json!("sequence");
    let s = d.ok("outreach.start", plan).await;
    let id = s["id"].as_str().unwrap();
    let s = d.ok("outreach.approve", json!({ "id": id, "fingerprint": s["fingerprint"] })).await;
    assert!(s["steps"].as_array().unwrap().iter().all(|x| x["state"] == "approved"));
    d.to_next(id).await;
    assert_eq!(d.sent(id, 1).await["state"], "active", "the rest is approved too");
    let s = d.ok("outreach.revise", json!({ "id": id, "step": "3", "working_days": 5 })).await;
    assert!(
        s["steps"].as_array().unwrap()[1..].iter().all(|x| x["state"] == "draft"),
        "a changed wait is a change"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approval_can_be_taken_back_and_runs_out() {
    let d = Desk::new().await;
    let id = d.start("asha@example.com").await;
    d.approve(&id, 1).await;
    d.k.clock().advance(9 * MINUTE);
    d.settle_down().await;
    d.ok("outreach.undo", json!({ "id": id })).await;
    d.k.clock().advance(HOUR);
    d.settle_down().await;
    assert!(d.inbox.left().is_empty());
    // Approved, then switched off for longer than the approval lasts.
    d.approve(&id, 1).await;
    d.ok("outreach.pause", json!({ "id": id })).await;
    d.k.clock().advance(5 * DAY);
    d.ok("outreach.resume", json!({ "id": id })).await;
    let s = d.until("the approval to run out", |v| v["state"] == "needs_approval", &id).await;
    assert!(s["reason"].as_str().unwrap().contains("ran out"), "{s:#}");
    assert!(d.inbox.left().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn suppression_added_after_approval_stops_it() {
    let d = Desk::new().await;
    let id = d.start("asha+garden@example.com").await;
    d.approve(&id, 1).await;
    let r =
        d.ok("suppression.add", json!({ "value": "Asha@Example.com", "reason": "Asked us to stop" })).await;
    assert_eq!(r["stopped"], 1);
    let s = d.get(&id).await;
    assert_eq!((s["state"].as_str(), s["ended_by"].as_str()), (Some("stopped"), Some("listed")));
    d.k.clock().advance(DAY);
    d.settle_down().await;
    assert!(d.inbox.left().is_empty());
    assert_eq!(d.err("outreach.start", d.plan("asha@example.com")).await.code, Code::Denied);
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_goes_when_the_do_not_contact_list_cannot_be_read() {
    let d = Desk::new().await;
    let id = d.start("asha@example.com").await;
    d.approve(&id, 1).await;
    d.k.db().write(|tx| Ok(tx.execute_batch("ALTER TABLE outreach_suppressions RENAME TO gone")?)).unwrap();
    let v = d
        .ok(
            "outreach.preflight",
            json!({ "channel": "gmail", "to": "ravi@example.com", "text": "Hello", "purpose": "service" }),
        )
        .await;
    assert_eq!((v["ok"].as_bool(), codes(&v)), (Some(false), vec!["suppression_unreadable".to_string()]));
    d.to_next(&id).await;
    d.settle_down().await;
    assert!(d.inbox.left().is_empty());
    d.k.db().write(|tx| Ok(tx.execute_batch("ALTER TABLE gone RENAME TO outreach_suppressions")?)).unwrap();
    d.to_next(&id).await;
    d.sent(&id, 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crash_while_sending_is_uncertain_and_never_sent_again() {
    let d = Desk::new().await;
    let id = d.start("asha@example.com").await;
    d.inbox.mode(Mode::Hangs);
    d.approve(&id, 1).await;
    d.to_next(&id).await;
    let inbox = d.inbox.clone();
    testkit::eventually("it to leave", || inbox.left().len() == 1).await;
    let d = d.restart().await;
    d.inbox.mode(Mode::Works);
    let s = d.until("a person to be asked", |v| v["state"] == "attention", &id).await;
    assert_eq!(s["steps"][0]["state"], "uncertain");
    assert_eq!(
        d.err(
            "outreach.approve",
            json!({ "id": id, "step": "1", "fingerprint": s["steps"][0]["fingerprint"] })
        )
        .await
        .code,
        Code::NotAllowedNow
    );
    d.k.clock().advance(30 * DAY);
    d.settle_down().await;
    let d = d.restart().await;
    d.k.clock().advance(DAY);
    d.settle_down().await;
    assert_eq!(d.inbox.left().len(), 1, "not once more, whatever happens");
    let s = d.ok("outreach.settle", json!({ "id": id, "step": "1", "sent": true })).await;
    assert_eq!(
        (s["state"].as_str(), s["steps"][0]["state"].as_str()),
        (Some("needs_approval"), Some("sent"))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn losing_track_parks_it_and_only_a_person_lets_it_go_again() {
    let d = Desk::new().await;
    let id = d.start("asha@example.com").await;
    d.inbox.mode(Mode::Loses);
    d.approve(&id, 1).await;
    d.to_next(&id).await;
    let s = d.until("a person to be asked", |v| v["state"] == "attention", &id).await;
    assert!(s["steps"][0]["receipt_id"].is_string(), "{s:#}");
    d.inbox.mode(Mode::Works);
    let s = d.ok("outreach.settle", json!({ "id": id, "step": "1", "sent": false })).await;
    assert_eq!(s["steps"][0]["state"], "draft", "it needs approving again");
    d.send_next(&id, 1).await;
    let left = d.inbox.left();
    assert_eq!(left.len(), 2);
    assert_ne!(left[0].key, left[1].key);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_service_that_is_down_is_tried_again_then_shown() {
    let d = Desk::new().await;
    let id = d.start("asha@example.com").await;
    d.inbox.mode(Mode::Unavailable);
    d.approve(&id, 1).await;
    for _ in 0..4 {
        d.to_next(&id).await;
        let was = d.get(&id).await["next_at"].clone();
        d.until("another try", |v| v["next_at"] != was, &id).await;
    }
    d.inbox.mode(Mode::Works);
    d.to_next(&id).await;
    d.sent(&id, 1).await;
    assert_eq!(d.inbox.left().len(), 1);
    assert_eq!(
        d.ok("outreach.health", json!({})).await["sent_today"],
        1,
        "tries that did not leave are not counted"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_the_inbox_would_hold_back_is_taken_back() {
    let d = Desk::new().await;
    let id = d.start("asha@example.com").await;
    d.inbox.mode(Mode::Queues);
    d.approve(&id, 1).await;
    d.to_next(&id).await;
    let now = d.k.now();
    let s = d.until("a later time", |v| v["next_at"].as_i64().is_some_and(|t| t > now + 2 * HOUR), &id).await;
    assert_eq!(s["steps"][0]["state"], "approved");
    assert_eq!(
        d.inbox.0.lock().unwrap().messages[0].state,
        "discarded",
        "the inbox must not send it by itself"
    );
    d.inbox.mode(Mode::Works);
    d.to_next(&id).await;
    d.sent(&id, 1).await;
    assert_eq!(d.inbox.left().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_follow_up_due_on_a_weekend_waits_and_keeps_its_hour_when_clocks_change() {
    let d = Desk::new().await;
    // Thursday 26 March 2026, 09:50 in London. Clocks go forward on Sunday the 29th.
    let thursday = 1_774_518_600_000;
    d.k.clock().advance(thursday - d.k.now());
    let mut plan = d.plan("asha@example.com");
    plan["timezone"] = json!("Europe/London");
    plan["steps"][1] = json!({ "after_days": 2, "text": "Hello Asha, a second note." });
    let id = d.ok("outreach.start", plan).await["id"].as_str().unwrap().to_string();
    let s = d.send_next(&id, 1).await;
    let first = s["steps"][0]["sent_at"].as_i64().unwrap();
    let s = d.approve(&id, 2).await;
    let due = s["next_at"].as_i64().unwrap();
    // Saturday moves to Monday, and 10:00 stays 10:00: an hour less than four days.
    assert_eq!(due - first, 4 * DAY - HOUR);
    d.to_next(&id).await;
    d.sent(&id, 2).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_account_is_named_kept_and_never_swapped() {
    let d = Desk::new().await;
    let client = d
        .ok("objects.create", json!({ "type": "customer", "fields": { "name": "Fern and Co" } }))
        .await["id"]
        .clone();
    let mut plan = d.plan("asha@example.com");
    plan["about"] = json!({ "type": "customer", "id": client });
    let e = d.err("outreach.start", plan.clone()).await;
    assert_eq!(e.code, Code::InvalidInput);
    assert!(e.recovery.unwrap().contains("connections.list"));
    plan["from"] = json!({ "connection_id": "con_gone" });
    assert_eq!(d.err("outreach.start", plan.clone()).await.code, Code::AuthRequired);
    plan["from"] = json!({ "connection_id": "con_wa" });
    assert_eq!(
        d.err("outreach.start", plan.clone()).await.code,
        Code::InvalidInput,
        "a phone cannot send an email"
    );
    d.inbox.0.lock().unwrap().connections.push(connection("con_fern", "gmail", "hello@fern.example"));
    assert_eq!(
        d.err("outreach.start", d.plan("ravi@example.com")).await.code,
        Code::InvalidInput,
        "two mailboxes: say which"
    );
    plan["from"] = json!({ "connection_id": "con_fern" });
    let s = d.ok("outreach.start", plan).await;
    let id = s["id"].as_str().unwrap();
    assert_eq!(s["sender"], "hello@fern.example");
    d.approve(id, 1).await;
    // The same connection signed in as somebody else: not what was approved.
    d.inbox.0.lock().unwrap().connections[2] = connection("con_fern", "gmail", "other@fern.example");
    d.to_next(id).await;
    let s = d.until("the approval to lapse", |v| v["state"] == "needs_approval", id).await;
    assert!(s["reason"].as_str().unwrap().contains("account changed"), "{s:#}");
    // Gone altogether: parked, and not sent from the other mailbox.
    d.approve(id, 1).await;
    d.inbox.0.lock().unwrap().connections.pop();
    d.to_next(id).await;
    let s = d.until("a person to be asked", |v| v["state"] == "attention", id).await;
    assert!(s["reason"].as_str().unwrap().contains("not connected"));
    assert!(d.inbox.left().is_empty());
    d.inbox.0.lock().unwrap().connections.push(connection("con_fern", "gmail", "other@fern.example"));
    d.ok("outreach.resume", json!({ "id": id })).await;
    d.to_next(id).await;
    d.sent(id, 1).await;
    assert_eq!(d.inbox.left()[0].from, "con_fern");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_inbox_that_does_not_say_which_account_is_refused() {
    let d = Desk::new().await;
    let id = d.start("asha@example.com").await;
    d.inbox.0.lock().unwrap().drops_from = true;
    d.approve(&id, 1).await;
    d.to_next(&id).await;
    d.until("a person to be asked", |v| v["state"] == "attention", &id).await;
    assert!(d.inbox.left().is_empty());
    let v = d.ok("outreach.preflight", json!({ "channel": "gmail", "to": "x@example.com", "text": "Hi", "purpose": "service", "about": { "type": "customer", "id": "c" } })).await;
    assert_eq!(codes(&v), ["sender_missing"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn one_first_message_ever_whatever_it_is_called() {
    let d = Desk::new().await;
    let id = d.start("asha@example.com").await;
    let again = d.ok("outreach.start", d.plan("Asha+again@example.com")).await;
    assert_eq!(
        (again["id"].as_str(), again["existing"].as_bool()),
        (Some(id.as_str()), Some(true)),
        "the open one comes back"
    );
    // Other words would be another message. It is not made, and the caller hears so.
    let mut words = d.plan("asha@example.com");
    words["steps"][0]["text"] = json!("Something else altogether.");
    let e = d.err("outreach.start", words.clone()).await;
    assert_eq!(e.code, Code::Conflict);
    assert_eq!(e.message, "A message to them about this is still open, so this one was not made.");
    words["if_open"] = json!("give_back");
    let open = d.ok("outreach.start", words).await;
    assert_eq!((open["id"].as_str(), open["existing"].as_bool()), (Some(id.as_str()), Some(true)));
    let mut other = d.plan("asha@example.com");
    for name in ["sales", "partnership", "something_new"] {
        other["purpose"] = json!(name);
        assert_eq!(d.err("outreach.start", other.clone()).await.code, Code::Conflict, "{name}");
    }
    d.send_next(&id, 1).await;
    d.ok("outreach.stop", json!({ "id": id })).await;
    for name in ["outreach", "sales"] {
        other["purpose"] = json!(name);
        assert_eq!(d.err("outreach.start", other.clone()).await.code, Code::Conflict, "{name}, ever");
    }
    // Never written to: stopping before anything left leaves the door open.
    let b = d.start("ravi@example.com").await;
    d.ok("outreach.stop", json!({ "id": b })).await;
    assert_ne!(d.start("ravi@example.com").await, b);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reminder_needs_something_real_behind_it_and_may_come_again() {
    let d = Desk::new().await;
    let customer =
        d.ok("objects.create", json!({ "type": "customer", "fields": { "name": "Asha Rao" } })).await["id"]
            .clone();
    let mut plan = d.plan("asha@example.com");
    plan["purpose"] = json!("payment_reminder");
    plan["about"] = json!({ "type": "customer", "id": customer });
    plan["from"] = json!({ "connection_id": "con_mail" });
    assert!(d.err("outreach.start", plan.clone()).await.message.contains("rests on"));
    for b in [
        json!({ "type": "invoice", "id": customer }),
        json!({ "type": "customer", "id": "obj_made_up" }),
        json!({ "type": "message", "id": "msg_made_up" }),
    ] {
        plan["basis"] = b;
        assert_eq!(d.err("outreach.start", plan.clone()).await.code, Code::InvalidInput);
    }
    plan["basis"] = json!({ "type": "customer", "id": customer });
    let id = d.ok("outreach.start", plan.clone()).await["id"].as_str().unwrap().to_string();
    assert_eq!(d.ok("outreach.start", plan.clone()).await["id"], json!(id), "one open at a time");
    d.send_next(&id, 1).await;
    let r = d.ok("outreach.about", json!({ "type": "customer", "id": customer })).await;
    assert_eq!(
        (r["sent"].as_u64(), r["waiting"].as_u64(), r["last_sent_on"].as_str()),
        (Some(1), Some(2), Some("2026-01-05"))
    );
    d.ok("outreach.stop", json!({ "id": id, "reason": "Paid" })).await;
    let second = d.ok("outreach.start", plan.clone()).await;
    let id2 = second["id"].as_str().unwrap();
    assert_ne!(id2, id);
    // Its first message still keeps its distance from the last one.
    d.approve(id2, 1).await;
    d.to_next(id2).await;
    let now = d.k.now();
    let s = d.until("the gap", |v| v["next_at"].as_i64().is_some_and(|t| t > now + 20 * HOUR), id2).await;
    assert!(s["reason"].as_str().unwrap().contains("recently"), "{s:#}");
    d.to_next(id2).await;
    d.sent(id2, 1).await;
    let r = d.ok("outreach.about", json!({ "type": "customer", "id": customer })).await;
    assert_eq!(
        (r["sent"].as_u64(), r["stopped"].as_u64(), r["sequences"].as_array().unwrap().len()),
        (Some(2), Some(1), 2)
    );
    // After they say stop, not even a reminder.
    d.ok("consent.record", json!({ "address": "asha@example.com", "purpose": "messages", "granted": false, "evidence": { "source": "call" } })).await;
    assert_eq!(d.get(id2).await["ended_by"], "stop");
    assert_eq!(d.err("outreach.start", plan).await.code, Code::Conflict);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_uncertain_message_counts_as_sent_about_a_record() {
    let d = Desk::new().await;
    let customer =
        d.ok("objects.create", json!({ "type": "customer", "fields": { "name": "Asha Rao" } })).await["id"]
            .clone();
    let mut plan = d.plan("asha@example.com");
    plan["about"] = json!({ "type": "customer", "id": customer });
    plan["from"] = json!({ "connection_id": "con_mail" });
    let id = d.ok("outreach.start", plan).await["id"].as_str().unwrap().to_string();
    d.inbox.mode(Mode::Loses);
    d.approve(&id, 1).await;
    d.to_next(&id).await;
    d.until("a person to be asked", |v| v["state"] == "attention", &id).await;
    let q = json!({ "type": "customer", "id": customer });
    assert_eq!(d.ok("outreach.about", q.clone()).await["sent"], 1);
    d.ok("outreach.settle", json!({ "id": id, "step": "1", "sent": false })).await;
    let r = d.ok("outreach.about", q).await;
    assert_eq!((r["sent"].as_u64(), r["last_sent_on"].as_str()), (Some(0), None));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_days_messages_are_approved_one_by_one_in_one_go() {
    let d = Desk::new().await;
    let mut ids = vec![];
    for to in ["asha@example.com", "ravi@example.com", "mina@example.com"] {
        ids.push(d.start(to).await);
    }
    let p = d.ok("outreach.prepared", json!({})).await;
    let m = p["messages"].as_array().unwrap();
    assert_eq!((p["total"].as_u64(), m.len()), (Some(3), 3), "only the next message of each");
    assert!(m.iter().all(|x| x["checks"]["ok"] == true && x["text"].as_str().unwrap().contains("garden")));
    let take =
        |i: usize| json!({ "id": m[i]["id"], "step": m[i]["step"], "fingerprint": m[i]["fingerprint"] });
    // One is edited after it was read, one gets somebody else's fingerprint.
    d.ok("outreach.revise", json!({ "id": ids[1], "step": "1", "text": "Hello Ravi, new words." })).await;
    let mut wrong = take(2);
    wrong["fingerprint"] = m[0]["fingerprint"].clone();
    let r = d.ok("outreach.approve_many", json!({ "messages": [take(0), take(1), wrong] })).await;
    let ok: Vec<bool> =
        r["results"].as_array().unwrap().iter().map(|x| x["approved"].as_bool().unwrap()).collect();
    assert_eq!((ok, r["approved"].as_u64()), (vec![true, false, false], Some(1)));
    assert_eq!(r["results"][1]["problem"]["code"], "conflict");
    assert_eq!(d.ok("outreach.prepared", json!({})).await["total"], 2);
    d.ok("outreach.skip", json!({ "id": ids[1], "step": "1" })).await;
    assert_eq!(d.ok("outreach.prepared", json!({})).await["total"], 1, "the next one is not due today");
}

#[tokio::test(flavor = "multi_thread")]
async fn limits_hold_messages_until_tomorrow_and_unset_means_unlimited() {
    let d = Desk::new().await;
    let h = d.ok("outreach.health", json!({})).await;
    assert!(h["limits"][0].as_str().unwrap().starts_with("No limit"));
    d.ok("outreach.limits_save", json!({ "daily": 1 })).await;
    let (a, b) = (d.start("asha@example.com").await, d.start("ravi@example.com").await);
    d.approve(&a, 1).await;
    d.approve(&b, 1).await;
    d.k.clock().advance(11 * MINUTE);
    testkit::eventually("one to leave", || d.inbox.left().len() == 1).await;
    d.settle_down().await;
    assert_eq!(d.inbox.left().len(), 1);
    let waiting = if d.get(&a).await["steps"][0]["state"] == "sent" { b } else { a };
    let next = d.get(&waiting).await["next_at"].as_i64().unwrap();
    assert_eq!(next, START + 14 * HOUR, "midnight in the workspace's timezone");
    d.k.clock().advance(next - d.k.now() + 1);
    d.sent(&waiting, 1).await;
    let s = d.ok("outreach.limits_save", json!({ "clear": ["daily"] })).await;
    assert!(s["daily"].is_null());
    d.ok("outreach.limits_save", json!({ "daily": 0 })).await;
    let v = d
        .ok(
            "outreach.preflight",
            json!({ "channel": "gmail", "to": "x@example.com", "text": "Hi", "purpose": "service" }),
        )
        .await;
    assert_eq!(codes(&v), ["limit_day"], "none is not the same as no limit");
}

/// One direct message through the inbox, as a person at the desk would send it.
async fn direct(d: &Desk, to: &str, key: &str) -> Result<Value, chausar_kernel::Error> {
    d.owner
        .call(
            "inbox.send",
            json!({ "to": to, "channel": "gmail", "text": "Hello, I saw your garden plans.", "purpose": "outreach", "key": key }),
        )
        .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_send_the_service_refused_does_not_use_up_the_daily_limit() {
    let d = Desk::new().await;
    d.ok("outreach.limits_save", json!({ "daily": 1 })).await;
    d.inbox.mode(Mode::Unavailable);
    let e = direct(&d, "asha@example.com", "k1").await.unwrap_err();
    assert_eq!(e.code, Code::Unavailable, "the service said no, clearly");
    // The place is still there, for anyone, and for the same words again.
    assert_eq!(d.ok("outreach.health", json!({})).await["sent_today"], 0, "nothing went");
    d.inbox.mode(Mode::Works);
    direct(&d, "ravi@example.com", "k2").await.expect("the refused one took no place");
    assert_eq!(d.inbox.left().len(), 1);
    // And now the day is full.
    let e = direct(&d, "meera@example.com", "k3").await.unwrap_err();
    assert_eq!(e.code, Code::Denied, "{e:?}");
    assert!(e.data.unwrap()["blocks"].to_string().contains("limit_day"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_send_whose_outcome_is_uncertain_still_uses_the_daily_limit() {
    let d = Desk::new().await;
    d.ok("outreach.limits_save", json!({ "daily": 1 })).await;
    d.inbox.mode(Mode::Loses);
    let e = direct(&d, "asha@example.com", "k1").await.unwrap_err();
    assert_eq!(e.code, Code::Uncertain);
    d.inbox.mode(Mode::Works);
    let e = direct(&d, "ravi@example.com", "k2").await.unwrap_err();
    assert_eq!(e.code, Code::Denied, "it may have gone, so its place is taken: {e:?}");
    assert!(e.data.unwrap()["blocks"].to_string().contains("limit_day"));
    // A refusal after an unclear try of the same words does not give the place back either.
    d.inbox.mode(Mode::Unavailable);
    direct(&d, "asha@example.com", "k1b").await.unwrap_err();
    assert_eq!(d.ok("outreach.health", json!({})).await["sent_today"], 1);
}
