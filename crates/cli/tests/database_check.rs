//! Exercise the same sidecar commands the desktop calls, with no engine or
//! owner account. A separate process matters for SQLite's file locks.
use chausar_kernel::{new_id, rusqlite::Connection};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const DB: &str = "chausar.sqlite";
const RESTORE: &[&str] = &["restore", "--latest", "--if-damaged"];
const FRESH: &[&str] = &["recover", "--fresh", "--if-damaged"];

struct Home(PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut all = BTreeMap::new();
    for entry in fs::read_dir(dir).unwrap() {
        let p = entry.unwrap().path();
        if p.is_dir() {
            all.extend(files(&p));
        } else {
            all.insert(p.clone(), fs::read(p).unwrap());
        }
    }
    all
}

impl Home {
    fn new() -> Self {
        let root = std::env::temp_dir().join(new_id("check private #"));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("codex")).unwrap();
        Self(root)
    }

    fn database(&self) -> Connection {
        let db = Connection::open(self.0.join(DB)).unwrap();
        db.execute_batch(
            "PRAGMA page_size=4096;
             CREATE TABLE schema_migrations(module TEXT, version INTEGER);
             INSERT INTO schema_migrations VALUES('kernel',1);
             CREATE TABLE private_synthetic(name TEXT);
             INSERT INTO private_synthetic VALUES('fictional private row');",
        )
        .unwrap();
        db
    }

    fn output(&self, args: &[&str]) -> std::process::Output {
        Command::new(env!("CARGO_BIN_EXE_chausar"))
            .env_clear()
            .env("HOME", &self.0)
            .env("CHAUSAR_HOME", &self.0)
            .env("CODEX_HOME", self.0.join("codex"))
            .env("TOKIO_WORKER_THREADS", "2")
            .args(args)
            .output()
            .unwrap()
    }

    fn run(&self, args: &[&str], code: i32) {
        let out = self.output(args);
        assert_eq!(out.status.code(), Some(code), "{args:?}: {out:?}");
        if args != ["backup"] && args != ["start"] {
            assert!(out.stdout.is_empty() && out.stderr.is_empty(), "{out:?}");
        }
    }

    fn check(&self, code: i32) {
        let before = files(&self.0);
        self.run(&["database-check"], code);
        assert_eq!(files(&self.0), before);
    }
}

#[test]
fn healthy_and_busy_databases_never_offer_replacement() {
    let home = Home::new();
    home.check(5);
    let db = home.database();
    home.check(0);
    db.execute_batch("BEGIN EXCLUSIVE").unwrap();
    // Opening and closing the database in this process would release its POSIX locks.
    home.run(&["database-check"], 3);
    home.run(FRESH, 3);
    db.execute_batch("ROLLBACK").unwrap();
    home.check(0);
    home.run(FRESH, 5);
    home.run(RESTORE, 5);
    let lock = fs::File::open(home.0.join("engine.lock")).unwrap();
    lock.try_lock().unwrap();
    fs::write(home.0.join("engine.json"), "private metadata").unwrap();
    home.check(3);
    home.run(FRESH, 3);
    drop(lock);
    home.check(0);
}

#[test]
fn wal_checks_never_create_sidecars_or_ignore_unfinished_changes() {
    let home = Home::new();
    let db = home.database();
    fs::write(home.0.join("engine.lock"), "").unwrap();
    db.execute_batch("PRAGMA journal_mode=WAL; INSERT INTO private_synthetic VALUES('recent')").unwrap();
    home.check(0);
    drop(db);
    home.check(0);
    fs::write(home.0.join("chausar.sqlite-wal"), "pending").unwrap();
    home.check(6);
    home.run(FRESH, 5);
    fs::write(home.0.join("chausar.sqlite-journal"), "pending").unwrap();
    home.check(6);
}

#[test]
fn page_damage_with_a_valid_header_is_reported_and_a_verified_restore_keeps_the_original() {
    let home = Home::new();
    drop(home.database());
    fs::create_dir(home.0.join("files")).unwrap();
    let file = home.0.join("files/note");
    fs::write(&file, "backed up").unwrap();
    home.run(&["backup"], 0);
    fs::write(&file, "current").unwrap();
    let mut damaged = fs::read(home.0.join(DB)).unwrap();
    damaged[4096..8192].fill(0x5a);
    fs::write(home.0.join(DB), &damaged).unwrap();
    fs::write(home.0.join("engine.lock"), "").unwrap();
    home.run(&["start"], 4);
    home.check(4);
    let backup = fs::read_dir(home.0.join("backups")).unwrap().next().unwrap().unwrap().path();
    let good = fs::read(backup.join(DB)).unwrap();
    fs::write(backup.join(DB), "bad backup").unwrap();
    let before = files(&home.0);
    home.run(RESTORE, 9);
    assert_eq!(files(&home.0), before);
    fs::write(backup.join(DB), good).unwrap();
    let before = files(&backup);
    home.run(RESTORE, 0);
    home.check(0);
    assert_eq!(files(&backup), before);
    assert_eq!(fs::read_to_string(file).unwrap(), "backed up");
    let kept = fs::read_dir(home.0.join("replaced")).unwrap().next().unwrap().unwrap().path();
    assert_eq!(fs::read(kept.join(DB)).unwrap(), damaged);
    assert_eq!(fs::read_to_string(kept.join("files/note")).unwrap(), "current");
}

