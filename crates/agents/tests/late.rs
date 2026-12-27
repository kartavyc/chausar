//! What still comes from a turn that is no longer the run's: stopped, cut off, or given up on.
mod common;
use chausar_kernel::testkit::eventually;
use chausar_kernel::{Error, Result};
use chausar_providers::ProviderHub;
use chausar_providers::runtime::{Capabilities, Ended, ModelInfo, Runtime, TurnEvent, TurnRequest};
use chausar_providers::testkit::{Scripted, answer};
use common::*;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Semaphore;

#[derive(Clone, Copy)]
enum Then {
    /// Use a tool, and report whether it was let in.
    Act,
    /// End with an error.
    Fail,
    /// Nothing, ever.
    Nothing,
}
/// A program that does not listen when it is told to stop. Its first turn goes on until the test
/// lets it, does one thing more and ends. Any later turn answers at once.
struct Deaf {
    then: Then,
    started: Semaphore,
    go: Semaphore,
    turns: AtomicUsize,
    acted: Mutex<Vec<Result<serde_json::Value>>>,
}
impl Deaf {
    async fn desk(then: Then) -> (Desk, Arc<Deaf>) {
        let it = Arc::new(Deaf {
            then,
            started: Semaphore::new(0),
            go: Semaphore::new(0),
            turns: AtomicUsize::new(0),
            acted: Mutex::default(),
        });
        let hub = ProviderHub::empty();
        hub.add("deaf", "Deaf", it.clone());
        (Desk::on(hub, Scripted::echo()).await, it)
    }
}
#[async_trait::async_trait]
impl Runtime for Deaf {
    fn capabilities(&self) -> Capabilities {
        Scripted::echo().capabilities()
    }
    async fn models(&self) -> Result<Vec<ModelInfo>> {
        Scripted::echo().models().await
    }
    async fn turn(&self, req: TurnRequest, _: tokio::sync::mpsc::Sender<TurnEvent>) -> Result<Ended> {
        if self.turns.fetch_add(1, Ordering::SeqCst) > 0 {
            return Ok(Ended { text: "Carried on.".into(), ..Default::default() });
        }
        self.started.add_permits(1);
        self.go.acquire().await.expect("told to go").forget();
        match self.then {
            Then::Act => {
                let r = req.tools.call("fixture.note", json!({ "text": "late" })).await;
                self.acted.lock().expect("acted").push(r);
                Ok(Ended { text: "Noted.".into(), ..Default::default() })
            }
            Then::Fail => Err(Error::invalid("The model cannot do this.")),
            Then::Nothing => std::future::pending().await,
        }
    }
}
fn set(d: &Desk, sql: &str, run: &str) {
    d.k.db().write(|tx| Ok(tx.execute(sql, [run])?)).expect("writes");
}

/// The run is over in the records, and the word has not reached the program yet. What it does in
/// between is not done.
#[tokio::test(flavor = "multi_thread")]
async fn a_program_cannot_act_for_work_that_is_over() {
    for over in [
        "UPDATE runs SET state='stopped' WHERE id=?",
        "UPDATE runs SET turn_open=0 WHERE id=?",
        "UPDATE runs SET turn=turn+1 WHERE id=?",
    ] {
        let (d, deaf) = Deaf::desk(Then::Act).await;
        let run = text(&d.say(&d.chat().await, "Note it").await, "run_id");
        deaf.started.acquire().await.expect("starts").forget();
        set(&d, over, &run);
        deaf.go.add_permits(1);
        eventually("the late call", || !deaf.acted.lock().expect("acted").is_empty()).await;
        let e = deaf.acted.lock().expect("acted")[0].clone().expect_err(over);
        assert!(e.message.contains("This work was stopped"), "{over}: {e:?}");
        assert_eq!(d.world.noted.load(Ordering::SeqCst), 0, "{over}");
    }
}

