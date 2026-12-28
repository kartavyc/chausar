//! A lead that handed work out still knows who it is waiting for after a restart, also while an AI
//! usage limit holds the teammate or the lead, or a teammate has run out of budget.
mod common;

use chausar_kernel::testkit::START;
use chausar_kernel::{Code, Error, MINUTE};
use chausar_providers::testkit::{Scripted, Step, answer, call};
use common::*;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const ASK: &str = "Prepare the spring evening";

fn delegate_both() -> Step {
    Step::CallAll(vec![
        ("tasks.delegate".into(), json!({"agent":"Asha","title":"Design a banner"})),
        ("tasks.delegate".into(), json!({"agent":"Ravi","title":"Book a hall"})),
    ])
}

fn limit() -> Step {
    Step::Fail(
        Error::new(Code::RateLimited, "The AI reached its limit.")
            .data(json!({ "retry_at": START + 60 * MINUTE })),
    )
}

/// Everyone in the chat's one group of shared work, as the summary reads it.
async fn rows(d: &Desk, chat: &str) -> Vec<Value> {
    let page = d.ok("runs.helpers", json!({"scope":"chat","id":chat})).await;
    page["groups"][0].as_array().unwrap_or_else(|| panic!("no shared work in {page}")).clone()
}

fn row(rows: &[Value], agent: &str) -> Value {
    rows.iter().find(|r| r["agent_id"] == agent).unwrap_or_else(|| panic!("no {agent} in {rows:?}")).clone()
}

/// What the chat list and the team dialog say this run is waiting for.
async fn awaited(d: &Desk, chat: &str, run: &str) -> Value {
    let c = d.ok("conversations.get", json!({ "id": chat })).await;
    let active = c["active"].as_array().expect("active runs");
    active.iter().find(|r| r["id"] == run).expect("still active")["waiting_for"].clone()
}

fn waits(run: &Value) -> Vec<(String, String, String)> {
    let mut all: Vec<_> = run["waiting"]
        .as_array()
        .expect("waits")
        .iter()
        .map(|w| (text(w, "kind"), text(w, "key"), text(w, "id")))
        .collect();
    all.sort();
    all
}

