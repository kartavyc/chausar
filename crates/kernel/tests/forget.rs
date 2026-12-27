//! Work that was running when someone was forgotten must not bring them back.

use chausar_kernel::forget::{Forget, Kept, scrub_table};
use chausar_kernel::testkit::{self, eventually, first_workspace, owner};
use chausar_kernel::{JobCtx, JobHandler, Kernel, Migration, Module, NewJob, Outcome, Result, Setup, Tx};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use tokio::sync::Notify;

const NAME: &str = "Riya Quartermaine";

/// Reads a record, takes its time, then writes a copy with the name it read.
struct Copier {
    read: Arc<Notify>,
    go: Arc<Notify>,
}
#[async_trait::async_trait]
impl JobHandler for Copier {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let name: String =
            job.read(|c| Ok(c.query_row("SELECT text FROM late_people", [], |r| r.get(0))?))?;
        self.read.notify_one();
        self.go.notified().await;
        job.write(|tx| {
            tx.execute(
                "INSERT INTO late_copies(id, workspace_id, text) VALUES('c1',?,?)",
                [job.workspace()?, &format!("Copy of {name}")],
            )?;
            Ok(())
        })?;
        Outcome::done()
    }
}
struct Late {
    copier: std::sync::Mutex<Option<Copier>>,
    calls: Arc<AtomicUsize>,
}
impl Module for Late {
    fn name(&self) -> &'static str {
        "late"
    }
    fn migrations(&self) -> Vec<Migration> {
        vec![Migration {
            module: "late",
            version: 1,
            sql: "CREATE TABLE late_people(id TEXT PRIMARY KEY, workspace_id TEXT, text TEXT);
                  CREATE TABLE late_copies(id TEXT PRIMARY KEY, workspace_id TEXT, text TEXT);",
        }]
    }
    fn register(&self, s: &mut Setup) {
        s.job("late.copy", self.copier.lock().unwrap().take().unwrap());
    }
    fn forget(&self, tx: &Tx, f: &Forget) -> Result<Option<Vec<Kept>>> {
        self.calls.fetch_add(1, SeqCst);
        for t in ["late_people", "late_copies"] {
            scrub_table(tx, t, "id", &["text"], Some(&f.workspace_id), &f.values())?;
        }
        Ok(Some(vec![]))
    }
}
/// Keeps an invoice with their name on it, as the law wants.
struct Keeps(Arc<AtomicUsize>);
impl Module for Keeps {
    fn name(&self) -> &'static str {
        "keeps"
    }
    fn migrations(&self) -> Vec<Migration> {
        let sql =
            "CREATE TABLE IF NOT EXISTS keeps_invoices(id TEXT PRIMARY KEY, workspace_id TEXT, text TEXT);";
        vec![Migration { module: "keeps", version: 1, sql }]
    }
    fn register(&self, _: &mut Setup) {}
    fn forget(&self, _: &Tx, _: &Forget) -> Result<Option<Vec<Kept>>> {
        self.0.fetch_add(1, SeqCst);
        Ok(Some(vec![]))
    }
}

fn text(k: &Kernel, table: &str) -> String {
    let sql = format!("SELECT coalesce(group_concat(text),'') FROM {table}");
    k.db().read(|c| Ok(c.query_row(&sql, [], |r| r.get(0))?)).unwrap()
}
fn one(k: &Kernel, sql: &str) -> i64 {
    k.db().read(|c| Ok(c.query_row(sql, [], |r| r.get(0))?)).unwrap()
}

