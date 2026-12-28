//! The explicit composer command is durable work of its own, without a chat message.
mod common;

use chausar_kernel::{Clock, job, testkit};
use chausar_providers::runtime::{Capabilities, Runtime};
use chausar_providers::testkit::{Scripted, Step, answer, call};
use common::*;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

const SUMMARY: &str = "The sample leaflet has an amber lining.";
const FIRST: &str = "Put an amber lining on the sample leaflet.";

async fn desk(previous: Option<Desk>) -> Desk {
    let (home, clock, brain, world) = if let Some(Desk { k, home, clock, brain, world }) = previous {
        k.shutdown().await;
        (home, clock, brain, world)
    } else {
        let brain = Scripted::replying(|_| vec![answer("Recorded.")]);
        brain.can(Capabilities { sessions: false, compact: false, ..brain.capabilities() });
        (testkit::temp_home(), Clock::manual(testkit::START), brain, Arc::new(World::default()))
    };
    let mut modules = modules(&brain, &world);
    modules.push(Box::new(chausar_server::ServerModule::default()));
    let k = testkit::open(home.clone(), clock.clone(), modules);
    k.start().await.unwrap();
    Desk { k, home, clock, brain, world }
}

async fn chat() -> (Desk, String) {
    let d = desk(None).await;
    let chat = d.chat().await;
    let sent = d.say(&chat, FIRST).await;
    d.until(&text(&sent, "run_id"), "done").await;
    (d, chat)
}

fn command_job(d: &Desk, chat: &str) -> String {
    d.k.db()
        .read(|db| {
            Ok(db.query_row(
                "SELECT id FROM jobs WHERE kind='agents.compact_chat' AND payload->>'$.chat'=?",
                [chat],
                |row| row.get(0),
            )?)
        })
        .expect("one compact request")
}

async fn wait_job(d: &Desk, id: &str, state: job::JobState) {
    testkit::eventually("compact job state", || {
        d.k.db().read(|db| Ok(job::get(db, id)?.state == state)).unwrap()
    })
    .await;
}

async fn restart_with_waiting_command(revoke: bool) {
    let (d, chat) = chat().await;
    let ws = testkit::first_workspace(&d.k);
    d.k.db().write(|tx| {
        tx.execute(
            "INSERT INTO devices(id,name,role,token_hash,created_at) VALUES('sample-owner','Sample owner','owner','synthetic',0)",
            [],
        )?;
        Ok(())
    }).unwrap();
    d.brain.then([call("fixture.send", json!({"to":"Rhea"})), answer("Please review.")]);
    let run = text(&d.say(&chat, "Review the sample binding.").await, "run_id");
    d.until(&run, "waiting").await;
    let approval = id(&d.ok("approvals.list", json!({})).await[0]);
    let device = d.owner().with_device(Some("sample-owner"), true).with_remote_origin(true);
    let input = json!({"id":chat,"when_idle":true});
    for _ in 0..2 {
        assert_eq!(device.call("conversations.compact", input.clone()).await.unwrap()["queued"], true);
    }
    drop(device);
    let job = command_job(&d, &chat);
    wait_job(&d, &job, job::JobState::Waiting).await;
    assert_eq!(d.brain.seen().len(), 2);
    if revoke {
        d.k.db()
            .write(|tx| {
                tx.execute("UPDATE devices SET revoked_at=? WHERE id='sample-owner'", [tx.now])?;
                Ok(())
            })
            .unwrap();
    }
    let d = desk(Some(d)).await;
    assert_eq!(testkit::first_workspace(&d.k), ws);
    d.brain.then([answer("The binding review is complete.")]);
    d.brain.then([answer(SUMMARY)]);
    d.ok("approvals.answer", json!({"id":approval,"seen":testkit::seen(&approval),"approve":false})).await;
    d.until(&run, "done").await;
    wait_job(&d, &job, if revoke { job::JobState::Failed } else { job::JobState::Done }).await;

    let context = d.ok("conversations.context", json!({"id":chat})).await;
    let seen = d.brain.seen();
    assert_eq!(context["agents"][0]["compact_next"], false);
    assert_eq!(seen.len(), if revoke { 3 } else { 4 });
    if revoke {
        assert!(context["summary"].is_null());
    } else {
        assert_eq!(context["summary"], SUMMARY);
        assert!(seen[3].text().contains(FIRST));
        assert!(!seen[3].text().contains("Review the sample binding."));
        assert!(seen[3].session.is_none() && seen[3].tools.is_empty());
    }
    assert!(!d.said(&chat).await.join("\n").contains("/compact"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_runs_once_after_the_waiting_reply_finishes_across_restart() {
    restart_with_waiting_command(false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_revoked_device_cannot_shorten_a_chat_after_restart() {
    restart_with_waiting_command(true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unusable_summary_releases_separate_pending_prompts_in_order() {
    let (d, chat) = chat().await;
    d.brain.then([Step::Pause(Duration::from_secs(2)), answer("Sample stock checked.")]);
    d.brain.then([answer("")]);
    let sent = d.say(&chat, "Check the sample stock.").await;
    d.turns(2).await;
    assert_eq!(d.run(&text(&sent, "run_id")).await["state"], "working");
    for words in ["Check the sample dimensions.", "Check the sample price."] {
        let sent = d.ok("messages.send", json!({"conversation_id":chat,"text":words,"mode":"queue"})).await;
        assert_eq!(sent["delivery"], "queued");
    }
    assert_eq!(d.ok("conversations.compact", json!({"id":chat,"when_idle":true})).await["queued"], true);
    let job = command_job(&d, &chat);
    wait_job(&d, &job, job::JobState::Failed).await;
    d.turns(5).await;
    let seen = d.brain.seen();
    assert_eq!(seen.len(), 5);
    assert!(seen[2].text().contains("Write the new summary of all of it."));
    assert!(!seen[2].text().contains("Check the sample dimensions."));
    assert!(seen[3].text().contains("Check the sample dimensions."));
    assert!(seen[4].text().contains("Check the sample price."));
    assert!(d.ok("conversations.context", json!({"id":chat})).await["summary"].is_null());
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_the_reply_cancels_the_waiting_compact_request() {
    let (d, chat) = chat().await;
    d.brain.then([Step::Hang]);
    let run = text(&d.say(&chat, "Check the sample box.").await, "run_id");
    d.turns(2).await;
    assert_eq!(d.ok("conversations.compact", json!({"id":chat,"when_idle":true})).await["queued"], true);
    let job = command_job(&d, &chat);
    wait_job(&d, &job, job::JobState::Waiting).await;
    d.ok("runs.stop", json!({"id":run})).await;
    wait_job(&d, &job, job::JobState::Cancelled).await;
    assert_eq!(d.brain.seen().len(), 2);
    assert!(d.ok("conversations.context", json!({"id":chat})).await["summary"].is_null());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_native_session_shortens_without_a_summary_turn_or_a_followup() {
    let d =
        Desk::new(Scripted::new([Step::Pause(Duration::from_secs(2)), answer("Sample box checked.")])).await;
    let chat = d.chat().await;
    let sent = d.say(&chat, "Check the sample box.").await;
    d.turns(1).await;
    let input = json!({"id":chat,"when_idle":true});
    assert_eq!(d.ok("conversations.compact", input).await["queued"], true);
    let job = command_job(&d, &chat);
    d.until(&text(&sent, "run_id"), "done").await;
    wait_job(&d, &job, job::JobState::Done).await;
    assert_eq!(d.brain.compactions(), 1);
    assert_eq!(d.brain.seen().len(), 1);
    assert_eq!(d.said(&chat).await.len(), 2);
}
