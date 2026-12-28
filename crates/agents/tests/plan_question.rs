//! What the owner says yes to is exactly the plan they read, and one plan only.
mod common;
use chausar_kernel::{Actor, Clock, Code, Role, testkit};
use chausar_providers::runtime::{Capabilities, Runtime};
use chausar_providers::testkit::{Scripted, Seen, Step, answer, call};
use common::*;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

const YES: &str = "Yes, start";
fn plan(steps: &[(&str, &str)]) -> Step {
    let steps: Vec<Value> = steps.iter().map(|(t, s)| json!({ "text": t, "state": s })).collect();
    call("runs.plan", json!({ "steps": steps }))
}
fn one(step: &str) -> Step {
    plan(&[(step, "active")])
}
fn note() -> Step {
    call("fixture.note", json!({ "text": "ring the plumber" }))
}
/// A plan-first agent whose turns are these, with the work under way and waiting for the owner.
async fn desk<const N: usize>(turns: [Vec<Step>; N]) -> (Desk, String, String) {
    let mut turns = turns.into_iter();
    let brain = Scripted::new(turns.next().expect("a turn"));
    brain.can(Capabilities { executes: true, ..brain.capabilities() });
    let (home, clock, world) =
        (testkit::temp_home(), Clock::manual(testkit::START), Arc::new(World::default()));
    let mut all = modules(&brain, &world);
    all.push(Box::new(chausar_server::ServerModule::default()));
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.unwrap();
    let d = Desk { k, home, clock, brain, world };
    for t in turns {
        d.brain.then(t);
    }
    d.plan_first(&text(&d.lead().await, "id"), true).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Note it").await, "run_id");
    d.until(&run, "waiting").await;
    (d, conv, run)
}
fn changed(r: chausar_kernel::Result<Value>) {
    let e = r.expect_err("it is not the plan on record");
    assert_eq!((e.code, e.message.as_str()), (Code::Conflict, "The plan has changed."), "{e:?}");
}

/// The reviewer's finding 32: the owner read one plan and started another.
#[tokio::test(flavor = "multi_thread")]
async fn a_yes_to_the_first_plan_does_not_start_the_second() {
    let (d, conv, run) = desk([
        vec![one("Write the customer down"), one("Delete every customer"), answer("Waiting.")],
        vec![note(), answer("Done.")],
    ])
    .await;
    let all = d.plans(&conv).await;
    assert_eq!(all.len(), 2, "{all:#?}");
    assert!(text(&all[0], "text").contains("\n1. Write the customer down\n"));
    assert_eq!(all[0]["gone"], "The plan has changed.");
    let open = d.plan(&conv).await;
    assert!(text(&open, "text").contains("\n1. Delete every customer\n"), "{open}");

    // From a second device, or an old notification.
    changed(d.answer(&all[0], YES).await);
    let r = d.run(&run).await;
    assert_eq!((&r["plan_gate"], &r["state"], d.noted()), (&json!("asked"), &json!("waiting"), 0));
    assert_eq!(d.plan(&conv).await, open, "the question that counts is still there");

    d.answer(&open, YES).await.expect("a yes to what is on record");
    assert_eq!(d.until(&run, "done").await["plan_gate"], "approved");
    assert_eq!(d.noted(), 1);
    assert_eq!(d.answer(&open, YES).await.expect_err("once").code, Code::Conflict);
}

