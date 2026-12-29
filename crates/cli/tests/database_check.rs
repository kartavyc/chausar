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

    fn run(&self, args: &[&str], code: i32) {
        let out = Command::new(env!("CARGO_BIN_EXE_chausar"))
            .env_clear()
            .env("HOME", &self.0)
            .env("CHAUSAR_HOME", &self.0)
            .env("CODEX_HOME", self.0.join("codex"))
            .env("TOKIO_WORKER_THREADS", "2")
            .args(args)
            .output()
            .unwrap();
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
