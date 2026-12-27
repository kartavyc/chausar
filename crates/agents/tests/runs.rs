//! Work that survives restarts, waits for what it needs and stops where it should.
mod common;
use chausar_kernel::testkit::{START, eventually};
use chausar_kernel::{Code, Error, MINUTE};
use chausar_providers::runtime::Usage;
use chausar_providers::testkit::{Scripted, Step, answer, call, fail, say};
use common::*;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;

#[tokio::test(flavor = "multi_thread")]
async fn a_crash_in_the_middle_continues_without_repeating_what_was_done() {
    let note = || call("fixture.note", json!({ "text": "ring the plumber" }));
    let d = Desk::new(Scripted::new([say("On it."), note(), Step::Hang])).await;
    d.brain.then([note(), call("fixture.note", json!({ "text": "a new one" })), answer("All noted.")]);
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Note that I must ring the plumber").await, "run_id");
    let world = d.world.clone();
    eventually("the first note", || world.noted.load(Ordering::SeqCst) == 1).await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    let d = d.crash().await;
    let r = d.until(&run, "done").await;
    assert_eq!(r["result"], "All noted.");
    assert_eq!(d.world.noted.load(Ordering::SeqCst), 2, "the finished call was answered from the record");
    let heard = d.heard();
    assert!(heard.contains("Note that I must ring the plumber"), "asked again: {heard}");
    assert!(heard.contains("Already finished, do not repeat:") && heard.contains("fixture.note"), "{heard}");
    let last = d.brain.last().expect("a turn");
    let saved = last.results[0].as_ref().expect("the saved result").as_str().expect("marked text");
    assert!(saved.starts_with("<outside") && saved.contains("ring the plumber"), "{saved}");
    let said = d.said(&conv).await;
    assert_eq!(said.iter().filter(|s| s.starts_with("owner:")).count(), 1, "{said:?}");
    assert!(said.iter().any(|s| s.contains("On it.")), "what was said before stays: {said:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_orderly_restart_continues_too() {
    let d = Desk::new(Scripted::new([say("Working."), Step::Hang])).await;
    d.brain.then([answer("Finished after the restart.")]);
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Take your time").await, "run_id");
    d.turns(1).await;
    let d = d.restart().await;
    assert_eq!(d.until(&run, "done").await["result"], "Finished after the restart.");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_outside_action_cut_off_in_the_middle_is_never_repeated() {
    let d = Desk::new(Scripted::new([call("fixture.slow_send", json!({ "to": "asha" }))])).await;
    d.brain.then([call("fixture.slow_send", json!({ "to": "asha" })), answer("I could not confirm it.")]);
    let lead = d.lead().await;
    d.ok("agents.update", json!({ "id": lead["id"], "autonomy": "autonomous" })).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Send it").await, "run_id");
    let world = d.world.clone();
    eventually("the send", || world.sent.load(Ordering::SeqCst) == 1).await;
    let d = d.crash().await;
    d.until(&run, "done").await;
    assert_eq!(d.world.sent.load(Ordering::SeqCst), 1);
    let e = d.brain.last().expect("a turn").results[0].clone().expect_err("refused");
    assert_eq!(e.code, Code::Uncertain, "{e:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approval_is_asked_once_and_the_agent_carries_on_when_it_is_answered() {
    let d = Desk::new(Scripted::new([
        call("fixture.send", json!({ "to": "asha" })),
        answer("I have asked you."),
    ]))
    .await;
    d.brain.then([answer("It is sent.")]);
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Tell Asha we are ready").await, "run_id");
    let r = d.until(&run, "waiting").await;
    assert_eq!(r["waiting"][0]["kind"], "approval", "{r:#}");
    assert_eq!(d.world.sent.load(Ordering::SeqCst), 0);
    let told = d.brain.last().expect("a turn").results[0].clone().expect("readable, not an error");
    assert_eq!(told["status"], "waiting_for_owner");

    // It survives a restart while waiting.
    let d = d.restart().await;
    let pending = d.ok("approvals.list", json!({})).await;
    let a = id(&pending[0]);
    d.ok(
        "approvals.answer",
        json!({ "id": a, "seen": chausar_kernel::testkit::seen(&a), "approve": true, "note": "go ahead" }),
    )
    .await;
    let r = d.until(&run, "done").await;
    assert_eq!(r["result"], "It is sent.");
    assert_eq!(d.world.sent.load(Ordering::SeqCst), 1);
    let heard = d.heard();
    assert!(
        heard.contains("The owner said yes") && heard.contains("go ahead") && heard.contains("sent_to"),
        "{heard}"
    );
    let calls = d.ok("runs.calls", json!({ "id": run })).await;
    assert_eq!(calls[0]["state"], "done", "{calls:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_is_heard_and_nothing_happens() {
    let d = Desk::new(Scripted::new([call("fixture.send", json!({ "to": "asha" })), answer("Asked.")])).await;
    d.brain.then([answer("Understood, I will not send it.")]);
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Tell Asha").await, "run_id");
    d.until(&run, "waiting").await;
    let a = id(&d.ok("approvals.list", json!({})).await[0]);
    d.ok(
        "approvals.answer",
        json!({ "id": a, "seen": chausar_kernel::testkit::seen(&a), "approve": false, "note": "not today" }),
    )
    .await;
    d.until(&run, "done").await;
    assert!(d.heard().contains("The owner said no") && d.heard().contains("not today"), "{}", d.heard());
    assert_eq!(d.world.sent.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn it_waits_for_a_connection_and_for_a_time() {
    let d = Desk::new(Scripted::new([call("fixture.needs", json!({})), answer("Please connect it.")])).await;
    d.brain.then([
        call("runs.wait", json!({ "minutes": 30, "what": "the export to be ready" })),
        answer("I will look again later."),
    ]);
    d.brain.then([answer("Here it is.")]);
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Get my notes").await, "run_id");
    let r = d.until(&run, "waiting").await;
    assert_eq!(r["waiting"][0]["kind"], "connection");
    tokio::time::sleep(std::time::Duration::from_millis(200)).await; // the watcher goes to sleep
    d.k.db().write(|tx| tx.wake_jobs("connection:notes")).expect("wakes");
    d.turns(2).await;
    assert!(d.heard().contains("notes is connected now"), "{}", d.heard());
    let r = d.until(&run, "waiting").await;
    assert_eq!(r["waiting"][0]["until"], START + 30 * MINUTE);
    d.clock.advance(31 * MINUTE);
    assert_eq!(d.until(&run, "done").await["result"], "Here it is.");
    assert!(d.heard().contains("the export to be ready"), "{}", d.heard());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_usage_limit_is_waited_out_and_a_lost_sign_in_is_asked_for() {
    let limited = Error::new(Code::RateLimited, "Scripted has reached its limit.")
        .data(json!({ "retry_at": START + 60 * MINUTE }));
    let d = Desk::new(Scripted::new([Step::Fail(limited)])).await;
    d.brain.then([fail(Code::AuthRequired, "Sign in to Scripted again.")]);
    d.brain.then([answer("Back again.")]);
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Hello").await, "run_id");
    let r = d.until(&run, "waiting").await;
    assert_eq!(
        (r["waiting"][0]["kind"].as_str(), r["waiting"][0]["until"].as_i64()),
        (Some("provider"), Some(START + 60 * MINUTE))
    );
    d.clock.advance(61 * MINUTE);
    d.turns(2).await;
    let r = d.until(&run, "waiting").await;
    assert_eq!(r["waiting"][0]["until"], Value::Null, "a sign-in has no time limit");
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    d.k.db().write(|tx| tx.wake_jobs("provider:scripted")).expect("wakes");
    d.until(&run, "done").await;
    assert!(d.heard().contains("Hello"), "the question is not lost: {}", d.heard());
}

#[tokio::test(flavor = "multi_thread")]
async fn limits_are_enforced_and_can_be_raised() {
    let d = Desk::new(Scripted::replying(|_| {
        vec![call("runs.wait", json!({ "minutes": 1, "what": "more" })), answer("Still going.")]
    }))
    .await;
    d.brain.uses(Usage { input_tokens: 400, output_tokens: 100, ..Default::default() });
    let lead = d.lead().await;
    d.ok("agents.update", json!({ "id": lead["id"], "budget": { "tokens": 900 } })).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Keep going").await, "run_id");
    for turn in 1..=2 {
        d.turns(turn).await;
        d.until(&run, "waiting").await;
        d.clock.advance(2 * MINUTE);
    }
    let r = d.until(&run, "over_budget").await;
    assert_eq!(r["used"]["turns"], 2, "the third turn never started");
    assert_eq!(r["error"]["code"], "budget_exceeded");
    let e = d.call("runs.resume", json!({ "id": run })).await.expect_err("needs a new limit");
    assert_eq!(e.code, Code::InvalidInput);
    d.ok("runs.resume", json!({ "id": run, "budget": { "tokens": 1200 } })).await;
    d.turns(3).await;
    d.until(&run, "waiting").await;
    d.clock.advance(2 * MINUTE);
    d.until(&run, "over_budget").await;
    assert_eq!(d.brain.seen().len(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_can_join_the_work_in_progress() {
    let d =
        Desk::new(Scripted::new([say("Starting on red."), Step::AwaitSteer, answer("Done in blue.")])).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Paint it red").await, "run_id");
    d.turns(1).await;
    // The turn has begun; its first words are written down a moment later on a busy computer.
    for _ in 0..200 {
        if d.said(&conv).await.iter().any(|x| x.contains("Starting on red")) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let sent = d
        .ok("messages.send", json!({ "conversation_id": conv, "text": "Make it blue", "mode": "steer" }))
        .await;
    assert_eq!((sent["delivery"].as_str(), sent["run_id"].as_str()), (Some("steered"), Some(run.as_str())));
    d.until(&run, "done").await;
    assert_eq!(d.brain.seen().len(), 1, "the same turn");
    assert!(
        d.brain.last().expect("a turn").steered.iter().any(|i| format!("{i:?}").contains("Make it blue"))
    );
    let said = d.said(&conv).await;
    let at = |s: &str| said.iter().position(|x| x.contains(s)).unwrap_or_else(|| panic!("{s} in {said:?}"));
    assert!(
        at("Starting on red") < at("Make it blue") && at("Make it blue") < at("Done in blue"),
        "{said:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_ends_the_turn_and_withdraws_requests() {
    let d = Desk::new(Scripted::new([call("fixture.send", json!({ "to": "x" })), Step::Hang])).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Go").await, "run_id");
    let k = d.k.clone();
    eventually("a request", || {
        k.db()
            .read(|c| Ok(c.query_row("SELECT count(*) FROM approvals", [], |r| r.get::<_, i64>(0))?))
            .unwrap_or(0)
            == 1
    })
    .await;
    d.ok("runs.stop", json!({ "conversation_id": conv })).await;
    d.until(&run, "stopped").await;
    let state: String =
        d.k.db().read(|c| Ok(c.query_row("SELECT state FROM approvals", [], |r| r.get(0))?)).expect("one");
    assert_eq!(state, "withdrawn");
    // The next message starts fresh.
    d.brain.then([answer("Hello again.")]);
    let again = text(&d.say(&conv, "Hi").await, "run_id");
    d.until(&again, "done").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_outlives_a_crash_but_never_the_work_it_was_for() {
    // The owner answers while the turn that asked is still going.
    let d = Desk::new(Scripted::new([
        call("fixture.send", json!({ "to": "asha" })),
        Step::Pause(std::time::Duration::from_millis(400)),
        answer("I asked."),
    ]))
    .await;
    d.brain.then([answer("It is sent.")]);
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Tell Asha").await, "run_id");
    let mut asked = json!([]);
    for _ in 0..200 {
        asked = d.ok("approvals.list", json!({})).await;
        if asked[0].is_object() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    d.ok("approvals.answer", json!({ "id": asked[0]["id"], "seen": chausar_kernel::testkit::seen(&asked[0]["id"]), "approve": true })).await;
    assert_eq!(d.until(&run, "done").await["result"], "It is sent.");
    assert_eq!(d.world.sent.load(Ordering::SeqCst), 1);

    // Only the request was saved before the power went; the run learns of it from its event.
    let d = Desk::new(Scripted::new([Step::Hang])).await;
    d.brain.then([Step::Hang]);
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Wait").await, "run_id");
    d.turns(1).await;
    let lead = d.lead().await;
    let me = d.owner().with_actor(chausar_kernel::Actor::Agent { agent_id: id(&lead), run_id: run.clone() });
    let e = me.call("fixture.send", json!({ "to": "ravi" })).await.expect_err("asks");
    assert_eq!(e.code, Code::ApprovalRequired);
    let k = d.k.clone();
    let holds = |n: i64| {
        let k = k.clone();
        move || {
            k.db()
                .read(|c| {
                    let q = "SELECT count(*) FROM run_waits WHERE kind='approval' AND state='open'";
                    Ok(c.query_row(q, [], |r| r.get::<_, i64>(0))?)
                })
                .unwrap_or(-1)
                == n
        }
    };
    eventually("the wait", holds(1)).await;
    // A request made just as the work is stopped is withdrawn, not left to act later.
    d.ok("runs.stop", json!({ "id": run })).await;
    let e = me.call("fixture.send", json!({ "to": "meera" })).await.expect_err("asks");
    assert_eq!(e.code, Code::ApprovalRequired);
    let k = d.k.clone();
    eventually("both withdrawn", move || {
        k.db()
            .read(|c| {
                let q = "SELECT count(*) FROM approvals WHERE state='withdrawn'";
                Ok(c.query_row(q, [], |r| r.get::<_, i64>(0))?)
            })
            .unwrap_or(0)
            == 2
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_unread_copy_of_a_correction_runs_next_and_stop_keeps_it_stopped() {
    for stop in [false, true] {
        let after = if stop { Step::Hang } else { Step::Pause(std::time::Duration::from_millis(500)) };
        let d = Desk::new(Scripted::new([Step::AwaitSteer, after, answer("First done.")])).await;
        d.brain.then([answer("Second done.")]);
        let conv = d.chat().await;
        let run = text(&d.say(&conv, "Paint it").await, "run_id");
        d.turns(1).await;
        let correction = json!({"conversation_id": conv, "text": "Make it blue", "mode": "steer"});
        let first = d.ok("messages.send", correction.clone()).await;
        let second = d.ok("messages.send", correction).await;
        assert_eq!(first["delivery"], "steered");
        assert_eq!(second["delivery"], "steered");
        assert_ne!(first["message_id"], second["message_id"]);
        eventually("the first correction", || d.brain.last().is_some_and(|t| t.steered.len() == 1)).await;
        if stop {
            d.ok("runs.stop", json!({ "conversation_id": conv })).await;
            d.until(&run, "stopped").await;
            let fresh = text(&d.say(&conv, "Start fresh").await, "run_id");
            d.until(&fresh, "done").await;
            assert_ne!(run, fresh);
            assert_eq!(d.brain.seen().iter().filter(|t| t.run_id == run).count(), 1);
        } else {
            d.until(&run, "done").await;
            let seen = d.brain.seen();
            assert_eq!(seen.len(), 2);
            assert_eq!(seen[1].text().matches("Make it blue").count(), 1);
            let delivered = |m: &Value| {
                d.k.db()
                    .read(|c| {
                        Ok(c.query_row(
                            "SELECT turn FROM run_inputs WHERE run_id=? AND ref=?",
                            [&run, &text(m, "message_id")],
                            |row| row.get::<_, i64>(0),
                        )?)
                    })
                    .expect("a delivered correction")
            };
            assert_eq!((delivered(&first), delivered(&second)), (1, 2));
        }
    }
}
