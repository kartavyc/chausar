//! Subscribers hear everything: what happens right after the first start, and what was kept for them
//! when the engine stops in the middle of trying.

use chausar_kernel::testkit::{self, eventually, first_workspace, owner};
use chausar_kernel::{Clock, Error, Event, Kernel, Module, Result, Setup, Subscriber, hold};
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};

#[derive(Default)]
struct Ear {
    heard: AtomicUsize,
    tried: AtomicUsize,
    broken: AtomicBool,
}
struct Listens(Arc<Ear>);
#[async_trait::async_trait]
impl Subscriber for Listens {
    async fn on_event(&self, _: &Kernel, e: &Event) -> Result<()> {
        if e.kind != "created" {
            return Ok(());
        }
        self.0.tried.fetch_add(1, SeqCst);
        if self.0.broken.load(SeqCst) {
            return Err(Error::internal("not now"));
        }
        self.0.heard.fetch_add(1, SeqCst);
        Ok(())
    }
}
#[async_trait::async_trait]
impl Module for Listens {
    fn name(&self) -> &'static str {
        "listens"
    }
    fn register(&self, s: &mut Setup) {
        s.subscribe("listens", &["notes"], Listens(self.0.clone()));
    }
}
fn note(k: &Kernel, ws: &str) {
    k.db()
        .write(|tx| tx.emit(chausar_kernel::NewEvent::new(ws, "notes", "created", "n1", json!({}))))
        .unwrap();
}

/// On one thread the subscriber's own task has not had a turn yet when `start` returns.
#[tokio::test]
async fn the_first_thing_after_the_first_start_is_heard() {
    let ear = Arc::new(Ear::default());
    let k = testkit::open(
        testkit::temp_home(),
        Clock::manual(testkit::START),
        vec![Box::new(Listens(ear.clone()))],
    );
    let ws = first_workspace(&k);
    note(&k, &ws); // before the start: not for a subscriber that is new
    k.start().await.unwrap();
    note(&k, &ws);
    eventually("the note after the start", || ear.heard.load(SeqCst) > 0).await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(ear.heard.load(SeqCst), 1);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_was_kept_for_a_sleeping_workspace_survives_a_stop_while_it_fails() {
    let (home, clock, ear) = (testkit::temp_home(), Clock::manual(testkit::START), Arc::new(Ear::default()));
    let k = testkit::open(home.clone(), clock.clone(), vec![Box::new(Listens(ear.clone()))]);
    let ws = first_workspace(&k);
    k.start().await.unwrap();
    k.db().write(|tx| hold::put(tx, &ws, hold::Why::Arrived)).unwrap();
    note(&k, &ws);
    let kept = |k: &Kernel| -> i64 {
        k.db().read(|c| Ok(c.query_row("SELECT count(*) FROM held_events", [], |r| r.get(0))?)).unwrap()
    };
    eventually("kept", || kept(&k) > 0).await;
    ear.broken.store(true, SeqCst);
    k.db().write(|tx| hold::lift(tx, &ws)).unwrap();
    eventually("a first try", || ear.tried.load(SeqCst) > 0).await;
    k.shutdown().await;
    tokio::time::sleep(std::time::Duration::from_millis(900)).await;
    drop(k);

    ear.broken.store(false, SeqCst);
    let k = testkit::open(home, clock, vec![Box::new(Listens(ear.clone()))]);
    k.start().await.unwrap();
    eventually("heard after the restart", || ear.heard.load(SeqCst) == 1).await;
    let _ = owner(&k);
    k.shutdown().await;
}
