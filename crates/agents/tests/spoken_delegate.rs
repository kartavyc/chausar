//! One thing said in a live call starts one background task at most, however often a model asks.
mod common;

use chausar_kernel::{Actor, Code, Result};
use chausar_providers::testkit::{Scripted, Seen, Step, answer, call};
use common::*;
use serde_json::{Value, json};
use std::sync::Arc;

const TOOL: &str = "tasks.delegate";

fn give(agent: &str, title: &str) -> Value {
    json!({"agent":agent, "title":title, "background":true})
}
fn helper(s: &Seen) -> bool {
    ["You are Nila", "You are Ravi"].iter().any(|name| s.system.starts_with(name))
}
/// Hands the same words over again and again, to other people and under other names.
fn eager() -> Arc<Scripted> {
    Scripted::replying(|s| {
        if helper(s) {
            return vec![answer("Checked.")];
        }
        vec![
            call(TOOL, give("Nila", "Check the colours")),
            Step::CallAll(vec![
                (TOOL.into(), give("Ravi", "Check the sizes")),
                (TOOL.into(), give("Nila", "Check the colours")),
            ]),
            answer("Started."),
        ]
    })
}
async fn desk(brain: Arc<Scripted>) -> Desk {
    let d = Desk::new(brain).await;
    d.agent("Nila").await;
    d.agent("Ravi").await;
    d
}
async fn utter(d: &Desk, chat: &str, words: &str) -> Value {
    d.ok("messages.send", json!({"conversation_id":chat,"text":words,"spoken":true})).await
}
async fn tasks(d: &Desk) -> usize {
    d.ok("tasks.list", json!({})).await.as_array().unwrap().len()
}
async fn runs(d: &Desk, chat: &str) -> Vec<String> {
    d.ok("runs.list", json!({"conversation_id":chat})).await.as_array().unwrap().iter().map(id).collect()
}
/// What the tools answered in the last turn of a run.
fn results(d: &Desk, run: &str) -> Vec<Result<Value>> {
    d.brain.seen().into_iter().rfind(|s| s.run_id == run).unwrap().results
}
fn refused(r: &Result<Value>) -> bool {
    r.as_ref().is_err_and(|e| e.code == Code::NotAllowedNow)
}

#[tokio::test(flavor = "multi_thread")]
async fn each_utterance_starts_one_task_and_typed_requests_keep_their_freedom() {
    let d = desk(eager()).await;
    let chat = d.chat().await;
    for (n, words) in ["Check the colours and sizes.", "रंग और नाप फिर से देख लो।"].into_iter().enumerate()
    {
        let run = text(&utter(&d, &chat, words).await, "run_id");
        d.until(&run, "done").await;
        let got = results(&d, &run);
        assert!(got[0].is_ok(), "{got:?}");
        assert!(got[1..].iter().all(refused), "{got:?}");
        assert_eq!(tasks(&d).await, n + 1);
    }
    let run = text(&d.say(&chat, "Check the colours and sizes.").await, "run_id");
    d.until(&run, "done").await;
    assert!(results(&d, &run).iter().all(Result::is_ok));
    assert_eq!(tasks(&d).await, 5);
}

#[tokio::test(flavor = "multi_thread")]
async fn calls_at_the_same_moment_and_agents_sharing_the_words_start_one_task() {
    let brain = eager();
    brain.then([
        Step::CallAll(vec![
            (TOOL.into(), give("Nila", "Check the colours")),
            (TOOL.into(), give("Ravi", "Check the sizes")),
        ]),
        answer("Started."),
    ]);
    let d = desk(brain).await;
    let chat = d.chat().await;
    let run = text(&utter(&d, &chat, "Check both.").await, "run_id");
    d.until(&run, "done").await;
    assert_eq!(results(&d, &run).iter().filter(|r| r.is_ok()).count(), 1);
    assert_eq!(tasks(&d).await, 1);

    let (lead, asha) = (id(&d.lead().await), d.agent("Asha").await);
    let group = id(&d.ok("conversations.create", json!({"agent_ids":[lead,asha]})).await);
    d.ok("messages.send", json!({"conversation_id":group,"text":"दोनों देखो।","to":[lead,asha],"spoken":true}))
        .await;
    let both = runs(&d, &group).await;
    assert_eq!(both.len(), 2);
    let mut started = 0;
    for run in &both {
        d.until(run, "done").await;
        started += results(&d, run).iter().filter(|r| r.is_ok()).count();
    }
    assert_eq!((started, tasks(&d).await), (1, 2));
}

