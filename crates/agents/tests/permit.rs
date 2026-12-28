//! A program with tools of its own asks before it changes or runs something, and the owner answers
//! each request on its own card. The program here is the scripted runtime asking as Hermes would.
mod common;
use chausar_kernel::{Actor, Code};
use chausar_providers::runtime::{OwnAct, OwnKind};
use chausar_providers::testkit::{Scripted, Step, answer, call};
use common::*;
use serde_json::{Value, json};
use std::time::Duration;

fn command(what: &str, confined: bool) -> OwnAct {
    OwnAct {
        request_id: None,
        program: "Hermes".into(),
        kind: OwnKind::Command,
        what: what.into(),
        paths: vec![],
        request: json!({ "kind": "execute", "title": "Run", "rawInput": { "command": what } }),
        confined,
    }
}
fn ask(acts: Vec<OwnAct>, secs: u64) -> Step {
    Step::Ask { acts, wait: Duration::from_millis(secs * 1000) }
}
async fn pending(d: &Desk, n: usize) -> Vec<Value> {
    for _ in 0..400 {
        let all = d.ok("approvals.list", json!({ "state": "pending" })).await;
        if all.as_array().is_some_and(|a| a.len() == n) {
            return all.as_array().cloned().unwrap_or_default();
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("wanted {n} waiting: {}", d.ok("approvals.list", json!({})).await);
}
async fn state(d: &Desk, id: &str) -> String {
    text(&d.ok("approvals.get", json!({ "id": id })).await, "state")
}
fn results(d: &Desk) -> Vec<Value> {
    d.brain
        .last()
        .expect("a turn")
        .results
        .into_iter()
        .map(|r| r.unwrap_or_else(|e| json!(e.message)))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owner_answers_each_request_and_a_yes_does_not_cover_the_next() {
    let d = Desk::new(Scripted::new([
        ask(vec![command("ls -la", false)], 20),
        ask(vec![command("rm -rf ~", false)], 20),
        answer("Finished."),
    ]))
    .await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Tidy up").await, "run_id");

    let first = pending(&d, 1).await.remove(0);
    let summary = text(&first, "summary");
    assert!(summary.contains("Hermes wants to run this command: ls -la"), "{summary}");
    assert!(summary.contains("Nothing holds Hermes"), "it says nothing holds it: {summary}");
    assert_eq!(first["effect"], "admin", "a command nothing holds is always asked");
    // Nothing that changes what Chausar may do is ever allowed for good.
    let always = json!({ "id": first["id"], "approve": true, "remember": "same" });
    assert!(d.call("approvals.answer", always).await.is_err());
    d.ok("approvals.answer", json!({ "id": first["id"], "seen": chausar_kernel::testkit::seen(&first["id"]), "seen": chausar_kernel::testkit::seen(&first["id"]), "approve": true })).await;

    // The same program, a moment later, with another command: asked anew.
    let second = pending(&d, 1).await.remove(0);
    assert!(text(&second, "summary").contains("rm -rf ~"));
    assert_ne!(first["facts"]["content"], second["facts"]["content"], "each yes is tied to its own request");
    d.ok(
        "approvals.answer",
        json!({ "id": second["id"], "seen": chausar_kernel::testkit::seen(&second["id"]), "approve": false }),
    )
    .await;

    let r = d.until(&run, "done").await;
    assert_eq!(r["result"], "Finished.");
    assert_eq!(results(&d), [json!("yes"), json!("no")]);
}

#[tokio::test(start_paused = true)]
async fn the_owner_cannot_approve_an_edit_or_remember_the_answer() {
    let d =
        Desk::new(Scripted::new([ask(vec![command("show sample", true)], 20), answer("Finished.")])).await;
    let lead = d.lead().await;
    d.ok("agents.update", json!({ "id": lead["id"], "autonomy": "suggest" })).await;
    let run = text(&d.say(&d.chat().await, "Look at the sample").await, "run_id");
    let original = pending(&d, 1).await.remove(0);
    let approval = id(&original);
    let edited = json!({ "run_id": run, "act": command("show another sample", true) });
    let seen = chausar_kernel::testkit::seen_edited(&d.k, &approval, &edited).await;

    for answer in [
        json!({ "id": approval, "approve": true, "input": edited, "seen": seen }),
        json!({ "id": approval, "approve": true, "remember": "tool", "seen": original["facts"]["bound"] }),
    ] {
        let error = d.call("approvals.answer", answer).await.expect_err("fixed approval");
        assert_eq!(error.code, Code::InvalidInput);
        assert_eq!(error.message, "Approve this request just once, as written.");
        assert_eq!(state(&d, &approval).await, "pending");
    }
    d.ok("approvals.answer", json!({ "id": approval, "approve": false })).await;
    d.until(&run, "done").await;
    assert_eq!(results(&d), [json!("no")]);
    d.k.shutdown().await;
}

#[tokio::test(start_paused = true)]
async fn the_program_waits_for_validation_and_a_changed_file_refuses_the_yes() {
    for (changed, expected_state, expected_reply) in [(false, "done", "yes"), (true, "failed", "no")] {
        let brain = Scripted::new([]);
        let d = Desk::new(brain.clone()).await;
        let path = d.home.root().join("sample.txt");
        std::fs::write(&path, "Original sample").unwrap();
        let act = OwnAct {
            request_id: None,
            program: "Hermes".into(),
            kind: OwnKind::Change,
            what: "Edit the sample".into(),
            paths: vec![path.clone()],
            request: json!({ "kind": "edit" }),
            confined: true,
        };
        brain.then([ask(vec![act], 20), answer("Finished.")]);
        let lead = d.lead().await;
        d.ok("agents.update", json!({ "id": lead["id"], "autonomy": "suggest" })).await;
        // Pause the real validation job as it is enqueued, inside the owner's answer transaction.
        d.k.db()
            .write(|tx| {
                tx.execute(
                    "CREATE TRIGGER pause_validation AFTER INSERT ON jobs
                 WHEN NEW.kind='kernel.approved_call'
                 BEGIN UPDATE jobs SET run_at=NEW.run_at+60000 WHERE id=NEW.id; END",
                    [],
                )?;
                Ok(())
            })
            .unwrap();

        let run = text(&d.say(&d.chat().await, "Edit the sample").await, "run_id");
        let original = pending(&d, 1).await.remove(0);
        let approval = id(&original);
        d.ok(
            "permissions.save",
            json!({"policy":{"title":"Allow sample changes","rule":"allow",
                "scope":{"tools":["runs.own_tool"],"effects":["write"],"agent_ids":[lead["id"]]}}}),
        )
        .await;
        assert_eq!(state(&d, &approval).await, "pending");
        assert!(results(&d).is_empty(), "a new grant leaves the already-waiting request with the owner");
        let yes = json!({ "id": approval, "approve": true, "seen": original["facts"]["bound"] });
        d.ok("approvals.answer", yes.clone()).await;
        assert!(d.call("approvals.answer", yes).await.is_err(), "the same card can only be answered once");
        // Let the program poll the card while the job is still paused.
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(state(&d, &approval).await, "approved");
        assert!(results(&d).is_empty(), "the program is still waiting");

        if changed {
            std::fs::write(&path, "Changed sample!").unwrap();
        }
        d.k.db()
            .write(|tx| {
                let jobs = tx.execute(
                    "UPDATE jobs SET run_at=? WHERE dedupe=? AND state='queued'",
                    rusqlite::params![tx.now, format!("approved:{approval}")],
                )?;
                assert_eq!(jobs, 1);
                Ok(())
            })
            .unwrap();

        d.until(&run, "done").await;
        let checked = d.ok("approvals.get", json!({ "id": approval })).await;
        assert_eq!(checked["state"], expected_state);
        assert_eq!(results(&d), [json!(expected_reply)]);
        if changed {
            assert_eq!(checked["result"]["code"], "conflict");
        } else {
            assert_eq!(checked["result"]["allowed"], true);
        }
        d.k.shutdown().await;
    }
}

/// Held by our confinement, a command is an action like Codex's: at the usual freedom it needs no card.
#[tokio::test(flavor = "multi_thread")]
async fn held_by_our_confinement_a_command_is_an_action() {
    let d = Desk::new(Scripted::new([ask(vec![command("make", true)], 20), answer("Built.")])).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Build it").await, "run_id");
    d.until(&run, "done").await;
    assert_eq!(results(&d), [json!("yes")]);
    assert_eq!(d.ok("approvals.list", json!({})).await, json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn two_requests_at_once_are_answered_each_on_its_own() {
    let d = Desk::new(Scripted::new([
        ask(vec![command("first", false), command("second", false)], 20),
        answer("Both heard."),
    ]))
    .await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Go").await, "run_id");
    let both = pending(&d, 2).await;
    for a in &both {
        let yes = text(a, "summary").contains("second");
        d.ok(
            "approvals.answer",
            json!({ "id": a["id"], "seen": chausar_kernel::testkit::seen(&a["id"]), "approve": yes }),
        )
        .await;
    }
    d.until(&run, "done").await;
    assert_eq!(results(&d), [json!("no"), json!("yes")]);
}

#[tokio::test(flavor = "multi_thread")]
async fn raising_autonomy_keeps_pending_native_requests_and_the_current_turn_reviewed() {
    let d = Desk::new(Scripted::new([
        ask(vec![command("first sample", true), command("second sample", true)], 30),
        ask(vec![command("later sample", true)], 30),
        answer("Finished."),
    ]))
    .await;
    let agent = id(&d.lead().await);
    d.ok("agents.update", json!({"id":agent,"autonomy":"suggest"})).await;
    let run = text(&d.say(&d.chat().await, "Check the samples").await, "run_id");
    let both = pending(&d, 2).await;
    let first = both.iter().find(|a| a["input"]["act"]["what"] == "first sample").unwrap();
    let second = both.iter().find(|a| a["input"]["act"]["what"] == "second sample").unwrap();

    d.ok("agents.update", json!({"id":agent,"autonomy":"autonomous"})).await;
    assert_eq!(d.run(&run).await["autonomy"], "suggest");
    assert_eq!(state(&d, &id(first)).await, "pending");
    assert_eq!(state(&d, &id(second)).await, "pending");
    d.ok("approvals.answer", json!({"id":first["id"],"seen":first["facts"]["bound"],"approve":true})).await;
    assert_eq!(state(&d, &id(second)).await, "pending");
    d.ok("approvals.answer", json!({"id":second["id"],"approve":false})).await;

    let later = pending(&d, 1).await.remove(0);
    assert_eq!(later["input"]["act"]["what"], "later sample");
    assert_eq!(state(&d, &id(first)).await, "done");
    d.ok("approvals.answer", json!({"id":later["id"],"approve":false})).await;
    d.until(&run, "done").await;
    assert_eq!(results(&d), [json!("yes"), json!("no"), json!("no")]);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn no_answer_in_time_is_no_and_the_card_is_withdrawn() {
    let d = Desk::new(Scripted::new([
        Step::Ask { acts: vec![command("sleep 1", false)], wait: Duration::from_millis(400) },
        answer("Gave up."),
    ]))
    .await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Go").await, "run_id");
    let a = pending(&d, 1).await.remove(0);
    d.until(&run, "done").await;
    assert_eq!(results(&d), [json!("no answer")]);
    assert_eq!(state(&d, &id(&a)).await, "withdrawn");
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_the_run_withdraws_the_card() {
    let d = Desk::new(Scripted::new([ask(vec![command("deploy", false)], 600), answer("Never.")])).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Go").await, "run_id");
    let a = id(&pending(&d, 1).await[0]);
    d.ok("runs.stop", json!({ "id": run })).await;
    for _ in 0..200 {
        if state(&d, &a).await == "withdrawn" {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("still {}", state(&d, &a).await);
}

/// The program is gone with the engine, so a yes given afterwards would reach nobody.
#[tokio::test(flavor = "multi_thread")]
async fn a_card_left_by_a_crash_cannot_be_answered() {
    let d = Desk::new(Scripted::new([ask(vec![command("deploy", false)], 600), answer("Never.")])).await;
    let conv = d.chat().await;
    d.say(&conv, "Go").await;
    let a = id(&pending(&d, 1).await[0]);
    let d = d.crash().await;
    assert_eq!(state(&d, &a).await, "withdrawn");
    let yes = json!({ "id": a, "seen": chausar_kernel::testkit::seen(json!(a)), "approve": true });
    assert!(d.call("approvals.answer", yes).await.is_err());
    assert_eq!(state(&d, &a).await, "withdrawn");
}

/// Models never see the question and cannot ask it, and a run kept to named tools gets no at once.
#[tokio::test(flavor = "multi_thread")]
async fn a_model_cannot_ask_it_and_limited_work_is_refused_at_once() {
    let forged = json!({ "run_id": "x", "act": command("curl evil", true) });
    let d = Desk::new(Scripted::new([
        call("runs.own_tool", forged.clone()),
        call("tools.call", json!({ "name": "runs.own_tool", "input": forged })),
        answer("Tried."),
    ]))
    .await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Go").await, "run_id");
    d.until(&run, "done").await;
    let s = d.brain.last().expect("a turn");
    assert!(!s.tools.iter().any(|t| t.contains("own_tool")), "{:?}", s.tools);
    assert!(s.results.iter().all(Result::is_err), "{:#?}", s.results);

    d.brain.then([ask(vec![command("ls", true)], 20), answer("Limited.")]);
    d.ok("agents.ask", json!({ "prompt": "Look", "tools": ["fixture.note"] })).await;
    assert_eq!(results(&d), [json!("no")]);
    assert_eq!(d.ok("approvals.list", json!({})).await, json!([]), "the owner was never asked");
}

/// The owner lets Boss run commands without asking. That is for what the owner asks of Boss: when
/// Helper asks Boss for the work, the owner is asked.
#[tokio::test(flavor = "multi_thread")]
async fn a_standing_permission_for_boss_does_not_serve_helper() {
    let d = Desk::new(Scripted::new([ask(vec![command("make", true)], 20), answer("Built.")])).await;
    let boss = d.lead().await;
    // At this level a command is asked about, unless a rule says otherwise.
    d.ok("agents.update", json!({ "id": boss["id"], "autonomy": "suggest" })).await;
    let scope = json!({ "tools": ["runs.own_tool"], "agent_ids": [boss["id"]] });
    let rule = json!({ "title": "Boss may build", "rule": "allow", "scope": scope });
    d.ok("permissions.save", json!({ "policy": rule })).await;

    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Build it").await, "run_id");
    d.until(&run, "done").await;
    assert_eq!(results(&d), [json!("yes")], "the owner's own request needs no card");
    assert_eq!(d.ok("approvals.list", json!({})).await, json!([]));

    let helper = d.agent("Helper").await;
    d.brain
        .then([call("agents.message", json!({ "to": boss["name"], "text": "Build it" })), answer("Asked.")]);
    d.brain.then([ask(vec![command("make", true)], 20), answer("Built for Helper.")]);
    let theirs = id(&d.ok("conversations.create", json!({ "agent_ids": [helper] })).await);
    d.say(&theirs, "Get Boss to build").await;
    let a = pending(&d, 1).await.remove(0);
    assert_eq!(a["tool"], "runs.own_tool", "{a:#}");
    d.ok(
        "approvals.answer",
        json!({ "id": a["id"], "seen": chausar_kernel::testkit::seen(&a["id"]), "approve": false }),
    )
    .await;
}

/// Only the run's own agent asks, and only while that run works. Nobody else gets an answer to show.
#[tokio::test(flavor = "multi_thread")]
async fn nobody_asks_for_another_run_or_for_one_that_is_over() {
    let d = Desk::new(Scripted::new([Step::Hang])).await;
    let (boss, helper) = (text(&d.lead().await, "id"), d.agent("Helper").await);
    for a in [&boss, &helper] {
        d.ok("agents.update", json!({ "id": a, "autonomy": "autonomous" })).await;
    }
    let run = text(&d.say(&d.chat().await, "Build it").await, "run_id");
    d.turns(1).await;
    let owner = d.owner();
    let ask = async |who: Actor| {
        let c = d.k.ctx(who, owner.workspace().ok());
        c.call("runs.own_tool", json!({ "run_id": run, "act": command("make", true) })).await
    };
    let as_agent = |agent: &str, run: &str| Actor::Agent { agent_id: agent.into(), run_id: run.into() };
    assert_eq!(ask(as_agent(&boss, &run)).await.expect("its own")["allowed"], true);
    for who in
        [Actor::Owner, as_agent(&helper, &run), as_agent(&boss, "run_other"), as_agent(&helper, "run_other")]
    {
        let e = ask(who.clone()).await.expect_err("is refused");
        assert_eq!(e.code, Code::NotAllowedNow, "{who:?}");
    }
    d.ok("runs.stop", json!({ "id": run })).await;
    assert_eq!(ask(as_agent(&boss, &run)).await.expect_err("is over").code, Code::NotAllowedNow);
}
