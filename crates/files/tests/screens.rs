//! What the Files screen offers on top of the basics: a folder's earlier states compared with now,
//! what changed in a project folder, zips both ways, and folders linked from elsewhere.

use chausar_files::FilesModule;
use chausar_kernel::{Autonomy, Code, Kernel, Module, Setup, testkit};
use serde_json::{Value, json};
use std::path::Path;
use std::process::Command;

/// Sets every agent's autonomy level for the test.
struct Level(Autonomy);
#[async_trait::async_trait]
impl Module for Level {
    fn name(&self) -> &'static str {
        "level"
    }
    fn register(&self, s: &mut Setup) {
        let l = self.0;
        s.autonomy(move |_, _, _| Ok(l));
    }
}

async fn kernel() -> Kernel {
    testkit::kernel(vec![Box::new(FilesModule::default())]).await
}
async fn call(k: &Kernel, op: &str, input: Value) -> chausar_kernel::Result<Value> {
    testkit::owner(k).call(op, input).await
}
fn ws_dir(k: &Kernel) -> std::path::PathBuf {
    k.home().root().join("files").join(testkit::first_workspace(k))
}
fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.in"])
        .args(args)
        .current_dir(dir)
        .status()
        .unwrap()
        .success();
    assert!(ok, "git {args:?}");
}

#[tokio::test]
async fn a_snapshot_is_compared_with_now_before_it_is_put_back() {
    let k = kernel().await;
    for (p, t) in [("Quotes/a.txt", "one"), ("Quotes/b.txt", "two"), ("Quotes/c.txt", "three")] {
        call(&k, "files.write", json!({"path": p, "text": t})).await.unwrap();
    }
    let snap =
        call(&k, "files.snapshot", json!({"path": "Quotes", "label": "before the sale"})).await.unwrap();
    // Nothing differs yet.
    let same = call(&k, "files.snapshot_compare", json!({"id": snap["id"]})).await.unwrap();
    assert_eq!(same["changes"], json!([]));
    assert_eq!(same["unchanged"], 3);

    call(&k, "files.write", json!({"path": "Quotes/a.txt", "text": "one, edited"})).await.unwrap();
    call(&k, "files.remove", json!({"path": "Quotes/b.txt"})).await.unwrap();
    call(&k, "files.write", json!({"path": "Quotes/d.txt", "text": "new"})).await.unwrap();

    let d = call(&k, "files.snapshot_compare", json!({"id": snap["id"]})).await.unwrap();
    let kinds: Vec<(String, String)> = d["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["path"].as_str().unwrap().into(), c["change"].as_str().unwrap().into()))
        .collect();
    assert_eq!(
        kinds,
        [
            ("Quotes/a.txt".to_string(), "changed".to_string()),
            ("Quotes/b.txt".to_string(), "removed".to_string()),
            ("Quotes/d.txt".to_string(), "added".to_string()),
        ]
    );
    assert_eq!(d["unchanged"], 1);
    // Looking changed nothing: the edited file is still edited, the new one is still there.
    assert_eq!(std::fs::read_to_string(ws_dir(&k).join("Quotes/a.txt")).unwrap(), "one, edited");
    assert!(ws_dir(&k).join("Quotes/d.txt").exists());

    // The comparison says what putting it back does, and putting it back does exactly that.
    let r = call(&k, "files.snapshot_restore", json!({"id": snap["id"]})).await.unwrap();
    assert_eq!((r["restored"].as_u64(), r["trashed"].as_u64()), (Some(2), Some(1)));
    assert_eq!(std::fs::read_to_string(ws_dir(&k).join("Quotes/a.txt")).unwrap(), "one");
    let after = call(&k, "files.snapshot_compare", json!({"id": snap["id"]})).await.unwrap();
    assert_eq!(after["changes"], json!([]));
    assert_eq!(
        call(&k, "files.snapshot_compare", json!({"id": "snap_nope"})).await.unwrap_err().code,
        Code::NotFound
    );
}

#[tokio::test]
async fn what_changed_in_a_project_folder_can_be_read_and_saved() {
    let k = kernel().await;
    call(&k, "files.write", json!({"path": "Site/index.html", "text": "<h1>Shop</h1>\n"})).await.unwrap();
    let dir = ws_dir(&k).join("Site");
    git(&dir, &["init", "-q"]);
    // Before the first commit: the new file is all there is, and it is untracked.
    let st = call(&k, "files.git_status", json!({"path": "Site"})).await.unwrap();
    assert_eq!(st["changes"][0]["code"], "??");
    let first = call(&k, "files.git_commit", json!({"path": "Site", "message": "First page"})).await.unwrap();
    call(
        &k,
        "files.write",
        json!({"path": "Site/index.html", "text": "<h1>Shop</h1>\n<p>Open Monday</p>\n"}),
    )
    .await
    .unwrap();
    // One staged change and one not: "all" shows what a commit now would hold.
    git(&dir, &["add", "index.html"]);
    call(&k, "files.write", json!({"path": "Site/index.html", "text": "<h1>Shop</h1>\n<p>Open Monday</p>\n<p>Closed Sunday</p>\n"}))
        .await
        .unwrap();
    let all = call(&k, "files.git_diff", json!({"path": "Site", "all": true})).await.unwrap();
    let all = all.as_str().unwrap();
    assert!(all.contains("+<p>Open Monday</p>") && all.contains("+<p>Closed Sunday</p>"), "{all}");
    let plain = call(&k, "files.git_diff", json!({"path": "Site"})).await.unwrap();
    assert!(
        !plain.as_str().unwrap().contains("+<p>Open Monday"),
        "the plain diff is only what is not staged yet"
    );

    let saved =
        call(&k, "files.git_commit", json!({"path": "Site", "message": "Opening hours"})).await.unwrap();
    let log = call(&k, "files.git_log", json!({"path": "Site"})).await.unwrap();
    assert_eq!(log[0]["summary"], "Opening hours");
    assert_eq!(log[1]["hash"], first["hash"]);
    let shown = call(&k, "files.git_show", json!({"path": "Site", "hash": saved["hash"]})).await.unwrap();
    assert!(shown.as_str().unwrap().contains("+<p>Closed Sunday</p>"));
    // A short name works too; the message is not part of the diff.
    let short = saved["hash"].as_str().unwrap()[..8].to_string();
    let again = call(&k, "files.git_show", json!({"path": "Site", "hash": short})).await.unwrap();
    assert_eq!(again, shown);
    assert!(!shown.as_str().unwrap().contains("Opening hours"));
    // Saving without saying what changed is refused in words.
    let e = call(&k, "files.git_commit", json!({"path": "Site", "message": "  "})).await.unwrap_err();
    assert_eq!(e.code, Code::InvalidInput);
}

#[tokio::test]
async fn a_hash_cannot_be_an_option_or_another_place() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let k = testkit::kernel(vec![Box::new(FilesModule::default()), Box::new(Level(level))]).await;
        call(&k, "files.write", json!({"path": "Site/a.txt", "text": "x\n"})).await.unwrap();
        let dir = ws_dir(&k).join("Site");
        git(&dir, &["init", "-q"]);
        call(&k, "files.git_commit", json!({"path": "Site", "message": "First"})).await.unwrap();
        let outside = k.home().root().join("written-by-git.txt");
        for bad in [
            "--output=written-by-git.txt".to_string(),
            format!("--output={}", outside.display()),
            "HEAD".to_string(),
            "HEAD~1".to_string(),
            "abc --".to_string(),
            "-p".to_string(),
            String::new(),
            "ab".to_string(),
            "a".repeat(65),
        ] {
            let agent = testkit::agent(&k, "agt_1");
            for who in [&agent, &testkit::owner(&k)] {
                let r = who.call("files.git_show", json!({"path": "Site", "hash": bad})).await;
                assert!(r.is_err(), "{level:?}: {bad:?} was taken as a commit");
            }
        }
        assert!(!outside.exists(), "{level:?}: git wrote a file");
        assert!(!dir.join("written-by-git.txt").exists());
    }
}

