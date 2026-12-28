//! Recovery of an ACP turn after a native permission or an unclassified tool stream.

#[path = "common/acp_permission.rs"]
mod acp_permission;
mod common;

use chausar_kernel::{Code, testkit};
use chausar_providers::testkit::{PROVIDER, Scripted, Seen, Step, answer};
use chausar_providers::{PrivateDir, ProviderHub};
use common::{Desk, text};
use serde_json::{Value, json};
use std::time::Duration;

const REQUEST: &str = "Run the sample.";

async fn permission(place: &PrivateDir) -> (Desk, String, Value) {
    let retry = Scripted::replying(|_| vec![answer("Continued from the chat.")]);
    let hub = ProviderHub::empty();
    hub.add(PROVIDER, "Fixture ACP", acp_permission::runtime("command-stall", place));
    let d = Desk::on(hub, retry).await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, REQUEST).await, "run_id");
    let approval = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let approvals = d.ok("approvals.list", json!({"state":"pending"})).await;
            if let Some(approval) = approvals.as_array().and_then(|all| all.first()) {
                break approval.clone();
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("ACP asks before acting");
    (d, run, approval)
}

async fn answer_permission(d: &Desk, approval: &Value, approve: bool, place: &PrivateDir, option: &str) {
    d.ok(
        "approvals.answer",
        json!({"id":approval["id"],"seen":testkit::seen(&approval["id"]),"approve":approve}),
    )
    .await;
    testkit::eventually("ACP received the permission response", || {
        std::fs::read_to_string(place.path().join("outcome")).is_ok_and(|value| value == option)
    })
    .await;
}

fn run_events(d: &Desk, run: &str, kind: &str) -> Vec<Value> {
    d.k.db()
        .events_after(0, 10_000)
        .unwrap()
        .into_iter()
        .filter(|e| e.entity_id == run && e.topic == "runs" && e.kind == kind)
        .map(|e| e.data.clone())
        .collect()
}

fn receipts(d: &Desk, run: &str) -> Vec<Value> {
    run_events(d, run, "native_action_dispatching")
}

