//! The real queue and manual clock. A directory in place of a blob fails even as root.
use chausar_files::{FilesModule, Store};
use chausar_kernel::{Clock, Kernel, MINUTE, testkit};
use std::fs;
use std::path::PathBuf;

fn jobs(k: &Kernel, state: &str, attempts: u32) -> u32 {
    k.db()
        .read(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM jobs WHERE kind='files.cleanup'
             AND workspace_id IS NULL AND state=? AND attempts=?",
                (state, attempts),
                |r| r.get(0),
            )?)
        })
        .unwrap()
}

fn trash(store: &Store, ws: &str, name: &str, bytes: &[u8]) -> (String, PathBuf) {
    let path = format!("Attachments/{name}.bin");
    let file = store.write("owner", ws, &path, bytes, Default::default()).unwrap();
    store.remove("owner", ws, &path).unwrap();
    (file.id, store.blob_path(&file.sha256).unwrap())
}

#[tokio::test]
async fn failed_removals_retry_after_restart_and_recheck_new_references_and_replacements() {
    let home = testkit::temp_home();
    let clock = Clock::manual(testkit::START);
    let open = || testkit::open(home.clone(), clock.clone(), vec![Box::new(FilesModule::default())]);
    let k = open();
    let store = Store::new(k.clone());
    let ws = testkit::first_workspace(&k);
    let (_, orphan) = trash(&store, &ws, "gone", b"unused");
    let (_, reused) = trash(&store, &ws, "again", b"reused");
    let (_, replaced) = trash(&store, &ws, "edited", b"before");
    assert_eq!(store.empty_trash("owner", &ws, &|_, _| Ok(())).unwrap(), 3);
    assert_eq!(jobs(&k, "queued", 0), 3);
    for path in [&orphan, &reused, &replaced] {
        fs::rename(path, path.with_extension("held")).unwrap();
        fs::create_dir(path).unwrap();
    }
    k.start().await.unwrap();
    testkit::eventually("three failed deletes backed off", || jobs(&k, "queued", 1) == 3).await;
    k.shutdown().await;
    drop(store);
    drop(k);

    for path in [&orphan, &reused, &replaced] {
        fs::remove_dir(path).unwrap();
        fs::rename(path.with_extension("held"), path).unwrap();
    }
    fs::write(&replaced, b"edited").unwrap();
    clock.advance(MINUTE);
    let k = open();
    let store = Store::new(k.clone());
    let file = store.write("owner", &ws, "kept.bin", b"reused", Default::default()).unwrap();
    k.start().await.unwrap();
    testkit::eventually("recovered journal complete", || jobs(&k, "done", 2) == 3).await;
    assert!(!orphan.exists());
    assert_eq!(fs::read(replaced).unwrap(), b"edited");
    assert_eq!(fs::read(reused).unwrap(), b"reused");
    assert_eq!(store.read_bytes(&ws, &file, Some(1), 20).unwrap(), b"reused");
    k.shutdown().await;
}

#[tokio::test]
async fn purge_keeps_shared_versions_and_snapshots_and_rolls_back_the_queue_with_the_file() {
    let k = testkit::open(
        testkit::temp_home(),
        Clock::manual(testkit::START),
        vec![Box::new(FilesModule::default())],
    );
    let ws = testkit::first_workspace(&k);
    let store = Store::new(k.clone());
    let path = "Attachments/first.bin";
    let first = store.write("owner", &ws, path, b"snapshot", Default::default()).unwrap();
    store.snapshot("owner", &ws, "Attachments", None).unwrap();
    store.write("owner", &ws, path, b"shared", Default::default()).unwrap();
    let sibling = store.write("owner", &ws, "another.bin", b"shared", Default::default()).unwrap();
    store.remove("owner", &ws, path).unwrap();
    store.purge("owner", &ws, &first.id).unwrap();
    assert_eq!(jobs(&k, "queued", 0), 0);
    let (id, blob) = trash(&store, &ws, "fail", b"one copy");
    // A failed queue insertion must abort the purge itself.
    k.db()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER block_cleanup BEFORE INSERT ON jobs
            WHEN NEW.kind='files.cleanup' BEGIN SELECT RAISE(ABORT,'fixture'); END;",
            )?;
            Ok(())
        })
        .unwrap();
    assert!(store.purge("owner", &ws, &id).is_err());
    assert_eq!(store.versions(&ws, &id).unwrap().len(), 1);
    assert_eq!(fs::read(&blob).unwrap(), b"one copy");
    k.db()
        .write(|tx| {
            tx.execute_batch("DROP TRIGGER block_cleanup")?;
            Ok(())
        })
        .unwrap();
    store.purge("owner", &ws, &id).unwrap();
    k.start().await.unwrap();
    testkit::eventually("only the unshared revision is removed", || jobs(&k, "done", 1) == 1).await;
    assert!(!blob.exists());
    assert_eq!(fs::read(store.blob_path(&first.sha256).unwrap()).unwrap(), b"snapshot");
    assert_eq!(store.read_bytes(&ws, &sibling, Some(1), 20).unwrap(), b"shared");
    k.shutdown().await;
}

#[cfg(unix)]
#[tokio::test]
async fn cleanup_refuses_a_redirected_bucket_even_if_the_target_has_the_expected_bytes() {
    let k = testkit::open(
        testkit::temp_home(),
        Clock::manual(testkit::START),
        vec![Box::new(FilesModule::default())],
    );
    let ws = testkit::first_workspace(&k);
    let store = Store::new(k.clone());
    let (id, blob) = trash(&store, &ws, "redirect", b"keep me");
    store.purge("owner", &ws, &id).unwrap();
    let bucket = blob.parent().unwrap();
    let other = k.home().root().join("elsewhere");
    fs::rename(bucket, &other).unwrap();
    std::os::unix::fs::symlink(&other, bucket).unwrap();
    k.start().await.unwrap();
    testkit::eventually("refuse redirected bucket", || jobs(&k, "queued", 1) == 1).await;
    assert_eq!(fs::read(other.join(blob.file_name().unwrap())).unwrap(), b"keep me");
    k.shutdown().await;
}