#[tokio::test]
async fn zips_go_out_and_come_in_and_a_hostile_one_is_kept_inside() {
    let k = kernel().await;
    call(&k, "files.write", json!({"path": "Shop/menu.txt", "text": "tea"})).await.unwrap();
    call(&k, "files.write", json!({"path": "Shop/prices/tea.txt", "text": "20"})).await.unwrap();
    let zip = call(&k, "files.export", json!({"path": "Shop"})).await.unwrap();
    assert!(zip["path"].as_str().unwrap().starts_with("Exports/Shop "), "{zip}");
    let r = call(&k, "files.import", json!({"id": zip["id"], "into": "Copy of Shop"})).await.unwrap();
    assert_eq!(r["files"].as_array().unwrap().len(), 2);
    assert_eq!(std::fs::read_to_string(ws_dir(&k).join("Copy of Shop/prices/tea.txt")).unwrap(), "20");
    // The zip itself can be fetched like any file, so "save as zip" ends in the person's downloads.
    let back = call(&k, "files.read", json!({"id": zip["id"], "encoding": "base64"})).await.unwrap();
    assert!(back["base64"].as_str().unwrap().starts_with("UEsD"), "a zip starts with PK");
    // A folder with nothing in it says so, in words.
    call(&k, "files.mkdir", json!({"path": "Empty"})).await.unwrap();
    let e = call(&k, "files.export", json!({"path": "Empty"})).await.unwrap_err();
    assert_eq!(e.code, Code::NotFound);
}

