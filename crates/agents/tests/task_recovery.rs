//! A delegated task with an unknown action outcome must keep its original attempt.
mod common;

use chausar_kernel::{Code, testkit::eventually};
use chausar_providers::testkit::{Scripted, answer, call, fail};
use common::{Desk, id, text};
use serde_json::json;
use std::sync::{Arc, Mutex, atomic::Ordering};

const WORKER: &str = "Ishani";
const ORIGINAL: &str = "Record the sample action.";
const REVIEW: &str = "I checked the sample record. Summarize the recorded result only.";
const RESULT: &str = "The sample record was confirmed.";

#[tokio::test(flavor = "multi_thread")]
async fn scripted_task_retry_requires_review_of_the_same_run_even_after_restart() {
    let selected_task = Arc::new(Mutex::new(String::new()));
    let expected_task = selected_task.clone();
    let brain = Scripted::replying(move |turn| {
        let input = turn.text();
        if turn.system.lines().next().unwrap_or_default().contains(WORKER) {
            if input.contains(REVIEW) {
                assert!(!input.contains(ORIGINAL), "the review should replace the original brief: {input}");
                assert!(!input.contains("You have a task"), "the earlier assignment should not be replayed");
                return vec![answer(RESULT)];
            }
            return vec![
                call("fixture.note", json!({"text": "Sample action"})),
                fail(Code::Uncertain, "The sample action lost its acknowledgement."),
            ];
        }
        if input.contains("Give a sample task to Ishani.") {
            return vec![
                call("tasks.delegate", json!({"agent": WORKER, "title": "Sample task", "brief": ORIGINAL})),
                answer("Ishani is on it."),
            ];
        }
        if input.contains("Retry that sample task by ID.") {
            let task = expected_task.lock().unwrap().clone();
            return vec![call("tasks.delegate", json!({"id": task, "agent": WORKER})), answer("Checked.")];
        }
        if input.contains(RESULT) {
            return vec![answer("Received the reviewed result.")];
        }
        vec![answer("Waiting for a person to review the action.")]
    });
    let d = Desk::new(brain.clone()).await;
    let worker = d.agent(WORKER).await;
    let parent = text(&d.say(&d.chat().await, "Give a sample task to Ishani.").await, "run_id");
    eventually("the delegated parent heard it needs review", || {
        brain.seen().iter().any(|turn| {
            if turn.run_id != parent {
                return false;
            }
            let text = turn.text();
            if text.contains("Ask a person to check the original run") {
                assert!(!text.contains("Try it again"), "{text}");
                true
            } else {
                false
            }
        })
    })
    .await;
    d.until(&parent, "waiting").await;
    let task = d.ok("tasks.list", json!({"agent_id": worker})).await[0].clone();
    let task_id = id(&task);
    let run = text(&task, "run_id");
    *selected_task.lock().unwrap() = task_id.clone();
    assert_eq!(task["state"], "failed");
    assert_eq!(task["review_required"], true);
    assert_eq!(d.run(&run).await["error"]["code"], "uncertain");
    assert_eq!(d.world.noted.load(Ordering::SeqCst), 1);
    let dependent =
        id(&d.ok("tasks.create", json!({"title": "Use the result", "depends_on": [task_id]})).await);
    assert_eq!(d.ok("tasks.get", json!({"id": dependent})).await["state"], "waiting");

    scripted_retry_is_refused(&d, &task_id).await;
    let d = d.restart().await;
    d.ok("runs.stop", json!({"id": run})).await;
    let stopped = d.run(&run).await;
    assert_eq!(stopped["state"], "failed");
    assert_eq!(stopped["error"]["code"], "uncertain");
    scripted_retry_is_refused(&d, &task_id).await;

    for operation in [
        json!({"id": task_id, "event": "reopen"}),
        json!({"id": task_id, "event": "start"}),
        json!({"id": task_id, "agent_id": ""}),
    ] {
        assert_eq!(d.call("tasks.update", operation).await.unwrap_err().code, Code::Uncertain);
    }
    assert_eq!(
        d.call("tasks.handoff_options", json!({"id": task_id, "agent_id": worker})).await.unwrap_err().code,
        Code::Uncertain,
    );
    assert_eq!(
        d.call("runs.resume", json!({"id": run, "note": "  "})).await.unwrap_err().code,
        Code::Uncertain,
    );
    assert_eq!(d.ok("tasks.get", json!({"id": task_id})).await, task);
    assert_eq!(d.world.noted.load(Ordering::SeqCst), 1);

    d.ok("runs.resume", json!({"id": run, "note": REVIEW})).await;
    assert_eq!(d.until(&run, "done").await["result"], RESULT);
    assert_eq!(d.until(&parent, "done").await["result"], "Received the reviewed result.");
    let done = d.ok("tasks.get", json!({"id": task_id})).await;
    assert_eq!(done["state"], "done");
    assert_eq!(done["run_id"], run);
    assert_eq!(done["attempts"], 1);
    assert!(done.get("review_required").is_none());
    assert_eq!(d.ok("tasks.get", json!({"id": dependent})).await["state"], "todo");
    assert_eq!(d.world.noted.load(Ordering::SeqCst), 1);
    d.k.shutdown().await;
}

