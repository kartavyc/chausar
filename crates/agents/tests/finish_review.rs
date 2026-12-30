//! Real run and notice reads with a scripted AI. No desktop delivery or external tools.
mod common;
#[path = "finish_review/semantic.rs"]
mod semantic;

use chausar_kernel::{Actor, MINUTE, testkit};
use chausar_providers::testkit::{Scripted, Step, answer, call};
use common::*;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;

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
async fn incomplete_plan_respects_notice_preferences_and_never_starts_work() {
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
    // A review needs attention even when ordinary completion notices are off.
    d.ok("agents.update", json!({"id":lead,"notify":"needs_you"})).await;
    assert_eq!(notices(&d).await, after);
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
    // Adjacency alone is insufficient if an older exchange lost its request link.
    d.owner()
        .write(|tx| {
            tx.execute("UPDATE run_inputs SET ref=NULL WHERE run_id=? AND kind='message'", [id(&first)])?;
            Ok(())
        })
        .unwrap();
    assert!(d.run(&id(&second)).await.get("finish_review").is_none());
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

#[tokio::test(flavor = "multi_thread")]
async fn a_timer_carries_the_request_and_only_the_current_plan_counts() {
    for closed in [false, true] {
        let d = Desk::new(Scripted::new([
            plan("active"),
            lookup(),
            call("runs.wait", json!({"minutes":1,"what":"sample update"})),
            answer("Waiting."),
        ]))
        .await;
        enable(&d).await;
        let chat = d.chat().await;
        let run = text(&d.say(&chat, "Check the sample").await, "run_id");
        assert!(d.until(&run, "waiting").await.get("finish_review").is_none());
        if closed {
            d.brain.then([plan("done"), answer("All checked.")]);
        } else {
            d.brain.then([answer("All checked.")]);
        }
        d.clock.advance(2 * MINUTE);
        let result = d.until(&run, "done").await;
        assert_eq!(result["result"], "All checked.");
        if closed {
            assert!(result.get("finish_review").is_none());
            assert_eq!(notices(&d).await[0]["kind"], "finished");
        } else {
            assert_eq!(result["finish_review"], "open_plan");
            let notice = notices(&d).await;
            assert_eq!(notice[0]["kind"], "review");
            assert!(!notice.to_string().contains("private"));
        }
        assert_eq!(d.brain.seen().len(), 2);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn new_direction_does_not_inherit_a_failed_call_or_an_old_plan() {
    let d = Desk::new(Scripted::new([
        plan("active"),
        failed_change(),
        call("messages.ask", json!({"question":"Which title?"})),
        answer("Waiting for a title."),
    ]))
    .await;
    enable(&d).await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Create a task").await, "run_id");
    d.until(&run, "waiting").await;
    d.brain.then([lookup(), answer("There are three.")]);
    assert_eq!(text(&d.say(&chat, "Skip that. Just count the records.").await, "run_id"), run);
    let result = d.until(&run, "done").await;
    assert!(result.get("finish_review").is_none());
    assert_eq!(notices(&d).await[0]["kind"], "finished");
    assert_eq!(d.brain.seen().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_approval_is_not_a_failed_attempt() {
    let d = Desk::new(Scripted::new([call("fixture.send", json!({"to":"sample"})), answer("Asked.")])).await;
    enable(&d).await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Send a sample").await, "run_id");
    d.until(&run, "waiting").await;
    let approval = id(&d.ok("approvals.list", json!({})).await[0]);
    d.brain.then([answer("I did not send it.")]);
    d.ok("approvals.answer", json!({"id":approval,"seen":testkit::seen(&approval),"approve":false})).await;
    assert!(d.until(&run, "done").await.get("finish_review").is_none());
    assert_eq!(d.world.sent.load(Ordering::SeqCst), 0);
    assert_eq!(d.brain.seen().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_later_note_cannot_confirm_an_interrupted_change() {
    let d = Desk::new(Scripted::new([call("fixture.slow_send", json!({"to":"sample"}))])).await;
    let agent = enable(&d).await;
    d.ok("agents.update", json!({"id":agent,"autonomy":"autonomous"})).await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Send and note it").await, "run_id");
    testkit::eventually("the fictional send started", || d.world.sent.load(Ordering::SeqCst) == 1).await;
    assert!(d.run(&run).await.get("finish_review").is_none());
    d.brain.then([call("fixture.note", json!({"text":"private note"})), answer("Done.")]);
    let d = d.crash().await;
    assert_eq!(d.until(&run, "done").await["finish_review"], "action_uncertain");
    for _ in 0..2 {
        let notice = notices(&d).await;
        assert_eq!(notice[0]["kind"], "review");
        assert!(!notice.to_string().contains("private"));
        assert_eq!(d.run(&run).await["finish_review"], "action_uncertain");
    }
    assert_eq!(d.noted(), 1);
    assert_eq!(d.world.sent.load(Ordering::SeqCst), 1);
    assert_eq!(d.brain.seen().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_settled_receipt_beats_the_lost_call_after_interruption() {
    for happened in [false, true] {
        let d =
            Desk::new(Scripted::new([call("fixture.post", json!({"to":"sample","text":"private"}))])).await;
        let agent = enable(&d).await;
        d.ok("agents.update", json!({"id":agent,"autonomy":"autonomous"})).await;
        let chat = d.chat().await;
        let run = text(&d.say(&chat, "Post a sample").await, "run_id");
        testkit::eventually("the fictional post started", || d.world.posted.load(Ordering::SeqCst) == 1)
            .await;
        d.brain.then([answer("Waiting for confirmation.")]);
        let d = d.crash().await;
        let waiting = d.until(&run, "waiting").await;
        assert!(waiting.get("finish_review").is_none());
        let receipt = id(&d.ok("receipts.list", json!({})).await[0]);
        d.brain.then([answer("Checked.")]);
        d.ok("receipts.settle", json!({"id":receipt,"happened":happened,"attempt":1})).await;
        let result = d.until(&run, "done").await;
        if happened {
            assert!(result.get("finish_review").is_none());
            assert_eq!(notices(&d).await[0]["kind"], "finished");
        } else {
            assert_eq!(result["finish_review"], "action_failed");
            assert_eq!(notices(&d).await[0]["kind"], "review");
        }
        assert_eq!(d.brain.seen().len(), 3);
        assert_eq!(d.world.posted.load(Ordering::SeqCst), 1);
    }
}

#[tokio::test]
async fn different_progress_cannot_mask_the_same_final_answer_or_erase_either_reply() {
    use chausar_providers::testkit::say;

    let result = "मंगलवार को पहले गोदाम से दस डिब्बे भेजे जा सकते हैं।\n\n".repeat(4);
    let d = Desk::new(Scripted::new([say("पहला गोदाम देख रहा हूँ।"), lookup(), answer(&result)])).await;
    enable(&d).await;
    let chat = d.chat().await;
    let first = ask(&d, &chat, "पहले गोदाम में कितना सामान है?").await;
    d.brain.then([say("मैं अब दूसरा गोदाम देख रहा हूँ।"), lookup(), answer(&result)]);
    let second = ask(&d, &chat, "दूसरे गोदाम का क्या हाल है?").await;
    assert_eq!(second["finish_review"], "repeat_reply");
    assert_eq!(first["result"], result);
    assert_eq!(second["result"], result);
    let transcript = d.said(&chat).await;
    assert_eq!(transcript.len(), 4);
    assert!(transcript[1].contains(&result) && transcript[3].contains(&result));
    let d = d.restart().await;
    for _ in 0..2 {
        assert_eq!(d.run(&id(&second)).await, second);
        let revision = format!("{}:{}", id(&second), second["updated_at"]);
        assert!(
            notices(&d)
                .await
                .as_array()
                .unwrap()
                .iter()
                .any(|n| n["kind"] == "review" && n["revision"] == revision)
        );
    }
    assert_eq!(d.said(&chat).await, transcript);
    assert_eq!(d.brain.seen().len(), 2);
}

#[tokio::test]
async fn progress_is_not_a_result_and_distinct_text_after_the_tool_counts() {
    use chausar_providers::testkit::say;

    let repeated = "I am checking the number of boxes at the warehouse and the shipping schedule. ".repeat(4);
    let d = Desk::new(Scripted::new([say(&repeated), lookup(), answer("None.")])).await;
    enable(&d).await;
    let chat = d.chat().await;
    ask(&d, &chat, "How many are pending?").await;
    d.brain.then([say(&repeated), lookup(), answer("None.")]);
    let short = ask(&d, &chat, "How many are missing?").await;
    assert!(short.get("finish_review").is_none());

    // An identical long closing paragraph must not hide two different results.
    let closing = "The next collection is at the loading bay at noon. ".repeat(4);
    for (request, count) in [("Check the east wing", "Three boxes."), ("Check the west wing", "Seven boxes.")]
    {
        d.brain.then([lookup(), say(count), lookup(), answer(&closing)]);
        assert!(ask(&d, &chat, request).await.get("finish_review").is_none());
    }
    assert_eq!(d.brain.seen().len(), 4);
}

#[tokio::test]
async fn owner_supplied_wording_and_a_reply_to_a_specific_message_are_distinct_requests() {
    let literal = "This is the exact wording of the reviewed handover for this warehouse. ".repeat(3);
    let d = Desk::new(Scripted::replying({
        let literal = literal.clone();
        move |_| vec![lookup(), answer(&literal)]
    }))
    .await;
    enable(&d).await;
    let chat = d.chat().await;
    ask(&d, &chat, "Read the approved note").await;
    let request = format!("Check the note and quote this wording exactly.\n\n{literal}");
    let quoted = ask(&d, &chat, &request).await;
    assert!(quoted.get("finish_review").is_none());
    let message = id(&d.ok("messages.list", json!({"conversation_id":chat})).await[0]);
    let sent = d
        .ok("messages.send", json!({"conversation_id":chat,"text":"Check this version","reply_to":message}))
        .await;
    let separate = d.until(&text(&sent, "run_id"), "done").await;
    assert!(separate.get("finish_review").is_none());
    assert_eq!(separate["result"], literal);
    assert_eq!(d.brain.seen().len(), 3);
}
