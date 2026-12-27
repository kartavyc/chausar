//! providers-017: an engine killed outright leaves programs running. The next start ends exactly
//! those it wrote down, by process id and start time, and nothing else, whatever its name.
#![cfg(unix)]

mod support;
use std::path::Path;
use std::time::Duration;
use support::*;

#[test]
fn fixture() {
    play(|role, _io| match role {
        // An engine that starts one program and is then killed.
        "engine" => {
            let rt = tokio::runtime::Runtime::new().unwrap();
            rt.block_on(async {
                let dir = std::path::PathBuf::from(std::env::var("FIXTURE_DIR").unwrap());
                chausar_providers::started::keep_in(&dir.join("started"));
                let (p, _out) = chausar_providers::process::Process::start(&program("sleeper")).unwrap();
                std::fs::write(dir.join("ready"), "").unwrap();
                std::mem::forget(p);
                tokio::time::sleep(Duration::from_secs(3600)).await;
            })
        }
        // A program that does not end when its input does.
        _ => std::thread::sleep(Duration::from_secs(3600)),
    });
}

fn alive(pid: u32) -> bool {
    std::process::Command::new("/bin/kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}
/// Ends what the test started, also when it fails.
struct Ours(Vec<u32>);
impl Drop for Ours {
    fn drop(&mut self) {
        for pid in &self.0 {
            let _ = std::process::Command::new("/bin/kill").args(["-9", &pid.to_string()]).status();
        }
    }
}
fn sleepers(of: u32) -> Vec<u32> {
    let out = std::process::Command::new("/usr/bin/pgrep").args(["-P", &of.to_string()]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| l.trim().parse().ok()).collect()
}
async fn until(what: &str, f: impl Fn() -> bool) {
    for _ in 0..100 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{what}");
}
fn started(role: &str, dir: &Path) -> std::process::Child {
    std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "fixture", "--nocapture", "--test-threads=1"])
        .env_clear()
        .env("FIXTURE_ROLE", role)
        .env("FIXTURE_DIR", dir)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap()
}

#[tokio::test]
async fn what_a_killed_engine_left_running_is_ended_at_the_next_start_and_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join("started");
    let mut engine = started("engine", dir.path());
    let mut ours = Ours(vec![engine.id()]);
    until("the engine started its program", || dir.path().join("ready").exists()).await;
    let left = sleepers(engine.id());
    assert_eq!(left.len(), 1, "{left:?}");
    let left = left[0];
    ours.0.push(left);
    // The same program, not started by that engine, and one written down whose id was reused.
    let mut other = started("sleeper", dir.path());
    ours.0.push(other.id());
    let mut line = std::fs::read_to_string(&record).unwrap();
    line.push_str(&format!(
        "{{\"engine\":4000000,\"engine_began\":\"long ago\",\"pid\":{},\"began\":\"another time\"}}\n",
        other.id()
    ));
    std::fs::write(&record, line).unwrap();

    engine.kill().unwrap();
    engine.wait().unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(alive(left), "killed outright, the engine left it running");

    assert_eq!(chausar_providers::started::keep_in(&record), 1);
    until("what it left to end", || !alive(left)).await;
    assert!(alive(other.id()), "nothing it did not start itself, whatever its name");
    assert_eq!(std::fs::read_to_string(&record).unwrap(), "", "and the record is clear");
    other.kill().unwrap();
    other.wait().unwrap();
}
