//! A helper program must die with the work that asked for it, and with the engine. An FFmpeg left
//! running for hours with no parent is what this is about. Every case looks at the real process list.

use chausar_content::{media, proc};
use chausar_kernel::Code;
use std::process::Command;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

/// Process ids whose command line holds `needle`, from the process list.
fn find(needle: &str) -> Vec<u32> {
    let out = Command::new("/bin/ps").args(["-axo", "pid=,command="]).output().unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.contains(needle) && !l.contains("/bin/ps"))
        .filter_map(|l| l.split_whitespace().next()?.parse().ok())
        .collect()
}
/// Waits until at least `n` processes match.
async fn appears_n(needle: &str, n: usize) -> Vec<u32> {
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        let p = find(needle);
        if p.len() >= n || Instant::now() > end {
            return p;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
async fn appears(needle: &str) -> Vec<u32> {
    appears_n(needle, 2).await
}
async fn gone(needle: &str) -> bool {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        if find(needle).is_empty() {
            return true;
        }
        if Instant::now() > end {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
/// A program that starts another program and waits for it, so there is a grandchild to lose.
fn sh(tag: &str) -> (String, Vec<String>) {
    ("/bin/sh".into(), vec!["-c".into(), format!("sleep {tag} & wait"), "chausar-test".into()])
}
/// The pretend engine is stopped even when a check fails first.
struct Reap(std::process::Child);
impl Drop for Reap {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn tag() -> String {
    format!("{}.{}", 7000 + std::process::id() % 1000, std::process::id())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_helper_and_what_it_started_end_when_the_work_ends_any_way() {
    let watchers = format!("chausar-watch {}", std::process::id());

    // Cancelled.
    let t = format!("11{}", tag());
    let cancel = CancellationToken::new();
    let (c2, (prog, args)) = (cancel.clone(), sh(&t));
    let job = tokio::spawn(async move { media::run(&prog, &args, &c2).await });
    assert!(!appears(&format!("sleep {t}")).await.is_empty(), "the helper started");
    cancel.cancel();
    assert_eq!(job.await.unwrap().unwrap_err().code, Code::Cancelled);
    assert!(gone(&format!("sleep {t}")).await, "cancelled: the grandchild is gone");

    // Out of time.
    let t = format!("12{}", tag());
    let (prog, args) = sh(&t);
    let started = Instant::now();
    let e = media::run_for(&prog, &args, &CancellationToken::new(), Duration::from_millis(600))
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::Timeout, "{e:?}");
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(gone(&format!("sleep {t}")).await, "out of time: the grandchild is gone");

    // The work itself is dropped, as when the engine shuts down and abandons its jobs.
    let t = format!("13{}", tag());
    let (prog, args) = sh(&t);
    let job = tokio::spawn(async move { media::run(&prog, &args, &CancellationToken::new()).await });
    assert!(!appears(&format!("sleep {t}")).await.is_empty());
    job.abort();
    let _ = job.await;
    assert!(gone(&format!("sleep {t}")).await, "dropped: the grandchild is gone");

    // Finished by itself: nothing is left behind, not even the watcher.
    let out = media::run("/bin/echo", &["done".into()], &CancellationToken::new()).await.unwrap();
    assert_eq!(String::from_utf8_lossy(&out).trim(), "done");
    assert!(gone(&watchers).await, "finished: no watcher left: {:?}", find(&watchers));

    // A run that fails on its own is the same.
    assert!(media::run("/bin/sh", &["-c".into(), "exit 3".into()], &CancellationToken::new()).await.is_err());
    assert!(gone(&watchers).await);
    assert!(proc::render_limit(10_000) >= proc::LIMIT, "no run is without a limit");
}

/// The engine is killed outright, so no code of ours runs: the helper still goes.
#[tokio::test(flavor = "multi_thread")]
async fn a_helper_dies_when_the_engine_is_killed_outright() {
    if let Ok(t) = std::env::var("CHAUSAR_TEST_ENGINE") {
        // This copy of the test binary plays the engine: it starts a helper and waits for its end.
        let (prog, args) = sh(&t);
        if std::env::var("CHAUSAR_TEST_OLD_WAY").is_ok() {
            // How helpers were started before: only the program itself is killed on drop.
            let _ = tokio::process::Command::new(prog).args(args).kill_on_drop(true).status().await;
        } else {
            let _ = media::run(&prog, &args, &CancellationToken::new()).await;
        }
        return;
    }
    for old_way in [true, false] {
        let t = format!("{}{}", if old_way { 15 } else { 14 }, tag());
        let mut me = Command::new(std::env::current_exe().unwrap());
        me.args([
            "--exact",
            "a_helper_dies_when_the_engine_is_killed_outright",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("CHAUSAR_TEST_ENGINE", &t);
        if old_way {
            me.env("CHAUSAR_TEST_OLD_WAY", "1");
        }
        let mut engine = Reap(me.spawn().unwrap());
        let helper = appears(&format!("sleep {t}")).await;
        assert!(helper.len() >= 2, "the helper and its grandchild started: {helper:?}");
        engine.0.kill().unwrap(); // SIGKILL: nothing runs on the way out.
        engine.0.wait().unwrap();
        if old_way {
            // The control: without a watcher the helper is left running, so this test can fail.
            tokio::time::sleep(Duration::from_millis(1500)).await;
            let left = find(&format!("sleep {t}"));
            assert!(!left.is_empty(), "the control should leave an orphan");
            for pid in left {
                let _ = Command::new("/bin/kill").args(["-KILL", &pid.to_string()]).status();
            }
        } else {
            assert!(
                gone(&format!("sleep {t}")).await,
                "the helper outlived its engine: {:?}",
                find(&format!("sleep {t}"))
            );
        }
    }
}
