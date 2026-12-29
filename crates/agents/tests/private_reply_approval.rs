//! Exercise the approval job, wait, resumed chat and file store together.
mod common;
use chausar_files::{FilesModule, store::reply::continued};
use chausar_kernel::{Clock, Home, testkit};
use chausar_providers::testkit::{Scripted, Step, answer, call};
use common::*;
use serde_json::{Value, json};
use std::sync::Arc;

const PATH: &str = "Captions/first.z93q";
const BODY: &str = "OrchidMoon नमस्ते";
const NOTE: &str = "Unpublished revision";

async fn open(home: Home, brain: Arc<Scripted>) -> Desk {
    let clock = Clock::manual(testkit::START);
    let world = Arc::new(World::default());
    let mut all = modules(&brain, &world);
    all.push(Box::<FilesModule>::default());
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.unwrap();
    Desk { k, home, clock, brain, world }
}

fn write() -> Step {
    call("files.write", json!({"path":PATH,"text":BODY,"note":NOTE,"attach_to_reply":true}))
}

async fn pending() -> (Desk, String, String, Value) {
    let d = open(testkit::temp_home(), Scripted::new([write(), answer("Waiting for review.")])).await;
    d.ok(
        "permissions.save",
        json!({"policy":{"title":"Check changes","rule":"ask","scope":{"tools":["files.write"]}}}),
    )
    .await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Prepare captions.").await, "run_id");
    d.until(&run, "waiting").await;
    let req = d.ok("approvals.list", json!({"state":"pending"})).await[0].clone();
    assert_eq!(req["input"]["text"], BODY);
    assert!(req["facts"]["shown"].to_string().contains(BODY));
    (d, chat, run, req)
}

fn yes(req: &Value) -> Value {
    json!({"id":req["id"],"approve":true,"seen":req["facts"]["bound"]})
}

async fn attachments(d: &Desk, chat: &str) -> Vec<Value> {
    let messages = d.ok("messages.list", json!({"conversation_id":chat})).await;
    messages
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|m| m["parts"].as_array().unwrap())
        .filter(|p| p["type"] == "file")
        .cloned()
        .collect()
}

async fn assert_attachment(d: &Desk, chat: &str, file: &Value) {
    let parts = attachments(d, chat).await;
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0]["file_id"], file["id"]);
    assert_eq!(parts[0]["version"], file["version"]);
    assert_eq!(parts[0]["sha256"], file["sha256"]);
}

