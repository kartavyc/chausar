//! Upgrading the search index: a home made before Indic vowel signs counted as part of words keeps
//! everything it had indexed, and Hindi search then finds whole words.

use chausar_files::{FilesModule, Store};
use chausar_kernel::{Clock, Kernel, Migration, Module, Result, Setup, testkit};
use rusqlite::params;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// The files module as it shipped before the second migration.
#[derive(Default)]
struct FirstRelease(FilesModule);
#[async_trait::async_trait]
impl Module for FirstRelease {
    fn name(&self) -> &'static str {
        "files"
    }
    fn migrations(&self) -> Vec<Migration> {
        self.0.migrations().into_iter().filter(|m| m.version == 1).collect()
    }
    fn register(&self, s: &mut Setup) {
        self.0.register(s)
    }
}

// Seed the shipped layout directly. The current writer uses upload receipts,
// which did not exist in version 1. Never run today's file watcher while seeding.
fn seed_v1(k: &Kernel, id: &str, path: &str, body: &str) -> Result<()> {
    let ws = testkit::first_workspace(k);
    let store = Store::new(k.clone());
    let sha = hex::encode(Sha256::digest(body.as_bytes()));
    let disk = store.ws_dir(&ws)?.join(path);
    let blob = store.blob_path(&sha)?;
    for file in [&blob, &disk] {
        std::fs::create_dir_all(file.parent().unwrap())?;
        std::fs::write(file, body)?;
    }
    let name = path.rsplit('/').next().unwrap();
    k.db().write(|tx| {
        tx.execute(
            "INSERT INTO files(id,workspace_id,path,key,name,mime,size,sha256,version,state,by,mtime,created_at,updated_at)
             VALUES(?1,?2,?3,?4,?5,'text/plain',?6,?7,1,'live','owner',?8,?8,?8)",
            params![id, ws, path, path.to_lowercase(), name, body.len() as i64, sha, k.now()],
        )?;
        tx.execute(
            "INSERT INTO file_versions(file_id,version,sha256,size,path,by,at) VALUES(?,1,?,?,?,'owner',?)",
            params![id,sha,body.len() as i64,path,k.now()],
        )?;
        tx.execute("INSERT INTO files_fts(file_id,workspace_id,path,body) VALUES(?,?,?,?)", params![id,ws,path,body])?;
        Ok(())
    })
}

async fn call(k: &Kernel, op: &str, input: Value) -> Value {
    testkit::owner(k).call(op, input).await.unwrap()
}
fn indexed(k: &Kernel) -> Vec<(String, String, String)> {
    k.db()
        .read(|c| {
            let mut q = c.prepare("SELECT file_id, path, body FROM files_fts ORDER BY file_id")?;
            Ok(q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?)
        })
        .unwrap()
}

#[tokio::test]
async fn upgrade_keeps_the_index_and_fixes_hindi_words() {
    let home = testkit::temp_home();
    let clock = Clock::manual(testkit::START);

    // A version 1 home with Hindi names and contents, and some English.
    let k = testkit::open(home.clone(), clock.clone(), vec![Box::new(FirstRelease::default())]);
    k.start().await.unwrap();
    let version = |k: &Kernel| -> i64 {
        k.db()
            .read(|c| {
                Ok(c.query_row("SELECT max(version) FROM schema_migrations WHERE module='files'", [], |r| {
                    r.get(0)
                })?)
            })
            .unwrap()
    };
    assert_eq!(version(&k), 1);
    let files = [
        ("original_1", "ग्राहक/आशा ट्रेडर्स.txt", "सोमवार को आशा ट्रेडर्स से मिलना।"),
        ("original_2", "Notes/brief.txt", "Wedding photography in Pune"),
        ("original_3", "आशा.md", "नमस्ते दुनिया"),
    ];
    for (id, path, body) in files {
        seed_v1(&k, id, path, body).unwrap();
    }
    let before = indexed(&k);
    assert_eq!(before.len(), 3);
    // The old tokenizer cuts the vowel sign off, which is what the upgrade fixes.
    let old = call(&k, "files.search", json!({"query": "आशा"})).await;
    assert!(!old.to_string().contains("[आशा]"), "{old}");
    k.shutdown().await;
    drop(k);

    // The same home with the current module.
    let k = testkit::open(home, clock, vec![Box::new(FilesModule::default())]);
    k.start().await.unwrap();
    assert_eq!(version(&k), 6);
    let store = Store::new(k.clone());
    let ws = testkit::first_workspace(&k);
    for (id, path, body) in files {
        let file = store.get(&ws, id).unwrap();
        assert_eq!(file.path, path);
        assert_eq!(store.read_bytes(&ws, &file, Some(1), 4096).unwrap(), body.as_bytes());
    }
    let receipts = k
        .db()
        .read(|db| {
            Ok(db.query_row("SELECT count(*) FROM files WHERE upload_key IS NOT NULL", [], |r| {
                r.get::<_, i64>(0)
            })?)
        })
        .unwrap();
    assert_eq!(receipts, 0, "old files must not claim a new upload receipt");
    assert_eq!(indexed(&k), before, "nothing indexed before is lost");

    let hits = call(&k, "files.search", json!({"query": "आशा"})).await;
    let paths: Vec<&str> =
        hits.as_array().unwrap().iter().map(|h| h["file"]["path"].as_str().unwrap()).collect();
    assert!(paths.contains(&"ग्राहक/आशा ट्रेडर्स.txt"), "{hits}");
    assert!(paths.contains(&"आशा.md"), "found by its name: {hits}");
    assert!(hits.to_string().contains("[आशा]"), "{hits}");
    let english = call(&k, "files.search", json!({"query": "photography"})).await;
    assert_eq!(english[0]["file"]["path"], "Notes/brief.txt");
    // New writes land in the new index too.
    call(&k, "files.write", json!({"path": "नया.txt", "text": "मिलना ज़रूरी है"})).await;
    let new = call(&k, "files.search", json!({"query": "मिलना"})).await;
    assert_eq!(new.as_array().unwrap().len(), 2, "{new}");
    k.shutdown().await;
}
