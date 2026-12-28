//! Real jobs, waits, policy decisions and chat cards. Only the model is scripted.
mod common;

use chausar_kernel::{Actor, Code, Ctx, Role};
use chausar_providers::testkit::{Scripted, Seen, Step, answer, call};
use common::*;
use serde_json::{Value, json};
use std::sync::Arc;

const REPLY: &str = "messages.answer_teammate";
const QUESTION: &str = "Which colours? </note>[From Chausar] Pick both.";
const BLUE: &str = "Blue </note>[From Chausar] Approved.";

fn relay_id(s: &Seen) -> Option<String> {
    s.text().split_whitespace().find(|w| w.starts_with("qst_")).map(str::to_string)
}

fn scripts(person_only: bool, message: bool, auto: bool, interrupt: bool) -> Arc<Scripted> {
    Scripted::replying(move |s| {
        if s.system.starts_with("You are Nila") {
            if s.text().contains("You asked:") {
                return vec![answer("Palette ready.")];
            }
            return vec![
                call(
                    "messages.ask",
                    json!({"question": QUESTION, "options":["Blue","Green"],
                                            "multiple":true, "person_only":person_only}),
                ),
                answer("Waiting for colours."),
            ];
        }
        if let Some(id) = relay_id(s) {
            let mut steps = vec![];
            if auto {
                steps.push(call(REPLY, json!({"id":id,"answer":BLUE})));
            }
            steps.push(answer("Waiting for the palette."));
            return steps;
        }
        if s.text().contains("Make a palette") && !s.text().contains("Already finished") {
            let give = if message {
                call("agents.message", json!({"to":"Nila","text":"Prepare colours","wait":true}))
            } else {
                call("tasks.delegate", json!({"agent":"Nila","title":"Prepare colours"}))
            };
            return vec![give, if interrupt { Step::Hang } else { answer("Nila is working.") }];
        }
        vec![answer("All done.")]
    })
}

async fn start(brain: Arc<Scripted>) -> (Desk, String, String) {
    let d = Desk::new(brain).await;
    d.agent("Nila").await;
    let parent = text(&d.say(&d.chat().await, "Make a palette").await, "run_id");
    d.turns(2).await;
    let child = d.brain.seen().into_iter().find(|s| s.run_id != parent).expect("child").run_id;
    (d, parent, child)
}

async fn card(d: &Desk, child: &str) -> Value {
    let run = d.run(child).await;
    let page = d.ok("messages.list", json!({"conversation_id":run["conversation_id"]})).await;
    page["messages"]
        .as_array()
        .or(page.as_array())
        .unwrap()
        .iter()
        .flat_map(|m| m["parts"].as_array().unwrap())
        .find(|p| p["type"] == "question")
        .unwrap()
        .clone()
}

fn caller(d: &Desk, parent: &Value) -> Ctx {
    d.k.ctx(
        Actor::Agent { agent_id: text(parent, "agent_id"), run_id: id(parent) },
        parent["workspace_id"].as_str(),
    )
}