#[test]
fn a_missing_backup_never_falls_back_to_a_fresh_start() {
    let home = Home::new();
    let bytes = b"not a database";
    fs::write(home.0.join(DB), bytes).unwrap();
    home.check(7);
    home.run(RESTORE, 8);
    assert_eq!(fs::read(home.0.join(DB)).unwrap(), bytes);
    home.run(FRESH, 0);
    assert!(!home.0.join(DB).exists());
    let kept = fs::read_dir(home.0.join("damaged")).unwrap().next().unwrap().unwrap().path();
    assert_eq!(fs::read(kept.join(DB)).unwrap(), bytes);
}

#[cfg(unix)]
#[test]
fn links_are_never_inspected_or_moved() {
    let home = Home::new();
    let target = home.0.join("outside");
    fs::write(&target, "synthetic").unwrap();
    std::os::unix::fs::symlink(&target, home.0.join(DB)).unwrap();
    home.check(5);
    home.run(FRESH, 5);
    assert!(home.0.join(DB).is_symlink());
    assert_eq!(fs::read_to_string(target).unwrap(), "synthetic");
}

#[test]
fn an_unreadable_database_cannot_bypass_workspace_restore_checks() {
    let home = Home::new();
    drop(home.database());
    home.run(&["backup"], 0);
    fs::write(home.0.join("engine.lock"), "").unwrap();
    fs::write(home.0.join(DB), "synthetic private content").unwrap();
    let before = files(&home.0);
    home.check(7);
    home.run(RESTORE, 10);
    assert_eq!(files(&home.0), before);
}

#[test]
fn an_empty_existing_file_does_not_silently_initialize_a_new_home() {
    let home = Home::new();
    fs::write(home.0.join(DB), []).unwrap();
    home.run(&["start"], 4);
    home.check(7);
    assert_eq!(fs::metadata(home.0.join(DB)).unwrap().len(), 0);
}

impl Home {
    // Keep fixture order deterministic even when both copies are made in one millisecond.
    fn backup_at(&self, at: i64, text: &str) -> PathBuf {
        fs::create_dir_all(self.0.join("files")).unwrap();
        fs::write(self.0.join("files/note"), text).unwrap();
        self.run(&["backup"], 0);
        let newest = fs::read_dir(self.0.join("backups")).unwrap().flatten().map(|e| e.path()).max().unwrap();
        let copy = self.0.join(format!("backups/chausar-{at}"));
        fs::rename(newest, &copy).unwrap();
        let path = copy.join("manifest.json");
        let mut m: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        m["created_at"] = at.into();
        fs::write(path, m.to_string()).unwrap();
        copy
    }

    fn review(&self, args: &[&str]) -> serde_json::Value {
        let before = files(&self.0);
        let out = self.output(args);
        assert!(out.status.success(), "{out:?}");
        assert!(out.stderr.is_empty());
        let body = String::from_utf8(out.stdout).unwrap();
        for private in ["private", "profile-a", "schema", "manifest", "files/note"] {
            assert!(!body.contains(private), "{body}");
        }
        assert_eq!(files(&self.0), before);
        let result: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(result["review"].as_str().unwrap().len(), 64);
        result
    }

    fn damage(&self) -> Vec<u8> {
        fs::write(self.0.join("engine.lock"), "").unwrap();
        let mut bytes = fs::read(self.0.join(DB)).unwrap();
        bytes[4096..8192].fill(0x5a);
        fs::write(self.0.join(DB), &bytes).unwrap();
        self.run(&["start"], 4);
        assert!(!self.0.join("engine.json").exists());
        bytes
    }
}