#[tokio::test]
async fn work_that_was_running_does_not_bring_them_back() {
    let (read, go) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let (late, keeps) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let k = testkit::kernel(vec![
        Box::new(Late {
            copier: std::sync::Mutex::new(Some(Copier { read: read.clone(), go: go.clone() })),
            calls: late.clone(),
        }),
        Box::new(Keeps(keeps.clone())),
    ])
    .await;
    let ws = first_workspace(&k);
    owner(&k)
        .write(|tx| {
            tx.execute("INSERT INTO late_people VALUES('p1',?,?)", [&ws, NAME])?;
            tx.execute("INSERT INTO keeps_invoices VALUES('i1',?,?)", [&ws, NAME])?;
            tx.enqueue(NewJob::new(&ws, "late.copy", serde_json::json!({})))
        })
        .unwrap();
    read.notified().await;

    let who = Forget {
        workspace_id: ws.clone(),
        record_id: "p1".into(),
        names: vec![NAME.into()],
        addresses: vec!["riya.q@example.test".into()],
        ..Default::default()
    };
    k.forget("owner", &who).unwrap();
    assert_eq!(text(&k, "late_people"), "[forgotten]");
    let look = "SELECT count(*) FROM jobs WHERE kind='kernel.forget_again'";
    assert_eq!(one(&k, look), 1);
    let plain = "SELECT count(*) FROM jobs WHERE payload LIKE '%iya%'";
    assert_eq!(one(&k, plain), 0, "the job does not say who");

    go.notify_one();
    eventually("the copy that came too late", || !text(&k, "late_copies").is_empty()).await;
    let open = "SELECT count(*) FROM jobs WHERE state IN ('queued','running','waiting')";
    eventually("the second look", || one(&k, open) == 0).await;
    assert_eq!(text(&k, "late_copies"), "Copy of [forgotten]");
    assert_eq!(one(&k, "SELECT count(*) FROM secrets"), 0, "nothing about them waits in the vault");
    assert_eq!(text(&k, "keeps_invoices"), NAME, "what is kept on purpose stays");
    assert_eq!((late.load(SeqCst), keeps.load(SeqCst)), (2, 1), "only where they came back");
    k.shutdown().await;
}

#[tokio::test]
async fn the_second_look_survives_a_restart_and_changes_nothing_without_need() {
    let module = |calls: &Arc<AtomicUsize>| -> Vec<Box<dyn Module>> { vec![Box::new(Keeps(calls.clone()))] };
    let calls = Arc::new(AtomicUsize::new(0));
    let home = testkit::temp_home();
    let clock = chausar_kernel::clock::Clock::manual(1_790_000_000_000);
    let k = testkit::open(home.clone(), clock.clone(), module(&calls));
    k.start().await.unwrap();
    let ws = first_workspace(&k);
    let who = Forget { workspace_id: ws, names: vec![NAME.into()], ..Default::default() };
    k.forget("owner", &who).unwrap();
    k.shutdown().await;
    let k = testkit::open(home, clock, module(&calls));
    k.start().await.unwrap();
    let open = "SELECT count(*) FROM jobs WHERE state IN ('queued','running','waiting')";
    eventually("the second look", || one(&k, open) == 0).await;
    assert_eq!(one(&k, "SELECT count(*) FROM secrets"), 0);
    assert_eq!(calls.load(SeqCst), 1);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn lifting_lets_them_write_again_and_brings_back_nothing() {
    let k = testkit::kernel(vec![]).await;
    let ws = first_workspace(&k);
    let keys = vec!["+919812398123".to_string(), "asha@kaveri.example".to_string()];
    let other = vec!["+919800000000".to_string()];
    k.db().write(|tx| chausar_kernel::forget::mark(tx, &ws, &keys).map(|_| ())).unwrap();
    k.db().write(|tx| chausar_kernel::forget::mark(tx, &ws, &other).map(|_| ())).unwrap();
    let asked =
        |k: &Kernel, a: &[String]| k.db().read(|c| chausar_kernel::forget::forgotten(c, &ws, a)).unwrap();
    assert_eq!(asked(&k, &keys), [true, true]);
    // Another workspace's lift and an empty key take nothing.
    assert_eq!(k.db().write(|tx| chausar_kernel::forget::lift(tx, "other_ws", &keys)).unwrap(), 0);
    assert_eq!(k.db().write(|tx| chausar_kernel::forget::lift(tx, &ws, &[" ".to_string()])).unwrap(), 0);
    assert_eq!(k.db().write(|tx| chausar_kernel::forget::lift(tx, &ws, &keys)).unwrap(), 2);
    assert_eq!(asked(&k, &keys), [false, false], "they may write to us again");
    assert_eq!(asked(&k, &other), [true], "somebody else stays forgotten");
    assert_eq!(
        k.db().write(|tx| chausar_kernel::forget::lift(tx, &ws, &keys)).unwrap(),
        0,
        "nothing the second time"
    );
    k.shutdown().await;
}
