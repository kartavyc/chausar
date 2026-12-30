use super::{DB, create, open_ro, recover, restore, restore_until, sha256_file, verify};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Clock, Home, Kernel, testkit};
use std::path::Path;
use std::time::Duration;

const NAME: &str = "browser-saved-signin:776f726b:70726f66696c65:fixture";
const CONTROL: &str = "browser-saved-signin-other:fixture";
const MARKER: &[u8] = b"synthetic-browser-seal-for-backup-testing";

fn setup() -> (Home, Kernel) {
    let dir = testkit::temp_home();
    let k = testkit::open(dir.clone(), Clock::manual(testkit::START), vec![]);
    k.db()
        .write(|tx| {
            add_signin(tx)?;
            tx.execute("INSERT INTO secrets VALUES (?,X'00',1)", [CONTROL])?;
            Ok(())
        })
        .unwrap();
    (dir, k)
}

fn add_signin(db: &Connection) -> chausar_kernel::rusqlite::Result<()> {
    // The large stand-in value spans overflow pages. No actual login is used.
    db.execute("INSERT INTO secrets VALUES (?,?,1)", params![NAME, MARKER.repeat(400)])?;
    Ok(())
}

fn has(path: &Path, key: &str) -> bool {
    open_ro(path)
        .unwrap()
        .query_row("SELECT EXISTS(SELECT 1 FROM secrets WHERE name=?)", [key], |row| row.get(0))
        .unwrap()
}

fn check_clean(path: &Path) {
    assert!(!has(path, NAME));
    assert!(has(path, CONTROL));
    let bytes = std::fs::read(path).unwrap();
    for excluded in [NAME.as_bytes(), MARKER] {
        assert!(!bytes.windows(excluded.len()).any(|window| window == excluded));
    }
}

#[test]
fn running_and_offline_backups_exclude_browser_signins_and_their_sealed_bytes() {
    for running in [true, false] {
        let (dir, k) = setup();
        if !running {
            assert!(k.db().close(Duration::from_secs(5)));
        }
        let backup = create(dir.root(), running.then_some(&k)).unwrap();
        check_clean(&backup.dir.join(DB));
        verify(&backup.dir).unwrap();
        assert!(has(&dir.root().join(DB), NAME), "the live sign-in is untouched");
        if running {
            assert!(k.db().close(Duration::from_secs(5)));
        }
        std::fs::remove_dir_all(dir.root()).unwrap();
    }
}

#[test]
fn legacy_restore_and_interrupted_completion_strip_browser_signins() {
    for interrupted in [false, true] {
        let (dir, k) = setup();
        let home = dir.root();
        let backup = create(home, Some(&k)).unwrap();
        assert!(k.db().close(Duration::from_secs(5)));
        let source = backup.dir.join(DB);
        let mut legacy = verify(&backup.dir).unwrap();
        add_signin(&Connection::open(&source).unwrap()).unwrap();
        legacy.bytes = std::fs::metadata(&source).unwrap().len();
        legacy.sha256 = sha256_file(&source).unwrap();
        std::fs::write(backup.dir.join("manifest.json"), serde_json::to_vec(&legacy).unwrap()).unwrap();

        let kept = if interrupted {
            let kept = restore_until(home, &backup.dir, 6).unwrap();
            // Emulate a pre-filter build interrupted after installing the legacy copy.
            std::fs::copy(&source, home.join(DB)).unwrap();
            assert!(has(&home.join(DB), NAME));
            assert_eq!(recover(home).unwrap(), Some(true));
            kept
        } else {
            restore(home, &backup.dir).unwrap()
        };
        check_clean(&home.join(DB));
        check_clean(&kept.join(DB));
        assert!(has(&source, NAME));
        verify(&backup.dir).unwrap();
        std::fs::remove_dir_all(home).unwrap();
    }
}

fn add_editor_state(db: &Connection) {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS inbox_mail_recovery(id TEXT PRIMARY KEY);
         INSERT INTO inbox_mail_recovery VALUES('private-editor');
         INSERT INTO secrets VALUES('mail-reply:edit',X'ABCDEF',1);
         INSERT INTO settings VALUES('account:primary-pool:agent','previous-choice',1);",
    )
    .unwrap();
}

fn editor_state(path: &Path) -> (i64, i64, i64, i64, i64) {
    open_ro(path)
        .unwrap()
        .query_row(
            "SELECT (SELECT COUNT(*) FROM inbox_mail_recovery),
                (SELECT COUNT(*) FROM secrets WHERE name='mail-reply:edit'),
                (SELECT COUNT(*) FROM settings WHERE key='account:primary-pool:agent'),
                (SELECT COUNT(*) FROM secrets WHERE name='mail-reply-other:keep'),
                (SELECT COUNT(*) FROM settings WHERE key='account:primary-pool-other:keep')",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap()
}

#[test]
fn an_explicit_restore_never_revives_the_editor_or_pool_even_with_no_new_events() {
    let live = (1, 1, 1, 1, 1);
    let clean = (0, 0, 0, 1, 1);
    for interrupted in [false, true] {
        let (dir, k) = setup();
        let home = dir.root();
        let db = home.join(DB);
        k.db()
            .write(|tx| {
                tx.execute_batch(
                    "INSERT INTO secrets VALUES('mail-reply-other:keep',X'00',1);
             INSERT INTO settings VALUES('account:primary-pool-other:keep','keep',1);",
                )?;
                add_editor_state(tx);
                Ok(())
            })
            .unwrap();
        let backup = create(home, Some(&k)).unwrap();
        assert!(k.db().close(Duration::from_secs(5)));
        let source = backup.dir.join(DB);
        assert_eq!(editor_state(&source), clean);
        assert_eq!(editor_state(&db), live);
        // Recreate an older backup and discard the reply locally. Neither
        // operation changes the event high water mark or lineage.
        let mut legacy = verify(&backup.dir).unwrap();
        add_editor_state(&Connection::open(&source).unwrap());
        legacy.bytes = std::fs::metadata(&source).unwrap().len();
        legacy.sha256 = sha256_file(&source).unwrap();
        std::fs::write(backup.dir.join("manifest.json"), serde_json::to_vec(&legacy).unwrap()).unwrap();
        Connection::open(&db)
            .unwrap()
            .execute_batch(
                "DELETE FROM inbox_mail_recovery; DELETE FROM secrets WHERE name='mail-reply:edit';",
            )
            .unwrap();
        let kept = if interrupted {
            let kept = restore_until(home, &backup.dir, 6).unwrap();
            std::fs::copy(&source, &db).unwrap();
            assert_eq!(recover(home).unwrap(), Some(true));
            kept
        } else {
            restore(home, &backup.dir).unwrap()
        };
        assert_eq!(editor_state(&db), clean);
        assert_eq!(editor_state(&kept.join(DB)), clean);
        assert_eq!(editor_state(&source), live);
        verify(&backup.dir).unwrap();
        std::fs::remove_dir_all(home).unwrap();
    }
}