fn assert_reviewed_continuation(seen: &Seen, note: &str) {
    assert_eq!(seen.session, None);
    let input = seen.text();
    assert!(input.contains(note));
    assert!(input.contains("Do not repeat the action while its outcome is uncertain."));
    assert!(!input.contains(REQUEST));

    let request = seen.history.iter().position(|p| !p.from_agent && p.text.contains(REQUEST)).unwrap();
    let partial =
        seen.history.iter().position(|p| p.from_agent && p.text.contains(acp_permission::PARTIAL)).unwrap();
    let warning = seen
        .history
        .iter()
        .position(|p| !p.from_agent && p.text.contains("The outcome of an earlier action is uncertain."))
        .unwrap();
    assert!(request < partial && partial < warning);
    assert!(seen.history[partial].text.contains("This reply was interrupted."));
    assert!(seen.history[partial].text.contains("<note from=\"you\">"));
    assert!(seen.history[warning].text.contains("Do not repeat it based on this history."));
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_an_acp_turn_after_approval_cancels_it_and_keeps_review_required_after_restart() {
    let place = PrivateDir::new().unwrap();
    let (d, run, approval) = permission(&place).await;
    answer_permission(&d, &approval, true, &place, "yes").await;
    let chat = text(&d.run(&run).await, "conversation_id");
    assert!(bound(&d, &chat).is_some());
    let expected = vec![json!({"provider_id":PROVIDER,"turn":1})];
    assert_eq!(receipts(&d, &run), expected);

    let stopped = d.ok("runs.stop", json!({"id":run})).await;
    assert_eq!(stopped["stopped"], 1);
    let failed = d.run(&run).await;
    assert_eq!(failed["state"], "failed");
    assert_eq!(failed["error"]["code"], "uncertain");
    assert_eq!(failed["turn"], 1);
    assert_eq!(bound(&d, &chat), None);
    assert_eq!(run_events(&d, &run, "interrupted"), vec![json!({"turn":1})]);
    // The harness checks whether the turn was stopped every five seconds. Require the
    // committed interruption event to reach the stalled child without that wait.
    tokio::time::timeout(
        Duration::from_secs(4),
        testkit::eventually("ACP received session/cancel", || place.path().join("cancelled").is_file()),
    )
    .await
    .expect("Stop cancels the active provider promptly");
    assert_eq!(d.ok("runs.stop", json!({"id":run})).await["stopped"], 0);

    let d = d.restart().await;
    assert_eq!(d.run(&run).await["error"]["code"], "uncertain");
    assert_eq!(receipts(&d, &run), expected);
    for input in [json!({"id":run}), json!({"id":run,"note":"  "})] {
        assert_eq!(d.call("runs.resume", input).await.unwrap_err().code, Code::Uncertain);
    }
    assert!(d.brain.seen().is_empty());

    let note = "I verified the sample action ran. Summarize the result.";
    d.ok("runs.resume", json!({"id":run,"note":note})).await;
    d.until(&run, "done").await;
    let seen = d.brain.seen();
    assert_eq!(seen.len(), 1);
    assert_reviewed_continuation(&seen[0], note);
    assert_eq!(receipts(&d, &run), expected);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn crash_after_acp_permission_retries_only_the_denied_request() {
    for (approve, option) in [(true, "yes"), (false, "no")] {
        let place = PrivateDir::new().unwrap();
        let (d, run, approval) = permission(&place).await;
        answer_permission(&d, &approval, approve, &place, option).await;
        assert_eq!(d.run(&run).await["state"], "working");
        let expected = if approve { vec![json!({"provider_id":PROVIDER,"turn":1})] } else { vec![] };
        assert_eq!(receipts(&d, &run), expected);

        let d = d.crash().await;
        assert_eq!(receipts(&d, &run), expected);
        if approve {
            let stopped = d.until(&run, "failed").await;
            assert_eq!(stopped["error"]["code"], "uncertain");
            assert_eq!(stopped["turn"], 1);
            assert!(stopped["waiting"].as_array().unwrap().is_empty());
            assert!(d.brain.seen().is_empty());
            let error = d.call("runs.resume", json!({"id":run})).await.unwrap_err();
            assert_eq!(error.code, Code::Uncertain);
            assert!(error.recovery.unwrap().contains("add a note"));
            let note = "I checked the result. Summarize what is done.";
            d.ok("runs.resume", json!({"id":run,"note":note})).await;
            d.until(&run, "done").await;
            assert_reviewed_continuation(&d.brain.last().unwrap(), note);
        } else {
            d.until(&run, "done").await;
            let seen = d.brain.last().unwrap();
            assert_eq!(seen.session, None);
            assert!(seen.text().contains(REQUEST));
        }
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn acp_withholds_the_grant_when_the_audit_transaction_fails() {
    let place = PrivateDir::new().unwrap();
    let (d, run, approval) = permission(&place).await;
    d.k.db()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER reject_native_dispatch BEFORE INSERT ON events
                 WHEN NEW.topic='runs' AND NEW.kind='native_action_dispatching'
                 BEGIN SELECT RAISE(ABORT, 'fixture rejected dispatch record'); END;",
            )?;
            Ok(())
        })
        .unwrap();
    answer_permission(&d, &approval, true, &place, "cancelled").await;
    assert!(receipts(&d, &run).is_empty());
    d.ok("runs.stop", json!({"id":run})).await;
    assert_eq!(d.run(&run).await["state"], "stopped");
    d.k.shutdown().await;
}

fn bound(d: &Desk, chat: &str) -> Option<String> {
    d.k.db()
        .read(|db| {
            use rusqlite::OptionalExtension;
            Ok(db
                .query_row("SELECT session FROM agent_sessions WHERE conversation_id=?", [chat], |r| r.get(0))
                .optional()?
                .flatten())
        })
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crash_during_acp_restore_retries_the_request_without_the_saved_session() {
    let place = PrivateDir::new().unwrap();
    let brain = Scripted::replying(|_| vec![answer("Fresh answer.")]);
    let hub = ProviderHub::empty();
    hub.add(PROVIDER, "Fixture ACP", acp_permission::runtime("restore-stall", &place));
    let d = Desk::on(hub, brain.clone()).await;
    let chat = d.chat().await;
    let first = text(&d.say(&chat, "Start a sample chat.").await, "run_id");
    assert_eq!(d.until(&first, "done").await["result"], "Initial reply.");
    assert!(bound(&d, &chat).unwrap().starts_with(acp_permission::SESSION));

    let run = text(&d.say(&chat, REQUEST).await, "run_id");
    testkit::eventually("ACP restoring before Started", || {
        std::fs::read_to_string(place.path().join("outcome")).is_ok_and(|value| value == "restoring")
    })
    .await;
    let d = d.crash().await;
    d.until(&run, "done").await;
    let seen = brain.last().unwrap();
    assert!(seen.text().contains(REQUEST));
    assert_eq!(seen.session, None);
    d.k.shutdown().await;
}

#[tokio::test(start_paused = true)]
async fn a_hard_silence_timeout_discards_an_unclassified_acp_session_before_manual_retry() {
    // An unidentified tools.call can still be buffered inside the adapter. The harness sees
    // Started followed by silence, never the end-of-stream classification.
    let brain = Scripted::new([Step::Hang]);
    brain.with_unattributed_tool_steps().then([answer("Fresh answer.")]);
    let d = Desk::new(brain.clone()).await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Check the sample.").await, "run_id");
    testkit::eventually("the ACP session saved at Started", || bound(&d, &chat).is_some()).await;

    tokio::time::sleep(Duration::from_secs(46 * 60)).await;
    d.until(&run, "waiting").await;
    assert_eq!(bound(&d, &chat), None);
    d.ok("runs.resume", json!({"id":run,"note":"Try the check from the chat."})).await;
    d.until(&run, "done").await;
    assert_eq!(brain.last().unwrap().session, None);
    d.k.shutdown().await;
}
