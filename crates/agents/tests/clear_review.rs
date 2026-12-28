//! What the owner is told when clearing a chat: a review is their choice, clearing never waits for
//! one, and a cleared chat is not learned from. Scripted model, manual clock, fictional words.
mod common;
use chausar_kernel::{Code, MINUTE, testkit::eventually};
use chausar_providers::testkit::{Scripted, Step, answer, data, fail};
use common::*;
use serde_json::{Value, json};
use std::time::Duration;

const LEARNED: &str = "Classes are planned every Monday morning.";

/// Answers chats, and does `review` when asked to look back at one.
async fn desk(review: Vec<Step>) -> Desk {
    Desk::new(Scripted::replying(move |s| {
        if s.system.contains("You look back at finished work") {
            review.clone()
        } else {
            vec![answer("The class list is ready.")]
        }
    }))
    .await
}
fn finds() -> Step {
    data(json!({"memories":[{"text":LEARNED,"kind":"fact","subject":null,"quote":null}],"skill":null}))
}
async fn chat(d: &Desk) -> String {
    let c = d.chat().await;
    let words = "Please prepare the class list, because we always plan every class on Monday morning.";
    d.until(&text(&d.say(&c, words).await, "run_id"), "done").await;
    c
}
async fn status(d: &Desk, c: &str) -> Value {
    d.ok("skills.review_status", json!({"id":c})).await
}
async fn review(d: &Desk, c: &str) {
    let key = status(d, c).await["key"].clone();
    d.ok("skills.review_chat", json!({"id":c,"key":key})).await;
}
async fn clear(d: &Desk, c: &str) {
    d.ok("conversations.clear", json!({"id":c})).await;
    assert!(d.said(c).await.is_empty());
}
fn reviews(d: &Desk) -> usize {
    d.brain.seen().iter().filter(|s| s.system.contains("You look back at finished work")).count()
}
async fn learned(d: &Desk) -> Vec<Value> {
    let all = d.ok("memory.list", json!({})).await;
    all.as_array().unwrap().iter().filter(|m| m["text"] == LEARNED).cloned().collect()
}
async fn settled(d: &Desk) {
    eventually("the review jobs to end", || {
        let open: i64 =
            d.k.db()
                .read(|db| {
                    Ok(db.query_row(
                        "SELECT count(*) FROM jobs WHERE kind='agents.learn' AND state IN ('queued','running','waiting')",
                        [],
                        |r| r.get(0),
                    )?)
                })
                .unwrap();
        open == 0
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn clearing_never_starts_a_review_even_with_automatic_ones_on() {
    let d = desk(vec![finds()]).await;
    let agent = d.review_agent().await;
    d.allow_reviews(&agent, 10, false).await;
    let was = json!({"turns":0,"idle_minutes":10,"archive":false});
    let now = json!({"turns":0,"idle_minutes":10,"archive":true});
    d.ok("skills.set_review_timing", json!({"expected":was,"timing":now})).await;
    let c = chat(&d).await;
    clear(&d, &c).await;
    // The quiet period of the replies that are gone runs out.
    d.clock.advance(30 * MINUTE);
    settled(&d).await;
    assert_eq!(reviews(&d), 0);
    assert!(learned(&d).await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_finished_review_saved_stays_and_names_the_cleared_chat() {
    let d = desk(vec![finds()]).await;
    let c = chat(&d).await;
    review(&d, &c).await;
    settled(&d).await;
    assert!(status(&d, &c).await["reviewed_at"].is_number());
    // Reviewing alone clears nothing.
    assert!(!d.said(&c).await.is_empty());
    clear(&d, &c).await;
    let kept = learned(&d).await;
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0]["origin"]["conversation_id"], c);
    assert_eq!(status(&d, &c).await["replies"], 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn clearing_during_a_review_saves_nothing_from_it() {
    let d = desk(vec![Step::Pause(Duration::from_millis(800)), finds()]).await;
    let c = chat(&d).await;
    review(&d, &c).await;
    eventually("the review to begin", || reviews(&d) == 1).await;
    clear(&d, &c).await;
    settled(&d).await;
    assert!(learned(&d).await.is_empty());
    let after = status(&d, &c).await;
    assert!(after["reviewed_at"].is_null() && after["key"].is_null());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_review_is_not_reported_as_done_and_does_not_block_clearing() {
    let d = desk(vec![fail(Code::Unavailable, "The scripted model is away.")]).await;
    let c = chat(&d).await;
    review(&d, &c).await;
    settled(&d).await;
    let after = status(&d, &c).await;
    assert!(after["reviewed_at"].is_null() && after["pending"] == false);
    assert_eq!(after["replies"], 1);
    clear(&d, &c).await;
    assert!(learned(&d).await.is_empty());
}
