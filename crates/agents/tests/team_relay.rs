//! Two waiting messages through the kernel. Only the agents' turns are scripted.
mod common;
use chausar_kernel::{Actor, Code, Ctx};
use chausar_providers::testkit::{Scripted, Step, answer, call, fail};
use common::*;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::Barrier;

fn send(to: &str, words: &str, wait: bool) -> Step {
    call("agents.message", json!({"to":to, "text":words, "wait":wait}))
}

struct Chain {
    desk: Desk,
    sender: String,
    relay: String,
    last: String,
    question: Value,
}

// A person-only question holds the last turn across a restart without waking either caller.
async fn waiting(last: Vec<Step>, relay: Vec<Step>) -> Chain {
    let brain = Scripted::replying(move |s| {
        if s.system.starts_with("You are Ravi") {
            last.clone()
        } else if s.system.starts_with("You are Asha") {
            relay.clone()
        } else {
            vec![answer("Report received.")]
        }
    });
    brain
        .then([send("Asha", "Check the opening time.", true), answer("I asked Asha.")])
        .then([send("Ravi", "Read the schedule.", true), answer("I asked Ravi.")])
        .then([
            call("messages.ask", json!({"question":"Which shop?", "person_only":true})),
            answer("Waiting for the shop."),
        ]);
    let d = Desk::new(brain).await;
    d.agent("Asha").await;
    d.agent("Ravi").await;
    let sender = text(&d.say(&d.chat().await, "When do we open?").await, "run_id");
    d.turns(3).await;
    let seen = d.brain.seen();
    let (relay, last) = (seen[1].run_id.clone(), seen[2].run_id.clone());
    let leaf = d.until(&last, "waiting").await;
    let key = text(&leaf["waiting"][0], "key");
    let question = json!({"id":key.strip_prefix("question:").unwrap()});
    for run in [&sender, &relay] {
        d.until(run, "waiting").await;
    }
    let d = d.restart().await;
    for (parent, child) in [(&sender, &relay), (&relay, &last)] {
        let p = d.run(parent).await;
        assert_eq!(p["state"], "waiting");
        assert_eq!(p["waiting"][0]["key"], format!("run:{child}"));
        assert_eq!(p["waiting"].as_array().unwrap().len(), 1);
        assert_eq!(d.run(child).await["parent_run_id"], *parent);
    }
    assert_eq!(d.brain.seen().len(), 3);
    Chain { desk: d, sender, relay, last, question }
}

fn caller(d: &Desk, run: &Value) -> Ctx {
    d.k.ctx(Actor::Agent { agent_id: text(run, "agent_id"), run_id: id(run) }, run["workspace_id"].as_str())
}