async fn scripted_retry_is_refused(d: &Desk, task: &str) {
    let retry = text(&d.say(&d.chat().await, "Retry that sample task by ID.").await, "run_id");
    d.until(&retry, "done").await;
    let attempt = d.brain.seen().into_iter().find(|seen| seen.run_id == retry).unwrap();
    let error = attempt.results[0].as_ref().unwrap_err();
    assert_eq!(error.code, Code::Uncertain);
    assert!(error.recovery.as_deref().is_some_and(|recovery| recovery.contains("add a note")));
    let runs = d.ok("runs.list", json!({"task_id": task})).await;
    assert_eq!(runs.as_array().map(Vec::len), Some(1));
}

#[tokio::test(flavor = "multi_thread")]
async fn ordinary_failed_task_can_be_delegated_again_with_its_brief() {
    let brain = Scripted::new([fail(Code::InvalidInput, "The sample fixture rejected the first request.")]);
    brain.then([answer("Recorded on the second attempt.")]);
    let d = Desk::new(brain.clone()).await;
    let worker = d.agent(WORKER).await;
    let first =
        d.ok("tasks.delegate", json!({"agent": worker, "title": "Sample task", "brief": ORIGINAL})).await;
    d.until(&text(&first, "run_id"), "failed").await;
    let retry = d.ok("tasks.delegate", json!({"id": first["id"], "agent": worker})).await;
    assert_ne!(retry["run_id"], first["run_id"]);
    assert_eq!(retry["attempts"], 2);
    d.until(&text(&retry, "run_id"), "done").await;
    assert!(brain.last().unwrap().text().contains(ORIGINAL));
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_a_queued_review_keeps_the_same_task_attempt_after_restart() {
    let brain = Scripted::new([
        call("fixture.note", json!({"text": ORIGINAL})),
        fail(Code::Uncertain, "The sample action lost its acknowledgement."),
    ]);
    let d = Desk::new(brain.clone()).await;
    let worker = d.agent(WORKER).await;
    let replacement = d.agent("Leela").await;
    let task =
        d.ok("tasks.delegate", json!({"agent": worker, "title": "Sample task", "brief": ORIGINAL})).await;
    let task_id = id(&task);
    let run = text(&task, "run_id");
    d.until(&run, "failed").await;

    d.ok("agents.pause", json!({"id": worker})).await;
    assert_eq!(d.ok("runs.resume", json!({"id": run, "note": REVIEW})).await["state"], "queued");
    assert_eq!(d.ok("runs.stop", json!({"id": run})).await["stopped"], 1);
    assert_eq!(d.run(&run).await["error"]["code"], "uncertain");

    let d = d.restart().await;
    let kept = d.ok("tasks.get", json!({"id": task_id})).await;
    assert_eq!(kept["run_id"], run);
    assert_eq!(kept["attempts"], 1);
    assert_eq!(kept["review_required"], true);
    for (op, input) in [
        ("tasks.delegate", json!({"id": task_id, "agent": replacement})),
        ("tasks.handoff_options", json!({"id": task_id, "agent_id": replacement})),
    ] {
        assert_eq!(d.call(op, input).await.unwrap_err().code, Code::Uncertain);
    }
    assert_eq!(d.call("runs.resume", json!({"id": run})).await.unwrap_err().code, Code::Uncertain);
    assert_eq!(brain.seen().len(), 1, "the stopped review never reached the model");

    brain.then([answer(RESULT)]);
    d.ok("agents.resume", json!({"id": worker})).await;
    d.ok("runs.resume", json!({"id": run, "note": "Summarize the existing sample record."})).await;
    assert_eq!(d.until(&run, "done").await["result"], RESULT);
    assert!(!d.heard().contains(ORIGINAL));
    assert!(!d.heard().contains(REVIEW), "the stopped continuation's note was retired");
    assert_eq!(d.world.noted.load(Ordering::SeqCst), 1);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_a_task_with_a_sending_receipt_keeps_review_required_after_restart() {
    let brain = Scripted::new([call("fixture.post", json!({"to": "asha", "text": "Sample post"}))]);
    let d = Desk::new(brain.clone()).await;
    let worker = d.agent(WORKER).await;
    let replacement = d.agent("Leela").await;
    d.ok("agents.update", json!({"id": worker, "autonomy": "autonomous"})).await;
    let task =
        d.ok("tasks.delegate", json!({"agent": worker, "title": "Sample task", "brief": ORIGINAL})).await;
    let task_id = id(&task);
    let run = text(&task, "run_id");
    eventually("the post reached the fixture", || d.world.posted.load(Ordering::SeqCst) == 1).await;
    let receipt = d.ok("receipts.list", json!({})).await[0].clone();
    let receipt_id = id(&receipt);
    assert_eq!(receipt["state"], "sending");

    let delegate = json!({"id": task_id, "agent": replacement});
    assert_eq!(d.call("tasks.delegate", delegate.clone()).await.unwrap_err().code, Code::Uncertain);
    assert_eq!(d.run(&run).await["state"], "working", "the refused handoff rolls back");
    assert_eq!(d.ok("runs.stop", json!({"id": run})).await["stopped"], 1);
    assert_eq!(d.run(&run).await["error"]["code"], "uncertain");
    assert_eq!(d.ok("runs.stop", json!({"id": run})).await["stopped"], 0);

    let d = d.restart().await;
    let stopped = d.ok("tasks.get", json!({"id": task_id})).await;
    assert_eq!(stopped["agent_id"], worker);
    assert_eq!(stopped["run_id"], run);
    assert_eq!(stopped["attempts"], 1);
    assert_eq!(stopped["review_required"], true);
    assert_eq!(d.ok("receipts.list", json!({})).await[0]["state"], "uncertain");
    assert_eq!(d.call("tasks.delegate", delegate).await.unwrap_err().code, Code::Uncertain);
    assert_eq!(
        d.call("runs.resume", json!({"id": run, "note": "  "})).await.unwrap_err().code,
        Code::Uncertain
    );

    brain.then([answer(RESULT)]);
    d.ok("receipts.settle", json!({"id": receipt_id, "happened": true, "attempt": 1})).await;
    assert_eq!(d.run(&run).await["state"], "failed");
    d.ok("runs.resume", json!({"id": run, "note": REVIEW})).await;
    assert_eq!(d.until(&run, "done").await["result"], RESULT);
    assert!(!d.heard().contains(ORIGINAL));
    assert!(d.heard().contains(REVIEW));
    assert_eq!(d.world.posted.load(Ordering::SeqCst), 1);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_ask_with_no_uncertainty_can_resume_without_a_note() {
    let brain = Scripted::new([fail(Code::InvalidInput, "The fixture refused before doing anything.")]);
    brain.then([answer(RESULT)]);
    let d = Desk::new(brain.clone()).await;
    let ask = d.ok("agents.ask", json!({"prompt": ORIGINAL, "background": true})).await;
    let run = text(&ask, "run_id");
    assert_eq!(d.until(&run, "failed").await["error"]["code"], "invalid_input");
    d.ok("runs.resume", json!({"id": run})).await;
    assert_eq!(d.until(&run, "done").await["result"], RESULT);
    assert!(d.heard().contains(ORIGINAL));
    d.k.shutdown().await;
}
