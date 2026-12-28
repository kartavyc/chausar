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
    expect_permission(place, option).await;
}

async fn expect_permission(place: &PrivateDir, option: &str) {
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

async fn parallel_permissions(place: &PrivateDir, role: &str) -> (Desk, String, [Value; 2]) {
    let hub = ProviderHub::empty();
    hub.add(PROVIDER, "Fixture ACP", acp_permission::runtime(role, place));
    let d = Desk::on(hub, Scripted::new([])).await;
    let lead = d.lead().await;
    d.ok("agents.update", json!({"id":lead["id"],"autonomy":"suggest"})).await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, REQUEST).await, "run_id");
    let approvals = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let pending = d.ok("approvals.list", json!({"state":"pending"})).await;
            if let [first, second] = pending.as_array().unwrap().as_slice() {
                break [first.clone(), second.clone()];
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{role} should produce two approvals for the same command"));
    (d, run, approvals)
}

async fn permission_reply(place: &PrivateDir, file: &str) -> Value {
    let path = place.path().join(file);
    let mut reply = Value::Null;
    testkit::eventually("the permission response", || {
        std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s).ok()).is_some_and(|value| {
            reply = value;
            true
        })
    })
    .await;
    reply
}

#[tokio::test(flavor = "multi_thread")]
async fn simultaneous_identical_acp_actions_need_separate_decisions() {
    for role in ["parallel-distinct", "parallel-repeated", "parallel-missing"] {
        let place = PrivateDir::new().unwrap();
        let (d, run, [first, second]) = parallel_permissions(&place, role).await;
        assert_ne!(first["id"], second["id"]);
        assert_ne!(first["facts"]["bound"], second["facts"]["bound"]);
        assert_eq!(first["facts"]["shown"], second["facts"]["shown"]);
        assert_eq!(first["summary"], second["summary"]);
        assert!(text(&first, "summary").contains("echo sample"));
        for approval in [&first, &second] {
            assert_eq!(approval["native_permission_delivery"], "waiting");
            let act = &approval["input"]["act"];
            let request_id = act["request_id"].as_str().expect("local permission request ID");
            assert!(act["request"].get("toolCallId").is_none());
            assert!(!approval["facts"]["shown"].to_string().contains(request_id));
        }
        assert_ne!(first["input"]["act"]["request_id"], second["input"]["act"]["request_id"]);

        let answer = |approval: &Value, seen: &Value, approve| json!({"id":approval["id"],"seen":seen,"approve":approve});
        assert_eq!(
            d.call("approvals.answer", answer(&second, &first["facts"]["bound"], true))
                .await
                .unwrap_err()
                .code,
            Code::Conflict
        );
        d.ok("approvals.answer", answer(&first, &first["facts"]["bound"], true)).await;
        let allowed = permission_reply(&place, "outcome").await;
        assert_eq!(allowed["result"]["outcome"], json!({"outcome":"selected","optionId":"yes"}));
        let pending = d.ok("approvals.list", json!({"state":"pending"})).await;
        let [pending] = pending.as_array().unwrap().as_slice() else { panic!("one decision still pending") };
        assert_eq!(pending["id"], second["id"]);
        assert_eq!(pending["native_permission_delivery"], "waiting");
        assert_eq!(receipts(&d, &run).len(), 1);

        d.ok("approvals.answer", answer(&second, &second["facts"]["bound"], false)).await;
        let refused = permission_reply(&place, "outcome-second").await;
        assert_ne!(refused["id"], allowed["id"]);
        assert_eq!(refused["result"]["outcome"], json!({"outcome":"selected","optionId":"no"}));
        d.until(&run, "done").await;
        let history = d.ok("approvals.list", json!({})).await;
        for (request, expected) in [(&first, "sent"), (&second, "withheld")] {
            let saved = history.as_array().unwrap().iter().find(|item| item["id"] == request["id"]).unwrap();
            assert_eq!(saved["native_permission_delivery"], expected);
        }
        assert_eq!(receipts(&d, &run).len(), 1);
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_an_acp_turn_withdraws_both_unanswered_parallel_permissions() {
    let place = PrivateDir::new().unwrap();
    let (d, run, approvals) = parallel_permissions(&place, "parallel-repeated").await;
    assert_eq!(d.ok("runs.stop", json!({"id":run})).await["stopped"], 1);
    let first = permission_reply(&place, "outcome").await;
    let second = permission_reply(&place, "outcome-second").await;
    assert_ne!(first["id"], second["id"]);
    for reply in [first, second] {
        assert_eq!(reply["result"]["outcome"], json!({"outcome":"cancelled"}));
    }
    assert_eq!(d.until(&run, "failed").await["error"]["code"], "uncertain");
    assert!(receipts(&d, &run).is_empty());

    let d = d.restart().await;
    for approval in approvals {
        let id = &approval["id"];
        let saved = d.ok("approvals.get", json!({"id":id})).await;
        assert_eq!(saved["state"], "withdrawn");
        assert_eq!(saved["native_permission_delivery"], "cancelled");
        assert!(d.call("approvals.answer", json!({"id":id,"approve":true})).await.is_err());
    }
    d.k.shutdown().await;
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
    let expected = vec![json!({"provider_id":PROVIDER,"turn":1,"approval_id":approval["id"]})];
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
    let saved = d.ok("approvals.get", json!({"id":approval["id"]})).await;
    assert_eq!(saved["native_permission_delivery"], "sent");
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
async fn crash_after_an_ordinary_acp_prompt_requires_review_with_either_permission_answer() {
    for (approve, option) in [(true, "yes"), (false, "no")] {
        let place = PrivateDir::new().unwrap();
        let (d, run, approval) = permission(&place).await;
        answer_permission(&d, &approval, approve, &place, option).await;
        assert_eq!(d.run(&run).await["state"], "working");
        let expected = if approve {
            vec![json!({"provider_id":PROVIDER,"turn":1,"approval_id":approval["id"]})]
        } else {
            vec![]
        };
        assert_eq!(receipts(&d, &run), expected);

        let d = d.crash().await;
        assert_eq!(receipts(&d, &run), expected);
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
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deny_saved_before_the_acp_card_is_answered_refuses_the_approval() {
    let place = PrivateDir::new().unwrap();
    let (d, run, approval) = permission(&place).await;
    deny_native_action(&d, &approval, true).await;
    let answer = json!({"id":approval["id"],"seen":approval["facts"]["bound"],"approve":true});
    assert_eq!(d.call("approvals.answer", answer).await.unwrap_err().code, Code::Denied);
    expect_permission(&place, "no").await;
    assert_eq!(d.ok("approvals.get", json!({"id":approval["id"]})).await["state"], "withdrawn");
    assert!(receipts(&d, &run).is_empty());
    d.ok("runs.stop", json!({"id":run})).await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deny_saved_after_the_acp_card_is_answered_blocks_the_approved_job() {
    let place = PrivateDir::new().unwrap();
    let (d, run, approval) = permission(&place).await;
    deny_native_action(&d, &approval, false).await;
    d.k.db().write(|tx| {
        tx.execute_batch(
            "CREATE TRIGGER deny_before_validation AFTER UPDATE OF state ON approvals
             WHEN NEW.tool='runs.own_tool' AND NEW.state='approved'
             BEGIN UPDATE policies SET enabled=1 WHERE workspace_id=NEW.workspace_id AND title='Block native tools'; END;",
        )?;
        Ok(())
    }).unwrap();
    answer_permission(&d, &approval, true, &place, "no").await;
    let checked = d.ok("approvals.get", json!({"id":approval["id"]})).await;
    assert_eq!(checked["state"], "failed");
    assert_eq!(checked["result"]["code"], "denied");
    assert_eq!(checked["native_permission_delivery"], "withheld");
    assert!(receipts(&d, &run).is_empty());
    d.ok("runs.stop", json!({"id":run})).await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_acp_writer_refuses_a_deny_committed_after_its_dispatch_record() {
    let place = PrivateDir::new().unwrap();
    let (d, run, approval) = permission(&place).await;
    deny_native_action(&d, &approval, false).await;
    d.k.db().write(|tx| {
        tx.execute_batch(
            "CREATE TRIGGER deny_before_write AFTER INSERT ON events
             WHEN NEW.topic='runs' AND NEW.kind='native_action_dispatching'
             BEGIN UPDATE policies SET enabled=1 WHERE workspace_id=NEW.workspace_id AND title='Block native tools'; END;",
        )?;
        Ok(())
    }).unwrap();
    answer_permission(&d, &approval, true, &place, "cancelled").await;
    let checked = d.ok("approvals.get", json!({"id":approval["id"]})).await;
    assert_eq!(checked["state"], "done");
    assert_eq!(checked["result"]["allowed"], true);
    assert_eq!(checked["native_permission_delivery"], "withheld");
    let events: Vec<_> =
        d.k.db()
            .events_after(0, 10_000)
            .unwrap()
            .into_iter()
            .filter(|e| {
                e.topic == "approvals"
                    && e.kind == "delivery_changed"
                    && e.entity_id == approval["id"].as_str().unwrap()
            })
            .map(|e| e.data)
            .collect();
    assert_eq!(events.last(), Some(&json!({"native_permission_delivery":"withheld"})));
    assert_eq!(receipts(&d, &run), [json!({"provider_id":PROVIDER,"turn":1,"approval_id":approval["id"]})]);
    assert!(!place.path().join("acted").exists());
    assert_eq!(d.ok("runs.calls", json!({"id":run})).await, json!([]));
    d.ok("runs.stop", json!({"id":run})).await;
    assert_eq!(d.run(&run).await["error"]["code"], "uncertain");
    d.k.shutdown().await;
}

async fn deny_native_action(d: &Desk, approval: &Value, enabled: bool) {
    d.ok(
        "permissions.save",
        json!({"policy": {
            "title":"Block native tools", "rule":"deny", "enabled":enabled,
            "scope":{"tools":["runs.own_tool"],"effects":[approval["effect"]]}
        }}),
    )
    .await;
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
    assert!(!place.path().join("acted").exists());
    d.ok("runs.stop", json!({"id":run})).await;
    assert_eq!(d.run(&run).await["error"]["code"], "uncertain");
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
