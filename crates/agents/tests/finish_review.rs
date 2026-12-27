//! Real run and notice reads with a scripted AI. No desktop delivery or external tools.
mod common;

use chausar_kernel::{Actor, testkit};
use chausar_providers::testkit::{Scripted, Step, answer, call};
use common::*;
use serde_json::{Value, json};

async fn enable(d: &Desk) -> String {
    let lead = d.lead().await;
    assert_eq!(lead["finish_check"], false);
    let agent = id(&lead);
    let saved = d.ok("agents.update", json!({"id":agent,"notify":"everything","finish_check":true})).await;
    assert_eq!(saved["finish_check"], true);
    agent
}
async fn ask(d: &Desk, chat: &str, prompt: &str) -> Value {
    let run = text(&d.say(chat, prompt).await, "run_id");
    d.until(&run, "done").await
}
async fn notices(d: &Desk) -> Value {
    d.ok("runs.notices", json!({})).await
}
fn lookup() -> Step {
    call("fixture.find", json!({"what":"private fixture"}))
}
fn plan(state: &str) -> Step {
    call("runs.plan", json!({"steps":[{"text":"private task","state":state}]}))
}
fn failed_change() -> Step {
    call("tasks.create", json!({"title":""}))
}

#[tokio::test]
async fn incomplete_plan_changes_only_an_existing_notice_and_never_starts_work() {
    let d = Desk::new(Scripted::new([plan("active"), lookup(), answer("A private result.")])).await;
    let lead = id(&d.lead().await);
    d.ok("agents.update", json!({"id":lead,"notify":"everything"})).await;
    let chat = d.chat().await;
    let run = ask(&d, &chat, "private request").await;
    assert!(run.get("finish_review").is_none());
    let before = notices(&d).await;
    assert_eq!(before[0]["kind"], "finished");
    enable(&d).await;
    let after = notices(&d).await;
    let mut expected = before;
    expected[0]["kind"] = json!("review");
    assert_eq!(after, expected);
    assert!(!after.to_string().contains("private"));
    let mut detailed = run.clone();
    detailed["finish_review"] = json!("open_plan");
    assert_eq!(d.run(&id(&run)).await, detailed);
    assert_eq!(d.ok("runs.list", json!({})).await[0], run);
    assert_eq!(d.brain.seen().len(), 1);
    d.ok("agents.update", json!({"id":lead,"notify":"needs_you"})).await;
    assert_eq!(notices(&d).await, json!([]));
    d.ok("agents.update", json!({"id":lead,"notify":"nothing"})).await;
    assert_eq!(notices(&d).await, json!([]));
    d.ok("agents.update", json!({"id":lead,"notify":"everything"})).await;
    let message = id(&d.ok("messages.list", json!({"conversation_id":chat})).await[0]);
    d.ok("conversations.read", json!({"id":chat,"message_id":message,"advance_only":true})).await;
    assert_eq!(notices(&d).await, json!([]));
    assert_eq!(d.brain.seen().len(), 1);
}

#[tokio::test]
async fn later_success_or_a_closed_plan_has_no_warning() {
    let d = Desk::new(Scripted::new([failed_change(), lookup(), answer("Checked.")])).await;
    enable(&d).await;
    let chat = d.chat().await;
    let first = ask(&d, &chat, "Create a task").await;
    assert_eq!(first["finish_review"], "action_failed");
    d.brain.then([
        plan("pending"),
        failed_change(),
        call("tasks.create", json!({"title":"Check fixtures"})),
        plan("done"),
        answer("Created."),
    ]);
    let second = ask(&d, &chat, "Try with a title").await;
    assert!(second.get("finish_review").is_none());
    assert_eq!(d.brain.seen().len(), 2);
}

#[tokio::test]
async fn repeated_plain_reply_needs_a_changed_request_and_no_new_artifact() {
    let prose = "This is an unusually long repeated answer about the exact same handover and pending items. "
        .repeat(3);
    let d = Desk::new(Scripted::new([lookup(), answer(&prose)])).await;
    enable(&d).await;
    let chat = d.chat().await;
    let first = ask(&d, &chat, "Show the invoice list").await;
    assert!(first.get("finish_review").is_none());
    d.brain.then([lookup(), answer(&prose)]);
    let second = ask(&d, &chat, "Show something different").await;
    assert_eq!(second["finish_review"], "repeat_reply");
    d.brain.then([lookup(), answer(&prose)]);
    let same = ask(&d, &chat, "Show something different").await;
    assert!(same.get("finish_review").is_none());
    d.brain.then([call("fixture.note", json!({"text":"new evidence"})), answer(&prose)]);
    let changed = ask(&d, &chat, "Write a separate note").await;
    assert!(changed.get("finish_review").is_none());
    assert_eq!(d.noted(), 1);
    let other = d.chat().await;
    d.brain.then([lookup(), answer(&prose)]);
    assert!(ask(&d, &other, "Unrelated chat").await.get("finish_review").is_none());
    assert_eq!(d.brain.seen().len(), 5);
}

