//! When somebody changes a file after it was attached, a delayed send must never
//! give a model the replacement. Use the real queue, version store and chat history.
use chausar_files::Store;
use chausar_kernel::testkit::{self, START, eventually};
use chausar_kernel::{Clock, Code, Ctx};
use chausar_providers::runtime::Input;
use chausar_providers::testkit::{Scripted, answer};
use serde_json::{Value, json};
use std::sync::Arc;

async fn desk() -> (Ctx, Arc<Scripted>, Value) {
    let brain = Scripted::new([answer("Done.")]);
    let mut modules = chausar_engine::modules();
    modules.retain(|m| m.name() != "providers");
    modules.push(Box::new(chausar_providers::testkit::module(brain.clone())));
    let k = testkit::open(testkit::temp_home(), Clock::manual(START), modules);
    k.start().await.expect("starts");
    let c = testkit::owner(&k);
    let chat = c.call("conversations.create", json!({})).await.expect("chat");
    c.call("conversations.pause", json!({"id": chat["id"]})).await.expect("pause");
    (c, brain, chat["id"].clone())
}

async fn file(c: &Ctx, name: &str, text: &str) -> Value {
    c.call("files.write", json!({"path":name, "text":text})).await.expect("write file")
}
fn pin(file: &Value) -> Value {
    json!({"id":file["id"],"version":file["version"], "sha256":file["sha256"]})
}

#[tokio::test(flavor = "multi_thread")]
async fn delivery_keeps_the_order_and_original_receipt_but_never_substitutes_an_edit() {
    let (c, brain, chat) = desk().await;
    let a = file(&c, "a.txt", "abc").await;
    let b = file(&c, "b.txt", "original").await;
    let d = file(&c, "d.txt", "same").await;
    let input = json!({"conversation_id":chat, "text":"Review these", "files":[a["id"],b["id"],d["id"]],
        "expect_files":[pin(&a),pin(&b),pin(&d)]});
    let sent = c.call("messages.send", input).await.expect("send");
    assert_eq!(sent["delivery"], "queued");
    let queue = c.call("messages.queue", json!({"conversation_id":chat})).await.expect("queue");
    let pinned = &queue[0]["files"];
    assert_eq!(pinned[1]["version"], 1);
    assert_eq!(pinned[1]["sha256"], b["sha256"]);
    // A second edit can even restore the same bytes. Version 3 was never selected.
    file(&c, "b.txt", "replacement").await;
    let current = file(&c, "b.txt", "original").await;
    assert_eq!(current["version"], 3);
    assert_eq!(current["sha256"], b["sha256"]);
    c.call("conversations.resume", json!({"id":chat})).await.expect("resume");
    eventually("agent sees the files", || brain.last().is_some()).await;
    let seen = brain.last().expect("one turn");
    let [
        Input::Text { .. },
        Input::File { path: first, .. },
        Input::Text { text },
        Input::File { path: last, .. },
    ] = seen.input.as_slice()
    else {
        panic!("attachment order changed: {:?}", seen.input)
    };
    assert!(
        text.contains("Attachment 2") && text.contains("Do not look up") && text.contains("attach it again")
    );
    assert_eq!(std::fs::read_to_string(last).unwrap(), "same");
    // Even an edit *after* lookup cannot change the bytes the provider opens.
    file(&c, "a.txt", "new").await;
    assert_eq!(std::fs::read_to_string(first).unwrap(), "abc");
    let history = c.call("messages.list", json!({"conversation_id":chat})).await.expect("messages");
    let message = history.as_array().unwrap().iter().find(|m| m["id"] == sent["message_id"]).unwrap();
    assert_eq!(&message["parts"].as_array().unwrap()[1..], pinned.as_array().unwrap());
    let read = c.call("files.read", json!({"id": a["id"], "version": 1})).await.expect("original");
    assert_eq!(read["text"], "abc");
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_send_itself_checks_the_selected_order_count_version_and_hash() {
    let (c, brain, chat) = desk().await;
    let old = file(&c, "a.txt", "first").await;
    let a = file(&c, "a.txt", "second").await;
    let b = file(&c, "b.txt", "third").await;
    let mut wrong_hash = pin(&a);
    wrong_hash["sha256"] = b["sha256"].clone();
    for (expect_files, reason) in [
        (json!([]), Code::InvalidInput),
        (json!([pin(&b), pin(&a)]), Code::InvalidInput),
        (json!([pin(&old), pin(&b)]), Code::Conflict),
        (json!([wrong_hash, pin(&b)]), Code::Conflict),
    ] {
        let input = json!({"conversation_id": chat, "files":[a["id"],b["id"]], "expect_files":expect_files});
        let e = c.call("messages.send", input).await.expect_err("wrong revision");
        assert_eq!(e.code, reason);
    }
    assert_eq!(c.call("messages.queue", json!({"conversation_id":chat})).await.unwrap(), json!([]));
    assert!(brain.seen().is_empty());
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn older_clients_are_pinned_and_a_missing_copy_is_never_replaced_with_a_live_path() {
    let (c, brain, chat) = desk().await;
    let store = Store::new(c.k.clone());
    let mut files = Vec::new();
    for name in ["draft", "held", "removed", "missing", "legacy", "bad", "nohistory"] {
        files.push(file(&c, &format!("{name}.txt"), name).await);
    }
    let ids: Vec<_> = files.iter().map(|f| &f["id"]).collect();
    let sent = c.call("messages.send", json!({"conversation_id":chat,"files":ids})).await.unwrap();
    let queue = c.call("messages.queue", json!({"conversation_id":chat})).await.unwrap();
    for (n, f) in files.iter().enumerate() {
        assert_eq!(queue[0]["files"][n]["sha256"], f["sha256"]);
    }
    c.call("files.mark", json!({"id":ids[0],"draft":true})).await.unwrap();
    c.call("files.mark", json!({"id":ids[1],"withheld":"Not final"})).await.unwrap();
    c.call("files.remove", json!({"path":files[2]["path"]})).await.unwrap();
    let blob = |n: usize| store.blob_path(files[n]["sha256"].as_str().unwrap()).unwrap();
    std::fs::remove_file(blob(3)).unwrap();
    std::fs::write(blob(5), b"xxx").unwrap();
    c.k.db().write(|tx| {
        // Simulate a message queued before revisions were saved, and a legacy file
        // with no version history. Neither makes the current bytes safe to deliver.
        tx.execute("UPDATE queued_messages SET files=json_remove(files, '$[4].sha256','$[4].version') WHERE id=?", [sent["message_id"].as_str().unwrap()])?;
        tx.execute("DELETE FROM file_versions WHERE file_id=?", [ids[6].as_str().unwrap()])?;
        Ok(())
    }).unwrap();
    for (n, expected) in [(3, "missing"), (6, "nohistory")] {
        assert!(c.call("files.read", json!({"id": ids[n], "version":1})).await.is_err());
        assert_eq!(c.call("files.read", json!({"id":ids[n]})).await.unwrap()["text"], expected);
    }
    assert!(c.call("files.locate", json!({"id":ids[4],"attachment":true})).await.is_err());
    assert!(c.call("files.locate", json!({"id":ids[4]})).await.is_ok());
    c.call("conversations.resume", json!({"id":chat})).await.unwrap();
    eventually("missing attachment notice", || brain.last().is_some()).await;
    let seen = brain.last().unwrap();
    assert_eq!(seen.input.len(), files.len() + 1);
    for part in &seen.input[1..] {
        assert!(matches!(part, Input::Text { text } if text.contains("attach it again")), "{part:?}");
    }
    c.k.shutdown().await;
}
