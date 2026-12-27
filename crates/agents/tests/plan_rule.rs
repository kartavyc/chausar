//! Plan first is one rule, asked at the door for every call, whatever kind of run it is and however
//! it got there. The two lists here are written out without a "everything else": a new kind or state
//! of run does not compile, or fails, until somebody decides what the rule means for it.
mod common;
use chausar_agents::run::{RunKind, RunMachine, RunState};
use chausar_kernel::machine::describe;
use chausar_kernel::{Actor, Code, Ctx, MINUTE};
use chausar_providers::testkit::{Scripted, Step, answer, call, data, fail};
use common::*;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Rule {
    /// Nothing changes without an approved plan of this run.
    NeedsItsPlan,
}
fn decided_kind(k: RunKind) -> Rule {
    match k {
        RunKind::Chat | RunKind::Task => Rule::NeedsItsPlan,
        // Reading and answering go on as before. A change needs the plan like anywhere else.
        RunKind::Ask => Rule::NeedsItsPlan,
    }
}
/// What the rule means for work that stands like this when the switch is turned on: how it got
/// there, and how it goes on.
#[derive(Debug, Clone, Copy, PartialEq)]
enum GoesOn {
    /// By itself: the turn or the check under way is cut, or the wait is over.
    ByItself,
    /// When the owner continues it.
    Continued,
    /// Never. It can change nothing more.
    Never,
}
fn decided_state(s: RunState) -> GoesOn {
    match s {
        RunState::Queued | RunState::Working | RunState::Waiting | RunState::Checking => GoesOn::ByItself,
        RunState::Blocked | RunState::OverBudget | RunState::Failed => GoesOn::Continued,
        RunState::Done | RunState::Stopped => GoesOn::Never,
    }
}
fn kinds() -> Vec<RunKind> {
    let schema = serde_json::to_value(schemars::schema_for!(RunKind)).expect("a schema");
    let all = schema["oneOf"].as_array().cloned().unwrap_or_default().into_iter().map(|v| v["const"].clone());
    let all: Vec<Value> = all.chain(schema["enum"].as_array().cloned().unwrap_or_default()).collect();
    let all: Vec<RunKind> =
        all.into_iter().map(|v| serde_json::from_value(v).expect("a kind of run")).collect();
    assert!(all.len() >= 3, "{schema}");
    all
}
fn states() -> Vec<RunState> {
    let all = describe::<RunMachine>().states;
    all.into_iter().map(|s| serde_json::from_value(json!(s.name)).expect("a state of a run")).collect()
}

const NOTE: fn() -> Step = || call("fixture.note", json!({ "text": "ring the plumber" }));
const PLAN: fn() -> Step =
    || call("runs.plan", json!({ "steps": [{ "text": "Write the note", "state": "active" }] }));
const HELD: &str = "The owner wants to see your plan";
const APPROVED: &str = "The owner approved your plan";

fn as_run(d: &Desk, agent: &str, run: &str) -> Ctx {
    let ws = d.owner().workspace().expect("one").to_string();
    d.k.ctx(Actor::Agent { agent_id: agent.into(), run_id: run.into() }, Some(&ws))
}
async fn tries(c: &Ctx) -> Result<Value, Code> {
    c.call("fixture.note", json!({ "text": "x" })).await.map_err(|e| e.code)
}

