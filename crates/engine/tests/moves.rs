//! Moving a workspace between two engines that are real processes: one stopped dead right after
//! each step of a move leaves exactly one awake copy, and the move then goes on to the end; a
//! 1 GB file moves while each engine's memory stays small (measured).
//!
//! Each engine is this test program again, started with `CHAUSAR_TEST_ENGINE` set (see
//! `engine_process`), on its own home, port and empty Codex folder.

use chausar_kernel::{Clock, Home, testkit};
use chausar_server::{App, Config, devices::DeviceGate, owner_token, serve};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Not a test: the body of a child engine.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "started by the other tests as an engine of its own"]
async fn engine_process() {
    let Ok(home) = std::env::var("CHAUSAR_TEST_ENGINE") else { return };
    let addr = std::env::var("CHAUSAR_TEST_ADDR").unwrap();
    let k = testkit::open(Home::new(PathBuf::from(home)), Clock::System, chausar_engine::modules());
    k.start().await.unwrap();
    let owner = owner_token(&k).unwrap();
    let app = App { k: k.clone(), gate: Arc::new(DeviceGate { owner }) };
    serve(app, chausar_engine::routes(), Config::local(addr.parse().unwrap()), |_| {}).await.unwrap();
}

struct Engine {
    home: PathBuf,
    url: String,
    child: Option<Child>,
    die_after: Option<String>,
}
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}
impl Engine {
    fn new(name: &str) -> Engine {
        let home =
            std::env::temp_dir().join(format!("chausar-moves-{name}-{}-{}", std::process::id(), free_port()));
        std::fs::create_dir_all(&home).unwrap();
        Engine { home, url: format!("http://127.0.0.1:{}", free_port()), child: None, die_after: None }
    }
    async fn start(&mut self) {
        let codex = self.home.join("codex-empty");
        std::fs::create_dir_all(&codex).unwrap();
        let mut c = Command::new(std::env::current_exe().unwrap());
        c.args(["engine_process", "--exact", "--ignored", "--nocapture"])
            .env("CHAUSAR_TEST_ENGINE", &self.home)
            .env("CHAUSAR_TEST_ADDR", self.url.trim_start_matches("http://"))
            .env("CODEX_HOME", &codex)
            .env_remove("CHAUSAR_MOVE_DIE_AFTER")
            .env_remove("CHAUSAR_WORKER_DIE_AFTER")
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if let Some(step) = &self.die_after {
            match step.strip_prefix("worker:") {
                Some(w) => c.env("CHAUSAR_WORKER_DIE_AFTER", w),
                None => c.env("CHAUSAR_MOVE_DIE_AFTER", step),
            };
        }
        self.child = Some(c.spawn().unwrap());
        let started = Instant::now();
        while !Command::new("curl")
            .args(["-sf", &format!("{}/health", self.url)])
            .stdout(Stdio::null())
            .status()
            .unwrap()
            .success()
        {
            assert!(started.elapsed() < Duration::from_secs(60), "the engine did not start");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    fn pid(&self) -> u32 {
        self.child.as_ref().unwrap().id()
    }
    /// Stop it dead, as a crash would.
    fn kill(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = Command::new("kill").args(["-9", &c.id().to_string()]).status();
            let _ = c.wait();
        }
    }
    fn token(&self) -> String {
        std::fs::read_to_string(self.home.join("owner.token")).unwrap().trim().to_string()
    }
    /// An operation over HTTP, with curl: only to this computer.
    async fn call(&self, op: &str, ws: Option<&str>, input: Value) -> Value {
        let mut c = tokio::process::Command::new("curl");
        c.args(["-s", "-m", "900", "-X", "POST", "-H", "content-type: application/json"])
            .args(["-H", &format!("authorization: Bearer {}", self.token())])
            .args(["--data-binary", &input.to_string(), &format!("{}/api/op/{op}", self.url)]);
        if let Some(ws) = ws {
            c.args(["-H", &format!("x-chausar-workspace: {ws}")]);
        }
        let out = c.output().await.unwrap();
        serde_json::from_slice(&out.stdout).unwrap_or(json!({"error": "no answer"}))
    }
    /// Read straight from its database, only reading.
    fn awake(&self, ws: &str) -> bool {
        let db = self.home.join("chausar.sqlite");
        if !db.exists() {
            return false;
        }
        let c = chausar_kernel::rusqlite::Connection::open_with_flags(
            &db,
            chausar_kernel::rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        c.busy_timeout(Duration::from_secs(10)).unwrap();
        let here: bool = c
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM workspaces WHERE id=? AND state<>'archived')",
                [ws],
                |r| r.get(0),
            )
            .unwrap();
        let held: bool = c
            .query_row("SELECT EXISTS(SELECT 1 FROM holds WHERE workspace_id=?)", [ws], |r| r.get(0))
            .unwrap_or(false);
        here && !held
    }
}
impl Drop for Engine {
    fn drop(&mut self) {
        self.kill();
        std::fs::remove_dir_all(&self.home).ok();
    }
}

