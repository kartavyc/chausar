use super::*;
use crate::backup::{create, sha256_bytes};
use chausar_kernel::rusqlite::Connection;

struct Home {
    dir: PathBuf,
    /// Places of: a file version, an asset and its preview.
    version: String,
    asset: String,
    thumb: String,
}
impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
fn put(dir: &Path, tree: &str, body: &str) -> (String, String) {
    let sha = sha256_bytes(body.as_bytes());
    let rel = format!("{tree}/{}/{sha}", &sha[..2]);
    let p = dir.join(&rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, body).unwrap();
    (rel, sha)
}
fn sql(dir: &Path, sql: &str) {
    Connection::open(dir.join(DB)).unwrap().execute_batch(sql).unwrap();
}
/// The real tables of the two modules that keep objects.
fn home() -> Home {
    let dir = std::env::temp_dir().join(format!("chausar-objects-{}", chausar_kernel::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    sql(&dir, "CREATE TABLE schema_migrations(module TEXT, version INTEGER)");
    sql(&dir, include_str!("../../../../files/src/schema.sql"));
    sql(&dir, include_str!("../../../../content/src/schema.sql"));
    let (version, v) = put(&dir, "blobs", "first draft");
    let (asset, a) = put(&dir, "content/blobs", "picture");
    let (thumb, t) = put(&dir, "content/blobs", "preview");
    sql(
        &dir,
        &format!(
            "INSERT INTO files VALUES('file_1','ws_a','a.txt','a.txt','a.txt','text/plain',11,'{v}',1,'live','owner',0,0,0,NULL);
             INSERT INTO file_versions VALUES('file_1',1,'{v}',11,'a.txt','owner',NULL,0);
             INSERT INTO content_assets VALUES('asset_1','ws_a','image','p','image/png',7,'{a}',NULL,1,1,NULL,'[]','{{}}','{{}}','{{\"thumb\":\"{t}\"}}','active','owner',0,0);"
        ),
    );
    Home { dir, version, asset, thumb }
}

#[test]
fn missing_objects_are_previewed_then_brought_back_without_touching_anything_else() {
    let h = home();
    let b = create(&h.dir, None).unwrap();
    assert!(check(&h.dir, Scope::All).unwrap().sound());
    assert!(check_backup(&b.dir, Scope::All).unwrap().sound());
    // Work done after the backup stays.
    sql(&h.dir, "UPDATE content_assets SET name='renamed since'");
    for rel in [&h.version, &h.asset, &h.thumb] {
        std::fs::remove_file(h.dir.join(rel)).unwrap();
    }
    assert_eq!(check(&h.dir, Scope::All).unwrap().missing.len(), 3);
    assert_eq!(check(&h.dir, Scope::Files).unwrap().missing, std::slice::from_ref(&h.version));

    let plan = recover_missing(&h.dir, &b.dir, Scope::All, false).unwrap();
    assert_eq!(plan.recoverable.len(), 3);
    assert!(!plan.applied && !h.dir.join(&h.version).exists(), "a preview writes nothing");

    let done = recover_missing(&h.dir, &b.dir, Scope::Content, true).unwrap();
    assert_eq!(done.recoverable.len(), 2);
    assert!(!h.dir.join(&h.version).exists(), "outside the chosen store");
    recover_missing(&h.dir, &b.dir, Scope::All, true).unwrap();
    assert!(check(&h.dir, Scope::All).unwrap().sound());
    #[cfg(unix)]
    for rel in [&h.version, &h.asset, &h.thumb] {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(h.dir.join(rel)).unwrap().permissions().mode() & 0o077, 0);
    }
    let name: String = Connection::open(h.dir.join(DB))
        .unwrap()
        .query_row("SELECT name FROM content_assets", [], |r| r.get(0))
        .unwrap();
    assert_eq!(name, "renamed since");
    assert!(recover_missing(&h.dir, &b.dir, Scope::All, true).unwrap().recoverable.is_empty());
}

#[test]
fn a_damaged_object_stops_the_whole_recovery_and_is_never_replaced() {
    let h = home();
    let b = create(&h.dir, None).unwrap();
    std::fs::write(h.dir.join(&h.version), "something else").unwrap();
    std::fs::remove_file(h.dir.join(&h.asset)).unwrap();
    assert_eq!(check(&h.dir, Scope::All).unwrap().damaged, std::slice::from_ref(&h.version));
    let err = recover_missing(&h.dir, &b.dir, Scope::All, true).unwrap_err().to_string();
    assert!(err.contains(&h.version), "{err}");
    assert_eq!(std::fs::read_to_string(h.dir.join(&h.version)).unwrap(), "something else");
    assert!(!h.dir.join(&h.asset).exists(), "nothing at all was written");
}

#[test]
fn what_was_removed_since_the_backup_stays_removed() {
    let h = home();
    let b = create(&h.dir, None).unwrap();
    sql(&h.dir, "DELETE FROM file_versions; DELETE FROM files");
    std::fs::remove_file(h.dir.join(&h.version)).unwrap();
    let done = recover_missing(&h.dir, &b.dir, Scope::All, true).unwrap();
    assert!(done.recoverable.is_empty() && done.unavailable.is_empty());
    assert!(!h.dir.join(&h.version).exists());
}

#[test]
fn a_snapshot_keeps_its_objects_wanted() {
    let h = home();
    let v = h.version.rsplit('/').next().unwrap();
    sql(
        &h.dir,
        &format!(
            "DELETE FROM file_versions;
             INSERT INTO file_snapshots VALUES('snap_1','ws_a','s','','[{{\"sha256\":\"{v}\"}}]',1,11,'owner',0)"
        ),
    );
    assert_eq!(check(&h.dir, Scope::Files).unwrap().named, 1);
}

#[test]
fn a_backup_that_cannot_be_trusted_or_lacks_the_object_brings_nothing() {
    let h = home();
    std::fs::remove_file(h.dir.join(&h.asset)).unwrap();
    // Made after the loss: whole by its manifest, but it never had the object.
    let late = create(&h.dir, None).unwrap();
    assert_eq!(check_backup(&late.dir, Scope::All).unwrap().missing, std::slice::from_ref(&h.asset));
    let done = recover_missing(&h.dir, &late.dir, Scope::All, true).unwrap();
    assert_eq!(done.unavailable, std::slice::from_ref(&h.asset));

    std::fs::remove_file(h.dir.join(&h.version)).unwrap();
    std::fs::write(late.dir.join(files::DATA).join(&h.thumb), "changed").unwrap();
    let err = recover_missing(&h.dir, &late.dir, Scope::All, true).unwrap_err().to_string();
    assert!(err.contains("has changed"), "{err}");
    assert!(!h.dir.join(&h.version).exists());
}

#[test]
fn a_running_engine_or_an_unfinished_restore_refuses_writing() {
    let h = home();
    let b = create(&h.dir, None).unwrap();
    std::fs::remove_file(h.dir.join(&h.version)).unwrap();
    let engine = crate::daemon::lock(&h.dir).unwrap();
    let err = recover_missing(&h.dir, &b.dir, Scope::All, true).unwrap_err().to_string();
    assert!(err.contains("engine is running"), "{err}");
    drop(engine);
    std::fs::write(h.dir.join(RESTORING), "{}").unwrap();
    let err = recover_missing(&h.dir, &b.dir, Scope::All, true).unwrap_err().to_string();
    assert!(err.contains("restore was stopped"), "{err}");
    assert!(!h.dir.join(&h.version).exists());
}

#[cfg(unix)]
#[test]
fn a_link_in_the_way_is_never_written_through() {
    let h = home();
    let b = create(&h.dir, None).unwrap();
    let outside = h.dir.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let bucket = h.dir.join(&h.version).parent().unwrap().to_path_buf();
    std::fs::remove_dir_all(&bucket).unwrap();
    std::os::unix::fs::symlink(&outside, &bucket).unwrap();
    assert_eq!(check(&h.dir, Scope::Files).unwrap().blocked, std::slice::from_ref(&h.version));
    assert!(recover_missing(&h.dir, &b.dir, Scope::Files, true).is_err());
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
}

#[test]
fn a_name_that_is_not_a_hash_never_becomes_a_path() {
    let h = home();
    sql(&h.dir, "UPDATE file_versions SET sha256='../../engine.key'");
    assert!(check(&h.dir, Scope::Files).unwrap_err().to_string().contains("not a content hash"));
}
