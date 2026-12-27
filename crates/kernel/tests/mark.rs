//! Data put back from an older copy (a backup brought back, a copy put back by hand) starts asleep,
//! and what was decided after the copy was made stays decided (`mark`).

use chausar_kernel::hold::{self, Why};
use chausar_kernel::job::{JobCtx, JobHandler, Outcome};
use chausar_kernel::mark::{self, Why as Noticed};
use chausar_kernel::testkit::{self, first_workspace};
use chausar_kernel::*;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicU32, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::oneshot;

#[derive(Default)]
struct Counts {
    ran: AtomicU32,
    sent: AtomicU32,
    /// How far the mark said the data had come, and how far it had come, when the last call left.
    marked: AtomicI64,
    at: AtomicI64,
}
struct Demo(Arc<Counts>);
struct Work(Arc<Counts>);
#[async_trait::async_trait]
impl JobHandler for Work {
    async fn run(&self, _: JobCtx) -> Result<Outcome> {
        self.0.ran.fetch_add(1, SeqCst);
        Outcome::done()
    }
}
#[async_trait::async_trait]
impl Module for Demo {
    fn name(&self) -> &'static str {
        "demo"
    }
    fn register(&self, s: &mut Setup) {
        s.job("demo.work", Work(self.0.clone()));
        let n = self.0.clone();
        s.ops.add(Op::new(Effect::Send, "demo.send", "Send a note"), move |c: Ctx, i: serde_json::Value| {
            let n = n.clone();
            async move {
                let key = i["key"].as_str().unwrap_or("k").to_string();
                let k = c.k.clone();
                c.external("demo.send", &key, "a note", json!({}), || async move {
                    n.marked.store(mark::written(&k).unwrap_or(-1), SeqCst);
                    n.at.store(k.db().last_seq().unwrap(), SeqCst);
                    n.sent.fetch_add(1, SeqCst);
                    Dispatch::Confirmed(json!({}))
                })
                .await?;
                Ok(DONE)
            }
        });
    }
}