async fn workspace(a: &Engine) -> String {
    let w = a.call("workspaces.create", None, json!({"name": "Moving shop", "kind": "business"})).await;
    let ws = w["ok"]["id"].as_str().unwrap_or_else(|| panic!("{w}")).to_string();
    a.call("files.write", Some(&ws), json!({"path": "Notes/plan.txt", "text": "Plans for spring"})).await;
    ws
}
async fn pair(a: &Engine, b: &Engine) -> String {
    let s = a.call("servers.add", None, json!({"name": "Other", "url": b.url, "token": b.token()})).await;
    s["ok"]["id"].as_str().unwrap_or_else(|| panic!("{s}")).to_string()
}
async fn move_it(a: &Engine, ws: &str, to: &str) -> Value {
    let seen = a.call("transfer.waking", Some(ws), json!({"workspace_id": ws})).await;
    a.call(
        "servers.move_workspace",
        Some(ws),
        json!({"server_id": to, "workspace_id": ws, "seen": seen["ok"]["content"]}),
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_move_stopped_dead_at_any_step_leaves_one_awake_copy() {
    for step in ["asleep_here", "drained", "packed", "sent", "checked", "waking", "woken", "archived"] {
        let (mut a, mut b) = (Engine::new("a"), Engine::new("b"));
        a.start().await;
        b.start().await;
        let ws = workspace(&a).await;
        let to_b = pair(&a, &b).await;
        // Started again with the stop switched on: it stops dead right after writing down `step`.
        a.kill();
        a.die_after = Some(step.into());
        a.start().await;
        let r = move_it(&a, &ws, &to_b).await;
        a.kill();
        b.kill();
        let (here, there) = (a.awake(&ws), b.awake(&ws));
        let after_crash = (here, there);
        // Both come back; whatever was half done settles, and nothing is awake twice.
        a.die_after = None;
        a.start().await;
        b.start().await;
        let started = Instant::now();
        let mut settled = (a.awake(&ws), b.awake(&ws));
        while !(settled.0 ^ settled.1) && started.elapsed() < Duration::from_secs(30) {
            assert!(!(settled.0 && settled.1), "{step}: awake in both while settling");
            tokio::time::sleep(Duration::from_millis(200)).await;
            settled = (a.awake(&ws), b.awake(&ws));
        }
        a.kill();
        b.kill();
        assert!(
            after_crash.0 ^ after_crash.1 || !(after_crash.0 || after_crash.1),
            "{step}: awake in both: {r}"
        );
        assert!(
            settled.0 ^ settled.1,
            "{step}: after a restart it must be awake in exactly one place: {settled:?}"
        );
        // Moving again goes on to the end, unless it had already arrived.
        a.start().await;
        b.start().await;
        if settled.0 {
            let r = move_it(&a, &ws, &to_b).await;
            assert_eq!(r["ok"]["state"], "archived", "{step}: {r}");
        }
        a.kill();
        b.kill();
        assert!(!a.awake(&ws) && b.awake(&ws), "{step}: it ends awake there only");
        eprintln!(
            "{step}: after the crash here/there {after_crash:?}, after a restart {settled:?}, then moved"
        );
    }
}

/// The largest memory of `pid` while `f` runs, sampled every 50 ms.
async fn peak<F: std::future::Future>(pids: &[u32], f: F) -> (F::Output, Vec<u64>) {
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let watch: Vec<_> = pids
        .iter()
        .map(|&pid| {
            let stop = stop.clone();
            std::thread::spawn(move || {
                let mut top = 0u64;
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let out =
                        Command::new("ps").args(["-o", "rss=", "-p", &pid.to_string()]).output().unwrap();
                    let kb: u64 = String::from_utf8_lossy(&out.stdout).trim().parse().unwrap_or(0);
                    top = top.max(kb * 1024);
                    std::thread::sleep(Duration::from_millis(50));
                }
                top
            })
        })
        .collect();
    let out = f.await;
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    (out, watch.into_iter().map(|w| w.join().unwrap()).collect())
}
fn big_file(at: &Path, size: u64) {
    use std::io::Write;
    let mut f = std::io::BufWriter::new(std::fs::File::create(at).unwrap());
    let mut block = vec![0u8; 1 << 20];
    let mut x: u64 = 0x9E3779B97F4A7C15;
    for i in 0..size / block.len() as u64 {
        for (j, b) in block.iter_mut().enumerate() {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            *b = (x as u8) ^ (i as u8) ^ (j as u8);
        }
        f.write_all(&block).unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "writes 1 GB three times over; run on its own: cargo test -p chausar-engine --test moves -- --ignored a_1gb"]
async fn a_1gb_file_moves_with_little_memory() {
    let (mut a, mut b) = (Engine::new("a"), Engine::new("b"));
    a.start().await;
    b.start().await;
    let ws = workspace(&a).await;
    let to_b = pair(&a, &b).await;
    let src = a.home.join("big.bin");
    big_file(&src, 1 << 30);
    let up = Command::new("curl")
        .args(["-sS", "-w", "%{http_code}", "-X", "POST", "-H", "content-type: application/octet-stream"])
        .args([
            "-H",
            &format!("authorization: Bearer {}", a.token()),
            "-H",
            &format!("x-chausar-workspace: {ws}"),
        ])
        .args(["-T", &src.display().to_string(), &format!("{}/files?expect_version=0&path=big.bin", a.url)])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&up.stdout).contains("\"ok\""),
        "{} {} {:?}",
        String::from_utf8_lossy(&up.stdout),
        String::from_utf8_lossy(&up.stderr),
        up.status
    );
    std::fs::remove_file(&src).ok();
    let started = Instant::now();
    let (moved, top) = peak(&[a.pid(), b.pid()], move_it(&a, &ws, &to_b)).await;
    assert_eq!(moved["ok"]["state"], "archived", "{moved}");
    let mb = |b: u64| b / (1 << 20);
    eprintln!(
        "1 GB moved in {:.0} s; most memory: sending engine {} MB, receiving engine {} MB",
        started.elapsed().as_secs_f64(),
        mb(top[0]),
        mb(top[1])
    );
    assert!(top.iter().all(|&t| t < 200 << 20), "memory went over 200 MB: {top:?}");
    let got = b.call("files.list", Some(&ws), json!({})).await;
    assert!(got.to_string().contains("big.bin"), "{got}");
}