#[tokio::test(flavor = "multi_thread")]
async fn speaking_over_a_reply_is_a_new_request() {
    let brain = eager();
    brain.then([
        call(TOOL, give("Nila", "Check the colours")),
        call(TOOL, give("Ravi", "Check the colours")),
        Step::AwaitSteer,
        call(TOOL, give("Ravi", "Check the sizes")),
        call(TOOL, give("Nila", "Check the sizes")),
        answer("Both started."),
    ]);
    let d = desk(brain).await;
    let chat = d.chat().await;
    let run = text(&utter(&d, &chat, "Check the colours.").await, "run_id");
    let brain = d.brain.clone();
    let main = run.clone();
    chausar_kernel::testkit::eventually("both calls", move || {
        brain.seen().iter().any(|s| s.run_id == main && s.results.len() == 2)
    })
    .await;
    let more = json!({"conversation_id":chat,"text":"नाप भी देख लो।","mode":"steer","spoken":true});
    assert_eq!(d.ok("messages.send", more).await["delivery"], "steered");
    d.until(&run, "done").await;
    let got = results(&d, &run);
    assert!(got[0].is_ok() && refused(&got[1]) && got[2].is_ok() && refused(&got[3]), "{got:?}");
    assert_eq!(tasks(&d).await, 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crash_a_queue_and_asking_again_do_not_repeat_the_task() {
    let brain = eager();
    brain.then([call(TOOL, give("Nila", "Check the shades")), Step::Hang]);
    let d = desk(brain).await;
    let chat = d.chat().await;
    let sent = utter(&d, &chat, "Check the colours.").await;
    let (run, said) = (text(&sent, "run_id"), text(&sent, "message_id"));
    let brain = d.brain.clone();
    chausar_kernel::testkit::eventually("the first task", move || {
        brain.seen().iter().any(|s| s.results.first().is_some_and(Result::is_ok))
    })
    .await;
    let d = d.crash().await;
    d.until(&run, "done").await;
    let got = results(&d, &run);
    assert!(got.len() == 3 && got.iter().all(refused), "{got:?}");
    assert_eq!(tasks(&d).await, 1);

    // The same words again are a replay. Changed words are a request of their own.
    for (words, expected) in [("Check the colours.", 1), ("रंग और नाप देखो।", 2)] {
        let before = runs(&d, &chat).await;
        d.ok("messages.edit", json!({"id":said,"text":words,"rerun":true})).await;
        let again = runs(&d, &chat).await.into_iter().find(|r| !before.contains(r)).unwrap();
        d.until(&again, "done").await;
        assert_eq!(tasks(&d).await, expected);
    }

    // What was said while the chat was paused is still one utterance after a restart.
    d.ok("conversations.pause", json!({"id":chat})).await;
    assert_eq!(utter(&d, &chat, "Check once more.").await["delivery"], "queued");
    let d = d.restart().await;
    let before = runs(&d, &chat).await;
    d.ok("conversations.resume", json!({"id":chat})).await;
    let mut next = None;
    for _ in 0..200 {
        next = runs(&d, &chat).await.into_iter().find(|r| !before.contains(r));
        if next.is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    }
    d.until(&next.expect("the queued words were delivered"), "done").await;
    assert_eq!(tasks(&d).await, 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn two_approvals_for_one_utterance_start_one_task() {
    let d = desk(Scripted::replying(|s| {
        if helper(s) {
            vec![answer("Checked.")]
        } else if s.text().contains("Look at the sample") {
            vec![
                call(TOOL, give("Nila", "Check the colours")),
                call(TOOL, give("Ravi", "Check the sizes")),
                answer("Waiting for approval."),
            ]
        } else {
            vec![answer("Noted.")]
        }
    }))
    .await;
    let lead = id(&d.lead().await);
    d.ok("agents.update", json!({"id":lead,"autonomy":"suggest"})).await;
    let chat = d.chat().await;
    let run = text(&utter(&d, &chat, "Look at the sample.").await, "run_id");
    d.until(&run, "waiting").await;
    let pending = d.ok("approvals.list", json!({"state":"pending"})).await;
    let pending = pending.as_array().unwrap();
    assert_eq!((pending.len(), tasks(&d).await), (2, 0));
    let yes = |a: &Value| json!({"id":a["id"],"seen":chausar_kernel::testkit::seen(&a["id"]),"approve":true});
    d.ok("approvals.answer", yes(&pending[0])).await;
    let started = d.brain.clone();
    chausar_kernel::testkit::eventually("the approved task", move || started.seen().iter().any(helper)).await;
    let late = d.call("approvals.answer", yes(&pending[1])).await;
    assert_eq!(late.unwrap_err().code, Code::NotAllowedNow);
    assert_eq!(tasks(&d).await, 1);
    d.ok("runs.stop", json!({"id":run})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_yes_belongs_to_the_words_it_answers_even_after_the_caller_goes_on() {
    let d = desk(Scripted::replying(|s| {
        let words = s.text();
        if helper(s) {
            vec![answer("Checked.")]
        } else if words.contains("दूसरा नमूना देखो") {
            vec![call(TOOL, give("Ravi", "Check the sizes")), answer("Waiting for approval.")]
        } else if words.contains("Look at the sample") {
            vec![call(TOOL, give("Nila", "Check the colours")), answer("Waiting for approval.")]
        } else {
            vec![answer("Noted.")]
        }
    }))
    .await;
    let lead = id(&d.lead().await);
    d.ok("agents.update", json!({"id":lead,"autonomy":"suggest"})).await;
    let chat = d.chat().await;
    let run = text(&utter(&d, &chat, "Look at the sample.").await, "run_id");
    d.until(&run, "waiting").await;
    let first = d.ok("approvals.list", json!({"state":"pending"})).await[0].clone();
    d.clock.advance(1_000);
    assert_eq!(utter(&d, &chat, "दूसरा नमूना देखो।").await["run_id"], json!(run));
    d.turns(2).await;
    d.until(&run, "waiting").await;
    let pending = d.ok("approvals.list", json!({"state":"pending"})).await;
    let second = pending.as_array().unwrap().iter().find(|a| a["id"] != first["id"]).unwrap().clone();
    for (n, a) in [&second, &first].into_iter().enumerate() {
        let yes = json!({"id":a["id"],"seen":chausar_kernel::testkit::seen(&a["id"]),"approve":true});
        d.ok("approvals.answer", yes).await;
        let brain = d.brain.clone();
        chausar_kernel::testkit::eventually("the approved task", move || {
            brain.seen().iter().filter(|s| helper(s)).count() > n
        })
        .await;
    }
    assert_eq!(tasks(&d).await, 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_call_does_not_use_up_the_words_and_stop_does_not_free_them() {
    let brain = eager();
    brain.then([Step::Hang]);
    let d = desk(brain).await;
    let other = id(&d.ok("workspaces.create", json!({"name":"Other","kind":"business"})).await);
    let (lead, chat) = (id(&d.lead().await), d.chat().await);
    let run = text(&utter(&d, &chat, "Check the colours.").await, "run_id");
    d.turns(1).await;
    let nila = d.ok("agents.list", json!({})).await;
    let nila = id(nila.as_array().unwrap().iter().find(|a| a["name"] == "Nila").unwrap());
    let me = Actor::Agent { agent_id: lead, run_id: run.clone() };
    let elsewhere = d.k.ctx(me.clone(), Some(&other));
    assert!(elsewhere.call(TOOL, give("Nila", "Check the colours")).await.is_err());
    let imposter = d.owner().with_actor(Actor::Agent { agent_id: nila, run_id: run.clone() });
    assert!(imposter.call(TOOL, give("Ravi", "Check the colours")).await.is_err());
    let agent = d.owner().with_actor(me);
    // Refused after the words were claimed, so the claim has to go with it.
    assert!(agent.call(TOOL, give("Nila", "")).await.is_err());
    assert_eq!(tasks(&d).await, 0);
    agent.call(TOOL, give("Nila", "Check the colours")).await.unwrap();
    assert!(refused(&agent.call(TOOL, give("Ravi", "Check the sizes")).await));
    d.ok("runs.stop", json!({"id":run})).await;
    assert!(agent.call(TOOL, give("Ravi", "Check the sizes")).await.is_err());
    assert_eq!(tasks(&d).await, 1);
}
