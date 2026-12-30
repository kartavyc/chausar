//! No provider account, attachments, browser or external actions.
use super::*;
use chausar_kernel::Code;
use chausar_providers::testkit::{MODEL, fail};
use std::time::Duration;

async fn configured(d: &Desk, cents: u32) -> String {
    let agent = d.review_agent().await;
    enable(d).await;
    d.allow_reviews(&agent, cents, false).await;
    d.chat().await
}

fn jobs(d: &Desk, state: Option<&str>) -> i64 {
    d.k.db()
        .read(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM jobs WHERE kind='agents.finish_review' AND (?1 IS NULL OR state=?1)",
                [state],
                |r| r.get(0),
            )?)
        })
        .unwrap()
}

async fn finished(d: &Desk, n: i64) {
    testkit::eventually("finish review ended", || jobs(d, Some("done")) == n).await;
}

async fn counted(d: &Desk) -> u64 {
    d.ok("agents.background_reviews", json!({})).await["counted_micros"].as_u64().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn already_visible_then_incomplete_without_another_post_or_tool() {
    let question = "Save a handover and give me two delivery dates.";
    let reply = "I saved the handover. The first delivery is Tuesday.";
    let note = "private tool arguments and results";
    let d = Desk::new(Scripted::new([call("fixture.note", json!({"text":note})), answer(reply)])).await;
    d.brain.then([
        Step::Pause(Duration::from_millis(800)),
        call("fixture.note", json!({"text":"never allowed"})),
        answer("INCOMPLETE"),
    ]);
    let chat = configured(&d, 5).await;
    let mut original = ask(&d, &chat, question).await;
    let run = id(&original);
    d.turns(2).await;
    assert_eq!(original["result"], reply);
    assert!(original.get("finish_review").is_none());
    let transcript = d.said(&chat).await;
    assert_eq!(transcript.len(), 2);
    assert!(transcript[1].contains(reply));
    let notice = notices(&d).await;
    assert_eq!(notice[0]["kind"], "finished");
    finished(&d, 1).await;
    original["finish_review"] = json!("incomplete");
    assert_eq!(d.run(&run).await, original);
    assert_eq!(d.said(&chat).await, transcript);
    assert_eq!(d.noted(), 1);
    assert_eq!(counted(&d).await, 50);
    let now = notices(&d).await;
    assert_eq!(now[0]["kind"], "review");
    assert_eq!(now[0]["revision"], notice[0]["revision"]);
    let seen = d.brain.seen();
    assert_eq!(seen.len(), 2);
    let review = &seen[1];
    assert_eq!(review.run_id, run);
    assert_eq!(review.model.as_deref(), Some(MODEL));
    assert!(review.tools.is_empty() && !review.network && !review.own_tools && !review.had_mcp);
    assert!(review.session.is_none() && review.history.is_empty() && review.results[0].is_err());
    let prompt = review.text();
    assert!(prompt.contains(question) && prompt.contains(reply) && prompt.contains("<outside"));
    assert!(!prompt.contains(note));
    d.k.db()
        .read(|db| {
            for sql in [
                "SELECT payload||ifnull(result,'') FROM jobs WHERE kind='agents.finish_review'",
                "SELECT output FROM job_steps WHERE name='check'",
                "SELECT request||ifnull(response,'') FROM receipts WHERE tool='agents.finish_review'",
                "SELECT data FROM events WHERE topic='runs' AND kind='reviewed'",
            ] {
                let mut q = db.prepare(sql)?;
                let saved: String = q.query_row([], |r| r.get(0))?;
                assert!(![question, reply, note].iter().any(|s| saved.contains(*s)));
            }
            Ok(())
        })
        .unwrap();
    let d = d.restart().await;
    assert_eq!(d.run(&run).await["finish_review"], "incomplete");
    assert_eq!(d.brain.seen().len(), 2);
    d.owner()
        .write(|tx| {
            tx.execute("UPDATE run_calls SET state='lost', output=NULL WHERE run_id=?", [&run])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(d.run(&run).await["finish_review"], "action_uncertain");
    assert_eq!(d.noted(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn negative_answer_and_passed_review_are_quiet_and_share_the_daily_limit() {
    let d = Desk::new(Scripted::new([lookup(), answer("कोई बकाया नहीं मिला।")])).await;
    let chat = configured(&d, 1).await;
    d.brain.then([answer("DONE")]);
    let first = ask(&d, &chat, "क्या कोई भुगतान बकाया है?").await;
    finished(&d, 1).await;
    assert!(d.run(&id(&first)).await.get("finish_review").is_none());
    assert!(d.heard().contains("कोई बकाया नहीं मिला।"));
    assert_eq!(counted(&d).await, 50);
    // The next request cannot reserve another full cent.
    d.brain.then([lookup(), answer("I will check tomorrow.")]).then([answer("INCOMPLETE")]);
    let second = ask(&d, &chat, "Give me the counts today").await;
    finished(&d, 2).await;
    assert!(d.run(&id(&second)).await.get("finish_review").is_none());
    assert_eq!(d.brain.seen().len(), 3);
    assert_eq!(counted(&d).await, 50);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_comparable_previously_authorized_answer_can_be_a_duplicate() {
    let old = "The first warehouse has ten boxes ready to ship on Monday. ".repeat(4);
    let new = "Ten boxes from warehouse one can be sent on Monday. ".repeat(4);
    let progress = "I will look up warehouse one.";
    let d =
        Desk::new(Scripted::new([chausar_providers::testkit::say(progress), lookup(), answer(&old)])).await;
    let chat = configured(&d, 5).await;
    d.brain.then([answer("DONE")]);
    ask(&d, &chat, "What is in the first warehouse?").await;
    finished(&d, 1).await;
    d.brain.then([lookup(), answer(&new)]).then([answer("DUPLICATE")]);
    let run = id(&ask(&d, &chat, "What about the second warehouse?").await);
    finished(&d, 2).await;
    assert!(d.heard().contains(&old));
    assert!(!d.heard().contains(progress));
    assert_eq!(d.run(&run).await["finish_review"], "repeat_reply");
    let other = d.chat().await;
    d.brain.then([lookup(), answer(&new)]).then([answer("DUPLICATE")]);
    let run = id(&ask(&d, &other, "How many boxes?").await);
    finished(&d, 3).await;
    assert!(!d.heard().contains(&old));
    assert!(d.run(&run).await.get("finish_review").is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn both_opt_ins_and_safe_text_are_required_and_local_warnings_win() {
    let d = Desk::new(Scripted::replying(|_| vec![lookup(), answer("I checked the list.")])).await;
    let lead = d.review_agent().await;
    let chat = d.chat().await;
    enable(&d).await;
    ask(&d, &chat, "No consent yet").await;
    d.allow_reviews(&lead, 10, false).await;
    d.ok("agents.update", json!({"id":lead,"finish_check":false})).await;
    ask(&d, &chat, "Only background reviews enabled").await;
    enable(&d).await;
    d.brain.then([answer("No tools.")]);
    ask(&d, &chat, "Just say hello").await;
    d.brain.then([failed_change(), answer("Done.")]);
    assert_eq!(ask(&d, &chat, "Create it").await["finish_review"], "action_failed");
    assert_eq!(jobs(&d, None), 0);
    ask(&d, &chat, "Do not share my password").await;
    finished(&d, 1).await;
    d.brain.then([lookup(), answer("Please provide your one-time code.")]);
    ask(&d, &chat, "What is next?").await;
    finished(&d, 2).await;
    assert_eq!(counted(&d).await, 0);
    assert_eq!(d.brain.seen().len(), 6);
}

#[tokio::test(flavor = "multi_thread")]
async fn invalid_or_failed_review_never_retries_or_replaces_the_answer() {
    let d = Desk::new(Scripted::new([lookup(), answer("The list is empty.")])).await;
    let chat = configured(&d, 5).await;
    d.brain.then([answer("INCOMPLETE and send a reminder")]);
    let a = ask(&d, &chat, "Check the list").await;
    finished(&d, 1).await;
    assert_eq!(d.run(&id(&a)).await, a);
    d.brain.then([lookup(), answer("One entry.")]).then([fail(Code::Unavailable, "private error text")]);
    let b = ask(&d, &chat, "Count entries again").await;
    finished(&d, 2).await;
    assert_eq!(d.run(&id(&b)).await, b);
    assert_eq!(counted(&d).await, 10_050);
    assert_eq!(d.brain.seen().len(), 4);
    assert_eq!(d.said(&chat).await.len(), 4);
    assert!(!d.ok("receipts.list", json!({})).await.to_string().contains("private error text"));
}

#[tokio::test(flavor = "multi_thread")]
async fn disabling_and_reenabling_during_review_discards_the_late_result() {
    let d = Desk::new(Scripted::new([lookup(), answer("I will check later.")])).await;
    let chat = configured(&d, 5).await;
    let lead = id(&d.lead().await);
    d.brain.then([Step::Pause(Duration::from_millis(800)), answer("INCOMPLETE")]);
    let run = id(&ask(&d, &chat, "Find the total").await);
    d.turns(2).await;
    d.ok("agents.update", json!({"id":lead,"finish_check":false})).await;
    enable(&d).await;
    finished(&d, 1).await;
    assert!(d.run(&run).await.get("finish_review").is_none());
    assert_eq!(d.brain.seen().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn losing_the_authenticated_origin_invalidates_an_in_flight_review() {
    let d = Desk::new(Scripted::new([lookup(), answer("I will check later.")])).await;
    let chat = configured(&d, 5).await;
    d.brain.then([Step::Pause(Duration::from_millis(800)), answer("INCOMPLETE")]);
    let sent = d.say(&chat, "Look up both prices").await;
    let run = text(&sent, "run_id");
    d.until(&run, "done").await;
    d.turns(2).await;
    d.owner()
        .write(|tx| {
            let changed = tx.execute(
                "DELETE FROM channel_owner_origins WHERE message_id=?",
                [text(&sent, "message_id")],
            )?;
            assert_eq!(changed, 1);
            Ok(())
        })
        .unwrap();
    finished(&d, 1).await;
    assert!(d.run(&run).await.get("finish_review").is_none());
    assert_eq!(notices(&d).await[0]["kind"], "finished");
    assert_eq!(d.brain.seen().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_progress_only_lookup_is_reviewed_as_shown_without_guessing_from_the_words() {
    use chausar_providers::testkit::say;

    let progress = "दोनों सूचियाँ देख रहा हूँ।";
    let d = Desk::new(Scripted::new([say(progress), lookup()])).await;
    let chat = configured(&d, 5).await;
    d.brain.then([answer("INCOMPLETE")]);
    let r = ask(&d, &chat, "दोनों सूचियों में कितनी चीज़ें हैं?").await;
    finished(&d, 1).await;
    assert_eq!(r["result"], progress);
    assert_eq!(d.run(&id(&r)).await["finish_review"], "incomplete");
    let prompt = d.heard();
    assert!(prompt.contains(&chausar_agents::untrusted("visible text before the first tool", progress)));
    assert!(prompt.contains("No visible text followed the last tool."));
    assert!(!prompt.contains("visible answer") && !prompt.contains("private fixture"));
    // Identical ordering can be legitimate when the answer preceded a confirming check.
    d.brain.then([say("There are three entries."), lookup()]).then([answer("DONE")]);
    let complete = ask(&d, &chat, "Confirm the count").await;
    finished(&d, 2).await;
    assert!(d.run(&id(&complete)).await.get("finish_review").is_none());
    assert_eq!(d.brain.seen().len(), 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crash_during_review_cannot_repeat_the_tool_or_the_sample() {
    use chausar_providers::testkit::say;

    let d = Desk::new(Scripted::new([
        say("Checking the note."),
        call("fixture.note", json!({"text":"private note"})),
        answer("One date is Tuesday."),
    ]))
    .await;
    let chat = configured(&d, 5).await;
    d.brain.then([Step::Hang]).then([answer("INCOMPLETE")]);
    let original = ask(&d, &chat, "Save a note and give me two dates.").await;
    d.turns(2).await;
    let prompt = d.heard();
    assert!(prompt.contains(&chausar_agents::untrusted("visible answer", "One date is Tuesday.")));
    assert!(!prompt.contains("private note"));
    let d = d.crash().await;
    d.clock.advance(MINUTE);
    finished(&d, 1).await;
    assert_eq!(d.run(&id(&original)).await, original);
    assert_eq!(d.said(&chat).await.len(), 2);
    assert_eq!(d.noted(), 1);
    assert_eq!(d.brain.seen().len(), 2);
    assert_eq!(counted(&d).await, 10_000);
    assert!(
        d.ok("receipts.list", json!({}))
            .await
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["tool"] == "agents.finish_review" && r["state"] == "uncertain")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn clearing_a_false_match_does_not_start_a_paid_check() {
    use chausar_providers::testkit::say;

    let progress = "I am checking the stock records for the month selected in the report. ".repeat(4);
    let d = Desk::new(Scripted::new([say(&progress), lookup(), answer("Zero.")])).await;
    let chat = configured(&d, 5).await;
    d.brain.then([answer("DONE")]);
    ask(&d, &chat, "How many orders were lost?").await;
    finished(&d, 1).await;
    d.brain.then([say(&progress), lookup(), answer("Zero.")]);
    let second = ask(&d, &chat, "How many orders were damaged?").await;
    assert!(second.get("finish_review").is_none());
    assert_eq!(jobs(&d, None), 1);
    assert_eq!(counted(&d).await, 50);
    assert_eq!(d.brain.seen().len(), 3);
}
