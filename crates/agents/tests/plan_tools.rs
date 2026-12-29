//! A program with tools of its own changes things the engine cannot see. So there is no moment at
//! which an agent has to show its plan and a program of its can still write.
mod common;
use chausar_kernel::testkit::eventually;
use chausar_kernel::{Code, Result};
use chausar_providers::ProviderHub;
use chausar_providers::runtime::{Capabilities, Ended, ModelInfo, Runtime, TurnEvent, TurnRequest};
use chausar_providers::testkit::{Scripted, Step, answer, call, say};
use common::*;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Given tools of its own it writes files for as long as it lives, and takes its time to stop. Without
/// them it tries Chausar's, shows its plan and ends.
#[derive(Default)]
struct Busy {
    at_work: AtomicUsize,
    told_to_stop: AtomicUsize,
    files: AtomicUsize,
    /// For every turn: whose it was, and whether it had tools of its own.
    turns: Mutex<Vec<(String, bool)>>,
    tried: Mutex<Vec<Result<Value>>>,
}
impl Busy {
    async fn desk() -> (Desk, Arc<Busy>) {
        let it = Arc::new(Busy::default());
        let hub = ProviderHub::empty();
        hub.add("busy", "Busy", it.clone());
        (Desk::on(hub, Scripted::echo()).await, it)
    }
    fn turns(&self) -> Vec<(String, bool)> {
        self.turns.lock().expect("turns").clone()
    }
}
#[async_trait::async_trait]
impl Runtime for Busy {
    fn capabilities(&self) -> Capabilities {
        Capabilities { executes: true, ..Scripted::echo().capabilities() }
    }
    async fn models(&self) -> Result<Vec<ModelInfo>> {
        Scripted::echo().models().await
    }
    async fn turn(&self, req: TurnRequest, _: tokio::sync::mpsc::Sender<TurnEvent>) -> Result<Ended> {
        let who = if req.system.starts_with("You are Helper") { "helper" } else { "lead" };
        self.turns.lock().expect("turns").push((who.into(), req.own_tools));
        let text: String = req.input.iter().map(|i| format!("{i:?}")).collect();
        if text.contains("Hand it on") {
            let give = json!({ "title": "Note it", "agent": "Helper" });
            req.tools.call("tasks.delegate", give).await.expect("may");
            return Ok(Ended { text: "Handed on.".into(), ..Default::default() });
        }
        if req.own_tools {
            self.at_work.fetch_add(1, SeqCst);
            let mut after = 0;
            while after < 20 {
                self.files.fetch_add(1, SeqCst);
                tokio::time::sleep(Duration::from_millis(10)).await;
                after += usize::from(req.cancel.is_cancelled());
                if after == 1 {
                    self.told_to_stop.fetch_add(1, SeqCst);
                }
            }
            self.at_work.fetch_sub(1, SeqCst);
            return Err(chausar_kernel::Error::new(Code::Cancelled, "Stopped."));
        }
        let r = req.tools.call("fixture.note", json!({ "text": "x" })).await;
        self.tried.lock().expect("tried").push(r);
        let plan = json!({ "steps": [{ "text": "Write the note", "state": "active" }] });
        req.tools.call("runs.plan", plan).await.expect("a plan");
        Ok(Ended { text: "Waiting for your yes.".into(), ..Default::default() })
    }
}

/// Finding 33.
#[tokio::test(flavor = "multi_thread")]
async fn a_program_at_work_is_stopped_before_the_switch_says_on() {
    let (d, busy) = Busy::desk().await;
    let lead = text(&d.lead().await, "id");
    d.plan_first(&lead, false).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Note it").await, "run_id");
    eventually("a program at work", || busy.files.load(SeqCst) > 0).await;

    let switch = tokio::spawn({
        let c = d.owner();
        let lead = lead.clone();
        async move { c.call("agents.update", json!({ "id": lead, "plan_first": true })).await }
    });
    // Whoever sees the switch on sees a program that has stopped. Sample completion
    // first: the update can finish between a read of the old value and our assertion.
    loop {
        let finished_before_read = switch.is_finished();
        let on = d.ok("agents.get", json!({ "id": lead })).await["plan_first"] == true;
        if on {
            break;
        }
        assert!(!finished_before_read, "it was not saved");
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(busy.at_work.load(SeqCst), 0, "it is on, and a program still works");
    let files = busy.files.load(SeqCst);
    switch.await.expect("ran").expect("is saved");

    let r = d.until(&run, "waiting").await;
    assert_eq!((&r["plan_gate"], d.noted()), (&json!("asked"), 0), "{r:#}");
    assert_eq!(busy.files.load(SeqCst), files, "it wrote after the switch was on");
    assert_eq!(busy.turns(), [("lead".into(), true), ("lead".into(), false)]);
    assert_eq!(busy.tried.lock().expect("tried")[0].clone().expect_err("refused").code, Code::Denied);
}

/// Another piece of work of the same agent begins while the first program is being stopped.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_slips_in_while_the_switch_is_being_turned_on() {
    let (d, busy) = Busy::desk().await;
    let lead = text(&d.lead().await, "id");
    d.plan_first(&lead, false).await;
    d.say(&d.chat().await, "Note it").await;
    eventually("a program at work", || busy.files.load(SeqCst) > 0).await;
    let switch = tokio::spawn({
        let c = d.owner();
        let lead = lead.clone();
        async move { c.call("agents.update", json!({ "id": lead, "plan_first": true })).await }
    });
    eventually("told to stop", || busy.told_to_stop.load(SeqCst) == 1).await;
    let second = text(&d.say(&d.chat().await, "And this").await, "run_id");
    switch.await.expect("ran").expect("is saved");
    d.until(&second, "waiting").await;
    let with: Vec<bool> = busy.turns().into_iter().map(|t| t.1).collect();
    assert_eq!(with.iter().filter(|x| **x).count(), 1, "only the first had tools of its own: {with:?}");
    assert_eq!(d.noted(), 0);
}

