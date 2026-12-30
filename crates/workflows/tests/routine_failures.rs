//! Real ticks and end jobs with a manual clock and the local agent fixture.
mod common;

use chausar_kernel::{Code, Ctx, DAY, Empty, Error, HOUR, MINUTE, Module, NewEvent, Op, Setup, testkit};
use common::*;
use serde_json::{Value, json};
use std::sync::Arc;

async fn recurring(b: &Bench) -> Value {
    let r = b
        .op(
            "routines.save",
            json!({
                "title":"Check stock","schedule":{"every":"1m"},"do":{"prompt":"Count the crates"}
            }),
        )
        .await;
    json!({"id":r["id"]})
}

async fn due(b: &Bench, input: &Value) {
    let row = b.op("routines.get", input.clone()).await;
    b.set_clock(row["next_at"].as_i64().unwrap());
    testkit::eventually("the scheduled question", || {
        b.sql("SELECT count(*) FROM workflow_steps WHERE state='waiting' AND wait_kind='agent'") == ["1"]
    })
    .await;
}

fn credit(account: &str) -> Value {
    json!({"code":"budget_exceeded","message":"Account out of credit.",
        "recovery":"Add credit.","data":{"provider":account}})
}

async fn fail(b: &Bench, input: &Value, error: Value) -> Value {
    let waits = b.sql("SELECT wait_key FROM workflow_steps WHERE state='waiting' AND wait_kind='agent'");
    let id = waits[0].strip_prefix("agent_run:").unwrap();
    let run = b.w.runs.lock().unwrap().insert(id.into(), ("failed".into(), json!({"error":error})));
    assert_eq!(run.unwrap().0, "working");
    let ws = testkit::first_workspace(&b.k);
    b.k.db().write(|tx| tx.emit(NewEvent::new(&ws, "runs", "state", id, json!({"to":"failed"})))).unwrap();
    testkit::eventually("the occurrence settled", || {
        b.sql("SELECT outcome FROM routine_log ORDER BY id DESC LIMIT 1") == ["failed"]
    })
    .await;
    b.op("routines.get", input.clone()).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn provider_reset_uses_the_first_eligible_slot_and_caps_the_hold_at_one_day() {
    let b = Bench::new().await;
    let input = recurring(&b).await;
    for (delay, gap) in [(7 * MINUTE, 7 * MINUTE), (8 * MINUTE + 1, 9 * MINUTE), (9 * DAY, DAY)] {
        due(&b, &input).await;
        let mut err = credit("orchard");
        err["data"]["retry_at"] = json!(b.k.now() + delay);
        let row = fail(&b, &input, err).await;
        assert_eq!(row["next_at"], b.k.now() + gap);
        let ws = testkit::first_workspace(&b.k);
        b.k.db().write(|tx| chausar_workflows::routines::retime(tx, &ws)).unwrap();
        assert_eq!(b.op("routines.get", input.clone()).await["next_at"], row["next_at"]);
        assert_eq!(row["state"], "failing");
        assert_eq!(
            b.sql("SELECT count(*) FROM jobs WHERE kind='routines.tick' AND state IN ('queued','waiting')"),
            ["1"]
        );
    }
    due(&b, &input).await;
    let mut expired = credit("orchard");
    expired["data"]["retry_at"] = json!(b.k.now() - 1);
    let row = fail(&b, &input, expired).await;
    assert_eq!(row["next_at"], b.k.now() + 5 * MINUTE);
    b.w.answers.lock().unwrap().push(json!({"text":"All counted"}));
    b.op("routines.run_now", input.clone()).await;
    testkit::eventually("the owner verified the repair", || {
        b.sql("SELECT state FROM routines") == ["active"]
    })
    .await;
    let row = b.op("routines.get", input).await;
    assert_eq!(row["failures"], 0);
    assert_eq!(row["next_at"], b.k.now() + MINUTE);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_same_scheduled_failure_pauses_once_across_restart_and_resume_starts_fresh() {
    let b = Bench::new().await;
    let input = recurring(&b).await;
    for (account, gap) in [("orchard", 5), ("orchard", 10), ("harbour", 5), ("harbour", 10)] {
        due(&b, &input).await;
        let row = fail(&b, &input, credit(account)).await;
        assert_eq!(row["next_at"], b.k.now() + gap * MINUTE);
    }
    due(&b, &input).await;
    let row = fail(&b, &input, json!({"code":"internal","message":"Service fault."})).await;
    assert_eq!(row["state"], "failing");
    let mut b = b;
    for minutes in [5, 10, 20, 40] {
        due(&b, &input).await;
        let row = fail(&b, &input, credit("harbour")).await;
        assert_eq!(row["next_at"], b.k.now() + minutes * MINUTE);
        if minutes == 10 {
            b.k = crash(&b.k, &b.w).await;
        }
    }
    due(&b, &input).await;
    let paused = fail(&b, &input, credit("harbour")).await;
    assert_eq!(paused["state"], "paused");
    assert!(paused["next_at"].is_null());
    let advice = paused["last"]["recovery"].as_str().unwrap();
    assert!(advice.starts_with("Add credit.\n") && advice.contains("resume the routine"));
    let root = paused["last"]["run_id"].as_str().unwrap();
    b.k.db().write(|tx| chausar_workflows::routines::ended(tx, root)).unwrap();
    assert_eq!(b.sql("SELECT count(*) FROM events WHERE topic='routines' AND kind='trouble'"), ["2"]);
    assert_eq!(
        b.sql("SELECT count(*) FROM jobs WHERE kind='routines.tick' AND state IN ('queued','waiting')"),
        ["0"]
    );
    b.op("routines.resume", input.clone()).await;
    due(&b, &input).await;
    let row = fail(&b, &input, credit("harbour")).await;
    assert_eq!(row["failures"], 1);
    assert_eq!(row["next_at"], b.k.now() + 5 * MINUTE);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_account_failure_cannot_override_the_owners_edit_or_pause() {
    let b = Bench::new().await;
    let input = recurring(&b).await;
    due(&b, &input).await;
    let edit = b.op("routines.save", json!({
        "id":input["id"],"title":"New count","schedule":{"every":"2m"},"do":{"prompt":"Count the shelves"}
    })).await;
    let row = fail(&b, &input, credit("old")).await;
    assert_eq!(row["next_at"], edit["next_at"]);
    assert_eq!(row["failures"], 0);
    due(&b, &input).await;
    b.op("routines.pause", input.clone()).await;
    let paused = fail(&b, &input, credit("old")).await;
    assert_eq!(paused["state"], "paused");
    assert_eq!(paused["failures"], 0);
    assert!(paused["next_at"].is_null());
    assert_eq!(b.sql("SELECT count(*) FROM events WHERE topic='routines' AND kind='trouble'"), ["0"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_trial_and_a_cancelled_turn_do_not_count_as_account_failures() {
    let b = Bench::new().await;
    let input = recurring(&b).await;
    due(&b, &input).await;
    let first = fail(&b, &input, credit("orchard")).await;
    b.op("routines.test", input.clone()).await;
    testkit::eventually("trial turn", || {
        b.sql("SELECT count(*) FROM workflow_steps WHERE state='waiting' AND wait_kind='agent'") == ["1"]
    })
    .await;
    let trial = fail(&b, &input, credit("orchard")).await;
    assert_eq!(trial["failures"], 1);
    assert_eq!(trial["next_at"], first["next_at"]);
    due(&b, &input).await;
    let root = b.op("routines.get", input.clone()).await["run_id"].clone();
    b.op("workflows.run_cancel", json!({"id":root})).await;
    testkit::eventually("cancelled", || {
        b.sql("SELECT outcome FROM routine_log ORDER BY id DESC LIMIT 1") == ["stopped"]
    })
    .await;
    due(&b, &input).await;
    let next = fail(&b, &input, credit("orchard")).await;
    assert_eq!(next["failures"], 2);
    assert_eq!(next["next_at"], b.k.now() + 10 * MINUTE);
}

struct Account;
impl Module for Account {
    fn name(&self) -> &'static str {
        "account_fixture"
    }
    fn register(&self, s: &mut Setup) {
        s.ops.add(Op::read("fixture.account", "Check the account"), |c: Ctx, _: Empty| async move {
            match c.k.now() - testkit::START {
                0 => Ok(json!({})),
                MINUTE => Err(Error::new(Code::RateLimited, "Limit reached.")
                    .data(json!({"provider":"orchard","retry_at":testkit::START+12*MINUTE}))),
                _ => {
                    Err(Error::new(Code::AuthRequired, "Sign-in expired.")
                        .data(json!({"provider":"orchard"})))
                }
            }
        });
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_check_observes_the_rate_reset_and_a_sign_in_failure_pauses_without_starting_work() {
    let w = Arc::new(World::default());
    let mut all = modules(&w, 0);
    all.push(Box::new(Account));
    let b = Bench { k: testkit::kernel(all).await, w };
    let r = b
        .op(
            "routines.save",
            json!({
                "title":"Check access","schedule":{"every":"1m"},"check":{"op":"fixture.account"},
                "do":{"prompt":"Count the crates"}
            }),
        )
        .await;
    b.k.clock().advance(MINUTE);
    testkit::eventually("rate limit recorded", || b.sql("SELECT state FROM routines") == ["failing"]).await;
    let input = json!({"id":r["id"]});
    let row = b.op("routines.get", input.clone()).await;
    assert_eq!(row["next_at"], testkit::START + 12 * MINUTE);
    b.set_clock(testkit::START + 12 * MINUTE);
    testkit::eventually("sign-in required", || b.sql("SELECT state FROM routines") == ["paused"]).await;
    let row = b.op("routines.get", input).await;
    assert!(row["next_at"].is_null());
    assert!(row["last"]["recovery"].as_str().unwrap().contains("Sign in again"));
    assert!(b.w.asked.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_retried_check_in_is_one_occurrence_and_a_success_clears_the_streak() {
    let b = Bench::new().await;
    let input = recurring(&b).await;
    due(&b, &input).await;
    let unavailable = json!({"code":"conflict",
        "message":"The AI account, model or thinking level for this check-in is unavailable.",
        "recovery":"Check access in AI settings or change the AI for this check-in."});
    let first = fail(&b, &input, unavailable.clone()).await;
    let root = &first["last"]["run_id"];
    for _ in 0..4 {
        b.op("workflows.run_retry", json!({"id":root})).await;
        testkit::eventually("another attempt", || {
            b.sql("SELECT count(*) FROM workflow_steps WHERE state='waiting' AND wait_kind='agent'") == ["1"]
        })
        .await;
        let row = fail(&b, &input, unavailable.clone()).await;
        assert_eq!(row["state"], "failing");
        assert_eq!(row["failures"], 1);
        assert_eq!(row["next_at"], b.k.now() + 5 * MINUTE);
    }
    b.w.answers.lock().unwrap().push(json!({"text":"All counted"}));
    b.op("workflows.run_retry", json!({"id":root})).await;
    testkit::eventually("verified the account", || b.sql("SELECT state FROM routines") == ["active"]).await;
    assert_eq!(b.sql("SELECT outcome FROM routine_log"), ["done"]);
    due(&b, &input).await;
    let row = fail(&b, &input, unavailable).await;
    assert_eq!(row["failures"], 1);
    assert_eq!(row["next_at"], b.k.now() + 5 * MINUTE);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn skipping_a_temporary_limit_keeps_the_timer_across_restart_and_edits() {
    let mut b = Bench::new().await;
    let input = recurring(&b).await;
    let old = b.op("routines.get", input.clone()).await;
    let mut edit = json!({"id":input["id"],"expected":old["revision"],"title":old["title"],
        "schedule":old["schedule"],"do":old["do"],"limit_policy":"skip","catch_up":"once"});
    let saved = b.op("routines.save", edit.clone()).await;
    assert_ne!(saved["hash"], old["hash"]);
    assert_eq!(saved["next_at"], old["next_at"]);
    assert_eq!(saved["limit_policy"], "skip");
    let mut reset = credit("orchard");
    reset["data"]["retry_at"] = json!(testkit::START + HOUR);
    for i in 1..=3 {
        due(&b, &input).await;
        let row = fail(&b, &input, reset.clone()).await;
        assert_eq!(row["last"]["outcome"], "failed");
        assert!(row["last"]["run_id"].is_string());
        assert_eq!(row["state"], "active");
        assert_eq!(row["failures"], 0);
        assert_eq!(row["next_at"], testkit::START + (i + 1) * MINUTE);
        if i == 1 {
            b.k = crash(&b.k, &b.w).await;
            let list = b.op("routines.list", json!({})).await;
            assert_eq!(list[0]["limit_policy"], "skip");
            assert_eq!(list[0]["catch_up"], "once");
            assert!(list[0]["reads"].to_string().contains("usage limit"));
        }
    }
    assert_eq!(b.sql("SELECT count(DISTINCT run_id) FROM routine_log"), ["3"]);
    let latest = b.op("routines.get", input.clone()).await;
    edit["expected"] = latest["revision"].clone();
    edit["limit_policy"] = json!("wait");
    let wait = b.op("routines.save", edit).await;
    assert_eq!(wait["hash"], old["hash"]);
    assert_eq!(wait["next_at"], latest["next_at"]);
    due(&b, &input).await;
    let row = fail(&b, &input, reset).await;
    assert_eq!(row["next_at"], testkit::START + HOUR);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_limited_check_is_a_failed_read_and_the_next_slot_still_checks_sign_in() {
    let w = Arc::new(World::default());
    let mut all = modules(&w, 0);
    all.push(Box::new(Account));
    let b = Bench { k: testkit::kernel(all).await, w };
    let saved = b
        .op(
            "routines.save",
            json!({
                "title":"Check access","schedule":{"every":"1m"},"check":{"op":"fixture.account"},
                "limit_policy":"skip","catch_up":"skip","do":{"prompt":"Count the crates"}
            }),
        )
        .await;
    let input = json!({"id":saved["id"]});
    b.k.clock().advance(MINUTE);
    testkit::eventually("failed check", || b.sql("SELECT outcome FROM routine_log") == ["failed"]).await;
    let row = b.op("routines.get", input.clone()).await;
    assert!(row["last"]["run_id"].is_null());
    assert!(row["last"]["note"].as_str().unwrap().contains("Looking first did not work"));
    assert!(row["last"]["recovery"].as_str().unwrap().contains("next scheduled time"));
    assert_eq!(row["state"], "active");
    assert_eq!(row["next_at"], testkit::START + 2 * MINUTE);
    b.k.clock().advance(MINUTE);
    testkit::eventually("sign-in required", || b.sql("SELECT state FROM routines") == ["paused"]).await;
    assert_eq!(b.sql("SELECT count(*) FROM workflow_runs"), ["0"]);
    assert_eq!(b.sql("SELECT count(*) FROM events WHERE topic='routines' AND kind='finished'"), ["0"]);
    assert!(b.w.asked.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn changing_only_the_limit_requires_a_fresh_review_and_does_not_mask_missing_credit() {
    let b = Bench::new().await;
    let input = recurring(&b).await;
    let paused = b.op("routines.pause", input.clone()).await;
    let mut edit = json!({"id":input["id"],"title":paused["title"],"schedule":paused["schedule"],
        "do":paused["do"],"limit_policy":"later"});
    assert!(b.owner().call("routines.save", edit.clone()).await.is_err());
    edit["limit_policy"] = json!("skip");
    let changed = b.op("routines.save", edit).await;
    assert_eq!(changed["state"], "paused");
    assert!(changed["next_at"].is_null());
    let stale = b.owner().call("routines.resume", json!({"id":input["id"],"hash":paused["hash"]})).await;
    assert_eq!(stale.unwrap_err().code, Code::Conflict);
    b.op("routines.resume", json!({"id":input["id"],"hash":changed["hash"]})).await;
    due(&b, &input).await;
    let row = fail(&b, &input, credit("orchard")).await;
    assert_eq!(row["state"], "failing");
    assert_eq!(row["next_at"], b.k.now() + 5 * MINUTE);
}