#[tokio::test]
async fn checks_are_local_to_the_visible_human_chat() {
    let d = Desk::new(Scripted::new([plan("pending"), lookup(), answer("Partial result")])).await;
    let lead = enable(&d).await;
    let chat = d.chat().await;
    let run = ask(&d, &chat, "Check this").await;
    assert_eq!(run["finish_review"], "open_plan");
    let other = id(&d.ok("workspaces.create", json!({"name":"Different","kind":"business"})).await);
    let outside = d.k.ctx(Actor::Owner, Some(&other));
    assert!(outside.call("runs.get", json!({"id":run["id"]})).await.is_err());
    assert_eq!(outside.call("runs.notices", json!({})).await.unwrap(), json!([]));
    let agent = testkit::agent(&d.k, &lead);
    assert!(agent.call("runs.notices", json!({})).await.is_err());
    if let Ok(view) = agent.call("runs.get", json!({"id":run["id"]})).await {
        assert!(view.get("finish_review").is_none());
    }
    d.ok("conversations.archive", json!({"id":chat})).await;
    assert_eq!(notices(&d).await, json!([]));
    assert!(d.run(&id(&run)).await.get("finish_review").is_none());
}

#[tokio::test]
async fn a_lost_receipt_never_triggers_a_retry_and_an_edit_clears_the_warning() {
    let d = Desk::new(Scripted::new([call("fixture.note", json!({"text":"Written once"})), answer("Ready")]))
        .await;
    enable(&d).await;
    let chat = d.chat().await;
    let r = id(&ask(&d, &chat, "Write this").await);
    // Model an interrupted receipt without killing the test engine.
    d.owner()
        .write(|tx| {
            tx.execute("UPDATE run_calls SET state='lost', output=NULL WHERE run_id=?", [&r])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(d.run(&r).await["finish_review"], "action_uncertain");
    assert_eq!(notices(&d).await[0]["kind"], "review");
    d.owner()
        .write(|tx| {
            tx.execute("UPDATE messages SET edited_at=updated_at WHERE run_id=?", [&r])?;
            Ok(())
        })
        .unwrap();
    assert!(d.run(&r).await.get("finish_review").is_none());
    assert_eq!(d.noted(), 1);
    assert_eq!(d.brain.seen().len(), 1);
}

#[tokio::test]
async fn an_unattached_hidden_file_is_not_a_successful_delivery() {
    use chausar_files::FilesModule;
    use chausar_kernel::{Clock, testkit::START};
    use std::sync::Arc;
    let brain = Scripted::new([
        call("files.write", json!({"path":".working.md","text":"Fictional notes","attach_to_reply":true})),
        answer("Here is the result."),
    ]);
    let world = Arc::new(World::default());
    let mut all = modules(&brain, &world);
    all.push(Box::<FilesModule>::default());
    let home = testkit::temp_home();
    let clock = Clock::manual(START);
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.expect("starts");
    let d = Desk { k, home, clock, brain, world };
    enable(&d).await;
    let chat = d.chat().await;
    let r = ask(&d, &chat, "Save and attach a note").await;
    assert_eq!(r["finish_review"], "file_missing", "{:?}", d.brain.seen()[0].results);
    let n = notices(&d).await;
    assert_eq!(n[0]["kind"], "review");
    assert!(!n.to_string().contains("working"));
    d.brain.then([
        call("files.write", json!({"path":"final.md","text":"Revised draft","attach_to_reply":true})),
        answer("Attached."),
    ]);
    let fixed = ask(&d, &chat, "Attach the public version").await;
    assert!(fixed.get("finish_review").is_none());
    assert_eq!(d.brain.seen().len(), 2);
}

#[tokio::test]
async fn short_replies_and_repeated_non_tool_answers_are_not_warnings() {
    let prose = "The same long answer, without making any calls. ".repeat(5);
    let d = Desk::new(Scripted::new([lookup(), answer("Nothing to report.")])).await;
    enable(&d).await;
    let chat = d.chat().await;
    for (n, steps) in [
        (0, None),
        (1, Some(vec![lookup(), answer("Nothing to report.")])),
        (2, Some(vec![answer(&prose)])),
        (3, Some(vec![answer(&prose)])),
    ] {
        if let Some(s) = steps {
            d.brain.then(s);
        }
        let r = ask(&d, &chat, &format!("Question {n}")).await;
        assert!(r.get("finish_review").is_none());
    }
    assert_eq!(d.brain.seen().len(), 4);
}