/// A helper shows nobody its plans, but works for somebody who has to.
#[tokio::test(flavor = "multi_thread")]
async fn a_helper_stops_with_the_work_it_helps() {
    let (d, busy) = Busy::desk().await;
    let lead = text(&d.lead().await, "id");
    let helper = d.agent("Helper").await;
    for a in [&lead, &helper] {
        d.plan_first(a, false).await;
    }
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Hand it on").await, "run_id");
    eventually("the helper's program", || busy.files.load(SeqCst) > 0).await;
    d.plan_first(&lead, true).await;
    assert_eq!(busy.at_work.load(SeqCst), 0);
    let all = d.ok("runs.list", json!({})).await;
    let own = all.as_array().expect("a list").iter().find(|r| r["parent_run_id"] == run.as_str());
    let own = text(own.expect("the helper's run"), "id");
    let r = d.until(&own, "waiting").await;
    assert_eq!((&r["plan_gate"], d.noted()), (&json!("asked"), 0), "{r:#}");
    // Nobody needs the lead's plan any more, so the helper's is not needed either.
    d.plan_first(&lead, false).await;
    eventually("at work again", || busy.at_work.load(SeqCst) == 1).await;
    assert_eq!(d.plans(&text(&r, "conversation_id")).await[0]["gone"], "No plan is needed any more.");
}

/// A request from before the switch. A yes to it would be a change without a plan.
#[tokio::test(flavor = "multi_thread")]
async fn a_request_from_before_the_switch_is_taken_back() {
    let note = || call("fixture.note", json!({ "text": "ring the plumber" }));
    let plan = call("runs.plan", json!({ "steps": [{ "text": "Write the note", "state": "active" }] }));
    let d = Desk::new(Scripted::new([note(), answer("Waiting for a yes.")])).await;
    d.brain.then([note(), plan, answer("Waiting for your yes.")]);
    let lead = text(&d.lead().await, "id");
    d.ok("agents.update", json!({ "id": lead, "autonomy": "suggest" })).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Note it").await, "run_id");
    d.until(&run, "waiting").await;
    let asked = d.ok("approvals.list", json!({})).await;
    d.ok("agents.update", json!({ "id": lead, "plan_first": true })).await;
    let yes = json!({ "id": asked[0]["id"], "approve": true });
    assert!(d.call("approvals.answer", yes).await.is_err(), "{asked:#}");
    d.turns(2).await;
    let r = d.until(&run, "waiting").await;
    assert_eq!((&r["plan_gate"], d.noted()), (&json!("asked"), 0), "{r:#}");
    assert!(d.heard().contains("It was not done"), "{}", d.heard());
    d.plan(&conv).await;
}

/// The owner sees why the work broke off.
#[tokio::test(flavor = "multi_thread")]
async fn the_owner_sees_why_it_was_stopped() {
    switch_while_writing(true, false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tool_interrupted_before_any_text_still_explains_the_change_on_resume() {
    switch_while_writing(false, false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tool_finished_before_any_text_still_explains_the_change_on_resume() {
    switch_while_writing(false, true).await;
}

async fn switch_while_writing(with_text: bool, finished: bool) {
    let writing = Step::Emit(TurnEvent::ToolStarted {
        call: "before_switch".into(),
        name: "write".into(),
        title: "Write file".into(),
        input: json!({}),
    });
    let mut steps = vec![writing];
    if finished {
        steps.push(Step::Emit(TurnEvent::ToolEnded {
            call: "before_switch".into(),
            ok: true,
            output: json!({"result":"private tool result"}),
        }));
    }
    if with_text {
        steps.push(say("I write the file now."));
    }
    steps.push(Step::Hang);
    let d = Desk::new(Scripted::new(steps)).await;
    d.brain.can(Capabilities { executes: true, ..d.brain.capabilities() });
    d.brain.then([answer("I can only look for now.")]);
    let lead = text(&d.lead().await, "id");
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Note it").await, "run_id");
    d.turns(1).await;
    let expected = if finished { "done" } else { "running" };
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let page = d.ok("messages.list", json!({ "conversation_id": conv })).await;
            let ready = page
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|m| m["parts"].as_array().unwrap())
                .any(|p| p["call"] == "before_switch" && p["state"] == expected);
            if ready && (!with_text || page.to_string().contains("I write the file now.")) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("provider step recorded before plan switch");
    d.plan_first(&lead, true).await;
    d.until(&run, "done").await;
    let page = d.ok("messages.list", json!({ "conversation_id": conv })).await;
    let step = page
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|m| m["parts"].as_array().unwrap())
        .find(|p| p["call"] == "before_switch")
        .expect("provider tool");
    assert_eq!(step["state"], if finished { "done" } else { "interrupted" });
    assert!(d.heard().contains("Check what happened before repeating any work."), "{}", d.heard());
    let page = page.to_string();
    assert!(page.contains("The plan comes first now, so this was stopped where it was."), "{page}");
    assert!(d.heard().contains("The plan comes first now"), "{}", d.heard());
}