#[test]
fn native_review_skips_broken_backups_and_restores_only_the_chosen_date() {
    let home = Home::new();
    drop(home.database());
    fs::write(home.0.join("key.json"), r#"{"check":"profile-a"}"#).unwrap();
    let older = home.backup_at(1_600_000_000_000, "first");
    home.backup_at(1_610_000_000_000, "second copy");
    let broken = home.backup_at(1_620_000_000_000, "third copy with damage");
    fs::write(broken.join("data/files/note"), "changed").unwrap();
    let original = home.damage();
    let summary = home.review(&["database-review"]);
    assert_eq!(summary["skipped"], true);
    assert_eq!(summary["at"], 1_610_000_000_000_i64);
    let choice = home.review(&["database-review", "--before", "1610000000000"]);
    assert_eq!(choice["at"], 1_600_000_000_000_i64);
    assert_eq!(choice["files"], 1);
    assert_eq!(choice["when"].as_str().unwrap().len(), 19);
    let review = choice["review"].as_str().unwrap();
    let args = &["database-replace", "--review", review, "--backup", "1600000000000"];
    let before = files(&home.0);
    home.run(&["database-replace", "--review", review, "--backup", "1610000000000"], 5);
    home.run(&["database-replace", "--review", review, "--fresh"], 5);
    let lock = fs::File::open(home.0.join("engine.lock")).unwrap();
    lock.try_lock().unwrap();
    home.run(args, 3);
    drop(lock);
    assert_eq!(files(&home.0), before);
    let manifest = older.join("manifest.json");
    let bytes = fs::read(&manifest).unwrap();
    let mut changed: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    changed["engine_version"] = "other".into();
    fs::write(&manifest, changed.to_string()).unwrap();
    home.run(args, 5);
    fs::write(manifest, bytes).unwrap();
    fs::write(home.0.join("key.json"), r#"{"check":"profile-b"}"#).unwrap();
    home.run(&["database-review"], 12);
    home.run(args, 12);
    fs::write(home.0.join("key.json"), r#"{"check":"profile-a"}"#).unwrap();
    let mut changed = original.clone();
    changed[4200] ^= 1;
    fs::write(home.0.join(DB), changed).unwrap();
    home.run(args, 5);
    fs::write(home.0.join(DB), &original).unwrap();
    assert_eq!(files(&home.0), before);
    let saved = files(&home.0.join("backups"));
    home.run(args, 0);
    home.check(0);
    assert_eq!(fs::read(home.0.join("files/note")).unwrap(), b"first");
    let kept = fs::read_dir(home.0.join("replaced")).unwrap().next().unwrap().unwrap().path();
    assert_eq!(fs::read(kept.join(DB)).unwrap(), original);
    assert_eq!(fs::read(kept.join("files/note")).unwrap(), b"third copy with damage");
    assert_eq!(files(&home.0.join("backups")), saved);
    home.run(args, 5);
}

#[test]
fn review_is_bound_to_one_home_and_never_assumes_a_missing_profile_matches() {
    let a = Home::new();
    let b = Home::new();
    for home in [&a, &b] {
        drop(home.database());
        home.backup_at(1_600_000_000_000, "note");
        home.damage();
        home.run(&["database-review"], 12);
    }
    let empty = a.review(&["database-review", "--fresh"]);
    let args = &["database-replace", "--review", empty["review"].as_str().unwrap(), "--fresh"];
    let before = files(&b.0);
    b.run(args, 5);
    assert_eq!(files(&b.0), before);
    let backups = files(&a.0.join("backups"));
    a.run(args, 0);
    assert!(!a.0.join(DB).exists());
    assert_eq!(files(&a.0.join("backups")), backups);
}

#[test]
fn startup_recovers_a_missing_original_before_checking_and_never_serves_damaged_data() {
    let home = Home::new();
    let kept = home.0.join("replaced/1234");
    fs::create_dir_all(&kept).unwrap();
    fs::write(kept.join(DB), "damaged original").unwrap();
    fs::write(home.0.join("chausar.sqlite.restoring"), "unfinished").unwrap();
    fs::write(home.0.join("damaged.json"), "{}").unwrap();
    let journal = home.0.join("restoring.json");
    fs::write(&journal, "invalid journal").unwrap();
    home.check(6);
    for _ in 0..2 {
        home.run(&["start"], 4);
        assert!(!home.0.join(DB).exists());
        assert!(!home.0.join("engine.json").exists());
        assert_eq!(fs::read(&journal).unwrap(), b"invalid journal");
    }
    let restore = |path: &Path| {
        fs::write(&journal, serde_json::json!({"from":"fixture","kept":path,"trees":[]}).to_string())
            .unwrap();
    };
    let other = Home::new();
    restore(&other.0.join("replaced/1234"));
    home.run(&["start"], 4);
    assert!(journal.exists());
    restore(&kept);
    home.run(&["start"], 4);
    assert_eq!(fs::read(home.0.join(DB)).unwrap(), b"damaged original");
    assert!(!journal.exists());
    assert!(!home.0.join("engine.json").exists());
    assert!(!home.0.join("owner.token").exists());
    home.check(7);
}

#[test]
fn malformed_pending_requests_stay_available_for_recovery_without_starting_services() {
    let home = Home::new();
    drop(home.database());
    fs::write(home.0.join("engine.lock"), "").unwrap();
    for invalid in ["broken", r#"{"from":"../foreign","before":"chausar-3","asked_at":1}"#] {
        fs::write(home.0.join("restore-request.json"), invalid).unwrap();
        let before = files(&home.0);
        home.check(6);
        home.run(&["start"], 4);
        assert_eq!(files(&home.0), before);
        assert!(!home.0.join("engine.json").exists());
    }
}
