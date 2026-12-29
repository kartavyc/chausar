//! Exercise the installed command path, including a failed boot and a move
//! between two disposable engines. No account, external service or app profile.
use chausar_kernel::{Clock, VERSION, new_id, rusqlite::Connection};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

const NAME: &str = "Fictional Orchid Shop";
const FILE: &str = "orchid-ledger.txt";
const MESSAGE: &str = "Private order for Rani at rani@example.invalid";

struct Installation {
    root: PathBuf,
    child: Option<Child>,
}

impl Installation {
    fn new() -> Self {
        let root = std::env::temp_dir().join(new_id("support"));
        for dir in ["engine", "codex", "tmp"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        Self { root, child: None }
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_chausar"));
        cmd.env_clear()
            .current_dir(&self.root)
            .env("HOME", &self.root)
            .env("TMPDIR", self.root.join("tmp"))
            .env("CODEX_HOME", self.root.join("codex"))
            .env("CHAUSAR_HOME", self.root.join("engine"))
            .env("CHAUSAR_KEY", "file")
            .env("TOKIO_WORKER_THREADS", "2");
        cmd
    }

    fn serve(&self) -> Command {
        let mut cmd = self.command();
        cmd.args(["serve", "--addr", "127.0.0.1:0"]);
        cmd
    }

    fn start(&mut self, interrupt: bool) {
        let mut cmd = self.serve();
        if interrupt {
            cmd.env("CHAUSAR_MOVE_DIE_AFTER", "checked");
        }
        self.child = Some(cmd.stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
        let child = self.child.as_mut().unwrap();
        let until = Instant::now() + Duration::from_secs(90);
        loop {
            assert!(child.try_wait().unwrap().is_none(), "test engine failed to start");
            if let Ok(data) = fs::read(self.root.join("engine/engine.json"))
                && serde_json::from_slice::<Value>(&data).unwrap()["pid"] == child.id()
            {
                return;
            }
            assert!(Instant::now() < until, "test engine did not become ready");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn expect_exit(&mut self) -> std::process::ExitStatus {
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(status) = self.child.as_mut().unwrap().try_wait().unwrap() {
                self.child = None;
                return status;
            }
            assert!(Instant::now() < until, "the test engine did not stop");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn request(&self, op: &str, ws: Option<&str>, input: Value) -> Output {
        let mut cmd = self.command();
        cmd.args(["call", op, "-"]);
        if let Some(ws) = ws {
            cmd.args(["--workspace", ws]);
        }
        // Keep even a disposable engine's token off the command line.
        let mut child =
            cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(input.to_string().as_bytes()).unwrap();
        child.wait_with_output().unwrap()
    }

    fn call(&self, op: &str, ws: Option<&str>, input: Value) -> Value {
        let out = self.request(op, ws, input);
        assert!(out.status.success(), "{op} failed");
        serde_json::from_slice(&out.stdout).unwrap()
    }

    fn report(&self) -> BTreeMap<String, Value> {
        let path = self.root.join(new_id("report"));
        let out = self.command().args(["diagnostics", "--out"]).arg(&path).output().unwrap();
        assert!(out.status.success());
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(File::open(path).unwrap()));
        let mut report = BTreeMap::new();
        for entry in tar.entries().unwrap() {
            let mut entry = entry.unwrap();
            assert!(entry.header().entry_type().is_file());
            assert!(entry.size() < 16 * 1024);
            let name = entry.path().unwrap().to_str().unwrap().to_string();
            let mut text = String::new();
            entry.read_to_string(&mut text).unwrap();
            for private in [NAME, FILE, MESSAGE, "Rani", "@", "://", "127.0.0.1", self.root.to_str().unwrap()]
            {
                assert!(!text.contains(private), "private data in {name}");
            }
            if let Ok(token) = fs::read_to_string(self.root.join("engine/owner.token")) {
                assert!(!text.contains(token.trim()));
            }
            assert!(report.insert(name, serde_json::from_str::<Value>(&text).unwrap()).is_none());
        }
        assert_eq!(
            report.keys().map(String::as_str).collect::<Vec<_>>(),
            ["about.json", "doctor.json", "logs/summary.json", "runtime.json", "status.json"]
        );
        let about = &report["about.json"];
        assert_eq!(about["os"], std::env::consts::OS);
        assert_eq!(about["arch"], std::env::consts::ARCH);
        assert_eq!(about["version"], VERSION);
        assert!(about["made_at"].as_i64().unwrap() <= Clock::System.now());
        report
    }

    fn awake(&self, ws: &str) -> bool {
        let db = Connection::open_with_flags(
            self.root.join("engine/chausar.sqlite"),
            chausar_kernel::rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM workspaces WHERE id=?1 AND state<>'archived'
            AND NOT EXISTS(SELECT 1 FROM holds WHERE workspace_id=?1))",
            [ws],
            |r| r.get(0),
        )
        .unwrap()
    }
}

impl Drop for Installation {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn failed_boot_preserves_damage_and_distinguishes_missing_from_unreadable() {
    let mut home = Installation::new();
    let db = home.root.join("engine/chausar.sqlite");
    let empty = home.report();
    assert_eq!(empty["doctor.json"]["database"], "missing");
    assert!(!db.exists());
    fs::write(&db, MESSAGE).unwrap();
    let before = Clock::System.now();
    home.child = Some(home.serve().stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
    assert_eq!(home.expect_exit().code(), Some(4));
    let failed = home.report();
    let status = &failed["status.json"];
    assert_eq!(status["running"], false);
    assert!(status["engine_version"].is_null());
    assert_eq!(status["damage_recorded"], true);
    let made = failed["about.json"]["made_at"].as_i64().unwrap();
    assert!((before..=made).contains(&status["damage_found_at"].as_i64().unwrap()));
    assert_eq!(failed["doctor.json"]["database"], "unreadable");
    for key in ["failed_runs", "job_queue", "mcp_health", "workspace_moves", "workspace_holds"] {
        assert_eq!(failed["runtime.json"][key], json!({"status":"unavailable"}));
    }
    assert_eq!(failed["logs/summary.json"]["error"], 1);
    assert!(failed["logs/summary.json"]["latest_error_utc"].is_string());
    assert_eq!(fs::read_to_string(db).unwrap(), MESSAGE);
}

#[test]
fn local_move_reports_survive_a_crash_stale_review_and_successful_retry() {
    let (mut source, mut target) = (Installation::new(), Installation::new());
    source.start(true);
    target.start(false);
    let fresh = source.report();
    assert_eq!(fresh["status.json"]["running"], true);
    assert_eq!(fresh["status.json"]["engine_version"], VERSION);
    assert!(fresh["status.json"]["engine_started_at"].is_i64());
    let runtime = &fresh["runtime.json"];
    assert_eq!(runtime["database"], "readable");
    assert_eq!(runtime["failed_runs"]["summary"]["failed"], 0);
    assert_eq!(runtime["job_queue"]["summary"]["failed_last_24_hours"], 0);
    assert_eq!(runtime["workspace_moves"], json!({"status":"available","summary":[]}));

    let workspace = source.call("workspaces.create", None, json!({"name":NAME, "kind":"business"}));
    let ws = workspace["id"].as_str().unwrap();
    source.call("files.write", Some(ws), json!({"path":FILE,"text":MESSAGE}));
    let info: Value =
        serde_json::from_slice(&fs::read(target.root.join("engine/engine.json")).unwrap()).unwrap();
    let token = fs::read_to_string(target.root.join("engine/owner.token")).unwrap();
    let server =
        source.call("servers.add", None, json!({"name":NAME, "url":info["url"], "token":token.trim()}));
    let review = json!({"workspace_id":ws});
    let seen = source.call("transfer.waking", Some(ws), review.clone());
    let mut input = json!({"workspace_id":ws, "server_id":server["id"], "seen":seen["content"]});
    let op = "servers.move_workspace";
    let interrupted = source.request(op, Some(ws), input.clone());
    assert!(!interrupted.status.success());
    assert!(!source.expect_exit().success());
    let stopped = source.report();
    assert_eq!(stopped["status.json"]["running"], false);
    assert!(stopped["status.json"]["engine_version"].is_null());
    let runtime = &stopped["runtime.json"];
    assert_eq!(runtime["workspace_moves"]["summary"][0]["stage"], "checked");
    assert_eq!(runtime["workspace_holds"]["summary"]["leaving"], 1);
    assert_eq!(target.report()["runtime.json"]["workspace_holds"]["summary"]["arrived"], 1);
    assert!(!source.awake(ws) && !target.awake(ws));

    source.start(false);
    let until = Instant::now() + Duration::from_secs(30);
    while !source.awake(ws) {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(50));
    }
    input["seen"] = json!("stale-review");
    let stale = source.request(op, Some(ws), input.clone());
    assert!(!stale.status.success());
    assert!(String::from_utf8_lossy(&stale.stderr).contains("conflict"));
    let failed = source.report();
    let runtime = &failed["runtime.json"];
    let stage = &runtime["workspace_moves"]["summary"][0];
    assert_eq!(stage["stage"], "checked");
    assert_eq!(stage["with_error"], 1);
    assert!(stage["latest_updated_at"].is_i64());
    assert_eq!(runtime["workspace_holds"]["summary"]["leaving"], 0);
    assert!(source.awake(ws) && !target.awake(ws));
    assert!(!serde_json::to_string(&failed).unwrap().contains(token.trim()));

    input["seen"] = source.call("transfer.waking", Some(ws), review)["content"].clone();
    let moved = source.call(op, Some(ws), input);
    assert_eq!(moved["state"], "archived");
    assert_eq!(moved["rows"], moved["there"]["added"]);
    assert_eq!(moved["bytes"], moved["there"]["bytes"]);
    assert_eq!(moved["pieces"], moved["there"]["pieces"]);
    assert!(moved["bytes"].as_u64().unwrap() > 0);
    let done = source.report();
    let runtime = &done["runtime.json"];
    let stages = runtime["workspace_moves"]["summary"].as_array().unwrap();
    assert_eq!(stages.len(), 1);
    assert_eq!(stages[0]["stage"], "archived");
    assert_eq!(stages[0]["with_error"], 0);
    assert_eq!(runtime["workspace_holds"]["summary"]["left"], 1);
    assert_eq!(target.report()["runtime.json"]["workspace_holds"]["summary"]["arrived"], 0);
    assert!(!source.awake(ws) && target.awake(ws));
    assert_eq!(target.call("files.read", Some(ws), json!({"path":FILE}))["text"], MESSAGE);
}

#[test]
fn running_engine_counts_recent_failure_fixtures_without_revealing_their_contents() {
    let mut live = Installation::new();
    live.start(false);
    // Plant only terminal rows. Nothing can be claimed or dispatched.
    let db = Connection::open(live.root.join("engine/chausar.sqlite")).unwrap();
    let at = Clock::System.now() - 1000;
    for (when, code) in [(at, "timeout"), (at - 1, FILE), (at - chausar_kernel::DAY, "denied")] {
        let error = json!({"message": MESSAGE, "code": code, "detail": "https://support.invalid/private"});
        db.execute(
            "INSERT INTO jobs(id,kind,payload,state,priority,run_at,attempts,max_attempts,error,created_at,updated_at)
             VALUES (?1,?2,?3,'failed',0,?4,1,1,?5,?4,?4)",
            (new_id("job"), NAME, json!({"file": FILE}).to_string(), when, error.to_string()),
        ).unwrap();
    }
    let report = live.report();
    assert_eq!(report["status.json"]["running"], true);
    let queue = &report["runtime.json"]["job_queue"]["summary"];
    assert_eq!(queue["failed_last_24_hours"], 2);
    assert_eq!(queue["latest_failed_at"], at);
    assert_eq!(
        queue["by_error_code"],
        json!({"status":"available","summary":{"timeout":1,"unclassified":1}})
    );
    assert_eq!(live.call("system.health", None, json!({}))["version"], VERSION);
}

#[test]
fn a_busy_home_can_report_a_different_engine_build_but_never_a_private_label() {
    let home = Installation::new();
    let lock = File::create(home.root.join("engine/engine.lock")).unwrap();
    lock.try_lock().unwrap();
    let launch = home.root.join("engine/engine.json");
    let at = Clock::System.now() - 1000;
    for label in ["9.8.7+ab12345", "9.8.7+orchid-ledger.txt"] {
        let data = json!({
            "version":label, "started_at":at, "url":"http://127.0.0.1:1",
            "home":home.root, "note":MESSAGE
        });
        fs::write(&launch, data.to_string()).unwrap();
        let report = home.report();
        let status = &report["status.json"];
        assert_eq!(status["running"], true);
        assert_eq!(status["engine_started_at"], at);
        if label.ends_with(".txt") {
            assert!(status["engine_version"].is_null());
        } else {
            assert_eq!(status["engine_version"], label);
        }
        assert_eq!(fs::read_to_string(&launch).unwrap(), data.to_string());
    }
}