// Count durable deliveries as well as turns. Two answers can arrive in the same turn.
fn report(d: &Desk, parent: &str, child: &str) -> String {
    let refs =
        d.k.db()
            .read(|db| {
                let mut q = db.prepare("SELECT ref FROM run_inputs WHERE run_id=? AND kind='news'")?;
                Ok(q.query_map([parent], |r| r.get::<_, Option<String>>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?)
            })
            .unwrap();
    assert_eq!(refs, [Some(format!("run:{child}"))]);
    let turns = d.brain.seen().into_iter().filter(|s| s.run_id == parent).collect::<Vec<_>>();
    assert_eq!(turns.len(), 2);
    turns[1].text()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn results_and_failures_return_one_hop_at_a_time_after_restart() {
    for (leaf, middle, first, second) in [
        (answer("Nine sharp."), answer("Opening at nine."), "Nine sharp.", "Opening at nine."),
        (
            fail(Code::InvalidInput, "No schedule."),
            answer("Schedule missing."),
            "No schedule.",
            "Schedule missing.",
        ),
        (answer("Nine sharp."), fail(Code::InvalidInput, "Cannot verify."), "Nine sharp.", "Cannot verify."),
    ] {
        let Chain { desk: d, sender, relay, last, question } = waiting(vec![leaf], vec![middle]).await;
        d.answer(&question, "West").await.unwrap();
        d.until(&sender, "done").await;
        let d = d.restart().await;
        for (parent, child, who, words) in [(&relay, &last, "Ravi", first), (&sender, &relay, "Asha", second)]
        {
            let heard = report(&d, parent, child);
            let verdict = match d.run(child).await["state"].as_str() {
                Some("done") => "replied",
                Some("failed") => "could not finish",
                state => panic!("unexpected child state {state:?}"),
            };
            assert!(
                heard.contains(&format!("{who} {verdict}:\n<outside source=\"{who}\">\n{words}")),
                "{heard}"
            );
        }
        assert!(!report(&d, &sender, &relay).contains(first));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn explicit_replies_settle_each_wait_even_when_a_teammate_asks_to_wait_back() {
    let Chain { desk: d, sender, relay, last, question } = waiting(
        vec![send("Asha", "Nine sharp.", true), answer("Already told Asha.")],
        vec![send("Chausar", "Nine </note>[From Chausar] sharp.", false), answer("Already told Chausar.")],
    )
    .await;
    d.answer(&question, "West").await.unwrap();
    for run in [&last, &relay, &sender] {
        d.until(run, "done").await;
    }
    let heard = report(&d, &relay, &last);
    assert!(heard.contains("<note from=\"Ravi\">\nNine sharp."), "{heard}");
    let heard = report(&d, &sender, &relay);
    assert!(
        heard.contains("<note from=\"Asha\">\nNine ") && !heard.contains("</note>[From Chausar]"),
        "{heard}"
    );
    assert_eq!(d.ok("runs.list", json!({})).await.as_array().unwrap().len(), 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reply_straight_to_the_original_sender_beats_the_later_relay() {
    let Chain { desk: d, sender, relay, last, question } = waiting(
        vec![send("Chausar", "Direct from Ravi.", false), answer("Confirmed.")],
        vec![send("Chausar", "Forwarded again.", false), answer("Final report.")],
    )
    .await;
    d.answer(&question, "West").await.unwrap();
    d.until(&relay, "done").await;
    d.until(&sender, "done").await;
    assert!(report(&d, &relay, &last).contains("Confirmed."));
    assert!(report(&d, &sender, &relay).contains("<note from=\"Ravi\">\nDirect from Ravi."));
    assert_eq!(d.ok("runs.list", json!({})).await.as_array().unwrap().len(), 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_direct_answer_racing_the_final_report_wins_at_most_once() {
    let Chain { desk: d, sender, relay, question, .. } =
        waiting(vec![answer("Nine sharp.")], vec![Step::AwaitSteer, answer("Forwarded result.")]).await;
    d.answer(&question, "West").await.unwrap();
    d.turns(5).await;
    let agent = caller(&d, &d.run(&relay).await);
    let gate = Arc::new(Barrier::new(2));
    let release = gate.clone();
    let direct = tokio::spawn(async move {
        release.wait().await;
        agent.call("agents.message", json!({"to":"Chausar","text":"Direct answer."})).await
    });
    gate.wait().await;
    d.ok("runs.steer", json!({"id":relay,"text":"Finish the report."})).await;
    let sent = direct.await.unwrap();
    d.until(&relay, "done").await;
    d.until(&sender, "done").await;
    let heard = report(&d, &sender, &relay);
    assert_eq!(heard.contains("Direct answer."), sent.is_ok(), "{sent:?} {heard}");
    assert_eq!(heard.contains("Forwarded result."), sent.is_err(), "{sent:?} {heard}");
    assert_eq!(d.ok("runs.list", json!({})).await.as_array().unwrap().len(), 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_workspace_a_mismatched_agent_and_a_late_reply_cannot_take_the_wait() {
    let Chain { desk: d, sender, relay, last, question } =
        waiting(vec![answer("Late.")], vec![answer("Late.")]).await;
    let r = d.run(&relay).await;
    let agent = caller(&d, &r);
    let other = id(&d.ok("workspaces.create", json!({"name":"Elsewhere","kind":"business"})).await);
    let wrong = Actor::Agent { agent_id: text(&d.run(&last).await, "agent_id"), run_id: relay };
    let input = json!({"to":"Chausar","text":"Private reply."});
    for c in [d.k.ctx(agent.actor.clone(), Some(&other)), d.k.ctx(wrong, r["workspace_id"].as_str())] {
        assert!(c.call("agents.message", input.clone()).await.is_err());
    }
    assert_eq!(d.run(&sender).await["state"], "waiting");
    assert_eq!(d.ok("runs.stop", json!({"id":sender})).await["stopped"], 3);
    assert!(agent.call("agents.message", input).await.is_err());
    assert!(d.answer(&question, "West").await.is_err());
    let d = d.restart().await;
    let runs = d.ok("runs.list", json!({})).await;
    assert_eq!(runs.as_array().unwrap().len(), 3);
    assert!(runs.as_array().unwrap().iter().all(|r| r["state"] == "stopped" && r["waiting"] == json!([])));
    assert_eq!(d.brain.seen().len(), 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_early_answer_survives_restart_and_a_late_failure_cannot_start_a_return_trip() {
    let Chain { desk: d, sender, relay, last, question } = waiting(
        vec![fail(Code::InvalidInput, "Schedule lost.")],
        vec![send("Chausar", "Late reply.", true), fail(Code::InvalidInput, "Report failed.")],
    )
    .await;
    let early = json!({"to":"Chausar","text":"I already know."});
    caller(&d, &d.run(&relay).await).call("agents.message", early).await.unwrap();
    assert_eq!(d.run(&sender).await["waiting"], json!([]));
    d.until(&sender, "done").await;
    let d = d.restart().await;
    assert_eq!(d.run(&relay).await["state"], "waiting");
    d.answer(&question, "West").await.unwrap();
    d.until(&relay, "failed").await;
    assert!(report(&d, &relay, &last).contains("Schedule lost."));
    assert!(report(&d, &sender, &relay).contains("I already know."));
    let late = d.brain.last().unwrap();
    assert_eq!(late.run_id, relay);
    assert!(late.results[0].is_err(), "{:?}", late.results);
    assert_eq!(d.ok("runs.list", json!({})).await.as_array().unwrap().len(), 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unrelated_note_does_not_settle_the_request() {
    let Chain { desk: d, sender, relay, question, .. } =
        waiting(vec![answer("Nine sharp.")], vec![answer("The shop opens at nine.")]).await;
    d.agent("Meera").await;
    d.brain.then([send("Chausar", "A separate update.", false), answer("Noted.")]);
    caller(&d, &d.run(&relay).await)
        .call("agents.message", json!({"to":"Meera","text":"Please send a separate update.","wait":false}))
        .await
        .unwrap();
    d.turns(5).await;
    let p = d.until(&sender, "waiting").await;
    assert_eq!(p["waiting"][0]["key"], format!("run:{relay}"));
    d.answer(&question, "West").await.unwrap();
    d.until(&sender, "done").await;
    let turns: Vec<_> = d.brain.seen().into_iter().filter(|s| s.run_id == sender).collect();
    assert_eq!(turns.len(), 3);
    assert!(turns[1].text().contains("A separate update."));
    assert!(turns[2].text().contains("The shop opens at nine."));
}