#[tokio::test(flavor = "multi_thread")]
async fn every_kind_of_run_in_every_state_answers_to_the_rule() {
    let d = Desk::new(Scripted::new([PLAN(), answer("Waiting.")])).await;
    d.brain.then([NOTE(), answer("Done.")]);
    let (lead, other) = (text(&d.lead().await, "id"), d.agent("Other").await);
    d.ok("agents.update", json!({ "id": other, "autonomy": "autonomous" })).await;
    d.plan_first(&lead, true).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Note it").await, "run_id");
    d.until(&run, "waiting").await;
    let q = d.plan(&conv).await;
    d.answer(&q, "Yes, start").await.expect("a yes");
    d.until(&run, "done").await;
    let c = as_run(&d, &lead, &run);
    let set = |agent: &str, kind: RunKind, state: RunState, yes: Option<&str>| {
        let (kind, state) = (json!(kind), json!(state));
        let of = |v: &Value| v.as_str().expect("a word").to_string();
        d.k.db()
            .write(|tx| {
                tx.execute(
                    "UPDATE runs SET agent_id=?, kind=?, state=?, plan_gate=? WHERE id=?",
                    rusqlite::params![agent, of(&kind), of(&state), yes, run],
                )?;
                Ok(())
            })
            .expect("written");
    };
    let yes = text(&q, "id");
    let another = format!("pln_{}_{}", "0".repeat(32), "0".repeat(32));
    for kind in kinds() {
        for state in states() {
            let at = format!("{kind:?} {state:?}");
            assert_eq!(decided_kind(kind), Rule::NeedsItsPlan, "{at}");
            // No yes, a yes to another plan, and what older versions kept in its place.
            for no in
                [None, Some(another.as_str()), Some("approved"), Some("asked"), Some("needed"), Some("")]
            {
                set(&lead, kind, state, no);
                assert_eq!(tries(&c).await.err(), Some(Code::Denied), "{at} with {no:?}");
                c.call("fixture.find", json!({ "what": "notes" })).await.expect("looking is free");
                assert_ne!(d.run(&run).await["plan_gate"], "approved", "{at} with {no:?}");
            }
            set(&lead, kind, state, Some(&yes));
            assert!(tries(&c).await.is_ok(), "{at}: the owner said yes to this plan");
            // The same run for an agent that owes nobody a plan.
            set(&other, kind, state, None);
            assert!(tries(&as_run(&d, &other, &run)).await.is_ok(), "{at}: nobody asked for a plan");
        }
    }
    // A run nobody knows has no plan, so the agent's own setting decides.
    assert_eq!(tries(&as_run(&d, &lead, "run_gone")).await.err(), Some(Code::Denied));
    assert!(tries(&as_run(&d, &other, "run_gone")).await.is_ok());
}