async fn hidden(d: &Desk, run: &str, req: &Value) {
    let other = testkit::agent(&d.k, "other");
    for (op, input) in [
        ("approvals.list", json!({})),
        ("approvals.get", json!({"id":req["id"]})),
        ("runs.calls", json!({"id":run})),
    ] {
        let v = other.call(op, input).await.unwrap();
        assert!(!v.to_string().contains(BODY) && !v.to_string().contains(NOTE), "{op}");
    }
    assert!(d.call("files.read", json!({"path":PATH})).await.is_err());
    d.owner()
        .read(|db| {
            for table in [
                "approvals",
                "events",
                "transitions",
                "jobs",
                "run_calls",
                "run_inputs",
                "messages",
                "message_parts",
                "decisions",
            ] {
                let mut stmt = db.prepare(&format!("SELECT * FROM {table}"))?;
                let mut rows = stmt.query([])?;
                while let Some(row) = rows.next()? {
                    for i in 0..row.as_ref().column_count() {
                        if let Ok(v) = row.get::<_, String>(i) {
                            assert!(!v.contains(BODY) && !v.contains(NOTE), "leaked in {table}");
                        }
                    }
                }
            }
            Ok(())
        })
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn only_owner_can_review_and_stop_destroys_the_request() {
    let (d, _, run, req) = pending().await;
    hidden(&d, &run, &req).await;
    d.ok("runs.stop", json!({"id":run})).await;
    assert!(d.call("approvals.answer", yes(&req)).await.is_err());
    assert!(!d.ok("approvals.list", json!({})).await.to_string().contains(BODY));
    hidden(&d, &run, &req).await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn delayed_yes_attaches_once_on_the_authorized_continuation() {
    let (d, chat, run, req) = pending().await;
    d.brain.then([answer("Ready.")]);
    d.ok("approvals.answer", yes(&req)).await;
    d.until(&run, "done").await;
    let a = d.ok("approvals.get", json!({"id":req["id"]})).await;
    assert_eq!(a["state"], "done", "{a}");
    let file = d.ok("files.read", json!({"path":PATH})).await;
    assert_eq!(file["text"], BODY);
    let calls = d.ok("runs.calls", json!({"id":run})).await;
    assert_eq!(calls.as_array().unwrap().len(), 1);
    assert_eq!(calls[0]["state"], "done");
    assert_eq!(calls[0]["turn"], 1);
    assert_eq!(calls[0]["approval_id"], req["id"]);
    assert_attachment(&d, &chat, &file["file"]).await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn refusal_or_new_deny_releases_the_wait_without_publishing() {
    for deny in [false, true] {
        let (d, _, run, req) = pending().await;
        d.brain.then([answer("No file.")]);
        if deny {
            d.ok(
                "permissions.save",
                json!({"policy":{"title":"No changes","rule":"deny","scope":{"tools":["files.write"]}}}),
            )
            .await;
            assert!(d.call("approvals.answer", yes(&req)).await.is_err());
        } else {
            d.ok("approvals.answer", json!({"id":req["id"],"approve":false})).await;
        }
        d.until(&run, "done").await;
        hidden(&d, &run, &req).await;
        assert_eq!(d.ok("runs.calls", json!({"id":run})).await[0]["state"], "failed");
        assert!(!d.owner().write(|tx| Ok(tx.prepare("SELECT 1 FROM reply_drafts")?.exists([])?)).unwrap());
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn stale_or_edited_review_cannot_convert_the_draft_to_a_workspace_save() {
    let (d, _, run, req) = pending().await;
    let mut stale = yes(&req);
    stale["seen"] = json!("stale");
    assert!(d.call("approvals.answer", stale).await.is_err());
    let mut edited = yes(&req);
    edited["input"] = json!({"path":PATH,"text":"Edited"});
    assert!(d.call("approvals.answer", edited).await.is_err());
    let other = d.owner().with_local_script();
    let masked = other.call("approvals.get", json!({"id":req["id"]})).await.unwrap();
    assert!(!masked.to_string().contains(BODY));
    assert!(other.call("approvals.answer", yes(&req)).await.is_err());
    hidden(&d, &run, &req).await;
    d.owner()
        .write(|tx| {
            tx.execute("UPDATE run_calls SET digest='different' WHERE run_id=?", [&run])?;
            Ok(())
        })
        .unwrap();
    assert!(d.call("approvals.answer", yes(&req)).await.is_err());
    assert!(!d.ok("approvals.list", json!({})).await.to_string().contains(BODY));
    d.ok("runs.stop", json!({"id":run})).await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_retires_the_private_card_and_wakes_its_wait() {
    let (d, _, run, req) = pending().await;
    d.brain.then([answer("No file.")]);
    let home = testkit::power_cut(&d.k).home(&d.k).await;
    let d = open(home, d.brain).await;
    d.until(&run, "done").await;
    assert_eq!(d.ok("approvals.get", json!({"id":req["id"]})).await["state"], "withdrawn");
    assert!(d.call("approvals.answer", yes(&req)).await.is_err());
    hidden(&d, &run, &req).await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn approval_stages_privately_and_stop_before_the_answer_drops_it() {
    let (d, _, run, req) = pending().await;
    d.brain.then([Step::Hang]);
    d.ok("approvals.answer", yes(&req)).await;
    testkit::eventually("continued after approval", || d.brain.seen().len() == 2).await;
    assert_eq!(d.ok("runs.calls", json!({"id":run})).await[0]["state"], "done");
    hidden(&d, &run, &req).await;
    d.ok("runs.stop", json!({"id":run})).await;
    d.until(&run, "stopped").await;
    hidden(&d, &run, &req).await;
    assert!(!d.owner().write(|tx| Ok(tx.prepare("SELECT 1 FROM reply_drafts")?.exists([])?)).unwrap());
    d.k.shutdown().await;
}

async fn pending_edit() -> (Desk, String, String, Value, Value) {
    let edit =
        call("files.write", json!({"path":PATH,"text":BODY,"expect_version":1,"attach_to_reply":true}));
    let d = open(testkit::temp_home(), Scripted::new([edit, answer("Waiting.")])).await;
    let old = d.ok("files.write", json!({"path":PATH,"text":"First"})).await;
    d.ok(
        "permissions.save",
        json!({"policy":{"title":"Check changes","rule":"ask","scope":{"tools":["files.write"]}}}),
    )
    .await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Edit captions.").await, "run_id");
    d.until(&run, "waiting").await;
    let req = d.ok("approvals.list", json!({"state":"pending"})).await[0].clone();
    (d, chat, run, req, old)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_explicit_versioned_edit_still_saves_as_soon_as_approved() {
    let (d, chat, run, req, old) = pending_edit().await;
    d.brain.then([answer("Ready.")]);
    d.ok("approvals.answer", yes(&req)).await;
    d.until(&run, "done").await;
    let saved = d.ok("files.read", json!({"id":old["id"]})).await;
    assert_eq!(saved["text"], BODY);
    assert_eq!(saved["file"]["version"], 2);
    assert_attachment(&d, &chat, &saved["file"]).await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_the_resumed_edit_leaves_the_save_without_an_attachment() {
    let (d, chat, run, req, old) = pending_edit().await;
    d.brain.then([Step::Hang]);
    d.ok("approvals.answer", yes(&req)).await;
    testkit::eventually("resumed edit", || d.brain.seen().len() == 2).await;
    d.ok("runs.stop", json!({"id":run})).await;
    assert!(attachments(&d, &chat).await.is_empty());
    assert_eq!(d.ok("files.read", json!({"id":old["id"]})).await["text"], BODY);
    assert_eq!(d.ok("files.read", json!({"id":old["id"],"version":1})).await["text"], "First");
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn approved_draft_can_be_checked_privately_on_the_resumed_turn() {
    let (d, chat, run, req) = pending().await;
    d.brain.then([call("files.read", json!({"path":PATH,"version":1})), Step::Hang]);
    d.ok("approvals.answer", yes(&req)).await;
    testkit::eventually("approved read", || {
        d.brain.last().is_some_and(|s| s.results.len() == 1 && d.brain.seen().len() == 2)
    })
    .await;
    let seen = d.brain.last().unwrap();
    let read = inside(seen.results[0].as_ref().unwrap());
    assert_eq!(read["text"], BODY);
    let other = d.chat().await;
    d.brain.then([
        call("files.read", json!({"path":PATH})),
        call("files.read", json!({"id":read["file"]["id"]})),
        answer("No file."),
    ]);
    let other_run = text(&d.say(&other, "Check the captions.").await, "run_id");
    d.until(&other_run, "done").await;
    let other_seen = d.brain.last().unwrap();
    assert_eq!(other_seen.results.len(), 2);
    assert!(other_seen.results.iter().all(Result::is_err));
    hidden(&d, &run, &req).await;
    assert!(attachments(&d, &chat).await.is_empty());
    d.ok("runs.stop", json!({"id":run})).await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_instruction_ends_the_approval_continuation() {
    for edit in [false, true] {
        let (d, chat, run, req) = if edit {
            let (d, chat, run, req, _) = pending_edit().await;
            (d, chat, run, req)
        } else {
            pending().await
        };
        d.brain.then([Step::AwaitSteer, call("files.read", json!({"path":PATH})), answer("Ready.")]);
        d.ok("approvals.answer", yes(&req)).await;
        testkit::eventually("resumed", || d.brain.seen().len() == 2).await;
        d.ok(
            "messages.send",
            json!({"conversation_id":chat,"mode":"steer","text":"Start a different request."}),
        )
        .await;
        d.until(&run, "done").await;
        assert!(attachments(&d, &chat).await.is_empty());
        if edit {
            assert_eq!(d.ok("files.read", json!({"path":PATH})).await["text"], BODY);
        } else {
            assert!(d.brain.last().unwrap().results[0].is_err());
            hidden(&d, &run, &req).await;
        }
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_approval_keeps_the_exact_history_of_the_same_draft() {
    let (d, chat, run, req) = pending().await;
    d.brain.then([
        call("files.write", json!({"path":PATH,"text":"Revised","attach_to_reply":true})),
        answer("Waiting for review."),
    ]);
    d.ok("approvals.answer", yes(&req)).await;
    testkit::eventually("second review", || d.brain.seen().len() == 2).await;
    d.until(&run, "waiting").await;
    let second = d.ok("approvals.list", json!({"state":"pending"})).await[0].clone();
    assert_ne!(second["id"], req["id"]);
    d.brain.then([
        call("files.read", json!({"path":PATH,"version":1})),
        call("files.read", json!({"path":PATH})),
        answer("Ready."),
    ]);
    d.ok("approvals.answer", yes(&second)).await;
    d.until(&run, "done").await;
    let seen = d.brain.last().unwrap();
    assert_eq!(inside(seen.results[0].as_ref().unwrap())["text"], BODY);
    let latest = inside(seen.results[1].as_ref().unwrap());
    assert_eq!(latest["text"], "Revised");
    assert_eq!(latest["file"]["version"], 2);
    assert_attachment(&d, &chat, &latest["file"]).await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_wait_origin_requester_and_approved_result_must_still_match() {
    for edit in [false, true] {
        let (d, _, run, req) = if edit {
            let (d, chat, run, req, _) = pending_edit().await;
            (d, chat, run, req)
        } else {
            pending().await
        };
        d.brain.then([Step::Hang]);
        d.ok("approvals.answer", yes(&req)).await;
        testkit::eventually("resumed", || d.brain.seen().len() == 2).await;
        d.owner().write(|tx| {
            let original: String = tx.query_row("SELECT id FROM run_calls WHERE run_id=?", [&run], |r| r.get(0))?;
            assert_eq!(continued(tx, &run, 2)?, [original]);
            for change in [
                "UPDATE approvals SET result='{}' WHERE id=?1",
                "UPDATE approvals SET actor=json_set(actor,'$.run_id','another') WHERE id=?1",
                "UPDATE events SET data=json_set(data,'$.call_id','another') WHERE entity_id=?1 AND kind='created'",
                "UPDATE run_waits SET key='approval:another' WHERE key='approval:'||?1",
                "UPDATE run_inputs SET ref='approval:another' WHERE ref='approval:'||?1",
                "UPDATE messages SET sender='person',device_id='another' WHERE sender='owner' AND ?1 IS NOT NULL",
            ] {
                tx.execute_batch("SAVEPOINT mismatch")?;
                assert_eq!(tx.execute(change,[req["id"].as_str().unwrap()])?,1);
                assert!(continued(tx, &run, 2)?.is_empty(), "{change}");
                tx.execute_batch("ROLLBACK TO mismatch; RELEASE mismatch")?;
            }
            Ok(())
        }).unwrap();
        d.ok("runs.stop", json!({"id":run})).await;
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_steered_automatic_revision_cannot_publish_the_previous_requests_history() {
    let (d, chat, run, req) = pending().await;
    d.brain.then([
        Step::AwaitSteer,
        call("files.write", json!({"path":PATH,"text":"Different request","attach_to_reply":true})),
        answer("Ready."),
    ]);
    d.ok("approvals.answer", yes(&req)).await;
    testkit::eventually("resumed", || d.brain.seen().len() == 2).await;
    let rule = d.ok("permissions.list", json!({})).await[0].clone();
    d.ok("permissions.remove", json!({"id":rule["id"]})).await;
    d.ok("messages.send", json!({"conversation_id":chat,"mode":"steer","text":"Start a different request."}))
        .await;
    d.until(&run, "done").await;
    assert!(attachments(&d, &chat).await.is_empty());
    assert!(d.call("files.read", json!({"path":PATH})).await.is_err());
    d.k.shutdown().await;
}
