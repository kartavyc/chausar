//! Exercise actual jobs and a manual clock, never a real provider.
mod common;
use chausar_kernel::{Actor, Code, MINUTE, Role, testkit::eventually};
use chausar_providers::testkit::{Scripted, answer, data};
use common::*;
use serde_json::{Value, json};

async fn desk() -> Desk {
    Desk::new(Scripted::replying(|s| {
        if s.system.contains("You look back at finished work") {
            vec![data(json!({"memories":[],"skill":null}))]
        } else {
            vec![answer("The draft is ready for your review.")]
        }
    }))
    .await
}

fn timing(turns: u8, idle: u8, archive: bool) -> Value {
    json!({"turns":turns,"idle_minutes":idle,"archive":archive})
}
async fn set(d: &Desk, expected: Value, timing: Value) {
    d.ok("skills.set_review_timing", json!({"expected":expected,"timing":timing})).await;
}
async fn say(d: &Desk, c: &str, label: &str) {
    let line = format!(
        "{label} Please review these class dates every Monday before preparing the next draft of the report."
    );
    d.until(&text(&d.say(c, &line).await, "run_id"), "done").await;
}
async fn status(d: &Desk, c: &str) -> Value {
    d.ok("skills.review_status", json!({"id":c})).await
}
fn pending(d: &Desk) -> Vec<i64> {
    d.k.db().read(|db| {
        let mut q=db.prepare("SELECT run_at FROM jobs WHERE kind='agents.learn' AND state IN ('queued','running','waiting')")?;
        Ok(q.query_map([],|r|r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }).unwrap()
}
fn reviews(d: &Desk) -> Vec<String> {
    d.brain
        .seen()
        .iter()
        .filter(|s| s.system.contains("You look back at finished work"))
        .map(|s| {
            assert!(!s.own_tools && s.tools.is_empty() && !s.had_mcp && !s.network);
            assert!(s.history.is_empty() && s.session.is_none());
            s.text()
        })
        .collect()
}
async fn reviewed(d: &Desk, n: usize) {
    eventually("the expected review to finish", || reviews(d).len() >= n && pending(d).is_empty()).await;
    assert_eq!(reviews(d).len(), n);
}

#[tokio::test(flavor = "multi_thread")]
async fn quiet_time_moves_to_the_last_completed_reply() {
    let d = desk().await;
    let agent = d.review_agent().await;
    d.allow_reviews(&agent, 10, false).await;
    let c = d.chat().await;
    set(&d, timing(0, 10, false), timing(0, 15, false)).await;
    say(&d, &c, "First").await;
    assert_eq!(pending(&d), vec![d.k.now() + 15 * MINUTE]);
    d.clock.advance(13 * MINUTE);
    say(&d, &c, "Second").await;
    assert_eq!(pending(&d), vec![d.k.now() + 15 * MINUTE]);
    assert_eq!(status(&d, &c).await["replies"], 2);
    d.clock.advance(15 * MINUTE);
    reviewed(&d, 1).await;
    let review = status(&d, &c).await;
    assert_eq!(review["replies"], 0);
    assert!(review["reviewed_at"].is_number() && review["key"].is_null());
    assert!(reviews(&d)[0].contains("First") && reviews(&d)[0].contains("Second"));
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_owner_can_review_once_and_only_the_previewed_replies() {
    let d = desk().await;
    let c = d.chat().await;
    let member =
        d.k.ctx(Actor::Person { device_id: "test".into(), role: Role::Member }, d.owner().workspace().ok());
    let update = json!({"expected":timing(0,10,false),"timing":timing(0,0,false)});
    assert!(member.call("skills.set_review_timing", update.clone()).await.is_err());
    d.ok("skills.set_review_timing", update.clone()).await;
    assert_eq!(d.call("skills.set_review_timing", update).await.unwrap_err().code, Code::Conflict);
    say(&d, &c, "Private words").await;
    let first = status(&d, &c).await;
    assert!(!first.to_string().contains("Private words"));
    assert!(member.call("skills.review_status", json!({"id":c})).await.is_err());
    say(&d, &c, "Other words").await;
    assert!(pending(&d).is_empty());
    assert!(d.call("skills.review_chat", json!({"id":c,"key":first["key"]})).await.is_err());
    let request = json!({"id":c,"key":status(&d,&c).await["key"]});
    assert!(member.call("skills.review_chat", request.clone()).await.is_err());
    let (a, b) = tokio::join!(
        d.call("skills.review_chat", request.clone()),
        d.call("skills.review_chat", request.clone())
    );
    assert_ne!(a.is_ok(), b.is_ok());
    reviewed(&d, 1).await;
    assert!(d.call("skills.review_chat", request).await.is_err());
    d.ok("skills.set_learning", json!({"level":"off","expected":"suggest"})).await;
    assert!(d.call("skills.review_status", json!({"id":c})).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn only_completed_turns_count_and_archive_is_a_separate_opt_in() {
    let d = desk().await;
    let agent = d.review_agent().await;
    d.allow_reviews(&agent, 10, false).await;
    let c = d.chat().await;
    let mut current = timing(0, 10, false);
    for n in [40, 20, 10] {
        let t = timing(n, 0, false);
        set(&d, current, t.clone()).await;
        current = t;
    }
    for i in 0..9 {
        say(&d, &c, &format!("Item-{i}")).await;
    }
    assert_eq!(status(&d, &c).await["replies"], 9);
    assert!(pending(&d).is_empty() && reviews(&d).is_empty());
    say(&d, &c, "Tenth").await;
    reviewed(&d, 1).await;
    assert!(reviews(&d)[0].contains("Tenth"));
    say(&d, &c, "Eleventh").await;
    d.ok("conversations.archive", json!({"id":c})).await;
    assert!(pending(&d).is_empty());
    d.ok("conversations.restore", json!({"id":c})).await;
    set(&d, current, timing(0, 0, true)).await;
    d.ok("conversations.archive", json!({"id":c})).await;
    reviewed(&d, 2).await;
    assert!(reviews(&d)[1].contains("Eleventh"));
    assert!(!reviews(&d)[1].contains("Tenth"));
}

#[tokio::test(flavor = "multi_thread")]
async fn higher_thresholds_start_once_each_and_do_not_replay_the_previous_batch() {
    let d = desk().await;
    let agent = d.review_agent().await;
    d.allow_reviews(&agent, 10, false).await;
    let c = d.chat().await;
    let mut old = timing(0, 10, false);
    for (index, n) in [20u8, 40].into_iter().enumerate() {
        let new = timing(n, 0, false);
        set(&d, old, new.clone()).await;
        old = new;
        for i in 1..n {
            say(&d, &c, &format!("Batch{n} item {i}")).await;
        }
        assert_eq!(status(&d, &c).await["replies"], n - 1);
        assert!(pending(&d).is_empty());
        assert_eq!(reviews(&d).len(), index);
        say(&d, &c, &format!("Batch{n} final")).await;
        reviewed(&d, index + 1).await;
        let prompt = &reviews(&d)[index];
        assert!(prompt.contains(&format!("Batch{n} item 1")) && prompt.contains(&format!("Batch{n} final")));
        assert_eq!(prompt.matches("Owner:").count(), usize::from(n));
        assert_eq!(status(&d, &c).await["replies"], 0);
    }
}
