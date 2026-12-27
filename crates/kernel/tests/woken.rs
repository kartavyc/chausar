//! A job that lies down to sleep in the same moment as its wake-up comes is woken all the same, and a clock
//! that jumps runs nothing twice.

use chausar_kernel::job::JobState;
use chausar_kernel::testkit::{self, eventually, first_workspace};
use chausar_kernel::*;
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

/// Looks, finds nothing, and before it is asleep the very thing it waits for happens.
struct Late(Arc<AtomicU32>);
#[async_trait::async_trait]
impl JobHandler for Late {
    async fn run(&self, j: JobCtx) -> Result<Outcome> {
        if self.0.fetch_add(1, SeqCst) > 0 {
            return Outcome::done();
        }
        j.k.db().write(|tx| tx.wake_jobs("door"))?;
        Ok(Outcome::Wait { key: "door".into(), until: None })
    }
}
/// The same with a wake-up for something else: this one goes on sleeping.
struct Other(Arc<AtomicU32>);
#[async_trait::async_trait]
impl JobHandler for Other {
    async fn run(&self, j: JobCtx) -> Result<Outcome> {
        self.0.fetch_add(1, SeqCst);
        j.k.db().write(|tx| tx.wake_jobs("window"))?;
        Ok(Outcome::Wait { key: "gate".into(), until: None })
    }
}
/// Counts how often it ran.
struct Once(Arc<AtomicU32>);
#[async_trait::async_trait]
impl JobHandler for Once {
    async fn run(&self, _: JobCtx) -> Result<Outcome> {
        self.0.fetch_add(1, SeqCst);
        tokio::task::yield_now().await;
        Outcome::done()
    }
}
struct Jobs(Arc<AtomicU32>, Arc<AtomicU32>, Arc<AtomicU32>);
#[async_trait::async_trait]
impl Module for Jobs {
    fn name(&self) -> &'static str {
        "jobs"
    }
    fn register(&self, s: &mut Setup) {
        s.job("test.late", Late(self.0.clone()));
        s.job("test.other", Other(self.1.clone()));
        s.job("test.once", Once(self.2.clone()));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wake_up_in_the_moment_of_lying_down_is_not_lost() {
    let (late, other) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
    let k = testkit::kernel(vec![Box::new(Jobs(late.clone(), other.clone(), Arc::default()))]).await;
    let ws = first_workspace(&k);
    let add = |kind: &str| k.db().write(|tx| tx.enqueue(NewJob::new(&ws, kind, json!({})))).unwrap();
    let state = |id: &str| k.db().read(|c| Ok(job::get(c, id)?.state)).unwrap();
    let (a, b) = (add("test.late"), add("test.other"));
    eventually("the late one to be woken and done", || state(&a) == JobState::Done).await;
    assert_eq!(late.load(SeqCst), 2);
    eventually("the other to lie down", || state(&b) == JobState::Waiting).await;
    assert_eq!(other.load(SeqCst), 1, "a wake-up for something else does not count");
    k.shutdown().await;
}

/// A computer that sleeps and wakes moves the clock by hours between two lines of ours.
#[tokio::test(flavor = "multi_thread")]
async fn a_clock_that_jumps_runs_nothing_twice() {
    const JOBS: u32 = 400;
    let ran = Arc::new(AtomicU32::new(0));
    let k = testkit::kernel(vec![Box::new(Jobs(Arc::default(), Arc::default(), ran.clone()))]).await;
    let ws = first_workspace(&k);
    let ids: Vec<String> = (0..JOBS)
        .map(|_| k.db().write(|tx| tx.enqueue(NewJob::new(&ws, "test.once", json!({})))).unwrap())
        .collect();
    let all_done = || {
        k.db()
            .read(|c| Ok(ids.iter().all(|i| job::get(c, i).is_ok_and(|j| j.state == JobState::Done))))
            .unwrap()
    };
    while !all_done() {
        k.clock().advance(HOUR);
        tokio::time::sleep(std::time::Duration::from_micros(200)).await;
    }
    assert_eq!(ran.load(SeqCst), JOBS, "some ran more than once");
    k.shutdown().await;
}
