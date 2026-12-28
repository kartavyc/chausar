//! A chat can finish while its teammate waits in a separate, durable work thread.
mod common;

use chausar_kernel::{Actor, Clock, Code, Role, testkit};
use chausar_providers::testkit::{Scripted, Step, answer, call};
use common::*;
use serde_json::{Value, json};
use std::sync::Arc;

const TOOL: &str = "tasks.delegate";

fn request() -> Value {
    json!({"agent":"Nila", "title":"Check the colours", "background":true})
}

async fn jobs(d: &Desk, chat: &str) -> Value {
    d.ok("tasks.chat_jobs", json!({"id":chat})).await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_chat_finishes_then_a_later_turn_and_restart_keep_the_same_live_task_and_result() {
    let brain = Scripted::new([call(TOOL, request()), answer("Nila is working.")]);
    brain.then([
        call("messages.ask", json!({"question":"Which colour should I check?"})),
        answer("I need the colour."),
    ]);
    let d = Desk::new(brain).await;
    d.agent("Nila").await;
    let chat = d.chat().await;
    let parent = text(&d.say(&chat, "Start a background check").await, "run_id");
    let finished = d.until(&parent, "done").await;
    assert_eq!(finished["waiting"], json!([]));
    assert_eq!(finished["result"], "Nila is working.");
    let first = jobs(&d, &chat).await;
    assert_eq!(first["active"], 1, "{first}");
    let job = &first["jobs"][0];
    let child = text(job, "run_id");
    assert_ne!(job["conversation_id"], chat);
    let waiting = d.until(&child, "waiting").await;
    assert_eq!(waiting["parent_run_id"], parent);
    assert_eq!(waiting["root_run_id"], parent);
    let key = text(&waiting["waiting"][0], "key");
    let question = key.strip_prefix("question:").unwrap();
    d.brain.then([answer("Independent reply.")]);
    let next = text(&d.say(&chat, "What time is it?").await, "run_id");
    assert_ne!(next, parent);
    d.until(&next, "done").await;
    let before = d.said(&chat).await;
    let d = d.restart().await;
    let pending = jobs(&d, &chat).await;
    assert_eq!(pending["jobs"][0]["run_state"], "waiting");
    assert_eq!(pending["jobs"][0]["run_id"], child);
    let other = d.chat().await;
    assert_eq!(jobs(&d, &other).await["jobs"], json!([]));
    d.brain.then([answer("Fern green matches.")]);
    d.ok("messages.answer", json!({"id":question,"answer":"Fern green"})).await;
    d.until(&child, "done").await;
    let after = jobs(&d, &chat).await;
    assert_eq!(after["completed"], 1);
    assert_eq!(after["active"], 0);
    assert_eq!(after["jobs"][0]["id"], job["id"]);
    assert_eq!(after["jobs"][0]["result"], "Fern green matches.");
    assert_ne!(after["jobs"][0]["revision"], job["revision"]);
    assert_eq!(d.said(&chat).await, before);
    assert_eq!(d.run(&parent).await["turn"], 1);
    assert_eq!(d.brain.seen().len(), 4);
    assert_eq!(jobs(&d.restart().await, &chat).await, after);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_background_task_cannot_start_another_background_task() {
    let d = Desk::new(Scripted::replying(|s| {
        if s.system.starts_with("You are Nila") {
            vec![call(TOOL, json!({"agent":"Ravi","title":"Nested","background":true})), answer("Done")]
        } else {
            vec![call(TOOL, request()), Step::Hang]
        }
    }))
    .await;
    d.agent("Nila").await;
    d.agent("Ravi").await;
    let chat = d.chat().await;
    let parent = text(&d.say(&chat, "Check colours").await, "run_id");
    d.turns(2).await;
    let child = text(&jobs(&d, &chat).await["jobs"][0], "run_id");
    d.until(&child, "done").await;
    let worker = d.brain.seen().into_iter().find(|s| s.run_id == child).unwrap();
    assert!(worker.results[0].is_err());
    assert_eq!(d.ok("tasks.list", json!({})).await.as_array().unwrap().len(), 1);
    d.ok("runs.stop", json!({"id":parent})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blocked_helper_marks_the_task_without_interrupting_the_active_parent() {
    let brain = Scripted::new([call(TOOL, request()), Step::Hang]);
    brain.then([call("runs.report", json!({"blocked":"Missing cover."})), answer("No cover yet.")]);
    let d = Desk::new(brain).await;
    d.agent("Nila").await;
    let chat = d.chat().await;
    let parent = text(&d.say(&chat, "Check colours").await, "run_id");
    d.turns(2).await;
    let task = jobs(&d, &chat).await["jobs"][0].clone();
    d.until(&text(&task, "run_id"), "blocked").await;
    let blocked = jobs(&d, &chat).await;
    assert_eq!(blocked["attention"], 1);
    assert_eq!(blocked["jobs"][0]["state"], "stuck");
    let notified =
        d.k.db()
            .read(|db| {
                Ok(db
                    .prepare("SELECT 1 FROM run_inputs WHERE run_id=? AND ref=?")?
                    .exists([&parent, &format!("task:{}", id(&task))])?)
            })
            .unwrap();
    assert!(!notified);
    assert_eq!(d.run(&parent).await["state"], "working");
    d.ok("runs.stop", json!({"id":parent})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_an_active_parent_still_stops_the_background_task() {
    let brain = Scripted::new([call(TOOL, request()), Step::Hang]);
    brain.then([Step::Hang]);
    let d = Desk::new(brain).await;
    d.agent("Nila").await;
    let chat = d.chat().await;
    let parent = text(&d.say(&chat, "Check colours").await, "run_id");
    d.turns(2).await;
    let task = jobs(&d, &chat).await["jobs"][0].clone();
    assert_eq!(d.ok("runs.stop", json!({"id":parent})).await["stopped"], 2);
    assert_eq!(d.run(&text(&task, "run_id")).await["state"], "stopped");
    assert_eq!(d.ok("tasks.get", json!({"id":task["id"]})).await["state"], "cancelled");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_helpers_tools_are_no_wider_than_the_callers_and_it_cannot_reuse_its_ended_turn() {
    let brain = Scripted::new([call(TOOL, request()), answer("Started.")]);
    brain.then([
        call("fixture.note", json!({"text":"No"})),
        call("fixture.find", json!({})),
        answer("Checked."),
    ]);
    let d = Desk::new(brain).await;
    d.agent("Nila").await;
    let agent = id(&d.lead().await);
    d.ok("agents.update", json!({"id":agent,"tools":["fixture.find"]})).await;
    let chat = d.chat().await;
    let parent = text(&d.say(&chat, "Check colours").await, "run_id");
    d.until(&parent, "done").await;
    let child = text(&jobs(&d, &chat).await["jobs"][0], "run_id");
    assert_eq!(d.until(&child, "done").await["tools"], json!(["fixture.find"]));
    let worker = d.brain.seen().into_iter().find(|s| s.run_id == child).unwrap();
    assert!(worker.results[0].is_err() && worker.results[1].is_ok());
    assert_eq!(d.noted(), 0);
    let late = d.owner().with_actor(Actor::Agent { agent_id: agent, run_id: parent });
    assert!(late.call(TOOL, request()).await.is_err());
    assert!(d.call(TOOL, request()).await.is_err());
    assert_eq!(jobs(&d, &chat).await["completed"], 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approval_cannot_move_to_a_different_teammate_with_the_same_name() {
    let d = Desk::new(Scripted::new([call(TOOL, request()), answer("Waiting for approval.")])).await;
    let first = d.agent("Nila").await;
    let agent = id(&d.lead().await);
    d.ok("agents.update", json!({"id":agent, "autonomy":"suggest"})).await;
    let chat = d.chat().await;
    let parent = text(&d.say(&chat, "Check colours").await, "run_id");
    d.until(&parent, "waiting").await;
    let pending = d.ok("approvals.list", json!({"state":"pending"})).await;
    assert_eq!(pending[0]["tool"], TOOL);
    assert_eq!(jobs(&d, &chat).await["active"], 0);
    d.ok("agents.update", json!({"id":first, "name":"First"})).await;
    d.agent("Nila").await;
    let id = &pending[0]["id"];
    let decision = d.call("approvals.answer", json!({"id":id,"seen":testkit::seen(id),"approve":true})).await;
    assert_eq!(decision.unwrap_err().code, Code::Conflict);
    assert_eq!(d.ok("tasks.list", json!({})).await, json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_losing_the_helper_after_the_parent_finishes_stops_the_work() {
    let brain = Scripted::new([call(TOOL, request()), answer("Started.")]);
    brain.then([Step::Hang]);
    let (home, clock, world) =
        (testkit::temp_home(), Clock::manual(testkit::START), Arc::new(World::default()));
    let mut all = modules(&brain, &world);
    all.push(Box::new(chausar_server::ServerModule::default()));
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.unwrap();
    let d = Desk { k, home, clock, brain, world };
    let ws = testkit::first_workspace(&d.k);
    d.k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
             VALUES('dev_sample','Test','member','synthetic',0,?)",
                [json!([ws]).to_string()],
            )?;
            Ok(())
        })
        .unwrap();
    let lead = id(&d.lead().await);
    let helper = d.agent("Nila").await;
    let chat = d.chat().await;
    let set = |agents: Value| json!({"id":"dev_sample","workspace_id":ws,"agents":agents});
    d.ok("devices.set_agents", set(json!({(lead.clone()):"chat",(helper):"chat"}))).await;
    let member = d.k.ctx(Actor::Person { device_id: "dev_sample".into(), role: Role::Member }, Some(&ws));
    let sent =
        member.call("messages.send", json!({"conversation_id":chat,"text":"Check colours"})).await.unwrap();
    d.until(&text(&sent, "run_id"), "done").await;
    d.turns(2).await;
    let job = jobs(&d, &chat).await["jobs"][0].clone();
    let child = text(&job, "run_id");
    let run = d.run(&child).await;
    assert!(!run["tools"].as_array().unwrap().iter().any(|t| t == "tasks.get"));
    d.ok("devices.set_agents", set(json!({(lead):"chat"}))).await;
    d.until(&child, "stopped").await;
    assert!(member.call("tasks.get", json!({"id":job["id"]})).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_side_chat_or_a_deferred_task_cannot_leave_an_independent_worker() {
    let brain = Scripted::new([call(TOOL, request()), answer("No work started.")]);
    let d = Desk::new(brain).await;
    d.agent("Nila").await;
    let chat = d.chat().await;
    let side = id(&d.ok("conversations.create", json!({"parent_id":chat})).await);
    d.until(&text(&d.say(&side, "Check colours").await, "run_id"), "done").await;
    assert!(d.brain.last().unwrap().results[0].is_err());

    let draft = id(&d.ok("tasks.create", json!({"title":"Existing task"})).await);
    d.brain.then([
        call(TOOL, json!({"agent":"Nila","background":true,"id":draft})),
        call(TOOL, json!({"agent":"Nila","background":true,"title":"Later","depends_on":[draft]})),
        answer("Neither request started work."),
    ]);
    d.until(&text(&d.say(&chat, "Check later").await, "run_id"), "done").await;
    let turn = d.brain.last().unwrap();
    assert_eq!(turn.results.len(), 2);
    assert!(turn.results.iter().all(Result::is_err));
    assert_eq!(d.ok("tasks.list", json!({})).await.as_array().unwrap().len(), 1);
    assert_eq!(jobs(&d, &chat).await["active"], 0);
}