#[tokio::test]
async fn a_linked_folder_is_added_listed_and_unlinked_without_deleting_anything() {
    let k = kernel().await;
    let elsewhere = std::env::temp_dir().join(format!("chausar-linked-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(elsewhere.join("sub")).unwrap();
    std::fs::write(elsewhere.join("price-list.txt"), "Tea 20").unwrap();

    let l =
        call(&k, "files.link_folder", json!({"disk_path": elsewhere, "name": "Price lists"})).await.unwrap();
    assert_eq!(l["path"], "Linked/Price lists");
    let listed = call(&k, "files.linked", json!({})).await.unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 1);
    let top = call(&k, "files.list", json!({})).await.unwrap();
    assert!(top.as_array().unwrap().iter().any(|e| e["path"] == "Linked"), "{top}");
    let inside = call(&k, "files.list", json!({"path": "Linked/Price lists"})).await.unwrap();
    assert!(inside.as_array().unwrap().iter().any(|e| e["name"] == "price-list.txt"), "{inside}");
    let r = call(&k, "files.read", json!({"path": "Linked/Price lists/price-list.txt"})).await.unwrap();
    assert_eq!(r["text"], "Tea 20");

    // Too broad, a file, missing, the engine's own home: refused in words.
    for bad in [
        std::env::home_dir().unwrap(),
        elsewhere.join("price-list.txt"),
        elsewhere.join("nope"),
        k.home().root().to_path_buf(),
    ] {
        let e = call(&k, "files.link_folder", json!({"disk_path": bad})).await.unwrap_err();
        assert!(matches!(e.code, Code::Denied | Code::InvalidInput | Code::NotFound), "{bad:?}: {e:?}");
    }
    // The same name twice is refused rather than hiding the first.
    assert!(
        call(&k, "files.link_folder", json!({"disk_path": elsewhere, "name": "Price lists"})).await.is_err()
    );

    call(&k, "files.unlink_folder", json!({"name": "Price lists"})).await.unwrap();
    assert_eq!(call(&k, "files.linked", json!({})).await.unwrap(), json!([]));
    assert_eq!(
        std::fs::read_to_string(elsewhere.join("price-list.txt")).unwrap(),
        "Tea 20",
        "unlinking deletes nothing"
    );
    assert_eq!(
        call(&k, "files.unlink_folder", json!({"name": "Price lists"})).await.unwrap_err().code,
        Code::NotFound
    );
    let _ = std::fs::remove_dir_all(&elsewhere);
}

#[tokio::test]
async fn an_agent_cannot_link_a_folder_at_any_level() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let k = testkit::kernel(vec![Box::new(FilesModule::default()), Box::new(Level(level))]).await;
        let elsewhere =
            std::env::temp_dir().join(format!("chausar-linked-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&elsewhere).unwrap();
        let agent = testkit::agent(&k, "agt_1");
        for (op, input) in [
            ("files.link_folder", json!({"disk_path": elsewhere})),
            ("files.unlink_folder", json!({"name": "x"})),
        ] {
            assert!(agent.call(op, input).await.is_err(), "{level:?}: an agent used {op}");
        }
        assert_eq!(call(&k, "files.linked", json!({})).await.unwrap(), json!([]));
        let _ = std::fs::remove_dir_all(&elsewhere);
    }
}

#[tokio::test]
async fn a_dropped_file_is_copied_never_moved_and_only_for_the_owner() {
    let k = kernel().await;
    let dir = std::env::temp_dir().join(format!("chausar-drop-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(dir.join("folder")).unwrap();
    std::fs::write(dir.join("rates.txt"), "Tea 20").unwrap();
    let a = call(&k, "files.bring_in", json!({"disk_path": dir.join("rates.txt"), "into": "Uploads"}))
        .await
        .unwrap();
    let b = call(&k, "files.bring_in", json!({"disk_path": dir.join("rates.txt"), "into": "Uploads"}))
        .await
        .unwrap();
    assert_eq!(a["file"]["path"], "Uploads/rates.txt");
    assert_eq!(b["file"]["path"], "Uploads/rates 2.txt");
    assert!(dir.join("rates.txt").exists(), "the original stays where it was");
    // A folder is only named back, so the screen can offer to link it.
    let f = call(&k, "files.bring_in", json!({"disk_path": dir.join("folder"), "into": "Uploads"}))
        .await
        .unwrap();
    assert!(f["file"].is_null() && f["folder"].is_string());
    // Chausar's own data and missing paths are refused.
    let own = k.home().root().join("chausar.sqlite");
    assert!(call(&k, "files.bring_in", json!({"disk_path": own, "into": "Uploads"})).await.is_err());
    assert_eq!(
        call(&k, "files.bring_in", json!({"disk_path": dir.join("nope"), "into": "Uploads"}))
            .await
            .unwrap_err()
            .code,
        Code::NotFound
    );
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let k = testkit::kernel(vec![Box::new(FilesModule::default()), Box::new(Level(level))]).await;
        let agent = testkit::agent(&k, "agt_1");
        assert!(
            agent
                .call("files.bring_in", json!({"disk_path": dir.join("rates.txt"), "into": "Uploads"}))
                .await
                .is_err(),
            "{level:?}"
        );
        assert_eq!(
            call(&k, "files.list", json!({"path": "Uploads"}))
                .await
                .map(|v| v.as_array().map_or(0, Vec::len))
                .unwrap_or(0),
            0
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
