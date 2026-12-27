//! Several agents on one piece of work.
mod common;
use chausar_kernel::Code;
use chausar_kernel::testkit::eventually;
use chausar_providers::testkit::{Scripted, Seen, Step, answer, call, fail, say};
use common::*;
use serde_json::{Value, json};
use std::sync::Arc;

/// Each agent follows its own script, told apart by name in its instructions.
fn team(f: impl Fn(&str, &Seen) -> Vec<Step> + Send + Sync + 'static) -> Arc<Scripted> {
    Scripted::replying(move |s| {
        let me = s.system.lines().next().unwrap_or_default().to_string();
        let who = ["Asha", "Ravi", "Meera"].into_iter().find(|n| me.contains(n)).unwrap_or("Chausar");
        f(who, s)
    })
}
fn task(to: &str, title: &str) -> Step {
    call(
        "tasks.delegate",
        json!({ "agent": to, "title": title, "brief": format!("{title}, please."), "outcome": "" }),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn parallel_work_comes_back_together_and_a_failure_is_dealt_with() {
    let brain = team(|who, s| match who {
        "Chausar" if s.text().contains("Plan the launch") => {
            vec![
                Step::CallAll(vec![
                    ("tasks.delegate".into(), json!({ "agent": "Asha", "title": "Write the invitation" })),
                    ("tasks.delegate".into(), json!({ "agent": "Ravi", "title": "Find a hall" })),
                ]),
                answer("Both are on it."),
            ]
        }
        "Chausar" if s.text().contains("failed") => {
            vec![answer("The invitation is ready. The hall is still missing.")]
        }
        "Chausar" => vec![answer("Noted.")],
        "Asha" => vec![answer("Dear friends, please come.")],
        _ => vec![fail(Code::InvalidInput, "The booking site is closed for ever.")],
    });
    let d = Desk::new(brain).await;
    d.agent("Asha").await;
    d.agent("Ravi").await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Plan the launch").await, "run_id");
    let r = d.until(&run, "done").await;
    assert_eq!(r["result"], "The invitation is ready. The hall is still missing.");
    let tasks = d.ok("tasks.list", json!({})).await;
    let state = |t: &str| {
        tasks.as_array().into_iter().flatten().find(|x| x["title"] == t).map(|x| x["state"].clone())
    };
    assert_eq!(state("Write the invitation"), Some(json!("done")));
    assert_eq!(state("Find a hall"), Some(json!("failed")));
    let heard: String = d.brain.seen().iter().filter(|s| s.run_id == run).map(Seen::text).collect();
    assert!(heard.contains("Dear friends") && heard.contains("closed for ever"), "{heard}");
    let children = d.ok("runs.list", json!({ "parent_run_id": run })).await;
    assert_eq!(children.as_array().map(Vec::len), Some(2));
    assert!(
        children.as_array().into_iter().flatten().all(|c| c["depth"] == 1 && c["root_run_id"] == json!(run))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn work_in_order_passes_results_on_and_a_dead_end_is_reported() {
    let d = Desk::new(team(|who, s| match who {
        "Asha" if s.text().contains("Second") => {
            vec![answer(if s.text().contains("forty-two") { "Used it." } else { "Missing." })]
        }
        _ => vec![answer("The number is forty-two.")],
    }))
    .await;
    let (asha, ravi) = (d.agent("Asha").await, d.agent("Ravi").await);
    // Nobody has the first one yet, so it cannot be over before the second is written down.
    let one = d.ok("tasks.create", json!({ "title": "First" })).await;
    let two =
        d.ok("tasks.create", json!({ "title": "Second", "agent_id": asha, "depends_on": [one["id"]] })).await;
    assert_eq!(two["state"], "waiting");
    let circle = d.call("tasks.update", json!({ "id": one["id"], "depends_on": [two["id"]] })).await;
    assert_eq!(circle.expect_err("a circle").code, Code::InvalidInput);
    d.ok("tasks.update", json!({ "id": one["id"], "agent_id": ravi, "event": "start" })).await;
    let owner = d.owner();
    let get = |id: &Value| {
        let (owner, id) = (owner.clone(), id.clone());
        async move { owner.call("tasks.get", json!({ "id": id })).await.expect("a task") }
    };
    for _ in 0..200 {
        if get(&two["id"]).await["state"] == "done" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    }
    let t = get(&two["id"]).await;
    assert_eq!((t["state"].as_str(), t["result"].as_str()), (Some("done"), Some("Used it.")), "{t:#}");

    let a = d.ok("tasks.create", json!({ "title": "Never mind" })).await;
    let b = d
        .ok("tasks.create", json!({ "title": "After that", "agent_id": asha, "depends_on": [a["id"]] }))
        .await;
    d.ok("tasks.update", json!({ "id": a["id"], "event": "cancel" })).await;
    let b = get(&b["id"]).await;
    assert_eq!(b["state"], "stuck");
    assert!(b["problem"].as_str().is_some_and(|p| p.contains("Never mind")), "{b:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_the_parent_stops_everyone_under_it() {
    let d = Desk::new(team(|who, _| match who {
        "Chausar" => vec![task("Asha", "Dig"), answer("Waiting for Asha.")],
        "Asha" => vec![task("Ravi", "Dig deeper"), say("Digging."), Step::Hang],
        _ => vec![Step::Hang],
    }))
    .await;
    d.agent("Asha").await;
    d.agent("Ravi").await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Dig").await, "run_id");
    d.turns(3).await;
    d.until(&run, "waiting").await;
    let stopped = d.ok("runs.stop", json!({ "id": run })).await;
    assert_eq!(stopped["stopped"], 3);
    let runs = d.ok("runs.list", json!({})).await;
    assert!(runs.as_array().into_iter().flatten().all(|r| r["state"] == "stopped"), "{runs:#}");
    let tasks = d.ok("tasks.list", json!({})).await;
    assert!(tasks.as_array().into_iter().flatten().all(|t| t["state"] == "cancelled"), "{tasks:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn work_cannot_be_passed_round_in_circles_or_without_end() {
    let d = Desk::new(team(|who, _| match who {
        "Chausar" => vec![task("Asha", "Do it"), answer("Passed on.")],
        "Asha" => vec![task("Chausar", "No, you do it"), answer("Could not pass it back.")],
        _ => vec![answer("ok")],
    }))
    .await;
    d.agent("Asha").await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Go").await, "run_id");
    d.turns(3).await;
    let seen = d.brain.seen();
    let asha = seen.iter().find(|s| s.run_id != run).expect("Asha's turn");
    assert!(
        asha.results[0].as_ref().expect_err("refused").message.contains("already waiting"),
        "{:?}",
        asha.results
    );
    d.until(&run, "done").await;

    // Width.
    let d = Desk::new(team(|who, _| match who {
        "Chausar" => {
            (0..9).map(|n| task("Asha", &format!("Piece {n}"))).chain([answer("All given.")]).collect()
        }
        _ => vec![Step::Hang],
    }))
    .await;
    d.agent("Asha").await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Go").await, "run_id");
    d.until(&run, "waiting").await;
    let results = d.brain.seen().iter().find(|s| s.run_id == run).expect("a turn").results.clone();
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 8, "{results:?}");
    assert_eq!(results[8].as_ref().expect_err("too many").code, Code::Denied);
}

#[tokio::test(flavor = "multi_thread")]
async fn teammates_can_ask_each_other_and_hear_the_reply() {
    let d = Desk::new(team(|who, s| match who {
        "Chausar" if s.text().contains("replied") => vec![answer("Ravi says nine.")],
        "Chausar" => vec![
            call("agents.message", json!({ "to": "ravi", "text": "When do we open?", "wait": true })),
            answer("I asked Ravi."),
        ],
        _ => vec![answer("At nine.")],
    }))
    .await;
    d.agent("Ravi").await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "When do we open?").await, "run_id");
    assert_eq!(d.until(&run, "done").await["result"], "Ravi says nine.");
    let ravi = d.brain.seen().into_iter().find(|s| s.run_id != run).expect("Ravi's turn");
    assert!(ravi.text().contains("When do we open?"), "{}", ravi.text());
    assert!(
        !ravi.text().contains("The owner: When"),
        "a teammate's words are not the owner's: {}",
        ravi.text()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_group_lets_the_named_speak_and_hand_over() {
    let d = Desk::new(team(|who, s| match who {
        "Asha" if s.text().contains("@Asha") => vec![answer("I think yes. @Ravi what about the cost?")],
        "Ravi" => vec![answer("It costs little.")],
        _ => vec![answer("Hm.")],
    }))
    .await;
    let (asha, ravi, meera) = (d.agent("Asha").await, d.agent("Ravi").await, d.agent("Meera").await);
    let conv = id(&d
        .ok(
            "conversations.create",
            json!({ "kind": "group", "title": "Shop", "agent_ids": [asha, ravi, meera] }),
        )
        .await);
    d.say(&conv, "Should we move, @Asha?").await;
    let k = d.k.clone();
    let c = conv.clone();
    eventually("both answers", move || {
        k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT count(*) FROM runs WHERE conversation_id=? AND state='done'",
                    [&c],
                    |r| r.get::<_, i64>(0),
                )?)
            })
            .unwrap_or(0)
            == 2
    })
    .await;
    let said = d.said(&conv).await;
    assert_eq!(said.len(), 3, "Meera was not asked: {said:?}");
    assert!(said[2].contains("costs little"), "{said:?}");
}

/// The same when the teammate was quicker than the timer: its answer is in, but the turn that asked for
/// it has not ended yet.
#[tokio::test(flavor = "multi_thread")]
async fn a_timer_for_a_teammate_who_has_already_answered_is_not_set() {
    let d = Desk::new(team(|who, s| match who {
        "Ravi" => vec![answer("Tea at seven.")],
        _ if s.text().contains("Tea at seven") => vec![answer("He wrote: Tea at seven.")],
        _ => vec![
            task("Ravi", "A line"),
            Step::Pause(std::time::Duration::from_secs(1)),
            call("runs.wait", json!({ "minutes": 30, "what": "Ravi's line" })),
            answer("Ravi is on it."),
        ],
    }))
    .await;
    d.agent("Ravi").await;
    let run = text(&d.say(&d.chat().await, "Get a line from Ravi").await, "run_id");
    assert_eq!(d.until(&run, "done").await["result"], "He wrote: Tea at seven.");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_timer_for_a_teammate_does_not_hold_finished_work_open() {
    let wait =
        |anyway: bool| call("runs.wait", json!({ "minutes": 30, "what": "Ravi's line", "anyway": anyway }));
    let d = Desk::new(team(move |who, s| match who {
        "Ravi" => vec![answer("Tea at seven.")],
        _ if s.text().contains("Tea at seven") => vec![answer("He wrote: Tea at seven.")],
        _ if s.text().contains("The time you were waiting for") => vec![answer("Time is up.")],
        _ => vec![task("Ravi", "A line"), wait(s.text().contains("remind me")), answer("Ravi is on it.")],
    }))
    .await;
    d.agent("Ravi").await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Get a line from Ravi").await, "run_id");
    assert_eq!(d.until(&run, "done").await["result"], "He wrote: Tea at seven.");

    // A time that matters by itself is kept, whatever the teammate does.
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Get a line from Ravi and remind me in half an hour").await, "run_id");
    let k = d.k.clone();
    eventually("the answer is in and only the timer is left", move || {
        let q = "SELECT r.state || ' ' || r.result || ' ' || (SELECT group_concat(kind) FROM run_waits WHERE state='open') FROM runs r WHERE r.depth=0 ORDER BY r.created_at DESC, r.id DESC LIMIT 1";
        k.db().read(|c| Ok(c.query_row(q, [], |r| r.get::<_, Option<String>>(0))?)).ok().flatten().as_deref()
            == Some("waiting He wrote: Tea at seven. time")
    })
    .await;
    d.clock.advance(31 * chausar_kernel::MINUTE);
    assert_eq!(d.until(&run, "done").await["result"], "Time is up.");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_whose_day_has_passed_is_overdue_from_the_start() {
    let d = Desk::new(Scripted::echo()).await;
    let past = chausar_kernel::testkit::START - 1000;
    let t = d.ok("tasks.create", json!({ "title": "Pay the rent", "due_at": past })).await;
    for _ in 0..200 {
        if d.ok("tasks.get", json!({ "id": t["id"] })).await["overdue"] == true {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    }
    panic!("never overdue");
}