fn open(home: &Path, n: &Arc<Counts>) -> Kernel {
    testkit::open(Home::new(home), Clock::System, vec![Box::new(Demo(n.clone()))])
}
fn copy_of(k: &Kernel) -> PathBuf {
    let p = k.home().root().parent().unwrap().join(format!("copy-{}.sqlite", new_id("c")));
    k.db().backup_to(&p).unwrap();
    p
}
/// Stopped the way the engine stops: the data file is let go before anybody can replace it.
async fn stop(k: &Kernel) {
    k.shutdown().await;
    assert!(k.db().close(std::time::Duration::from_secs(60)), "something was still reading after the stop");
}
/// What a person does by hand in Finder: the engine is stopped and the data file replaced.
fn put_back(home: &Path, copy: &Path) {
    for e in ["chausar.sqlite-wal", "chausar.sqlite-shm"] {
        let _ = std::fs::remove_file(home.join(e));
    }
    std::fs::copy(copy, home.join("chausar.sqlite")).unwrap();
}
fn system(k: &Kernel, ws: &str) -> Ctx {
    k.ctx(Actor::System { name: "chausar".into() }, Some(ws))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_put_back_by_hand_starts_asleep_and_sends_nothing_again() {
    let n = Arc::new(Counts::default());
    let home = testkit::temp_home().root().to_path_buf();
    let k = open(&home, &n);
    k.start().await.unwrap();
    let ws = first_workspace(&k);
    // A message on its way and a piece of work queued, as they were when the copy was made.
    k.db().write(|tx| tx.enqueue(NewJob::new(&ws, "demo.work", json!({})).at(k.now() + 3_600_000))).unwrap();
    let copy = copy_of(&k);
    system(&k, &ws).call("demo.send", json!({ "key": "m1" })).await.unwrap();
    assert_eq!(n.sent.load(SeqCst), 1);
    stop(&k).await;
    drop(k);

    put_back(&home, &copy);
    let k = open(&home, &n);
    k.start().await.unwrap();
    let held = k.db().read(|c| hold::get(c, &ws)).unwrap();
    assert_eq!(held.map(|h| h.why), Some(Why::PutBack), "the older copy starts asleep");
    let said = k.db().read(mark::put_back_said).unwrap().expect("the owner is told");
    assert_eq!(said.why, Noticed::Behind);
    assert!(said.data_from.is_some() && said.had_come_to.is_some(), "{said:?}");
    assert!(k.db().read(mark::last_put_back).unwrap().is_some(), "kept for modules after waking");
    // Its receipt is not in the copy, so the same message would leave again; asleep, it does not.
    let e = system(&k, &ws).call("demo.send", json!({ "key": "m1" })).await.unwrap_err();
    assert_eq!(e.code, Code::NotAllowedNow);
    assert_eq!(n.sent.load(SeqCst), 1, "nothing left a second time");
    // Only the owner, having seen what would start, switches it on.
    let list = k.db().read(|c| k.waking(c, &ws)).unwrap();
    k.wake("owner", &ws, &list.content, &hold::Keep::default()).unwrap();
    assert!(!k.is_held(&ws));
    // Started again on the same data, it is not taken for a put-back copy.
    stop(&k).await;
    drop(k);
    let k = open(&home, &n);
    assert!(!k.is_held(&ws), "an ordinary restart stays awake");
    stop(&k).await;
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_file(copy);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_mark_has_moved_before_anything_leaves() {
    let n = Arc::new(Counts::default());
    let home = testkit::temp_home().root().to_path_buf();
    let k = open(&home, &n);
    k.start().await.unwrap();
    let ws = first_workspace(&k);
    for i in 0..3 {
        // No pause: a copy made a moment before the call is still behind the mark.
        system(&k, &ws).call("demo.send", json!({ "key": format!("m{i}") })).await.unwrap();
        let (marked, at) = (n.marked.load(SeqCst), n.at.load(SeqCst));
        assert!(marked >= at, "call {i} left with the mark at {marked} and the data at {at}");
    }
    stop(&k).await;
    let _ = std::fs::remove_dir_all(&home);
}

#[derive(Default)]
struct PausingSealer {
    next: Mutex<Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>>,
}
impl Sealer for PausingSealer {
    fn seal(&self, plain: &[u8]) -> Result<Vec<u8>> {
        let next = self.next.lock().unwrap().take();
        if let Some((entered, resume)) = next {
            let _ = entered.send(());
            let _ = resume.blocking_recv();
        }
        testkit::PlainSealer.seal(plain)
    }

    fn open(&self, sealed: &[u8]) -> Result<Vec<u8>> {
        testkit::PlainSealer.open(sealed)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_while_the_mark_is_written_leaves_a_resolvable_receipt() {
    let home = tempfile::tempdir().unwrap();
    let sealer = Arc::new(PausingSealer::default());
    let n = Arc::new(Counts::default());
    let k = Kernel::open(
        Options {
            home: Home::new(home.path()),
            clock: Clock::manual(testkit::START),
            sealer: sealer.clone(),
            slots: 1,
        },
        vec![Box::new(Demo(n.clone()))],
    )
    .unwrap();
    let owner = testkit::owner(&k);
    let ws = first_workspace(&k);
    // Pause sealing the next recovery mark, after open has written the initial mark.
    let (entered, paused) = oneshot::channel();
    let (resume, release) = oneshot::channel();
    *sealer.next.lock().unwrap() = Some((entered, release));
    let stop = owner.cancel.child_token();
    let input = json!({"key": "cancelled-reply"});
    let call = tokio::spawn({
        let owner = owner.clone().with_cancel(stop.clone());
        let input = input.clone();
        async move { owner.call("demo.send", input).await }
    });
    tokio::time::timeout(Duration::from_secs(30), paused).await.unwrap().unwrap();
    let seq = k.db().last_seq().unwrap();
    let receipts = k.db().read(|db| external::list(db, &ws, None, 10)).unwrap();
    assert_eq!(receipts.len(), 1);
    let receipt = &receipts[0];
    assert_eq!(receipt.state, external::ReceiptState::Sending);
    assert_eq!(n.sent.load(SeqCst), 0);

    stop.cancel();
    assert_eq!(call.await.unwrap().unwrap_err().code, Code::Cancelled);
    let read = json!({"id": receipt.id});
    assert_eq!(owner.call("receipts.get", read.clone()).await.unwrap()["state"], "uncertain");
    let retry = owner.call("demo.send", input).await.unwrap_err();
    assert_eq!(retry.code, Code::Uncertain);
    assert_eq!(retry.data.unwrap()["receipt_id"], receipt.id);
    let settled = owner
        .call("receipts.settle", json!({"id": receipt.id, "happened": false, "attempt": 1}))
        .await
        .unwrap();
    assert_eq!(settled["state"], "not_done");
    assert_eq!(settled["attempts"], 1);
    resume.send(()).unwrap();
    testkit::eventually("recovery mark", || mark::written(&k).is_some_and(|written| written >= seq)).await;
    assert_eq!(owner.call("receipts.get", read).await.unwrap()["state"], "not_done");
    assert_eq!(n.sent.load(SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_was_decided_after_the_copy_stays_decided() {
    let n = Arc::new(Counts::default());
    let home = testkit::temp_home().root().to_path_buf();
    let k = open(&home, &n);
    k.start().await.unwrap();
    let ws = first_workspace(&k);
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO policies(id,workspace_id,title,rule,scope,limits,enabled,origin,created_at,updated_at) VALUES('pol_a',?,'Send freely','allow','{}','{\"per_day\":50}',1,'owner',1,1)",
                [&ws],
            )?;
            Ok(())
        })
        .unwrap();
    let copy = copy_of(&k);
    // After the copy: the rule narrowed, a rule that forbids added, a person forgotten, a key saved.
    k.db()
        .write(|tx| {
            tx.execute("UPDATE policies SET limits='{\"per_day\":2}' WHERE id='pol_a'", [])?;
            tx.execute(
                "INSERT INTO policies(id,workspace_id,title,rule,scope,limits,enabled,origin,created_at,updated_at) VALUES('pol_b',?,'Never pay','deny','{}','{}',1,'owner',2,2)",
                [&ws],
            )?;
            tx.execute(
                "INSERT INTO forgotten_addresses(workspace_id,hash,at) VALUES(?,'hash-of-asha',3)",
                [&ws],
            )?;
            k.vault().put(tx, "connection:con_a:token", &Secret::new("invented-token"))?;
            tx.emit(NewEvent::new(&ws, "demo", "decided", "x", json!({})))?;
            Ok(())
        })
        .unwrap();
    stop(&k).await;
    drop(k);
    put_back(&home, &copy);
    let k = open(&home, &n);
    let (limits, deny, forgotten): (String, i64, i64) = k
        .db()
        .read(|c| {
            Ok((
                c.query_row("SELECT limits FROM policies WHERE id='pol_a'", [], |r| r.get(0))?,
                c.query_row("SELECT count(*) FROM policies WHERE id='pol_b' AND rule='deny'", [], |r| {
                    r.get(0)
                })?,
                c.query_row("SELECT count(*) FROM forgotten_addresses WHERE hash='hash-of-asha'", [], |r| {
                    r.get(0)
                })?,
            ))
        })
        .unwrap();
    assert_eq!((limits.as_str(), deny, forgotten), ("{\"per_day\":2}", 1, 1));
    let token = k.vault().get("connection:con_a:token").unwrap();
    assert!(token.is_some(), "the saved key is still there");
    let said = k.db().read(mark::put_back_said).unwrap().unwrap();
    assert!(said.carried.get("policies").is_some_and(|n| *n == 2), "{said:?}");
    stop(&k).await;
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_file(copy);
}

#[tokio::test(flavor = "multi_thread")]
async fn other_data_or_no_mark_at_all_starts_asleep_too() {
    let n = Arc::new(Counts::default());
    // Another engine's data put in this home.
    let other = testkit::temp_home().root().to_path_buf();
    let k = open(&other, &n);
    let copy = copy_of(&k);
    stop(&k).await;
    drop(k);
    let home = testkit::temp_home().root().to_path_buf();
    let k = open(&home, &n);
    stop(&k).await;
    drop(k);
    put_back(&home, &copy);
    let k = open(&home, &n);
    let ws = first_workspace(&k);
    assert_eq!(k.db().read(|c| hold::get(c, &ws)).unwrap().map(|h| h.why), Some(Why::PutBack));
    assert_eq!(k.db().read(mark::put_back_said).unwrap().unwrap().why, Noticed::Other);
    stop(&k).await;
    drop(k);
    // A home whose mark is gone: a new computer, a copy without it, or a home from before marks.
    let lone = testkit::temp_home().root().to_path_buf();
    let k = open(&lone, &n);
    let ws = first_workspace(&k);
    stop(&k).await;
    drop(k);
    std::fs::remove_file(lone.join("mark.sealed")).unwrap();
    let k = open(&lone, &n);
    assert!(k.is_held(&ws), "no mark is asleep");
    assert_eq!(k.db().read(mark::put_back_said).unwrap().unwrap().why, Noticed::NoMark);
    stop(&k).await;
    for h in [other, home, lone] {
        let _ = std::fs::remove_dir_all(h);
    }
    let _ = std::fs::remove_file(copy);
}

/// Stop, put `copy` back by hand, open and start again.
async fn again(k: Kernel, home: &Path, copy: &Path, n: &Arc<Counts>) -> Kernel {
    stop(&k).await;
    drop(k);
    put_back(home, copy);
    let k = open(home, n);
    k.start().await.unwrap();
    k
}
fn wake_all(k: &Kernel) {
    let all: Vec<String> = k
        .db()
        .read(|c| {
            let mut q = c.prepare("SELECT workspace_id FROM holds")?;
            Ok(q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
        })
        .unwrap();
    for ws in all {
        let list = k.db().read(|c| k.waking(c, &ws)).unwrap();
        k.wake("owner", &ws, &list.content, &hold::Keep::default()).unwrap();
    }
}
/// A little work: things happen, the event numbers grow.
fn work(k: &Kernel, ws: &str, times: usize) {
    for i in 0..times {
        k.db().write(|tx| tx.emit(NewEvent::new(ws, "demo", "worked", &format!("w{i}"), json!({})))).unwrap();
    }
}
fn held(k: &Kernel, ws: &str) -> Option<Why> {
    k.db().read(|c| hold::get(c, ws)).unwrap().map(|h| h.why)
}

/// From the sixth safety review (finding 53), turned round: an old copy put back and woken, a
/// little work, then a NEWER copy, made after the yes and before the message left. Its number is
/// ahead of the mark, which went back with the first copy; its line is not the mark's. It must be
/// noticed, in either order, the same copy twice, and the message must not leave a second time.
#[tokio::test(flavor = "multi_thread")]
async fn copies_from_an_earlier_line_are_noticed_in_any_order_and_send_nothing_twice() {
    for newer_first in [false, true] {
        let n = Arc::new(Counts::default());
        let home = testkit::temp_home().root().to_path_buf();
        let k = open(&home, &n);
        k.start().await.unwrap();
        let ws = first_workspace(&k);
        let old = copy_of(&k);
        work(&k, &ws, 30);
        let newer = copy_of(&k);
        system(&k, &ws).call("demo.send", json!({ "key": "m1" })).await.unwrap();
        assert_eq!(n.sent.load(SeqCst), 1);
        let (first, second) = if newer_first { (&newer, &old) } else { (&old, &newer) };

        let k = again(k, &home, first, &n).await;
        assert_eq!(held(&k, &ws), Some(Why::PutBack), "first copy (newer first: {newer_first})");
        wake_all(&k);
        work(&k, &ws, 2);
        let k = again(k, &home, second, &n).await;
        assert_eq!(
            held(&k, &ws),
            Some(Why::PutBack),
            "second copy, from the line before (newer first: {newer_first})"
        );
        // Woken with its earlier yeses, the same message still does not leave again: what left is
        // carried from the mark.
        wake_all(&k);
        system(&k, &ws).call("demo.send", json!({ "key": "m1" })).await.unwrap();
        assert_eq!(n.sent.load(SeqCst), 1, "it left once (newer first: {newer_first})");
        // The same copy a second time.
        let k = again(k, &home, second, &n).await;
        assert_eq!(held(&k, &ws), Some(Why::PutBack), "the same copy twice (newer first: {newer_first})");
        stop(&k).await;
        let _ = std::fs::remove_dir_all(&home);
        for c in [old, newer] {
            let _ = std::fs::remove_file(c);
        }
    }
}

/// A copy made after a put back, on the new line, and a home from before lines existed.
#[tokio::test(flavor = "multi_thread")]
async fn a_copy_from_after_a_put_back_and_one_from_before_lines_are_noticed() {
    let n = Arc::new(Counts::default());
    let home = testkit::temp_home().root().to_path_buf();
    let k = open(&home, &n);
    k.start().await.unwrap();
    let ws = first_workspace(&k);
    let first = copy_of(&k);
    work(&k, &ws, 3);
    let k = again(k, &home, &first, &n).await;
    wake_all(&k);
    let later = copy_of(&k);
    work(&k, &ws, 3);
    let k = again(k, &home, &later, &n).await;
    assert_eq!(held(&k, &ws), Some(Why::PutBack), "a copy from after the first put back");
    wake_all(&k);
    // Before lines: the copy has no name of its line at all.
    let before = copy_of(&k);
    rusqlite::Connection::open(&before)
        .unwrap()
        .execute("DELETE FROM settings WHERE key LIKE 'engine.lineage%'", [])
        .unwrap();
    let k = again(k, &home, &before, &n).await;
    assert_eq!(held(&k, &ws), Some(Why::PutBack), "a home from before lines");
    // An ordinary restart on the same line is not a copy.
    wake_all(&k);
    stop(&k).await;
    drop(k);
    let k = open(&home, &n);
    assert_eq!(held(&k, &ws), None);
    stop(&k).await;
    let _ = std::fs::remove_dir_all(&home);
    for c in [first, later, before] {
        let _ = std::fs::remove_file(c);
    }
}

/// The same key sent on two lines: the copy holds its own receipt for it, one that says it did not
/// go, while on the mark's line it went. That does not fit; the copy's receipt then counts as may
/// have left, the message is refused until the owner settles it, and the page names it. A part of
/// what left cut short by a stop half way is ignored, and the rest still counts.
#[tokio::test(flavor = "multi_thread")]
async fn the_same_key_on_two_lines_is_held_as_may_have_left() {
    let n = Arc::new(Counts::default());
    let home = testkit::temp_home().root().to_path_buf();
    let k = open(&home, &n);
    k.start().await.unwrap();
    let ws = first_workspace(&k);
    let copy = copy_of(&k);
    system(&k, &ws).call("demo.send", json!({ "key": "m1" })).await.unwrap();
    system(&k, &ws).call("demo.send", json!({ "key": "m2" })).await.unwrap();
    assert_eq!(n.sent.load(SeqCst), 2);
    // On the copy's own line the same message was tried as another receipt, and did not go.
    rusqlite::Connection::open(&copy)
        .unwrap()
        .execute(
            "INSERT INTO receipts(id,workspace_id,tool,key,summary,request,state,attempts,created_at,updated_at) VALUES('rct_other',?,'demo.send','m1','a note','{}','failed',1,1,1)",
            [&ws],
        )
        .unwrap();
    stop(&k).await;
    drop(k);
    // A stop half way through adding to what left: a part cut short at the end.
    use std::io::Write;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(home.join("mark.receipts"))
        .unwrap()
        .write_all(&[200, 1, 0, 0, 7])
        .unwrap();
    put_back(&home, &copy);
    let k = open(&home, &n);
    k.start().await.unwrap();
    assert_eq!(held(&k, &ws), Some(Why::PutBack));
    let said = k.db().read(mark::put_back_said).unwrap().unwrap();
    assert!(
        said.not_put_back.iter().any(|x| x.table == "receipts" && x.rows == 1),
        "{:?}",
        said.not_put_back
    );
    let state: String = k
        .db()
        .read(|c| Ok(c.query_row("SELECT state FROM receipts WHERE id='rct_other'", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(state, "uncertain");
    wake_all(&k);
    let e = system(&k, &ws).call("demo.send", json!({ "key": "m1" })).await.unwrap_err();
    assert_eq!(e.code, Code::Uncertain, "{e:?}");
    // The other one, which fits, is known to have gone.
    system(&k, &ws).call("demo.send", json!({ "key": "m2" })).await.unwrap();
    assert_eq!(n.sent.load(SeqCst), 2);
    stop(&k).await;
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_file(copy);
}

/// What a call pays for the mark as the home grows. Run by hand:
/// `cargo test -p chausar-kernel --release --test mark -- --ignored --nocapture what_a_call_pays`
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn what_a_call_pays_for_the_mark_as_receipts_grow() {
    for size in [0usize, 1_000, 10_000, 100_000] {
        let n = Arc::new(Counts::default());
        let home = testkit::temp_home().root().to_path_buf();
        let k = open(&home, &n);
        let ws = first_workspace(&k);
        k.db()
            .write(|tx| {
                let mut q = tx.prepare("INSERT INTO receipts(id,workspace_id,tool,key,summary,request,state,attempts,created_at,updated_at) VALUES(?,?,'demo.send',?,'a note to someone','{\"to\":\"someone@example.com\"}','confirmed',1,1,1)")?;
                for i in 0..size {
                    q.execute(rusqlite::params![format!("rct_{i}"), ws, format!("old:{i}")])?;
                }
                Ok(())
            })
            .unwrap();
        stop(&k).await;
        drop(k);
        let t = std::time::Instant::now();
        let k = open(&home, &n);
        let opened = t.elapsed();
        k.start().await.unwrap();
        let calls = 50;
        let mut sending = std::time::Duration::ZERO;
        for i in 0..calls {
            let t = std::time::Instant::now();
            system(&k, &ws).call("demo.send", json!({ "key": format!("new:{i}") })).await.unwrap();
            sending += t.elapsed();
        }
        // What the mark adds to one call: one receipt changed since the last write, then the write.
        let mut write = std::time::Duration::ZERO;
        let mut lookup = std::time::Duration::ZERO;
        for i in 0..calls {
            k.db()
                .write(|tx| {
                    tx.execute("INSERT INTO receipts(id,workspace_id,tool,key,summary,request,state,attempts,created_at,updated_at) VALUES(?,?,'demo.send',?,'a note','{}','confirmed',1,1,1)", rusqlite::params![format!("rct_more_{i}"), ws, format!("more:{i}")])?;
                    tx.emit(NewEvent::new(&ws, "receipts", "created", &format!("rct_more_{i}"), json!({})))
                })
                .unwrap();
            let t = std::time::Instant::now();
            mark::write(&k).unwrap();
            write += t.elapsed();
            // And what finding a key costs a call, the mark aside.
            let t = std::time::Instant::now();
            k.db()
                .read(|c| {
                    Ok(c.query_row(
                        "SELECT count(*) FROM receipts WHERE workspace_id IS ? AND key=?",
                        rusqlite::params![ws, format!("more:{i}")],
                        |r| r.get::<_, i64>(0),
                    )?)
                })
                .unwrap();
            lookup += t.elapsed();
        }
        let write = write / calls;
        let lookup = lookup / calls;
        println!(
            "receipts {size:>7}: open {:>7.1} ms, a call that sends {:>6.2} ms, mark::write after one change {:>6.2} ms, finding a key {:>5.2} ms, mark file {} B, receipts file {} B",
            opened.as_secs_f64() * 1e3,
            sending.as_secs_f64() * 1e3 / calls as f64,
            write.as_secs_f64() * 1e3,
            lookup.as_secs_f64() * 1e3,
            std::fs::metadata(home.join("mark.sealed")).map(|m| m.len()).unwrap_or(0),
            std::fs::metadata(home.join("mark.receipts")).map(|m| m.len()).unwrap_or(0),
        );
        stop(&k).await;
        let _ = std::fs::remove_dir_all(&home);
    }
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        if e.path().is_dir() {
            copy_dir(&e.path(), &to.join(e.file_name()));
        } else {
            std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
        }
    }
}

/// Finding 60: the whole home folder, mark and all, copied to another place. There it starts
/// asleep and says why; waking makes the place its own. The old place goes on as before, and a
/// folder renamed where it is is not a copy.
#[tokio::test(flavor = "multi_thread")]
async fn a_whole_home_copied_to_another_place_starts_asleep() {
    let n = Arc::new(Counts::default());
    let home = testkit::temp_home().root().to_path_buf();
    let k = open(&home, &n);
    k.start().await.unwrap();
    let ws = first_workspace(&k);
    system(&k, &ws).call("demo.send", json!({ "key": "m1" })).await.unwrap();
    stop(&k).await;
    drop(k);
    let there = home.parent().unwrap().join(new_id("there")).join("Chausar");
    copy_dir(&home, &there);

    let k = open(&there, &n);
    k.start().await.unwrap();
    assert_eq!(held(&k, &ws), Some(Why::PutBack), "the copy in another place");
    let said = k.db().read(mark::put_back_said).unwrap().unwrap();
    assert_eq!(said.why, Noticed::Elsewhere);
    assert!(said.elsewhere);
    let e = system(&k, &ws).call("demo.send", json!({ "key": "m2" })).await.unwrap_err();
    assert_eq!(e.code, Code::NotAllowedNow, "{e:?}");
    assert_eq!(n.sent.load(SeqCst), 1);
    // Woken, the new place is its own: an ordinary restart there stays awake.
    wake_all(&k);
    stop(&k).await;
    drop(k);
    let k = open(&there, &n);
    assert_eq!(held(&k, &ws), None, "the new place after waking");
    stop(&k).await;
    drop(k);

    // The old place, where it was, and then renamed where it is: neither is a copy.
    let k = open(&home, &n);
    assert_eq!(held(&k, &ws), None, "the old place");
    stop(&k).await;
    drop(k);
    let renamed = home.with_file_name(new_id("renamed"));
    std::fs::rename(&home, &renamed).unwrap();
    let k = open(&renamed, &n);
    assert_eq!(held(&k, &ws), None, "a renamed folder");
    stop(&k).await;
    drop(k);
    let _ = std::fs::remove_dir_all(&renamed);
    let _ = std::fs::remove_dir_all(there.parent().unwrap());
}

/// The uses of a standing rule, kept beside the mark in parts like the receipts: a limit still
/// counts them after a copy from before them is put back, and the mark does not grow with them.
#[tokio::test(flavor = "multi_thread")]
async fn a_rule_used_after_the_copy_still_counts_and_the_mark_does_not_grow() {
    use chausar_kernel::policy::{self, Autonomy, Limits, PolicyInput, Question, Rule, Scope};
    let n = Arc::new(Counts::default());
    let home = testkit::temp_home().root().to_path_buf();
    let k = open(&home, &n);
    k.start().await.unwrap();
    let ws = first_workspace(&k);
    let rule = PolicyInput {
        title: "Three a day".into(),
        rule: Rule::Allow,
        scope: Scope { effects: vec![Effect::Send], ..Default::default() },
        limits: Limits { count_per_day: Some(3), ..Default::default() },
        enabled: true,
    };
    k.db().write(|tx| policy::save(tx, &ws, None, rule, "owner")).unwrap();
    let send = |k: &Kernel| {
        let facts = Facts { recipient: Some("ravi@example.com".into()), ..Default::default() };
        let q = Question {
            workspace_id: &ws,
            agent_id: Some("agt_1"),
            workflow_id: None,
            authors: &[],
            tool: "inbox.send",
            usual: Effect::Send,
            effect: Effect::Send,
            facts: &facts,
            autonomy: Autonomy::Prepare,
            timezone: "Asia/Kolkata",
        };
        k.db().write(|tx| policy::decide(tx, &q)).unwrap().rule
    };
    mark::write(&k).unwrap();
    let copy = copy_of(&k);
    for _ in 0..3 {
        assert_eq!(send(&k), Rule::Allow);
    }
    assert_ne!(send(&k), Rule::Allow, "the fourth today is over the limit");
    // What the rule let through went out, and that is an event.
    work(&k, &ws, 1);
    // Many uses of other rules, long ago and today: the mark stays the same size.
    let before = std::fs::metadata(home.join("mark.sealed")).unwrap().len();
    k.db()
        .write(|tx| {
            for i in 0..5_000 {
                tx.execute("INSERT INTO policy_uses(policy_id,at) VALUES('pol_other',?)", [i])?;
            }
            Ok(())
        })
        .unwrap();
    mark::write(&k).unwrap();
    let after = std::fs::metadata(home.join("mark.sealed")).unwrap().len();
    assert!(after < before + 512, "the mark grew from {before} to {after} bytes");

    let k = again(k, &home, &copy, &n).await;
    assert_eq!(held(&k, &ws), Some(Why::PutBack));
    assert_ne!(send(&k), Rule::Allow, "the uses of today still count after the copy is put back");
    stop(&k).await;
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_file(copy);
}
