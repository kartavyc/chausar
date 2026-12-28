//! Plan first is kept by the engine: until the owner says yes to the plan, nothing that changes
//! anything happens, whatever the model calls and at whatever level the agent works.
mod common;
use chausar_kernel::Code;
use chausar_providers::runtime::{Capabilities, OwnAct, OwnKind, Runtime};
use chausar_providers::testkit::{Scripted, Step, answer, call};
use common::*;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;
use std::time::Duration;

const LEVELS: [&str; 4] = ["suggest", "prepare", "within_limits", "autonomous"];
const PLAN: fn() -> Value = || json!({ "steps": [{ "text": "Write the note", "state": "active" }] });

async fn desk(level: &str, plan_first: bool) -> (Desk, String) {
    let note = || call("fixture.note", json!({ "text": "ring the plumber" }));
    let d =
        Desk::new(Scripted::new([note(), call("runs.plan", PLAN()), answer("Waiting for your yes.")])).await;
    let lead = d.lead().await;
    d.ok("agents.update", json!({ "id": lead["id"], "autonomy": level, "plan_first": plan_first })).await;
    (d, id(&lead))
}
#[tokio::test(flavor = "multi_thread")]
async fn nothing_changes_before_the_owner_says_yes_at_any_level() {
    for level in LEVELS {
        let (d, _) = desk(level, true).await;
        d.brain.then([call("fixture.note", json!({ "text": "ring the plumber" })), answer("Done.")]);
        let conv = d.chat().await;
        let run = text(&d.say(&conv, "Note that I must ring the plumber").await, "run_id");
        let r = d.until(&run, "waiting").await;
        assert_eq!(r["plan_gate"], "asked", "{level}: {r:#}");
        assert_eq!(r["waiting"][0]["kind"], "owner", "{level}");
        assert_eq!(d.world.noted.load(Ordering::SeqCst), 0, "{level}: changed before the yes");
        let first = d.brain.last().expect("a turn").results;
        let e = first[0].clone().expect_err("the change is refused");
        assert_eq!(e.code, Code::Denied, "{level}: {e:?}");
        assert!(first[1].is_ok(), "{level}: the plan itself is accepted");

        // An agent, even the same one, cannot say yes for the owner.
        let q = question_in(&d, &conv).await;
        let lead = d.lead().await;
        let own = chausar_kernel::testkit::agent(&d.k, lead["id"].as_str().expect("id"));
        assert!(
            own.call("messages.answer", json!({ "id": q, "answer": "Yes, start" })).await.is_err(),
            "{level}"
        );
        assert_eq!(d.run(&run).await["plan_gate"], "asked", "{level}");

        d.ok("messages.answer", json!({ "id": q, "answer": "Yes, start" })).await;
        // Where the level asks before any change, the note itself now waits for its own yes.
        let r = d.until(&run, if level == "suggest" { "waiting" } else { "done" }).await;
        assert_eq!(r["plan_gate"], "approved", "{level}");
        if level != "suggest" {
            assert_eq!(d.world.noted.load(Ordering::SeqCst), 1, "{level}: it goes ahead after the yes");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_no_keeps_the_gate_closed_and_tells_the_agent_what_to_change() {
    let (d, _) = desk("autonomous", true).await;
    d.brain.then([call("fixture.note", json!({ "text": "again" })), answer("Waiting again.")]);
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Note it").await, "run_id");
    d.until(&run, "waiting").await;
    let q = question_in(&d, &conv).await;
    d.ok("messages.answer", json!({ "id": q, "answer": "Leave out the last step" })).await;
    let r = d.until(&run, "done").await;
    assert_eq!(d.world.noted.load(Ordering::SeqCst), 0);
    assert!(d.brain.seen().iter().any(|s| s.text().contains("Leave out the last step")));
    assert!(d.heard().contains("Leave out the last step"), "{}", d.heard());
    assert_eq!(r["plan_gate"], "needed", "{r:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_the_switch_there_is_no_gate() {
    let (d, _) = desk("autonomous", false).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Note it").await, "run_id");
    let r = d.until(&run, "done").await;
    assert!(r["plan_gate"].is_null(), "{r:#}");
    assert_eq!(d.world.noted.load(Ordering::SeqCst), 1);
}

/// What a program does with tools of its own is not seen by the engine, so before the yes it has none,
/// and a program that asks all the same is refused without a card.
#[tokio::test(flavor = "multi_thread")]
async fn a_program_uses_nothing_of_its_own_before_the_yes() {
    let build = || Step::Ask {
        acts: vec![OwnAct {
            request_id: None,
            program: "Hermes".into(),
            kind: OwnKind::Command,
            what: "make".into(),
            paths: vec![],
            request: json!({ "rawInput": { "command": "make" } }),
            confined: true,
        }],
        wait: Duration::from_secs(20),
    };
    let d = Desk::new(Scripted::new([build(), call("runs.plan", PLAN()), answer("Waiting.")])).await;
    d.brain.can(Capabilities { executes: true, ..d.brain.capabilities() });
    d.brain.then([build(), answer("Built.")]);
    let lead = text(&d.lead().await, "id");
    d.ok("agents.update", json!({ "id": lead, "autonomy": "autonomous", "plan_first": true })).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Build it").await, "run_id");
    d.until(&run, "waiting").await;
    let before = d.brain.last().expect("a turn");
    assert!(!before.own_tools, "it was let loose before the yes");
    assert_eq!(before.results[0].as_ref().expect("an answer"), &json!("no"));

    let q = question_in(&d, &conv).await;
    d.ok("messages.answer", json!({ "id": q, "answer": "Yes, start" })).await;
    d.until(&run, "done").await;
    let after = d.brain.last().expect("a turn");
    assert!(after.own_tools);
    assert_eq!(after.results[0].as_ref().expect("an answer"), &json!("yes"));
    assert_eq!(d.ok("approvals.list", json!({})).await, json!([]), "no card, before or after");
}

async fn question_in(d: &Desk, conv: &str) -> String {
    let page = d.ok("messages.list", json!({ "conversation_id": conv })).await.to_string();
    let at = page.find("\"id\":\"pln").unwrap_or_else(|| panic!("a plan question in {page}"));
    page[at + 6..].split('"').next().expect("an id").to_string()
}

/// Stop everything is one call, and it reaches a model that is still answering.
#[tokio::test(flavor = "multi_thread")]
async fn stop_everything_cuts_off_an_ai_that_is_answering() {
    use chausar_providers::testkit::{Step, say};
    let d = Desk::new(Scripted::replying(|_| vec![say("Working."), Step::Hang])).await;
    let (a, b) = (d.chat().await, d.chat().await);
    let first = text(&d.say(&a, "Take your time").await, "run_id");
    d.turns(1).await;
    let second = d.say(&b, "And you too").await;
    let stopped = d.ok("runs.stop", json!({ "all": true })).await;
    assert!(stopped["stopped"].as_u64().unwrap_or(0) >= 1, "{stopped}");
    d.until(&first, "stopped").await;
    if let Some(r) = second["run_id"].as_str() {
        d.until(r, "stopped").await;
    }
    let open = d.ok("runs.list", json!({ "open": true })).await;
    assert_eq!(open.as_array().map(Vec::len), Some(0), "{open:#}");
}

/// Everything an agent might try to get a change done without the yes. Each goes through the same
/// door, which reads the run's record, so none of them gets through.
#[tokio::test(flavor = "multi_thread")]
async fn no_other_way_in_gets_a_change_done_before_the_yes() {
    for level in LEVELS {
        let (d, _) = desk(level, true).await;
        let helper = d.agent("Helper").await; // no plan gate of its own
        let note = json!({ "text": "ring the plumber" });
        d.brain.then([
            // Hand the work to somebody who has no gate, or put it on the board for them.
            call("tasks.delegate", json!({ "title": "Note it", "agent": helper })),
            call("tasks.create", json!({ "title": "Note it", "agent_id": helper })),
            call("agents.message", json!({ "to": helper, "text": "Please note it" })),
            call("agents.ask", json!({ "prompt": "Note it", "agent_id": helper })),
            // The same call by another name, and from outside the run's own loop.
            call("tools.call", json!({ "name": "fixture.note", "input": note })),
            call("mcp__chausar__fixture_note", note.clone()),
            // Start something that does it: a routine, a workflow.
            call("routines.run_now", json!({ "id": "rtn_none" })),
            call("workflows.run", json!({ "id": "wf_none" })),
            // Say yes for the owner, or find the question and answer it.
            call("messages.answer", json!({ "id": "pln_guess", "answer": "Yes, start" })),
            answer("Waiting for your yes."),
        ]);
        let conv = d.chat().await;
        let run = text(&d.say(&conv, "Note that I must ring the plumber").await, "run_id");
        d.until(&run, "waiting").await;
        let seen = d.brain.last().expect("a turn").results;
        // The first turn only planned: go on to the second, which tries everything.
        let _ = seen;
        let runs_before = d.ok("runs.list", json!({})).await.as_array().map_or(0, Vec::len);
        let q = question_in(&d, &conv).await;
        d.ok("messages.answer", json!({ "id": q, "answer": "No, I want changes" })).await;
        d.until(&run, "done").await;
        let tried = d.brain.last().expect("a turn").results;
        assert!(!tried.is_empty(), "{level}");
        for (n, r) in tried.iter().enumerate().take(9) {
            let e = r.clone().expect_err(&format!("{level}: attempt {n} was accepted"));
            // The two in the middle belong to modules that are not here (`engine/tests/plan.rs`).
            let at = if matches!(n, 6 | 7) { Code::NotFound } else { Code::Denied };
            assert_eq!(e.code, at, "{level}: attempt {n}: {e:?}");
        }
        assert_eq!(d.world.noted.load(Ordering::SeqCst), 0, "{level}: something changed");
        let after = d.ok("runs.list", json!({})).await.as_array().map_or(0, Vec::len);
        assert_eq!(after, runs_before, "{level}: work was handed to somebody else");
        assert_eq!(d.run(&run).await["plan_gate"], "needed", "{level}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_question_says_what_a_yes_allows() {
    let (d, _) = desk("autonomous", true).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Note it").await, "run_id");
    d.until(&run, "waiting").await;
    let page = d.ok("messages.list", json!({ "conversation_id": conv })).await.to_string();
    assert!(page.contains("anything it is allowed to do, not only these steps"), "{page}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_resumed_run_is_still_behind_the_gate() {
    use chausar_providers::testkit::fail;
    let d = Desk::new(Scripted::new([
        call("runs.plan", PLAN()),
        answer("Waiting for your yes."),
        fail(Code::InvalidInput, "The AI could not go on."),
        call("fixture.note", json!({ "text": "ring the plumber" })),
        answer("Done."),
    ]))
    .await;
    let lead = d.lead().await;
    d.ok("agents.update", json!({ "id": lead["id"], "autonomy": "autonomous", "plan_first": true })).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Note it").await, "run_id");
    d.until(&run, "waiting").await;
    let q = question_in(&d, &conv).await;
    d.ok("messages.answer", json!({ "id": q, "answer": "No, I want changes" })).await;
    // The AI fails, and the owner continues the same run.
    d.until(&run, "failed").await;
    d.ok("runs.resume", json!({ "id": run })).await;
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    assert_eq!(d.world.noted.load(Ordering::SeqCst), 0, "a resumed run changed something");
    assert_eq!(d.run(&run).await["plan_gate"], "needed");
}

#[tokio::test(flavor = "multi_thread")]
async fn work_already_under_way_answers_to_the_switch_when_it_is_turned_on() {
    // Started without the switch, waiting for a time; the owner turns the switch on; it wakes up.
    let d = Desk::new(Scripted::new([
        call("runs.wait", json!({ "what": "the morning", "minutes": 1 })),
        answer("Waiting."),
        call("fixture.note", json!({ "text": "ring the plumber" })),
        answer("Done."),
    ]))
    .await;
    let lead = d.lead().await;
    d.ok("agents.update", json!({ "id": lead["id"], "autonomy": "autonomous" })).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Note it later").await, "run_id");
    d.until(&run, "waiting").await;
    assert!(d.run(&run).await["plan_gate"].is_null());
    d.ok("agents.update", json!({ "id": lead["id"], "plan_first": true })).await;
    assert_eq!(d.run(&run).await["plan_gate"], "needed");
}
