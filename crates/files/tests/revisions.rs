//! A read of a numbered revision describes that revision, under today's restrictions.

use chausar_files::{FilesModule, Store};
use chausar_kernel::{Actor, Code, Kernel, testkit};
use serde_json::{Value, json};

async fn kernel() -> Kernel {
    testkit::kernel(vec![Box::new(FilesModule::default())]).await
}
async fn call(k: &Kernel, op: &str, input: Value) -> chausar_kernel::Result<Value> {
    testkit::owner(k).call(op, input).await
}
async fn read(k: &Kernel, input: Value) -> Value {
    call(k, "files.read", input).await.unwrap()
}
fn disk(k: &Kernel, path: &str) -> std::path::PathBuf {
    k.home().root().join("files").join(testkit::first_workspace(k)).join(path)
}
/// A picture of `size` bytes, as another program would save it.
fn picture(size: usize) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.resize(size, 0);
    bytes
}
/// What must come from the revision that was asked for.
fn described(file: &Value) -> Value {
    let keys = ["id", "version", "sha256", "size", "by", "path", "name", "mime"];
    Value::Object(keys.iter().map(|k| (k.to_string(), file[*k].clone())).collect())
}

#[tokio::test]
async fn an_earlier_revision_keeps_its_own_description_after_a_rename_and_a_new_type() {
    let k = kernel().await;
    let first =
        call(&k, "files.write", json!({"path": "Notes/plan.txt", "text": "first words"})).await.unwrap();
    let id = first["id"].clone();
    call(&k, "files.move", json!({"from": "Notes/plan.txt", "to": "Notes/photo.png"})).await.unwrap();

    // Still the current revision, so it is where the file is now.
    let now = read(&k, json!({"id": id, "version": 1})).await;
    assert_eq!((&now["file"]["path"], &now["text"]), (&json!("Notes/photo.png"), &json!("first words")));

    std::fs::write(disk(&k, "Notes/photo.png"), picture(64)).unwrap();
    let current = read(&k, json!({"id": id})).await;
    assert_eq!(current["file"]["version"], 2);
    assert_eq!(current["file"]["mime"], "image/png");
    assert_eq!(current["file"]["by"], "outside");
    assert!(current["base64"].is_string() && current.get("text").is_none());
    assert_eq!(read(&k, json!({"id": id, "version": 2})).await, current);

    // Something else now sits where the old revision was. Its place is reported, never opened.
    call(&k, "files.write", json!({"path": "Notes/plan.txt", "text": "somebody else"})).await.unwrap();
    for which in [json!({"id": id, "version": 1}), json!({"path": "Notes/photo.png", "version": 1})] {
        let old = read(&k, which).await;
        assert_eq!(described(&old["file"]), described(&first));
        assert_eq!(old["text"], "first words");
    }
    k.shutdown().await;
}

#[tokio::test]
async fn a_later_binary_or_large_revision_does_not_choose_how_an_older_one_is_read() {
    let k = kernel().await;
    let first = call(&k, "files.write", json!({"path": "shot.txt", "text": "small words"})).await.unwrap();
    let id = first["id"].clone();
    // Over what one read returns.
    std::fs::write(disk(&k, "shot.txt"), picture(17 << 20)).unwrap();
    let large = call(&k, "files.get", json!({"path": "shot.txt"})).await.unwrap();
    assert_eq!(large["version"], 2);
    for encoding in [None, Some("text")] {
        let old = read(&k, json!({"id": id, "version": 1, "encoding": encoding})).await;
        assert_eq!(described(&old["file"]), described(&first));
        assert_eq!(old["text"], "small words");
    }

    let small = call(&k, "files.write", json!({"path": "shot.txt", "text": "short again"})).await.unwrap();
    assert_eq!(small["version"], 3);
    let old = read(&k, json!({"id": id, "version": 2})).await;
    assert_eq!(described(&old["file"]), described(&large));
    assert!(old.get("text").is_none() && old.get("base64").is_none() && old["note"].is_string());
    let as_text = read(&k, json!({"id": id, "version": 2, "encoding": "text"})).await;
    assert!(as_text.get("text").is_none() && as_text["note"].is_string());
    let bytes = call(&k, "files.read", json!({"id": id, "version": 2, "encoding": "base64"})).await;
    assert_eq!(bytes.unwrap_err().code, Code::InvalidInput);
    assert_eq!(read(&k, json!({"id": id})).await["text"], "short again");
    k.shutdown().await;
}

#[tokio::test]
async fn an_earlier_revision_stays_under_todays_workspace_and_marks() {
    let k = kernel().await;
    let first = call(&k, "files.write", json!({"path": "Offer.txt", "text": "offer one"})).await.unwrap();
    let id = first["id"].clone();
    call(&k, "files.write", json!({"path": "Offer.txt", "text": "offer two"})).await.unwrap();

    let other = call(&k, "workspaces.create", json!({"kind": "personal", "name": "Other"})).await.unwrap();
    let elsewhere = k.ctx(Actor::Owner, other["id"].as_str());
    for which in [json!({"id": id, "version": 1}), json!({"path": "Offer.txt", "version": 1})] {
        assert_eq!(elsewhere.call("files.read", which).await.unwrap_err().code, Code::NotFound);
    }
    for version in [0, 9] {
        let e = call(&k, "files.read", json!({"id": id, "version": version})).await.unwrap_err();
        assert_eq!(e.code, Code::NotFound, "{version}");
    }

    let mark = json!({"id": id, "draft": true, "missing": ["price"], "withheld": "Not agreed"});
    call(&k, "files.mark", mark).await.unwrap();
    let old = read(&k, json!({"id": id, "version": 1})).await;
    assert_eq!(old["file"]["draft"], true);
    assert_eq!(old["file"]["missing"], json!(["price"]));
    assert_eq!(old["file"]["withheld"], "Not agreed");
    assert_eq!(old["file"]["state"], "live");

    call(&k, "files.remove", json!({"path": "Offer.txt"})).await.unwrap();
    assert_eq!(read(&k, json!({"id": id, "version": 1})).await["file"]["state"], "trashed");
    let gone = call(&k, "files.read", json!({"path": "Offer.txt", "version": 1})).await;
    assert_eq!(gone.unwrap_err().code, Code::NotFound);

    // A kept copy that no longer matches its hash is not passed off as the revision.
    let copy = Store::new(k.clone()).blob_path(first["sha256"].as_str().unwrap()).unwrap();
    std::fs::write(copy, "offer 0ne").unwrap();
    let damaged = call(&k, "files.read", json!({"id": id, "version": 1})).await;
    assert_eq!(damaged.unwrap_err().code, Code::NotFound);
    k.shutdown().await;
}
