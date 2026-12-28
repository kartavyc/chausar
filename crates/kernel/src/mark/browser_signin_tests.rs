use super::{FILE, Why, browser_signins, lineage, now_mark, put_back, read_file, sql_json, write};
use crate::saved_signins::Session;
use crate::vault::{clear_browser_saved_signins, remove_browser_saved_signins_prefix};
use crate::{Clock, Code, Error, Home, Kernel, Secret, testkit};
use rusqlite::types::ValueRef;
use serde_json::json;
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

const ENTRY: &str = "browser-saved-signin:776f726b:70726f66696c65:fixture";
const OTHER: &str = "browser-saved-signin:776f726b:6f74686572:fixture";
const PROVIDER: &str = "provider:fixture:key";
const FIXTURE: &str = "synthetic-rollback-fixture";

fn open(dir: &Path) -> Kernel {
    testkit::open(Home::new(dir), Clock::manual(testkit::START), vec![])
}

fn store(k: &Kernel, name: &str, value: &str) {
    k.db().write(|tx| k.vault().put(tx, name, &Secret::new(value))).unwrap();
}

fn close(k: Kernel) {
    assert!(k.db().close(Duration::from_secs(1)));
}

// Deliberately bypass the product backup API, which scrubs the synthetic records.
fn raw_copy(k: &Kernel, to: &Path) {
    assert!(k.db().checkpoint().unwrap());
    fs::copy(k.db().path(), to).unwrap();
}

#[test]
fn rollback_marks_cannot_preserve_or_restore_browser_signins() {
    let dir = tempfile::tempdir().unwrap();
    let k = open(dir.path());
    let fixture = Secret::new(FIXTURE);
    k.db()
        .write(|tx| {
            k.vault().put(tx, ENTRY, &fixture)?;
            k.vault().put(tx, PROVIDER, &fixture)
        })
        .unwrap();

    write(&k).unwrap();
    let current = read_file(&k, &k.home().root().join(FILE)).unwrap();
    assert_eq!(current.carried["secrets"].len(), 1);
    assert_eq!(current.carried["secrets"][0][0].1, json!({"t": PROVIDER}));
    let mut legacy = k.db().read(|c| now_mark(c, k.now())).unwrap();
    legacy.carried.get_mut("secrets").unwrap().push(vec![
        ("name".into(), json!({"t": ENTRY})),
        ("sealed".into(), sql_json(ValueRef::Blob(b"synthetic"))),
        ("updated_at".into(), json!({"i": k.now()})),
    ]);
    put_back(&k, Why::Behind, Some(&legacy), Some(&legacy), &[], &[], false).unwrap();
    assert!(k.vault().get(ENTRY).unwrap().is_none());
    assert!(k.vault().get(PROVIDER).unwrap().is_some());
}

#[test]
fn saved_signins_survive_restart_and_failed_mutations_without_events() {
    let dir = tempfile::tempdir().unwrap();
    let k = open(dir.path());
    let mark_path = dir.path().join(browser_signins::FILE);
    let seq = k.db().last_seq().unwrap();
    store(&k, ENTRY, FIXTURE);
    let generation = fs::read_to_string(&mark_path).unwrap();
    assert_eq!(uuid::Uuid::try_parse(&generation).unwrap().simple().to_string(), generation);
    store(&k, PROVIDER, FIXTURE);
    assert_eq!(fs::read_to_string(&mark_path).unwrap(), generation);

    let failed = k.db().write::<()>(|tx| {
        clear_browser_saved_signins(tx)?;
        Err(Error::internal("synthetic rollback"))
    });
    assert!(failed.is_err());
    // Prevent the atomic file replacement. SQLite must roll back the deletion.
    let blocker = mark_path.with_extension("tmp");
    fs::create_dir(&blocker).unwrap();
    assert!(k.db().write(|tx| Ok(clear_browser_saved_signins(tx)?)).is_err());
    fs::remove_dir(blocker).unwrap();
    assert_eq!(k.db().last_seq().unwrap(), seq);
    assert_eq!(fs::read_to_string(&mark_path).unwrap(), generation);
    close(k);

    let k = open(dir.path());
    assert_eq!(k.vault().get(ENTRY).unwrap().unwrap().expose(), FIXTURE);
    assert_eq!(k.db().last_seq().unwrap(), seq);
}

#[test]
fn lease_invalidation_after_the_mark_is_durable_rolls_back_the_write_and_mark() {
    for replacement in [false, true] {
        for invalidate in [Session::close, Session::expire] {
            let dir = tempfile::tempdir().unwrap();
            let k = open(dir.path());
            let file = dir.path().join(browser_signins::FILE);
            if replacement {
                store(&k, ENTRY, FIXTURE);
            }
            let previous = fs::read(&file).ok();
            let session = Session::new(Instant::now());
            let rejected = k.db().write_guarded(
                "fixture",
                |tx| {
                    assert!(session.live());
                    k.vault().put(tx, ENTRY, &Secret::new("synthetic pending write"))
                },
                || {
                    // The operation's transaction body finished and the next mark is on disk.
                    assert_ne!(Some(fs::read(&file).unwrap()), previous);
                    invalidate(&session);
                    session.at_commit(|| Ok(()))
                },
            );
            assert_eq!(rejected.unwrap_err().code, Code::Denied);
            assert_eq!(fs::read(&file).ok(), previous);
            assert!(!file.with_extension("tmp").exists());
            close(k);
            let reopened = open(dir.path());
            let saved = reopened.vault().get(ENTRY).unwrap();
            assert_eq!(saved.as_ref().map(Secret::expose), replacement.then_some(FIXTURE));
            close(reopened);
        }
    }
}

