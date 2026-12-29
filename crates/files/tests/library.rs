//! A client can revisit a folder using only opaque IDs. Reopening still needs
//! ordinary workspace listings. Empty folder changes also reach other clients.
use chausar_files::FilesModule;
use chausar_kernel::{Kernel, testkit};
use serde_json::{Value, json};

async fn call(k: &Kernel, op: &str, input: Value) -> Value {
    testkit::owner(k).call(op, input).await.unwrap()
}

#[tokio::test]
async fn empty_folders_announce_changes_without_recording_names() {
    let k = testkit::kernel(vec![Box::new(FilesModule::default())]).await;
    let ws = testkit::first_workspace(&k);
    let seq = k.db().last_seq().unwrap();
    for _ in 0..2 {
        call(&k, "files.mkdir", json!({"path":"चाय"})).await;
    }
    call(&k, "files.move", json!({"from":"चाय","to":"बिक्री/चाय"})).await;
    assert!(testkit::owner(&k).call("files.remove", json!({"path":"चाय"})).await.is_err());
    call(&k, "files.remove", json!({"path":"बिक्री/चाय"})).await;
    let events = k.db().events_after(seq, 100).unwrap();
    let changes: Vec<_> = events.iter().filter(|e| e.topic == "files").collect();
    assert_eq!(
        changes.iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(),
        ["folder_created", "folder_moved", "folder_removed"]
    );
    for e in changes {
        assert_eq!(e.workspace_id.as_ref(), Some(&ws));
        assert_eq!(e.actor, "owner");
        assert_eq!(e.data, json!({}));
        assert_eq!(e.entity_id, ws);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn identity_survives_restart_and_rename_but_not_replacement() {
    use chausar_kernel::Clock;
    let home = testkit::temp_home();
    let open =
        || testkit::open(home.clone(), Clock::manual(testkit::START), vec![Box::new(FilesModule::default())]);
    let k = open();
    let first = call(&k, "files.mkdir", json!({"path":"Orders/सप्ताह"})).await;
    let ids = &first["folder_ids"];
    if ids.is_null() && !cfg!(target_os = "macos") {
        // Some file systems do not report the birth time.
        return;
    }
    assert_eq!(ids.as_array().unwrap().len(), 2);
    assert_eq!(call(&k, "files.list", json!({})).await[0]["folder_ids"][0], ids[0]);
    assert_eq!(ids[1].as_str().unwrap().len(), 32);
    drop(k);
    let k = open();
    call(&k, "files.move", json!({"from":"Orders","to":"Sales"})).await;
    assert_eq!(call(&k, "files.list", json!({"path":"Sales"})).await[0]["folder_ids"], *ids);
    call(&k, "files.move", json!({"from":"Sales/सप्ताह","to":"Archive/Week"})).await;
    let moved = call(&k, "files.list", json!({"path":"Archive"})).await;
    assert_eq!(moved[0]["folder_ids"][1], ids[1]);
    assert_ne!(moved[0]["folder_ids"][0], ids[0]);
    call(&k, "files.remove", json!({"path":"Archive/Week"})).await;
    let new = call(&k, "files.mkdir", json!({"path":"Archive/Week"})).await;
    assert_ne!(new["folder_ids"][1], ids[1]);
    let linked = tempfile::tempdir().unwrap();
    std::fs::create_dir(linked.path().join("Private")).unwrap();
    call(&k, "files.link_folder", json!({"name":"Shop","disk_path":linked.path()})).await;
    let folders = call(&k, "files.list", json!({"path":"Linked/Shop"})).await;
    assert_eq!(folders[0]["name"], "Private");
    assert!(folders[0].get("folder_ids").is_none());
}

#[tokio::test]
async fn move_checks_the_selected_version_and_identity_even_on_rename() {
    let k = testkit::kernel(vec![Box::new(FilesModule::default())]).await;
    let f = call(&k, "files.write", json!({"path":"order.txt","text":"one"})).await;
    let mut input = json!({"from":"order.txt","to":"sent.txt","review":{"file_id":f["id"],"version":1}});
    let g = call(&k, "files.write", json!({"path":"order.txt","text":"two"})).await;
    assert!(testkit::owner(&k).call("files.move", input.clone()).await.is_err());
    input["review"]["version"] = g["version"].clone();
    input["review"]["file_id"] = json!("earlier-file");
    assert!(testkit::owner(&k).call("files.move", input.clone()).await.is_err());
    input["review"]["file_id"] = g["id"].clone();
    let moved = call(&k, "files.move", input).await;
    assert_eq!(moved[0]["id"], f["id"]);
    assert_eq!(moved[0]["path"], "sent.txt");
    assert_eq!(moved[0]["version"], 2);
}

#[tokio::test]
async fn reviewed_move_refuses_a_replaced_source_or_destination_and_never_recreates_it() {
    let k = testkit::kernel(vec![Box::new(FilesModule::default())]).await;
    let selected = |row: &Value| json!({"folder_ids":row["folder_ids"],"modified":row["modified"]});
    let src = call(&k, "files.mkdir", json!({"path":"Orders"})).await;
    let dst = call(&k, "files.mkdir", json!({"path":"Sales"})).await;
    let review = json!({"folder":selected(&src),"destination":selected(&dst)});
    let mut input = json!({"from":"Orders","to":"Sales/Orders","review":review});
    call(&k, "files.remove", json!({"path":"Sales"})).await;
    assert!(testkit::owner(&k).call("files.move", input.clone()).await.is_err());
    assert_eq!(call(&k, "files.list", json!({})).await.as_array().unwrap().len(), 1);
    let replacement = call(&k, "files.mkdir", json!({"path":"Sales"})).await;
    if dst["folder_ids"].is_null() {
        input["review"]["destination"]["modified"] = json!(-1);
    }
    assert!(testkit::owner(&k).call("files.move", input.clone()).await.is_err());
    input["review"]["destination"] = selected(&replacement);
    call(&k, "files.move", json!({"from":"Orders","to":"Earlier"})).await;
    let current = call(&k, "files.mkdir", json!({"path":"Orders"})).await;
    if src["folder_ids"].is_null() {
        input["review"]["folder"]["modified"] = json!(-1);
    }
    assert!(testkit::owner(&k).call("files.move", input.clone()).await.is_err());
    input["review"]["folder"] = selected(&current);
    call(&k, "files.move", input).await;
    assert_eq!(call(&k, "files.list", json!({"path":"Sales"})).await[0]["path"], "Sales/Orders");
}
