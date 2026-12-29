//! Context pressure and explicit recovery on fictional local accounts.
mod common;
use chausar_kernel::{Code, NewEvent, job, testkit};
use chausar_providers::ProviderHub;
use chausar_providers::runtime::{Capabilities, Runtime, Usage};
use chausar_providers::testkit::{PROVIDER, Scripted, Step, answer, call};
use common::*;
use serde_json::{Value, json};

const SUMMARY: &str = "You keep the memory";
const OLD: &str = "Use indigo thread.";
const LATEST: &str = "Prepare a quote for 20 dresses. Do not send it.";
const CHANGE: &str = "Change the quantity to 15. Keep the other instructions.";

async fn ask(d: &Desk, chat: &str, words: &str) {
    let sent = d.say(chat, words).await;
    d.until(&text(&sent, "run_id"), "done").await;
}

async fn meter(d: &Desk, chat: &str) -> Value {
    d.ok("conversations.context", json!({"id":chat})).await
}

#[tokio::test(flavor = "multi_thread")]
async fn stateless_pressure_counts_only_new_text_and_keeps_the_latest_request_on_failure() {
    for usable in [true, false] {
        let d = Desk::new(Scripted::replying(move |s| {
            vec![answer(if s.system.contains(SUMMARY) { if usable { OLD } else { "" } } else { "Recorded." })]
        }))
        .await;
        d.brain.can(Capabilities { sessions: false, compact: false, ..d.brain.capabilities() });
        d.brain.uses(Usage {
            context_tokens: Some(12_000),
            context_window: Some(16_000),
            ..Default::default()
        });
        let chat = d.chat().await;
        ask(&d, &chat, &OLD.repeat(1100)).await;
        ask(&d, &chat, "Add a green trim.").await;
        let view = meter(&d, &chat).await;
        assert_eq!(view["agents"][0]["percent"], 75);
        assert_eq!(view["agents"][0]["session"], false);
        assert_eq!(d.brain.seen().len(), 2, "replayed history must not count twice");

        let large = LATEST.repeat(100);
        ask(&d, &chat, &large).await;
        let seen = d.brain.seen();
        assert_eq!(seen.len(), 4);
        assert!(seen[2].system.contains(SUMMARY));
        assert!(seen[2].text().contains(OLD));
        assert!(!seen[2].text().contains(LATEST));
        assert!(seen[2].tools.is_empty() && seen[2].session.is_none());
        assert!(seen[3].text().contains(&large));
        let view = meter(&d, &chat).await;
        if usable {
            assert_eq!(view["summary"], OLD);
            assert!(seen[3].history.iter().any(|m| m.text.contains(OLD)));
        } else {
            assert!(view["summary"].is_null());
            assert!(seen[3].history.iter().any(|m| m.text.contains(&OLD.repeat(100))));
            assert_eq!(view["can_compact_now"], true);
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stale_meter_cannot_send_history_to_a_replacement_account() {
    let d = Desk::new(Scripted::echo()).await;
    let chat = d.chat().await;
    ask(&d, &chat, OLD).await;
    ask(&d, &chat, LATEST).await;
    let old = text(&meter(&d, &chat).await, "idle_revision");
    let replacement = Scripted::new([answer(OLD)]);
    d.k.ext::<ProviderHub>().unwrap().add(PROVIDER, "New account", replacement.clone());
    let stale = json!({"id":chat, "idle_revision":old});
    assert_eq!(d.call("conversations.compact_now", stale).await.unwrap_err().code, Code::Conflict);
    let stale = json!({"id":chat,"when_idle":true, "idle_revision":old});
    assert_eq!(d.call("conversations.compact", stale).await.unwrap_err().code, Code::Conflict);
    let current = meter(&d, &chat).await;
    assert!(current["agents"][0]["percent"].is_null());
    assert_eq!(current["agents"][0]["compact_next"], false);
    assert!(replacement.seen().is_empty());
    let revision = text(&current, "idle_revision");
    assert_ne!(old, revision);
    d.ok("conversations.compact_now", json!({"id":chat,"idle_revision":revision})).await;
    assert_eq!(replacement.seen().len(), 1);
    assert_eq!(meter(&d, &chat).await["summary"], OLD);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_exhausted_run_keeps_its_place_without_charging_for_an_unusable_summary() {
    let d = Desk::new(Scripted::new([answer("Recorded.")])).await;
    let chat = d.chat().await;
    let agent = id(&d.lead().await);
    d.ok("agents.update", json!({"id":agent,"budget":{"tool_calls":1}})).await;
    ask(&d, &chat, OLD).await;
    d.brain.then([
        call("fixture.note", json!({"text":"first"})),
        call("fixture.note", json!({"text":"second"})),
        Step::Hang,
    ]);
    let run = text(&d.say(&chat, LATEST).await, "run_id");
    d.until(&run, "over_budget").await;
    let view = meter(&d, &chat).await;
    assert_eq!(view["summary_paused"], true);
    assert_eq!(view["can_compact_now"], false);
    assert_eq!(view["can_compact"], false);
    assert!(view["idle_revision"].is_null());
    for (op, input) in [
        ("conversations.compact_now", json!({"id":chat})),
        ("conversations.compact", json!({"id":chat,"when_idle":true})),
        ("conversations.compact", json!({"id":chat})),
    ] {
        assert_eq!(d.call(op, input).await.unwrap_err().code, Code::Conflict);
    }
    assert_eq!(d.noted(), 1);
    assert_eq!(d.brain.seen().len(), 2);
    d.brain.then([answer("Ready for review.")]);
    d.ok("runs.resume", json!({"id":run,"note":CHANGE,"budget":{"tool_calls":2}})).await;
    d.until(&run, "done").await;
    assert!(d.heard().contains(CHANGE));
    assert_eq!(d.noted(), 1);
    assert_eq!(d.brain.compactions(), 0);
    let after = meter(&d, &chat).await;
    assert_eq!(after["summary_paused"], false);
    assert_eq!(after["can_compact_now"], true);
    assert_eq!(after["agents"][0]["compact_next"], false);
}

#[tokio::test(flavor = "multi_thread")]
async fn separate_idle_summary_waits_for_a_capped_reply_and_keeps_its_entire_corrected_request() {
    let d = Desk::new(Scripted::new([answer("Recorded.")])).await;
    let chat = d.chat().await;
    d.ok("agents.update", json!({"id":d.lead().await["id"],"budget":{"turns":1}})).await;
    ask(&d, &chat, OLD).await;
    d.brain.then([Step::AwaitSteer, answer("Updated.")]).then([answer(OLD)]);
    let run = text(&d.say(&chat, LATEST).await, "run_id");
    d.turns(2).await;
    let view = meter(&d, &chat).await;
    assert_eq!(view["can_compact_now"], false);
    assert_eq!(view["can_compact"], false);
    assert!(view["agents"][0]["summary_limit"].is_string());
    let revision = text(&view, "idle_revision");
    let command = json!({"id":chat,"when_idle":true,"idle_revision":revision});
    for _ in 0..2 {
        assert_eq!(d.ok("conversations.compact", command.clone()).await["queued"], true);
    }
    assert!(meter(&d, &chat).await["idle_revision"].is_null());
    assert_eq!(d.brain.seen().len(), 2);
    d.ok("messages.send", json!({"conversation_id":chat,"text":CHANGE,"mode":"steer"})).await;
    d.until(&run, "done").await;
    wait_summary(&d, job::JobState::Done).await;
    let seen = d.brain.seen();
    assert_eq!(seen.len(), 3);
    assert!(seen[2].system.contains(SUMMARY) && seen[2].text().contains(OLD));
    assert!(!seen[2].text().contains(LATEST) && !seen[2].text().contains(CHANGE));
    assert_eq!(meter(&d, &chat).await["messages_summarised"], 2);
    assert_eq!(d.brain.compactions(), 0);
    d.brain.then([answer("Still a draft.")]);
    ask(&d, &chat, "Check the draft.").await;
    let next = d.brain.last().unwrap();
    for text in [OLD, LATEST, CHANGE] {
        assert!(next.history.iter().any(|m| m.text.contains(text)), "{text}");
    }
}

async fn wait_summary(d: &Desk, state: job::JobState) {
    testkit::eventually("idle summary finished", || {
        d.k.db()
            .read(|db| {
                let id: String =
                    db.query_row("SELECT id FROM jobs WHERE kind='agents.compact_chat'", [], |row| {
                        row.get(0)
                    })?;
                Ok(job::get(db, &id)?.state == state)
            })
            .unwrap()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_revoked_then_restored_grant_cancels_a_reviewed_request_behind_an_approval() {
    let d = Desk::new(Scripted::new([answer("Recorded.")])).await;
    let chat = d.chat().await;
    ask(&d, &chat, OLD).await;
    d.brain.then([call("fixture.send", json!({"to":"Asha"})), answer("Please review.")]);
    let run = text(&d.say(&chat, "Review delivery.").await, "run_id");
    d.until(&run, "waiting").await;
    let approval = id(&d.ok("approvals.list", json!({})).await[0]);
    let revision = text(&meter(&d, &chat).await, "idle_revision");
    let command = json!({"id":chat,"when_idle":true,"idle_revision":revision});
    assert_eq!(d.ok("conversations.compact", command).await["queued"], true);
    wait_summary(&d, job::JobState::Waiting).await;
    // The test provider remains usable on the same client. The intervening
    // revocation alone must invalidate what the meter offered.
    let ws = testkit::first_workspace(&d.k);
    d.k.db()
        .write(|tx| {
            tx.emit(NewEvent::new(&ws, "providers", "access_revoked", PROVIDER, json!({})))?;
            Ok(())
        })
        .unwrap();
    d.brain.then([answer("No delivery.")]);
    d.ok(
        "approvals.answer",
        json!({"id":approval,"seen":testkit::seen(&approval),"approve":false,"note":"No delivery."}),
    )
    .await;
    d.until(&run, "done").await;
    wait_summary(&d, job::JobState::Failed).await;
    assert_eq!(d.brain.seen().len(), 3);
    assert_eq!(d.world.sent.load(std::sync::atomic::Ordering::SeqCst), 0);
    let view = meter(&d, &chat).await;
    assert_eq!(view["agents"][0]["compact_next"], false);
    assert!(view["summary"].is_null());
    assert_ne!(text(&view, "idle_revision"), revision);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_manual_idle_request_suppresses_the_background_attempt_even_if_the_answer_is_empty() {
    let d = Desk::new(Scripted::new([answer("Recorded.")])).await;
    let agent = d.review_agent().await;
    d.allow_reviews(&agent, 10, false).await;
    let chat = d.chat().await;
    ask(&d, &chat, &OLD.repeat(1100)).await;
    d.brain.uses(Usage { context_tokens: Some(14_000), context_window: Some(16_000), ..Default::default() });
    d.brain.then([Step::AwaitSteer, answer("Ready.")]).then([answer("")]);
    let run = text(&d.say(&chat, LATEST).await, "run_id");
    d.turns(2).await;
    let revision = text(&meter(&d, &chat).await, "idle_revision");
    let command = json!({"id":chat,"when_idle":true,"idle_revision":revision});
    assert_eq!(d.ok("conversations.compact", command).await["queued"], true);
    d.ok("messages.send", json!({"conversation_id":chat,"text":CHANGE,"mode":"steer"})).await;
    d.until(&run, "done").await;
    wait_summary(&d, job::JobState::Failed).await;
    assert_eq!(d.brain.seen().len(), 3);
    let automatic = d
        .k
        .db()
        .read(|db| Ok(db.prepare("SELECT 1 FROM jobs WHERE kind='agents.background_summary'")?.exists([])?))
        .unwrap();
    assert!(!automatic);
    let view = meter(&d, &chat).await;
    assert!(view["summary"].is_null());
    assert_eq!(view["can_compact_now"], true);
}