/// Taking work back from a server, stopped dead right after each step on this computer, which
/// drives it: never awake in both, and after a restart awake in exactly one; then it comes back.
#[tokio::test(flavor = "multi_thread")]
async fn taking_work_back_stopped_dead_at_any_step_leaves_one_awake_copy() {
    for step in ["releasing", "fetching", "checked", "waking_here", "back"] {
        let (mut a, mut b) = (Engine::new("a"), Engine::new("b"));
        a.start().await;
        b.start().await;
        let ws = workspace(&a).await;
        let to_b = pair(&a, &b).await;
        let seen = a.call("transfer.waking", Some(&ws), json!({"workspace_id": ws})).await;
        let w = a
            .call(
                "servers.give",
                Some(&ws),
                json!({"server_id": to_b, "workspace_id": ws, "seen": seen["ok"]["content"]}),
            )
            .await;
        assert_eq!(
            w["ok"]["state"],
            "working",
            "{step}: {w}\n{}",
            std::fs::read_to_string(a.home.join("logs/engine.log"))
                .unwrap_or_default()
                .lines()
                .filter(|l| l.contains("ERROR") || l.contains("WARN"))
                .take(20)
                .collect::<Vec<_>>()
                .join("\n")
        );
        let worker = w["ok"]["id"].as_str().unwrap().to_string();
        a.kill();
        a.die_after = Some(format!("worker:{step}"));
        a.start().await;
        let list = a.call("servers.take_back_list", None, json!({"worker_id": worker})).await;
        let r = a
            .call("servers.take_back", None, json!({"worker_id": worker, "seen": list["ok"]["content"]}))
            .await;
        a.kill();
        b.kill();
        let after_crash = (a.awake(&ws), b.awake(&ws));
        assert!(!(after_crash.0 && after_crash.1), "{step}: awake in both: {r}");
        a.die_after = None;
        a.start().await;
        b.start().await;
        let started = Instant::now();
        let mut settled = (a.awake(&ws), b.awake(&ws));
        while !(settled.0 ^ settled.1) && started.elapsed() < Duration::from_secs(30) {
            assert!(!(settled.0 && settled.1), "{step}: awake in both while settling");
            tokio::time::sleep(Duration::from_millis(200)).await;
            settled = (a.awake(&ws), b.awake(&ws));
        }
        assert!(
            settled.0 ^ settled.1,
            "{step}: after a restart it must be awake in exactly one place: {settled:?}"
        );
        if settled.1 {
            let list = a.call("servers.take_back_list", None, json!({"worker_id": worker})).await;
            let r = a
                .call("servers.take_back", None, json!({"worker_id": worker, "seen": list["ok"]["content"]}))
                .await;
            assert_eq!(r["ok"]["state"], "back", "{step}: {r}");
        }
        a.kill();
        b.kill();
        assert!(a.awake(&ws) && !b.awake(&ws), "{step}: it ends awake here only");
        eprintln!(
            "taking back, {step}: after the crash here/there {after_crash:?}, after a restart {settled:?}, then back"
        );
    }
}
