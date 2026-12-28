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
