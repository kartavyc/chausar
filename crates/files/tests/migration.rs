//! Upgrading the search index: a home made before Indic vowel signs counted as part of words keeps
//! everything it had indexed, and Hindi search then finds whole words.

use chausar_files::FilesModule;
use chausar_kernel::{Clock, Kernel, Migration, Module, Result, Setup, testkit};
use serde_json::{Value, json};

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
    async fn start(&self, k: &Kernel) -> Result<()> {
        self.0.start(k).await
    }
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
    call(&k, "files.write", json!({"path": "ग्राहक/आशा ट्रेडर्स.txt", "text": "सोमवार को आशा ट्रेडर्स से मिलना।"}))
        .await;
    call(&k, "files.write", json!({"path": "Notes/brief.txt", "text": "Wedding photography in Pune"})).await;
    call(&k, "files.write", json!({"path": "आशा.md", "text": "नमस्ते दुनिया"})).await;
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
    assert_eq!(version(&k), 4);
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