#[test]
fn a_sqlite_commit_refusal_preserves_the_previous_saved_signin_mark() {
    let dir = tempfile::tempdir().unwrap();
    let k = open(dir.path());
    store(&k, ENTRY, FIXTURE);
    let file = dir.path().join(browser_signins::FILE);
    let mark = fs::read(&file).unwrap();
    k.db().write(|tx| {
        tx.execute_batch(
            "CREATE TABLE fixture_parent (id INTEGER PRIMARY KEY);
             CREATE TABLE fixture_child (id INTEGER REFERENCES fixture_parent(id) DEFERRABLE INITIALLY DEFERRED);",
        )?;
        Ok(())
    }).unwrap();
    let rejected = k.db().write(|tx| {
        clear_browser_saved_signins(tx)?;
        tx.execute("INSERT INTO fixture_child VALUES (42)", [])?;
        Ok(())
    });
    assert!(rejected.is_err());
    assert_eq!(fs::read(&file).unwrap(), mark);
    close(k);
    let reopened = open(dir.path());
    assert_eq!(reopened.vault().get(ENTRY).unwrap().unwrap().expose(), FIXTURE);
    close(reopened);
}

#[test]
fn saved_signins_are_scrubbed_after_same_sequence_rollback() {
    for erasure in ["replacement", "entry", "profile", "workspace", "account"] {
        let dir = tempfile::tempdir().unwrap();
        let k = open(dir.path());
        store(&k, ENTRY, FIXTURE);
        store(&k, OTHER, FIXTURE);
        store(&k, PROVIDER, FIXTURE);
        let line = k.db().read(lineage).unwrap();
        let seq = k.db().last_seq().unwrap();
        let raw = dir.path().join("fixture.sqlite");
        raw_copy(&k, &raw);

        let mark_path = dir.path().join(browser_signins::FILE);
        let before = fs::read(&mark_path).unwrap();
        if erasure == "replacement" {
            store(&k, ENTRY, "synthetic replacement");
        } else {
            k.db()
                .write(|tx| {
                    let deleted = match erasure {
                        "entry" => remove_browser_saved_signins_prefix(tx, ENTRY)?,
                        "profile" => remove_browser_saved_signins_prefix(
                            tx,
                            "browser-saved-signin:776f726b:70726f66696c65:",
                        )?,
                        "workspace" => {
                            remove_browser_saved_signins_prefix(tx, "browser-saved-signin:776f726b:")?
                        }
                        "account" => clear_browser_saved_signins(tx)?,
                        _ => unreachable!(),
                    };
                    assert_eq!(deleted, if matches!(erasure, "workspace" | "account") { 2 } else { 1 });
                    Ok(())
                })
                .unwrap();
        }
        assert_ne!(fs::read(&mark_path).unwrap(), before, "{erasure}");
        assert_eq!(k.db().last_seq().unwrap(), seq, "{erasure}");
        close(k);

        let db_path = dir.path().join("chausar.sqlite");
        fs::copy(&raw, db_path).unwrap();
        let k = open(dir.path());
        assert_eq!(k.db().read(lineage).unwrap(), line, "{erasure}");
        assert_eq!(k.db().last_seq().unwrap(), seq, "{erasure}");
        assert!(k.vault().get(ENTRY).unwrap().is_none(), "{erasure}");
        assert!(k.vault().get(OTHER).unwrap().is_none(), "{erasure}");
        assert!(k.vault().get(PROVIDER).unwrap().is_some(), "{erasure}");
    }
}

#[test]
fn saved_signins_are_scrubbed_if_their_mark_or_database_generation_is_missing() {
    for missing_file in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let k = open(dir.path());
        store(&k, ENTRY, FIXTURE);
        store(&k, PROVIDER, FIXTURE);
        let seq = k.db().last_seq().unwrap();
        if missing_file {
            fs::remove_file(dir.path().join(browser_signins::FILE)).unwrap();
        } else {
            k.db()
                .write(|tx| {
                    tx.execute("DELETE FROM settings WHERE key=?", [browser_signins::GENERATION])?;
                    Ok(())
                })
                .unwrap();
        }
        close(k);

        let k = open(dir.path());
        assert_eq!(k.db().last_seq().unwrap(), seq);
        assert!(k.vault().get(ENTRY).unwrap().is_none());
        assert!(k.vault().get(PROVIDER).unwrap().is_some());
    }
}

#[test]
fn opening_a_scrubbed_snapshot_invalidates_the_previous_signin_generation() {
    let dir = tempfile::tempdir().unwrap();
    let k = open(dir.path());
    store(&k, ENTRY, FIXTURE);
    let raw = dir.path().join("raw.sqlite");
    let scrubbed = dir.path().join("scrubbed.sqlite");
    raw_copy(&k, &raw);
    k.db().backup_to(&scrubbed).unwrap();
    let db_path = k.db().path().to_path_buf();
    close(k);

    fs::copy(scrubbed, &db_path).unwrap();
    let k = open(dir.path());
    assert!(k.vault().get(ENTRY).unwrap().is_none());
    assert!(!dir.path().join(browser_signins::FILE).exists());
    close(k);

    fs::copy(raw, db_path).unwrap();
    let k = open(dir.path());
    assert!(k.vault().get(ENTRY).unwrap().is_none());
}
