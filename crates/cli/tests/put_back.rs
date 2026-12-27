//! Data brought back from an older copy starts asleep, through each real way it comes back:
//! `chausar restore`, Settings > Data > bring back a backup (`backups.restore`), and the data file
//! put back by hand. The page then says from when the data is (`transfer.put_back`).

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

struct Engine {
    home: PathBuf,
    url: String,
    addr: String,
}
impl Engine {
    fn run(&self, args: &[&str]) -> String {
        let codex = self.home.join("codex-empty");
        std::fs::create_dir_all(&codex).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_chausar"))
            .arg("--home")
            .arg(&self.home)
            .args(args)
            .env("CHAUSAR_KEY", "file")
            .env("CODEX_HOME", &codex)
            .env_remove("CHAUSAR_ADDR")
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }
    fn start(&self) {
        self.run(&["start", "--addr", &self.addr]);
    }
    fn call(&self, op: &str, input: Value) -> Value {
        let out = self.run(&["call", "--url", &self.url, op, &input.to_string()]);
        serde_json::from_str(&out).unwrap_or(Value::Null)
    }
    fn workspaces(&self) -> Vec<String> {
        let l = self.call("workspaces.list", json!({}));
        let l = l.get("workspaces").cloned().unwrap_or(l);
        l.as_array().unwrap().iter().map(|w| w["id"].as_str().unwrap().to_string()).collect()
    }
    /// Why each workspace sleeps, if it does.
    fn asleep(&self) -> Vec<Value> {
        self.workspaces()
            .iter()
            .map(|w| self.call("transfer.waking", json!({ "workspace_id": w }))["hold"]["why"].clone())
            .collect()
    }
    fn wake_all(&self) {
        for w in self.workspaces() {
            let l = self.call("transfer.waking", json!({ "workspace_id": w }));
            if !l["hold"].is_null() {
                self.call("transfer.wake", json!({ "workspace_id": w, "seen": l["content"] }));
            }
        }
    }
    fn wait_until_answering(&self) {
        for _ in 0..300 {
            let ok = Command::new("curl").args(["-fsS", &format!("{}/health", self.url)]).output().unwrap();
            if ok.status.success() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        panic!("the engine did not come back");
    }
}

fn newest_backup(home: &Path) -> PathBuf {
    let mut all: Vec<PathBuf> = std::fs::read_dir(home.join("backups"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("chausar.sqlite").exists())
        .collect();
    all.sort();
    all.pop().unwrap()
}

#[test]
fn data_from_an_older_copy_starts_asleep_whichever_way_it_came_back() {
    let home = std::env::temp_dir().join(format!("chausar-put-back-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let e = Engine {
        home: home.clone(),
        url: format!("http://127.0.0.1:{port}"),
        addr: format!("127.0.0.1:{port}"),
    };
    e.start();
    let result = std::panic::catch_unwind(|| {
        assert!(e.call("transfer.put_back", json!({})).is_null(), "a new engine was never put back");
        e.run(&["backup"]);
        let backup = newest_backup(&home);
        // Something happens after the backup.
        e.call("workspaces.create", json!({ "name": "After the backup", "kind": "business" }));
        std::thread::sleep(std::time::Duration::from_millis(1500));

        // 1. `chausar restore` with the engine stopped.
        e.run(&["stop"]);
        e.run(&["restore", backup.to_str().unwrap()]);
        e.start();
        let said = e.call("transfer.put_back", json!({}));
        assert_eq!(said["why"], "behind", "{said}");
        assert!(said["data_from"].is_i64() && said["had_come_to"].is_i64(), "{said}");
        assert!(e.asleep().iter().all(|w| w == "put_back"), "{:?}", e.asleep());
        let first = said["noticed_at"].clone();
        e.wake_all();
        e.call("workspaces.create", json!({ "name": "After waking", "kind": "business" }));
        std::thread::sleep(std::time::Duration::from_millis(1500));

        // 2. From Settings: the engine stops, puts the backup in place and starts again.
        let id = backup.file_name().unwrap().to_str().unwrap().to_string();
        e.call("backups.restore", json!({ "id": id }));
        std::thread::sleep(std::time::Duration::from_millis(2000));
        e.wait_until_answering();
        let said = e.call("transfer.put_back", json!({}));
        assert_eq!(said["why"], "behind", "{said}");
        assert_ne!(said["noticed_at"], first, "noticed again");
        assert!(e.asleep().iter().all(|w| w == "put_back"), "{:?}", e.asleep());
        let second = said["noticed_at"].clone();
        e.wake_all();
        e.call("workspaces.create", json!({ "name": "After waking again", "kind": "business" }));
        std::thread::sleep(std::time::Duration::from_millis(1500));

        // 3. By hand: the data file replaced while the engine is stopped.
        e.run(&["stop"]);
        for x in ["chausar.sqlite-wal", "chausar.sqlite-shm"] {
            let _ = std::fs::remove_file(home.join(x));
        }
        std::fs::copy(backup.join("chausar.sqlite"), home.join("chausar.sqlite")).unwrap();
        e.start();
        let said = e.call("transfer.put_back", json!({}));
        assert_eq!(said["why"], "behind", "{said}");
        assert_ne!(said["noticed_at"], second, "noticed again");
        assert!(e.asleep().iter().all(|w| w == "put_back"), "{:?}", e.asleep());

        // An ordinary stop and start is not taken for a copy put back.
        e.wake_all();
        e.run(&["stop"]);
        e.start();
        assert!(e.asleep().iter().all(Value::is_null), "{:?}", e.asleep());
    });
    let _ = Command::new(env!("CARGO_BIN_EXE_chausar")).arg("--home").arg(&home).arg("stop").output();
    let witness = home.parent().unwrap().join(".chausar-marks");
    let _ = std::fs::remove_dir_all(&home);
    let _ = witness;
    result.unwrap();
}

/// Finding 53, through the binary: an old backup brought back and woken, then a NEWER one, made
/// on the line before; then each again. Every one is noticed, whichever way it comes back.
#[test]
fn backups_from_the_line_before_are_noticed_after_a_first_put_back() {
    let home = std::env::temp_dir().join(format!("chausar-put-back-lines-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let e = Engine {
        home: home.clone(),
        url: format!("http://127.0.0.1:{port}"),
        addr: format!("127.0.0.1:{port}"),
    };
    e.start();
    let result = std::panic::catch_unwind(|| {
        let backup = |e: &Engine| {
            let out = e.run(&["backup"]);
            let dir =
                out.trim().strip_prefix("Backed up to ").unwrap().rsplit_once(" (").unwrap().0.to_string();
            PathBuf::from(dir)
        };
        let old = backup(&e);
        for i in 0..8 {
            e.call("workspaces.create", json!({ "name": format!("Between {i}"), "kind": "business" }));
        }
        let newer = backup(&e);
        e.call("workspaces.create", json!({ "name": "After both", "kind": "business" }));
        std::thread::sleep(std::time::Duration::from_millis(1200));
        let noticed = |e: &Engine, before: &Value, how: &str| -> Value {
            let said = e.call("transfer.put_back", json!({}));
            assert_ne!(said["noticed_at"], *before, "{how}: not noticed");
            assert!(e.asleep().iter().all(|w| w == "put_back"), "{how}: {:?}", e.asleep());
            e.wake_all();
            e.call("workspaces.create", json!({ "name": format!("After {how}"), "kind": "business" }));
            std::thread::sleep(std::time::Duration::from_millis(1200));
            said["noticed_at"].clone()
        };
        // 1. The old one, with `chausar restore`.
        e.run(&["stop"]);
        e.run(&["restore", old.to_str().unwrap()]);
        e.start();
        let at = noticed(&e, &Value::Null, "the old backup by chausar restore");
        // 2. The newer one, from Settings: ahead of the mark by number, on the line before.
        let id = newer.file_name().unwrap().to_str().unwrap().to_string();
        e.call("backups.restore", json!({ "id": id }));
        std::thread::sleep(std::time::Duration::from_millis(2000));
        e.wait_until_answering();
        let at = noticed(&e, &at, "the newer backup from Settings");
        // 3. The old one again, by hand.
        e.run(&["stop"]);
        for x in ["chausar.sqlite-wal", "chausar.sqlite-shm"] {
            let _ = std::fs::remove_file(home.join(x));
        }
        std::fs::copy(old.join("chausar.sqlite"), home.join("chausar.sqlite")).unwrap();
        e.start();
        let at = noticed(&e, &at, "the old backup again by hand");
        // 4. The newer one again, with `chausar restore`.
        e.run(&["stop"]);
        e.run(&["restore", newer.to_str().unwrap()]);
        e.start();
        noticed(&e, &at, "the newer backup again by chausar restore");
    });
    let _ = Command::new(env!("CARGO_BIN_EXE_chausar")).arg("--home").arg(&home).arg("stop").output();
    let _ = std::fs::remove_dir_all(&home);
    result.unwrap();
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        if e.path().is_dir() {
            copy_dir(&e.path(), &to.join(e.file_name()));
        } else if e.file_type().is_ok_and(|t| t.is_file()) {
            // A file the stopping engine removes as it goes may be gone already.
            let _ = std::fs::copy(e.path(), to.join(e.file_name()));
        }
    }
}

/// Finding 60, through the binary: the whole home folder, mark and key file included, copied to
/// another folder. There it starts asleep and says it ran elsewhere; the old one goes on awake.
#[test]
fn a_whole_home_copied_to_another_folder_starts_asleep() {
    let base = std::env::temp_dir().join(format!("chausar-elsewhere-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let engine = |home: PathBuf| {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        Engine { home, url: format!("http://127.0.0.1:{port}"), addr: format!("127.0.0.1:{port}") }
    };
    let (a, b) = (engine(base.join("home")), engine(base.join("copied")));
    let result = std::panic::catch_unwind(|| {
        a.start();
        a.call("workspaces.create", json!({ "name": "Studio", "kind": "business" }));
        std::thread::sleep(std::time::Duration::from_millis(1200));
        a.run(&["stop"]);
        copy_dir(&a.home, &b.home);
        let _ = std::fs::remove_file(b.home.join("engine.json"));
        b.start();
        let said = b.call("transfer.put_back", json!({}));
        assert_eq!(said["why"], "elsewhere", "{said}");
        assert_eq!(said["elsewhere"], true);
        assert!(b.asleep().iter().all(|w| w == "put_back"), "{:?}", b.asleep());
        b.run(&["stop"]);
        a.start();
        assert!(a.asleep().iter().all(Value::is_null), "the old place: {:?}", a.asleep());
        a.run(&["stop"]);
    });
    for e in [&a, &b] {
        let _ = Command::new(env!("CARGO_BIN_EXE_chausar")).arg("--home").arg(&e.home).arg("stop").output();
    }
    let _ = std::fs::remove_dir_all(&base);
    result.unwrap();
}

/// The power goes out, or the engine is killed: no farewell, nothing tidied up. The same data in the
/// same place goes on awake, with the last thing that was done in it.
#[test]
fn an_engine_that_was_killed_goes_on_awake() {
    let base = std::env::temp_dir().join(format!("chausar-killed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let e = Engine {
        home: base.join("home"),
        url: format!("http://127.0.0.1:{port}"),
        addr: format!("127.0.0.1:{port}"),
    };
    let result = std::panic::catch_unwind(|| {
        e.start();
        for round in 1..=3 {
            let made =
                e.call("workspaces.create", json!({ "name": format!("Studio {round}"), "kind": "business" }));
            let info: Value =
                serde_json::from_str(&std::fs::read_to_string(e.home.join("engine.json")).unwrap()).unwrap();
            let pid = info["pid"].as_u64().unwrap().to_string();
            assert!(Command::new("kill").args(["-9", &pid]).status().unwrap().success());
            while Command::new("kill").args(["-0", &pid]).output().unwrap().status.success() {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            e.start();
            assert!(e.workspaces().iter().any(|w| made["id"] == json!(w)), "round {round}: {made}");
            assert!(e.asleep().iter().all(Value::is_null), "round {round}: {:?}", e.asleep());
        }
        e.run(&["stop"]);
    });
    let _ = Command::new(env!("CARGO_BIN_EXE_chausar")).arg("--home").arg(&e.home).arg("stop").output();
    let _ = std::fs::remove_dir_all(&base);
    result.unwrap();
}