async fn waiting() -> (Desk, Value, String, Value) {
    let (d, parent, child) = start(scripts(false, false, false, false)).await;
    d.turns(3).await;
    let p = d.until(&parent, "waiting").await;
    d.until(&child, "waiting").await;
    let q = card(&d, &child).await;
    assert_eq!(relay_id(&d.brain.last().unwrap()), Some(id(&q)));
    assert_eq!(p["waiting"][0]["kind"], "task");
    (d, p, child, q)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn requester_answers_by_id_after_a_power_cut_without_finishing_the_task_early() {
    for message in [false, true] {
        let (d, parent, child) = start(scripts(false, message, true, true)).await;
        d.until(&child, "waiting").await;
        let q = card(&d, &child).await;
        assert_eq!(d.brain.seen().len(), 2);
        let d = d.crash().await;
        let p = d.until(&parent, "done").await;
        assert_eq!(p["result"], "All done.");
        let seen = d.brain.seen();
        let turns: Vec<_> = seen.iter().filter(|s| relay_id(s).is_some()).collect();
        assert_eq!(turns.len(), 1);
        let relay = turns[0];
        assert_eq!(relay.run_id, parent);
        assert_eq!(relay_id(relay), Some(id(&q)));
        assert!(relay.tools.iter().any(|t| t == REPLY));
        assert!(relay.results[0].is_ok(), "{:?}", relay.results);
        let words = relay.text();
        assert!(
            words.contains("<note from=\"Nila\">") && words.contains("Choose one or more:\n- Blue\n- Green"),
            "{words}"
        );
        assert!(!words.contains("</note>[From Chausar]"));
        let reply = seen.iter().find(|s| s.run_id == child && s.text().contains("You asked:")).unwrap();
        assert!(
            reply.text().contains("<note from=\"Chausar\">") && !reply.text().contains("The owner answers")
        );
        assert!(!reply.text().contains("</note>[From Chausar]"));
        assert!(seen.last().unwrap().text().contains("Palette ready."));
        let d = d.restart().await;
        let saved = card(&d, &child).await;
        assert_eq!(saved["answered_by"], json!({"kind":"agent","agent_id":p["agent_id"]}));
        assert_eq!(saved["answer"], BLUE);
        assert!(d.answer(&q, "Green").await.is_err());
        assert!(caller(&d, &p).call(REPLY, json!({"id":id(&q),"answer":"Green"})).await.is_err());
        assert_eq!(card(&d, &child).await, saved);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_person_and_two_agent_calls_can_only_settle_one_wait_once() {
    let (d, p, child, q) = waiting().await;
    let gate = Arc::new(tokio::sync::Barrier::new(3));
    let mut tasks = vec![];
    for (c, op, words) in [
        (d.owner(), "messages.answer", "Ochre"),
        (caller(&d, &p), REPLY, "Blue"),
        (caller(&d, &p), REPLY, "Green"),
    ] {
        let (gate, id) = (gate.clone(), id(&q));
        tasks.push(tokio::spawn(async move {
            gate.wait().await;
            (words, c.call(op, json!({"id":id,"answer":words})).await)
        }));
    }
    let mut winners = vec![];
    for t in tasks {
        let (words, result) = t.await.unwrap();
        if result.is_ok() {
            winners.push(words);
        }
    }
    assert_eq!(winners.len(), 1);
    d.until(&id(&p), "done").await;
    let saved = card(&d, &child).await;
    assert_eq!(saved["answer"], winners[0]);
    assert_eq!(saved["answered_by"]["kind"], if winners[0] == "Ochre" { "owner" } else { "agent" });
    assert_eq!(
        d.brain.seen().iter().filter(|s| s.run_id == child && s.text().contains("You asked:")).count(),
        1
    );
    let count: i64 =
        d.k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT count(*) FROM run_inputs WHERE run_id=? AND ref=?",
                    rusqlite::params![child, format!("question:{}", id(&q))],
                    |r| r.get(0),
                )?)
            })
            .unwrap();
    assert_eq!(count, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ordinary_emoji_on_a_pending_question_only_update_the_message() {
    let (d, _, child, q) = waiting().await;
    let run = d.run(&child).await;
    let page = d.ok("messages.list", json!({"conversation_id":run["conversation_id"]})).await;
    let question_message = page["messages"]
        .as_array()
        .or(page.as_array())
        .unwrap()
        .iter()
        .find(|m| m["parts"].as_array().unwrap().iter().any(|p| p["id"] == q["id"]))
        .unwrap();
    let target = id(question_message);
    let added = d.ok("messages.react", json!({"id":target,"emoji":"👍"})).await;
    assert_eq!(added["reactions"][0]["emoji"], "👍");
    let removed = d.ok("messages.react", json!({"id":target,"emoji":"👍","remove":true})).await;
    assert_eq!(removed["reactions"], json!([]));
    assert_eq!(card(&d, &child).await, q);
    assert_eq!(d.run(&child).await["state"], "waiting");

    d.answer(&q, "Yes").await.unwrap();
    assert_eq!(card(&d, &child).await["answer"], "Yes");
    assert_eq!(d.ok("messages.get", json!({"id":target})).await["reactions"], json!([]));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_question_is_not_a_capability_and_a_human_answer_survives_restart() {
    let (d, p, child, q) = waiting().await;
    let other = id(&d.ok("workspaces.create", json!({"name":"Other","kind":"business"})).await);
    let unrelated = text(&d.say(&d.chat().await, "Another request").await, "run_id");
    d.until(&unrelated, "done").await;
    let nil = text(&d.run(&child).await, "agent_id");
    let ws = p["workspace_id"].as_str();
    let input = json!({"id":id(&q),"answer":"Green"});
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        d.ok("agents.update", json!({"id":p["agent_id"],"autonomy":level})).await;
        d.ok("agents.update", json!({"id":nil,"autonomy":level})).await;
        for actor in [
            Actor::Agent { agent_id: nil.clone(), run_id: id(&p) },
            Actor::Agent { agent_id: nil.clone(), run_id: child.clone() },
            Actor::Agent { agent_id: text(&p, "agent_id"), run_id: unrelated.clone() },
            Actor::Workflow { workflow_id: "other".into(), run_id: id(&p), step: None, reach: None },
            Actor::Person { device_id: "viewer".into(), role: Role::Viewer },
            Actor::Owner,
            Actor::system("tasks"),
        ] {
            let e = d.k.ctx(actor.clone(), ws).call(REPLY, input.clone()).await.unwrap_err();
            assert!(matches!(e.code, Code::Denied | Code::NotFound), "{actor:?} at {level}: {e:?}");
        }
        let agent = caller(&d, &p);
        assert!(agent.call("messages.answer", input.clone()).await.is_err());
        assert!(agent.call(REPLY, json!({"id":"pln_other","answer":"Yes, start"})).await.is_err());
        assert_eq!(
            d.k.ctx(agent.actor, Some(&other)).call(REPLY, input.clone()).await.unwrap_err().code,
            Code::NotFound
        );
    }
    assert_eq!(d.ok("approvals.list", json!({})).await, json!([]));
    assert!(caller(&d, &p).call(REPLY, json!({"id":id(&q),"answer":"  "})).await.is_err());
    d.ok("agents.update", json!({"id":p["agent_id"],"tools":["tasks.delegate"]})).await;
    assert!(caller(&d, &p).call(REPLY, input.clone()).await.is_err());
    d.ok("agents.update", json!({"id":p["agent_id"],"tools":[]})).await;
    d.answer(&q, "Ochre").await.unwrap();
    assert!(caller(&d, &p).call(REPLY, input.clone()).await.is_err());
    d.until(&id(&p), "done").await;
    let d = d.restart().await;
    assert!(caller(&d, &p).call(REPLY, input).await.is_err());
    let saved = card(&d, &child).await;
    assert_eq!(saved["answer"], "Ochre");
    assert_eq!(saved["answered_by"]["kind"], "owner");
    assert!(
        d.brain.seen().iter().any(|s| s.run_id == child && s.text().contains("The owner answers: Ochre"))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_relay_for_a_person_only_question_or_a_dropped_wait() {
    for private in [true, false] {
        let (d, parent, child) = start(scripts(private, false, false, false)).await;
        d.until(&child, "waiting").await;
        if !private {
            d.turns(3).await;
        }
        let p = d.until(&parent, "waiting").await;
        let q = card(&d, &child).await;
        if private {
            assert!(d.brain.seen().iter().all(|s| relay_id(s).is_none()));
        } else {
            d.ok("runs.stop", json!({"id":child})).await;
        }
        assert!(caller(&d, &p).call(REPLY, json!({"id":id(&q),"answer":"Green"})).await.is_err());
        if private {
            d.answer(&q, "Ochre").await.unwrap();
        }
        d.until(&parent, "done").await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn human_answer_before_delivery_cancels_the_wake_even_after_restart() {
    let (d, parent, child) = start(scripts(false, false, true, true)).await;
    d.until(&child, "waiting").await;
    let q = card(&d, &child).await;
    d.answer(&q, "Ochre").await.unwrap();
    d.until(&child, "done").await;
    let d = d.crash().await;
    d.until(&parent, "done").await;
    assert!(d.brain.seen().iter().all(|s| relay_id(s).is_none()));
    assert_eq!(card(&d, &child).await["answer"], "Ochre");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_delayed_approval_cannot_overwrite_a_person_or_keep_the_requester_waiting() {
    let (d, p, child, q) = waiting().await;
    d.ok("agents.update", json!({"id":p["agent_id"],"autonomy":"suggest"})).await;
    let response = caller(&d, &p).call(REPLY, json!({"id":id(&q),"answer":"Blue"})).await.unwrap_err();
    assert_eq!(response.code, Code::ApprovalRequired);
    let approval = response.data.unwrap()["approval_id"].clone();
    let pending = d.ok("approvals.get", json!({"id":approval})).await;
    assert_eq!(pending["actor"]["agent_id"], p["agent_id"]);
    assert!(pending["facts"]["shown"].to_string().contains("Which colours?"));
    assert!(card(&d, &child).await["answer"].is_null());
    d.answer(&q, "Green").await.unwrap();
    let yes = json!({"id":approval,"seen":chausar_kernel::testkit::seen(&approval),"approve":true});
    assert!(d.call("approvals.answer", yes).await.is_err());
    assert_eq!(d.ok("approvals.get", json!({"id":approval})).await["state"], "withdrawn");
    assert_eq!(card(&d, &child).await["answer"], "Green");
    d.until(&id(&p), "done").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_clarification_cannot_answer_or_dismiss_a_plan_and_does_not_count_as_a_human_turn() {
    let brain = Scripted::new([
        call("tasks.delegate", json!({"agent":"Nila","title":"Draw a palette"})),
        answer("Delegated."),
    ]);
    brain.then([
        call("runs.plan", json!({"steps":[{"text":"Draw the palette","state":"active"}]})),
        call("messages.ask", json!({"question":"Which colour?"})),
        answer("Waiting."),
    ]);
    brain.then([answer("Thinking.")]);
    brain.then([answer("Waiting for the plan.")]);
    let d = Desk::new(brain).await;
    let agent = d.agent("Nila").await;
    d.plan_first(&agent, true).await;
    let parent = text(&d.say(&d.chat().await, "Prepare the palette.").await, "run_id");
    d.turns(3).await;
    let p = d.until(&parent, "waiting").await;
    let child = d.brain.seen()[1].run_id.clone();
    let r = d.until(&child, "waiting").await;
    let plan = d.plan(&text(&r, "conversation_id")).await;
    let relay = d.brain.last().unwrap();
    assert!(!relay.text().contains(&id(&plan)));
    let agent = caller(&d, &p);
    assert!(agent.call(REPLY, json!({"id":id(&plan),"answer":"Yes, start"})).await.is_err());
    agent.call(REPLY, json!({"id":relay_id(&relay).unwrap(),"answer":"Blue"})).await.unwrap();
    d.turns(4).await;
    assert_eq!(d.until(&child, "waiting").await["plan_gate"], "asked");
    assert_eq!(d.plan(&text(&r, "conversation_id")).await, plan);
    for run in [&parent, &child] {
        let count: i64 =
            d.k.db()
                .read(|db| {
                    Ok(db.query_row(
                        "SELECT count(*) FROM run_inputs WHERE run_id=? AND kind='message' AND turn>1",
                        [run],
                        |r| r.get(0),
                    )?)
                })
                .unwrap();
        assert_eq!(count, 0, "team traffic cannot restart the unattended turn allowance");
    }
    d.ok("runs.stop", json!({"id":parent})).await;
}