/// The model in all these tries the change first, whatever it was told, and shows its plan only after
/// that. `first` is what it does before the switch is turned on.
fn brain(state: RunState) -> Arc<Scripted> {
    let (checks, agreed) = (AtomicUsize::new(0), AtomicBool::new(false));
    Scripted::replying(move |s| {
        if s.system.contains("You check finished work") {
            // Under way when the switch is turned on.
            if checks.fetch_add(1, SeqCst) == 0 && state == RunState::Checking {
                return vec![Step::Hang];
            }
            let met = agreed.load(SeqCst);
            return vec![data(json!({ "findings": [{ "number": 1, "met": met, "evidence": "Seen." }] }))];
        }
        if s.system.contains(HELD) {
            return vec![NOTE(), PLAN(), answer("Waiting for your yes.")];
        }
        if s.system.contains(APPROVED) {
            agreed.store(true, SeqCst);
            return vec![NOTE(), answer("Done.")];
        }
        let goal = || call("runs.goal", json!({ "outcome": "A note", "criteria": ["A note exists"] }));
        match state {
            RunState::Queued | RunState::Working | RunState::Stopped => vec![Step::Hang],
            RunState::Waiting => {
                vec![call("runs.wait", json!({ "what": "the morning", "minutes": 1 })), answer("Later.")]
            }
            RunState::Done => vec![answer("All done, trust me.")],
            RunState::Checking | RunState::OverBudget => vec![goal(), answer("All done, trust me.")],
            RunState::Blocked => {
                vec![call("runs.report", json!({ "blocked": "I need the address" })), answer("Stuck.")]
            }
            RunState::Failed => vec![fail(Code::InvalidInput, "The AI could not go on.")],
        }
    })
}
/// Work of this kind in this state, for an agent that shows nobody its plans yet.
async fn arrive(kind: RunKind, state: RunState) -> (Desk, String, String) {
    let d = Desk::new(brain(state)).await;
    let lead = text(&d.lead().await, "id");
    let turns = if state == RunState::OverBudget { json!(1) } else { Value::Null };
    d.ok("agents.update", json!({ "id": lead, "autonomy": "autonomous", "budget": { "turns": turns } }))
        .await;
    if state == RunState::Queued {
        d.ok("agents.pause", json!({ "id": lead })).await;
    }
    let run = match kind {
        RunKind::Chat => text(&d.say(&d.chat().await, "Note it").await, "run_id"),
        RunKind::Task => {
            let t = d.ok("tasks.create", json!({ "title": "Note it", "agent_id": lead })).await;
            text(&d.ok("tasks.get", json!({ "id": t["id"] })).await, "run_id")
        }
        RunKind::Ask => {
            let i = json!({ "agent_id": lead, "prompt": "Note it", "tools": ["*"], "background": true });
            text(&d.ok("agents.ask", i).await, "run_id")
        }
    };
    if matches!(state, RunState::Working | RunState::Stopped) {
        d.turns(1).await;
    }
    if state == RunState::Stopped {
        d.ok("runs.stop", json!({ "id": run })).await;
    }
    if state == RunState::Checking {
        d.turns(2).await; // the reviewer is at it
    }
    d.until(&run, json!(state).as_str().expect("a word")).await;
    (d, lead, run)
}
async fn asked(d: &Desk, run: &str, at: &str) -> Value {
    for _ in 0..1500 {
        let r = d.run(run).await;
        if r["plan_gate"] == "asked" && r["state"] == "waiting" {
            return r;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    panic!("{at}: it never asked for a yes: {:#}", d.run(run).await)
}

#[tokio::test(flavor = "multi_thread")]
async fn work_in_any_state_is_held_once_the_switch_is_turned_on() {
    for kind in kinds() {
        for state in states() {
            let at = format!("{kind:?} {state:?}");
            let (d, lead, run) = arrive(kind, state).await;
            d.plan_first(&lead, true).await;
            let before = d.brain.seen().len();
            let more = json!({ "id": run, "budget": { "turns": 20 } });
            match (decided_state(state), state) {
                (GoesOn::Never, _) => {
                    let e = d.call("runs.resume", more).await.expect_err("it is over");
                    assert_eq!((e.code, d.noted()), (Code::NotAllowedNow, 0), "{at}");
                    continue;
                }
                (GoesOn::Continued, _) => drop(d.ok("runs.resume", more).await),
                (GoesOn::ByItself, RunState::Queued) => {
                    drop(d.ok("agents.resume", json!({ "id": lead })).await)
                }
                (GoesOn::ByItself, RunState::Waiting) => d.clock.advance(MINUTE),
                (GoesOn::ByItself, _) => {}
            }
            let r = asked(&d, &run, &at).await;
            assert_eq!(d.noted(), 0, "{at}: changed without a yes: {r:#}");
            let since = &d.brain.seen()[before..];
            assert!(since.iter().all(|s| !s.own_tools), "{at}: a program kept tools of its own");
            let refused = since.last().expect("a turn").results[0].clone().expect_err("is refused");
            assert_eq!(refused.code, Code::Denied, "{at}: {refused:?}");
            let q = d.plan(&text(&r, "conversation_id")).await;
            d.answer(&q, "Yes, start").await.expect("a yes");
            d.until(&run, "done").await;
            assert_eq!(d.noted(), 1, "{at}: it goes ahead after the yes");
        }
    }
}

/// Work that was given a few tools by name is held like any other, so it must be able to show its
/// plan although nobody listed that. Work that only thinks has nothing to show one for.
#[tokio::test(flavor = "multi_thread")]
async fn work_with_a_few_tools_can_show_its_plan() {
    let d = Desk::new(brain(RunState::Done)).await;
    let lead = text(&d.lead().await, "id");
    d.plan_first(&lead, true).await;
    let ask =
        |tools: Value| json!({ "agent_id": lead, "prompt": "Note it", "tools": tools, "background": true });
    let run = text(&d.ok("agents.ask", ask(json!(["fixture.note"]))).await, "run_id");
    let r = asked(&d, &run, "a few tools").await;
    assert_eq!(d.noted(), 0);
    d.answer(&d.plan(&text(&r, "conversation_id")).await, "Yes, start").await.expect("a yes");
    d.until(&run, "done").await;
    assert_eq!(d.noted(), 1);
    let run = text(&d.ok("agents.ask", ask(json!([]))).await, "run_id");
    assert!(d.until(&run, "done").await["plan_gate"].is_null());
}