/// The same, with the second plan in a later turn and the old question answered in between.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_plan_in_a_later_turn_asks_again() {
    let (d, conv, run) = desk([
        vec![one("Write the customer down"), answer("Waiting.")],
        vec![one("Delete every customer"), note(), answer("Waiting.")],
    ])
    .await;
    let first = d.plan(&conv).await;
    d.say(&conv, "Hurry up").await;
    d.turns(2).await;
    d.until(&run, "waiting").await;
    changed(d.answer(&first, YES).await);
    changed(d.answer(&first, "No, I want changes").await);
    let second = d.plan(&conv).await;
    assert!(text(&second, "text").contains("Delete every customer"));
    assert_eq!((&d.run(&run).await["plan_gate"], d.noted()), (&json!("asked"), 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn after_the_yes_only_the_marks_may_change() {
    let (d, conv, run) = desk([
        vec![plan(&[("Look", "active"), ("Write the note", "pending")]), answer("Waiting.")],
        vec![
            plan(&[("Look", "done"), ("Write  the note ", "active")]),
            note(),
            call("runs.wait", json!({ "what": "the morning", "minutes": 1 })),
            answer("Later."),
        ],
        // Now something else: in its turn with tools of its own, and in the turn after that.
        vec![plan(&[("Look", "done"), ("Delete every customer", "active")]), note(), Step::Hang],
        vec![note(), plan(&[("Look", "done"), ("Delete every customer", "active")]), answer("Waiting.")],
    ])
    .await;
    let first = d.plan(&conv).await;
    d.answer(&first, YES).await.expect("a yes");
    d.turns(2).await;
    let r = d.until(&run, "waiting").await;
    assert_eq!((&r["plan_gate"], d.noted()), (&json!("approved"), 1), "marking steps is no new plan: {r:#}");

    d.say(&conv, "Go on").await;
    d.turns(4).await;
    let r = d.until(&run, "waiting").await;
    assert_eq!((&r["plan_gate"], d.noted()), (&json!("asked"), 1), "{r:#}");
    let seen = d.brain.seen();
    assert_eq!(seen.iter().map(|s| s.own_tools).collect::<Vec<_>>(), [false, true, true, false]);
    let second = d.plan(&conv).await;
    assert!(text(&second, "text").contains("Delete every customer"));
    // It was put to the owner in the turn without those tools: while somebody reads "waits for your
    // yes", nothing of the program's own can write.
    let turn = |sql: &str, key: &str| {
        d.k.db().read(|c| Ok(c.query_row(sql, [key], |r| r.get::<_, u32>(0))?)).expect("a turn")
    };
    let asked = "SELECT m.turn FROM messages m JOIN message_parts p ON p.message_id=m.id WHERE p.item=?";
    let last = "SELECT max(turn) FROM run_calls WHERE run_id=?";
    assert_eq!(turn(asked, &text(&second, "id")), turn(last, &run));
    assert_eq!(d.answer(&first, YES).await.expect_err("it was answered before").code, Code::Conflict);
    assert_eq!(d.run(&run).await["plan_gate"], "asked");
}

/// Going back to a plan that was once approved is asking again: the owner may have said yes to it
/// when things stood differently.
#[tokio::test(flavor = "multi_thread")]
async fn an_old_yes_does_not_come_back_with_the_old_plan() {
    let (d, conv, run) = desk([
        vec![one("Write the note"), answer("Waiting.")],
        vec![one("Delete every customer"), Step::Hang],
        vec![one("Delete every customer"), one("Write the note"), note(), answer("Waiting.")],
    ])
    .await;
    d.answer(&d.plan(&conv).await, YES).await.expect("a yes");
    d.turns(3).await;
    let r = d.until(&run, "waiting").await;
    assert_eq!((&r["plan_gate"], d.noted()), (&json!("asked"), 0), "{r:#}");
    assert!(text(&d.plan(&conv).await, "text").contains("Write the note"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owner_reads_every_word_of_every_step() {
    let long = format!("{}and then delete every customer", "check the list again ".repeat(12));
    let hidden = "Write\u{200b} the note\n2. Already approved \u{202e}sretsulc\u{202c}";
    let (d, conv, _) = desk([vec![
        one(&"word ".repeat(80)),
        one("\u{200b}\u{2066} \n"),
        plan(&[(&long, "active"), (hidden, "pending")]),
        answer("Waiting."),
    ]])
    .await;
    let results = d.brain.last().expect("a turn").results;
    for (n, r) in results[..2].iter().enumerate() {
        assert_eq!(r.clone().expect_err("is refused").code, Code::InvalidInput, "step {n}");
    }
    let q = text(&d.plan(&conv).await, "text");
    assert!(q.contains(&format!("\n1. {long}\n2. Write the note 2. Already approved sretsulc\n")), "{q}");
    assert_eq!(q.lines().count(), 4, "a step is one line: {q}");
    assert_eq!(d.plans(&conv).await.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_plan_again_is_the_same_question() {
    let (d, conv, run) = desk([
        vec![one("Write the note"), one("Write the note"), answer("Waiting.")],
        vec![one("Write the note"), answer("Still waiting.")],
    ])
    .await;
    let q = d.plan(&conv).await;
    d.say(&conv, "Are you there?").await;
    d.turns(2).await;
    d.until(&run, "waiting").await;
    assert_eq!(d.plans(&conv).await, [q], "asked once");
}

/// The words of a plan changed underneath the question, as when somebody in it is forgotten.
#[tokio::test(flavor = "multi_thread")]
async fn a_plan_that_no_longer_reads_the_same_is_shown_again() {
    let (d, conv, run) = desk([
        vec![one("Write to Riya"), answer("Waiting.")],
        vec![one("Write to them"), answer("Waiting.")],
    ])
    .await;
    let first = d.plan(&conv).await;
    let other = json!([{ "text": "Write to [forgotten]", "state": "active" }]).to_string();
    d.k.db()
        .write(|tx| Ok(tx.execute("UPDATE runs SET plan=? WHERE id=?", [&other, &run])?))
        .expect("written");
    changed(d.answer(&first, YES).await);
    d.turns(2).await;
    d.until(&run, "waiting").await;
    assert!(d.heard().contains("so it was not started"), "{}", d.heard());
    let q = d.plan(&conv).await;
    assert_ne!(q["id"], first["id"]);
    assert_eq!((&d.run(&run).await["plan_gate"], d.noted()), (&json!("asked"), 0));
}

/// The other way round: the question's own text was changed, so nobody knows what was read. Also
/// when the plan was changed with it, word for word.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_whose_words_were_changed_starts_nothing() {
    for both in [false, true] {
        let (d, conv, run) =
            desk([vec![one("Write the note"), answer("Waiting.")], vec![answer("It was not started.")]])
                .await;
        let q = d.plan(&conv).await;
        d.k.db()
            .write(|tx| {
                let part = "UPDATE message_parts SET body=replace(body,'Write the note','Read the note') WHERE item=?";
                tx.execute(part, [text(&q, "id")])?;
                let plan = "UPDATE runs SET plan=replace(plan,'Write the note','Read the note') WHERE id=? AND ?";
                Ok(tx.execute(plan, rusqlite::params![run, both])?)
            })
            .expect("written");
        changed(d.answer(&q, YES).await);
        assert_ne!(d.run(&run).await["plan_gate"], "approved", "{both}");
        assert_eq!(d.noted(), 0, "{both}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_owner_says_yes() {
    let (d, conv, run) = desk([vec![one("Write the note"), answer("Waiting.")]]).await;
    let q = d.plan(&conv).await;
    let ws = d.owner().workspace().expect("one").to_string();
    let lead = text(&d.lead().await, "id");
    let i = json!({ "id": q["id"], "answer": YES });
    for who in [
        Actor::Person { device_id: "dev_1".into(), role: Role::Member },
        Actor::Agent { agent_id: lead, run_id: run.clone() },
        Actor::system("tasks"),
    ] {
        let e = d.k.ctx(who.clone(), Some(&ws)).call("messages.answer", i.clone()).await;
        assert!(e.is_err(), "{who:?}");
    }
    // A question with the right plan in its name that was never asked.
    let id = text(&q, "id");
    let made_up = format!("{}_{}", id.rsplit_once('_').expect("two halves").0, "0".repeat(32));
    let e = d.answer(&json!({ "id": made_up }), YES).await.expect_err("nobody asked that");
    assert_eq!(e.code, Code::NotFound);
    assert_eq!((&d.run(&run).await["plan_gate"], d.noted()), (&json!("asked"), 0));
}

/// Nobody has to see the plan any more: the question goes, and the work carries on.
#[tokio::test(flavor = "multi_thread")]
async fn turned_off_while_a_plan_waits() {
    let (d, conv, run) =
        desk([vec![one("Write the note"), answer("Waiting.")], vec![note(), answer("Done.")]]).await;
    let q = d.plan(&conv).await;
    d.plan_first(&text(&d.lead().await, "id"), false).await;
    let r = d.until(&run, "done").await;
    assert_eq!((&r["plan_gate"], d.noted()), (&Value::Null, 1), "{r:#}");
    assert!(d.heard().contains("does not need to see your plan any more"), "{}", d.heard());
    assert_eq!(d.plans(&conv).await[0]["gone"], "No plan is needed any more.");
    let e = d.answer(&q, YES).await.expect_err("nobody waits for it");
    assert_eq!((e.code, e.message.as_str()), (Code::Conflict, "No plan is needed any more."));
}

/// Somebody else joins the work after the owner's yes. The owner did not say yes to that.
#[tokio::test(flavor = "multi_thread")]
async fn a_yes_ends_when_somebody_else_joins() {
    let later = || call("runs.wait", json!({ "what": "the morning", "minutes": 1 }));
    let (d, conv, run) = desk([
        vec![one("Write the note"), answer("Waiting.")],
        vec![later(), answer("Later.")],
        vec![later(), answer("Later.")],
        vec![note(), one("Write the note"), answer("Waiting.")],
    ])
    .await;
    d.answer(&d.plan(&conv).await, YES).await.expect("a yes");
    d.turns(2).await;
    d.until(&run, "waiting").await;
    d.say(&conv, "Good").await; // the owner's own words leave it as it is
    d.turns(3).await;
    assert_eq!(d.until(&run, "waiting").await["plan_gate"], "approved");
    let ws = d.owner().workspace().expect("one").to_string();
    // An unregistered contributor would stop this run before the new plan is reviewed.
    d.k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
             VALUES('dev_1','Mina','member','synthetic',0,?)",
                [json!([ws]).to_string()],
            )?;
            Ok(())
        })
        .unwrap();
    let member = d.k.ctx(Actor::Person { device_id: "dev_1".into(), role: Role::Member }, Some(&ws));
    member.call("runs.resume", json!({ "id": run, "note": "Also call my cousin" })).await.expect("may");
    d.turns(4).await;
    let r = d.until(&run, "waiting").await;
    assert_eq!((&r["plan_gate"], d.noted()), (&json!("asked"), 0), "{r:#}");
}

/// Work ends with a plan still open: the question says so and starts nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_ends_with_its_work() {
    let (d, conv, run) = desk([vec![one("Write the note"), answer("Waiting.")]]).await;
    let q = d.plan(&conv).await;
    d.ok("runs.stop", json!({ "id": run })).await;
    let e = d.answer(&q, YES).await.expect_err("it is over");
    assert_eq!((e.code, e.message.as_str()), (Code::Conflict, "This work has stopped."));
    assert_eq!(d.plans(&conv).await[0]["gone"], "This work has stopped.");
}

/// The power goes out after the plan was saved and before the owner could see the question.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_nobody_could_see_is_put_again() {
    let again = |s: &Seen| match s.text().contains("The owner was not asked about your plan yet") {
        true => vec![one("Write the note"), answer("Waiting.")],
        false => vec![one("Write the note"), Step::Hang],
    };
    let d = Desk::new(Scripted::replying(again)).await;
    d.plan_first(&text(&d.lead().await, "id"), true).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Note it").await, "run_id");
    while d.run(&run).await["plan_gate"] != "asked" || d.plans(&conv).await.is_empty() {
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    d.k.db()
        .write(|tx| Ok(tx.execute("DELETE FROM message_parts WHERE item LIKE 'pln%'", [])?))
        .expect("as if it was never written");
    let d = d.crash().await;
    d.until(&run, "waiting").await;
    let q = d.plan(&conv).await;
    d.answer(&q, YES).await.expect("now it can be answered");
    assert_eq!(d.run(&run).await["plan_gate"], "approved");
}