async fn until_waits(d: &Desk, run: &str, kinds: &[&str]) -> Value {
    for _ in 0..2000 {
        let r = d.run(run).await;
        if r["state"] == "waiting" && waits(&r).iter().map(|w| w.0.as_str()).eq(kinds.iter().copied()) {
            return r;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    panic!("never waited for {kinds:?}: {:#}", d.run(run).await);
}

fn heard_by(d: &Desk, run: &str) -> Vec<String> {
    d.brain.seen().into_iter().filter(|s| s.run_id == run).map(|s| s.text()).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_teammate_held_by_a_usage_limit_is_still_named_after_a_restart() {
    let limited = AtomicBool::new(false);
    let d = Desk::new(Scripted::replying(move |s| {
        if s.system.starts_with("You are Asha") {
            vec![answer("Blue banner.")]
        } else if s.system.starts_with("You are Ravi") {
            if limited.swap(true, Ordering::SeqCst) { vec![answer("Hall booked.")] } else { vec![limit()] }
        } else if s.text().contains(" is done. Result:") {
            vec![answer("Both are back.")]
        } else if s.system.starts_with("You are Chausar") && s.text().contains(ASK) {
            vec![delegate_both(), answer("Asked both.")]
        } else {
            vec![answer("Noted.")]
        }
    }))
    .await;
    let asha = d.agent("Asha").await;
    let ravi = d.agent("Ravi").await;
    let chat = d.chat().await;
    let lead = text(&d.say(&chat, ASK).await, "run_id");
    d.until(&lead, "waiting").await;
    let team = rows(&d, &chat).await;
    let (banner, hall) = (row(&team, &asha), row(&team, &ravi));
    let (banner_run, hall_run) = (id(&banner), id(&hall));
    d.until(&banner_run, "done").await;
    let held = until_waits(&d, &hall_run, &["provider"]).await;
    assert_eq!(held["waiting"][0]["until"], START + 60 * MINUTE);

    // One finished reply does not wake the lead, and it no longer counts as awaited.
    let before = until_waits(&d, &lead, &["task"]).await;
    assert_eq!(before["waiting"][0]["key"], format!("task:{}", text(&hall, "task_id")));
    assert_eq!(before["waiting"][0]["title"], "Book a hall");
    assert_eq!(awaited(&d, &chat, &lead).await, json!(["Book a hall"]));

    let d = d.restart().await;
    assert_eq!(d.run(&lead).await["waiting"], before["waiting"]);
    assert_eq!(d.run(&hall_run).await["waiting"], held["waiting"]);
    assert_eq!(awaited(&d, &chat, &lead).await, json!(["Book a hall"]));
    let hall_row = row(&rows(&d, &chat).await, &ravi);
    assert_eq!(hall_row["state"], "waiting");
    assert_eq!(hall_row["task_id"], hall["task_id"]);
    assert_eq!(hall_row["parent_run_id"], lead);

    // Still inside the limit, nothing is asked again.
    d.clock.advance(30 * MINUTE);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(d.run(&hall_run).await["state"], "waiting");
    assert_eq!(heard_by(&d, &hall_run).len(), 1);
    assert_eq!(heard_by(&d, &lead).len(), 1);

    d.clock.advance(31 * MINUTE);
    let done = d.until(&lead, "done").await;
    assert_eq!(done["waiting"], json!([]));
    let heard = heard_by(&d, &lead);
    assert_eq!(heard.len(), 2, "both results arrive together: {heard:?}");
    assert!(heard[1].contains("Blue banner.") && heard[1].contains("Hall booked."), "{}", heard[1]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_result_that_arrives_while_the_leads_ai_is_held_is_kept_across_a_restart() {
    let limited = AtomicBool::new(false);
    let d = Desk::new(Scripted::replying(move |s| {
        if s.system.starts_with("You are Asha") {
            vec![Step::AwaitSteer, call("runs.report", json!({"blocked":"No logo."})), answer("Stuck.")]
        } else if s.system.starts_with("You are Ravi") {
            vec![Step::AwaitSteer, answer("Hall booked.")]
        } else if s.text().contains(" is stuck:") {
            if limited.swap(true, Ordering::SeqCst) {
                vec![answer("Asha still needs the logo.")]
            } else {
                vec![limit()]
            }
        } else if s.system.starts_with("You are Chausar") && s.text().contains(ASK) {
            vec![delegate_both(), answer("Asked both.")]
        } else {
            vec![answer("Noted.")]
        }
    }))
    .await;
    let asha = d.agent("Asha").await;
    let ravi = d.agent("Ravi").await;
    let chat = d.chat().await;
    let lead = text(&d.say(&chat, ASK).await, "run_id");
    d.until(&lead, "waiting").await;
    let mut team = rows(&d, &chat).await;
    for _ in 0..2000 {
        if [&asha, &ravi].iter().all(|a| row(&team, a)["can_guide"] == true) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
        team = rows(&d, &chat).await;
    }
    let guide = |r: &Value| json!({"id":r["id"],"expected_turn":r["turn"],"text":"Go ahead."});
    let (banner, hall) = (row(&team, &asha), row(&team, &ravi));
    d.ok("runs.guide", guide(&banner)).await;
    d.until(&id(&banner), "blocked").await;
    until_waits(&d, &lead, &["provider", "task", "task"]).await;
    d.ok("runs.guide", guide(&hall)).await;
    d.until(&id(&hall), "done").await;

    // The finished teammate drops off, but the lead cannot read the answer yet.
    let before = until_waits(&d, &lead, &["provider", "task"]).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(heard_by(&d, &lead).len(), 2);

    let d = d.restart().await;
    assert_eq!(waits(&d.run(&lead).await), waits(&before));
    assert_eq!(heard_by(&d, &lead).len(), 2);

    d.clock.advance(61 * MINUTE);
    until_waits(&d, &lead, &["task"]).await;
    let heard = heard_by(&d, &lead);
    assert_eq!(heard.len(), 3);
    assert!(heard[2].contains("Hall booked.") && heard[2].contains(" is stuck:"), "{}", heard[2]);
    assert_eq!(awaited(&d, &chat, &lead).await, json!(["Design a banner"]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_teammate_out_of_budget_is_still_awaited_after_a_restart() {
    let d = Desk::new(Scripted::replying(|s| {
        if s.system.starts_with("You are Ravi") {
            vec![call("runs.wait", json!({"minutes":1,"what":"the hall to open"})), answer("Checking.")]
        } else if s.text().contains(" is stuck:") {
            vec![answer("Ravi needs more turns.")]
        } else if s.system.starts_with("You are Chausar") && s.text().contains(ASK) {
            vec![
                call("tasks.delegate", json!({"agent":"Ravi","title":"Book a hall","budget":{"turns":1}})),
                answer("Asked Ravi."),
            ]
        } else {
            vec![answer("Noted.")]
        }
    }))
    .await;
    let ravi = d.agent("Ravi").await;
    let chat = d.chat().await;
    let lead = text(&d.say(&chat, ASK).await, "run_id");
    d.until(&lead, "waiting").await;
    let hall = row(&rows(&d, &chat).await, &ravi);
    d.until(&id(&hall), "waiting").await;
    d.clock.advance(2 * MINUTE);
    d.until(&id(&hall), "over_budget").await;
    for _ in 0..2000 {
        if heard_by(&d, &lead).len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    let before = until_waits(&d, &lead, &["task"]).await;

    let d = d.restart().await;
    assert_eq!(d.run(&lead).await["waiting"], before["waiting"]);
    assert_eq!(awaited(&d, &chat, &lead).await, json!(["Book a hall"]));
    let after = row(&rows(&d, &chat).await, &ravi);
    assert_eq!(after["state"], "over_budget");
    assert_eq!(after["task_id"], hall["task_id"]);
    assert_eq!(after["parent_run_id"], lead);
    assert_eq!(heard_by(&d, &lead).len(), 2);
}