/// Someone was forgotten while the program was at work, so the work started again. That the old turn
/// then fails says nothing about the new one.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_that_was_cut_off_cannot_fail_the_work() {
    let (d, deaf) = Deaf::desk(Then::Fail).await;
    let run = text(&d.say(&d.chat().await, "Write the letter").await, "run_id");
    deaf.started.acquire().await.expect("starts").forget();
    let who = chausar_kernel::Forget {
        workspace_id: d.owner().workspace().expect("one").into(),
        record_id: "per_1".into(),
        names: vec!["Riya Quartermaine".into()],
        ..Default::default()
    };
    d.k.forget("owner", &who).expect("forgets");
    deaf.go.add_permits(1);
    let r = loop {
        let r = d.run(&run).await;
        if r["state"] == "done" || r["state"] == "failed" {
            break r;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    };
    assert_eq!((&r["state"], &r["result"]), (&json!("done"), &json!("Carried on.")), "{r:#}");
}

/// The turn is cut off in the moment between its last words being saved and the run being ended with
/// them. Those words may be what had to go, so they do not become the result.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_cut_off_as_it_ends_does_not_end_the_work() {
    let brain = Scripted::new([answer("Old words.")]);
    brain.then([answer("Carried on.")]);
    let d = Desk::new(brain).await;
    let cut = "CREATE TRIGGER cut AFTER UPDATE OF state ON messages WHEN OLD.state='writing' AND NEW.state='complete' AND NEW.turn=1
         BEGIN UPDATE runs SET turn=turn+1, turn_open=0 WHERE id=NEW.run_id; END";
    d.k.db().write(|tx| Ok(tx.execute(cut, [])?)).expect("a trigger");
    let run = text(&d.say(&d.chat().await, "Write the letter").await, "run_id");
    let r = d.until(&run, "done").await;
    assert_eq!((&r["result"], d.brain.seen().len()), (&json!("Carried on."), 2));
}

/// Time stands still here except while everyone waits, so half an hour takes no time.
async fn waited(d: &Desk, run: &str) -> Duration {
    let start = tokio::time::Instant::now();
    while d.run(run).await["state"] == "working" && start.elapsed() < Duration::from_secs(2 * 60 * 60) {
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    start.elapsed()
}

#[tokio::test(start_paused = true)]
async fn a_program_that_never_ends_is_left_behind() {
    let (d, deaf) = Deaf::desk(Then::Nothing).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Write the letter").await, "run_id");
    deaf.started.acquire().await.expect("starts").forget();
    d.ok("runs.stop", json!({ "id": run })).await;
    // It is given time to end in good order, and no more. Then the agent can be asked again.
    let next = text(&d.say(&conv, "And now?").await, "run_id");
    tokio::time::sleep(Duration::from_secs(60)).await;
    let r = d.run(&run).await;
    assert_eq!((&r["state"], &r["used"]["turns"]), (&json!("stopped"), &json!(1)), "its turn is over: {r:#}");
    assert_eq!(d.run(&next).await["result"], "Carried on.");
}

#[tokio::test(start_paused = true)]
async fn a_program_that_goes_silent_is_given_up() {
    let (d, deaf) = Deaf::desk(Then::Nothing).await;
    let run = text(&d.say(&d.chat().await, "Write the letter").await, "run_id");
    deaf.started.acquire().await.expect("starts").forget();
    let took = waited(&d, &run).await;
    assert!(took > Duration::from_secs(44 * 60) && took < Duration::from_secs(47 * 60), "{took:?}");
    assert!(d.run(&run).await["waiting"].to_string().contains("stopped answering"));
}

/// The run ended in the records and nobody told the turn. It finds out by itself.
#[tokio::test(start_paused = true)]
async fn a_turn_notices_that_its_work_is_over() {
    let (d, deaf) = Deaf::desk(Then::Nothing).await;
    let run = text(&d.say(&d.chat().await, "Write the letter").await, "run_id");
    deaf.started.acquire().await.expect("starts").forget();
    set(&d, "UPDATE runs SET state='stopped', turn_open=0 WHERE id=?", &run);
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert_eq!(d.run(&run).await["used"]["turns"], 1, "its turn is over");
}
