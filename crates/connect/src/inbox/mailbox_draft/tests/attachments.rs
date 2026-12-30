use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

async fn pin(c: &Ctx, path: &str, bytes: &[u8]) -> Value {
    let f = c.call("files.write", json!({"path":path,"base64":STANDARD.encode(bytes)})).await.unwrap();
    json!({"id":f["id"],"version":f["version"],"sha256":f["sha256"],"path":f["path"],"name":f["name"]})
}

fn editor(req: &Value, named: bool) -> Value {
    let mut e = json!({"thread_id":req["thread_id"],"login":"a".repeat(64),
        "mail_edit":req["mail_edit"],"reply_revision":req["reply_revision"]});
    if named {
        e["local_id"] = json!("b".repeat(32));
    }
    e
}

async fn keep(c: &Ctx, req: &mut Value, named: bool, files: Value) {
    let e = editor(req, named);
    let before = c.call("inbox.mail_recovery", e.clone()).await.unwrap();
    let row =
        c.read(|db| connection::get(db, c.workspace()?, req["connection_id"].as_str().unwrap())).unwrap();
    let mut local = json!({"key":new_id("edit"), "revision":req["reply_revision"],"files":files,
        "text":req["reply"]["text"], "subject": req["reply"]["subject"],"parent":req["reply"]["parent"],
        "cc":{"value":"desk@example.test","source":req["source"],"updated":row.updated_at,"added":[]}});
    if named {
        local["name"] = json!("Private estimate");
    }
    let saved = c
        .call("inbox.keep_mail_reply", json!({"editor":e,"version":before["version"],"reply":local}))
        .await
        .unwrap();
    req["mail_recovery"] = json!({"login":e["login"],"version":saved["version"]});
    if named {
        req["mail_recovery"]["local_id"] = e["local_id"].clone();
    }
    req["files"] = files;
}

fn read_only(req: &Value) -> Value {
    let mut read = req.clone();
    read.as_object_mut().unwrap().remove("files");
    read["reply"] = Value::Null;
    read
}

#[tokio::test]
async fn exact_multipart_survives_restart_and_only_matching_pins_can_be_copied_back() {
    let (k, state, mut req) = fixture(Autonomy::Prepare).await;
    let c = testkit::owner(&k);
    let words = "नमस्ते\nPrice 99\n".as_bytes();
    let mut pdf = b"%PDF-1.7\n".to_vec();
    pdf.extend((0..1024 * 1024).map(|n| n as u8));
    let text = pin(&c, "Private/भाव.txt", words).await;
    let file = pin(&c, "Private/Quote.pdf", &pdf).await;
    keep(&c, &mut req, true, json!([text, file])).await;
    assert!(state.lock().unwrap().commands.is_empty());
    let input = review(&c, &req).await;
    assert_eq!(state.lock().unwrap().last, 10);
    c.call(SAVE, input.clone()).await.unwrap();
    c.call(SAVE, input).await.unwrap_err();
    {
        let s = state.lock().unwrap();
        assert_eq!(s.last, 11);
        let raw = &s.copies[&11];
        assert!(raw.contains("multipart/mixed"));
        for private in ["Private", "Bcc:", file["id"].as_str().unwrap(), file["sha256"].as_str().unwrap()] {
            assert!(!raw.contains(private));
        }
        let msg = mail_parser::MessageParser::default().parse(raw.as_bytes()).unwrap();
        assert_eq!(msg.in_reply_to().unwrap().first(), Some("parent@example.test"));
        assert_eq!(
            msg.references().unwrap().iter().collect::<Vec<_>>(),
            ["root@example.test", "parent@example.test"]
        );
        assert_eq!(msg.cc().unwrap().first().unwrap().address(), Some("desk@example.test"));
        let parts: Vec<_> = msg.attachments().collect();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].attachment_name(), Some("भाव.txt"));
        assert_eq!(parts[0].decoded().as_ref(), words);
        assert!(parts[1].is_content_type("application", "pdf"));
        assert!(parts[1].decoded().as_ref() == pdf);
    }
    c.read(|db| {
        let exposed = "SELECT count(*) FROM receipts WHERE request || response LIKE '%Quote.pdf%'
            OR request || response LIKE '%Private%' OR request || response LIKE '%desk@example.test%'";
        assert_eq!(db.query_row(exposed, [], |r| r.get::<_, i64>(0))?, 0);
        assert_eq!(db.query_row("SELECT count(*) FROM inbox_outbox", [], |r| r.get::<_, i64>(0))?, 0);
        Ok(())
    })
    .unwrap();
    let home = testkit::power_cut(&k).home(&k).await;
    let k = testkit::open(home, Clock::manual(testkit::START), modules(Autonomy::Prepare));
    let c = testkit::owner(&k);
    let read = read_only(&req);
    let shown = c.call(REVIEW, read.clone()).await.unwrap();
    assert_eq!(shown["previous"], req["reply"]);
    assert_eq!(shown["previous_files"][0]["pin"], text);
    assert_eq!(shown["previous_files"][1]["pin"], file);
    assert_eq!(shown["previous_files"][1]["size"], pdf.len());
    assert_eq!(
        c.call("inbox.mail_recovery", editor(&req, true)).await.unwrap()["reply"]["files"],
        req["files"]
    );
    pin(&c, "Private/भाव.txt", b"newer").await;
    let stale = c.call(REVIEW, read.clone()).await.unwrap();
    assert_eq!(stale["previous_files"][0]["name"], "भाव.txt");
    assert!(stale["previous_files"][0].get("pin").is_none());
    assert_eq!(stale["previous_files"][1]["pin"], file);
    c.call(DISCARD, review(&c, &read).await).await.unwrap();
    assert_eq!(state.lock().unwrap().copies.len(), 1);
    k.shutdown().await;
}

#[tokio::test]
async fn stale_or_substituted_files_and_sibling_versions_never_reach_append() {
    let (k, state, mut req) = fixture(Autonomy::Prepare).await;
    let c = testkit::owner(&k);
    let first = pin(&c, "One.txt", b"one").await;
    let second = pin(&c, "Two.txt", b"two").await;
    let mut original = req.clone();
    keep(&c, &mut original, false, json!([second])).await;
    keep(&c, &mut req, true, json!([first])).await;
    let input = review(&c, &req).await;
    for (path, value) in [
        ("/request/files", json!([])),
        ("/request/files", json!([second])),
        ("/request/files/0/version", json!(2)),
        ("/request/files/0/sha256", json!("a".repeat(64))),
        ("/request/files/0/path", json!("other/One.txt")),
        ("/request/mail_recovery", Value::Null),
        ("/request/mail_recovery", original["mail_recovery"].clone()),
        ("/request/reply/text", json!("different")),
        ("/request/reply/cc", json!([])),
    ] {
        let mut bad = input.clone();
        *bad.pointer_mut(path).unwrap() = value;
        c.call(SAVE, bad).await.unwrap_err();
    }
    keep(&c, &mut req, true, json!([first])).await;
    c.call(SAVE, input).await.unwrap_err();
    let input = review(&c, &req).await;
    pin(&c, "One.txt", b"new").await;
    c.call(SAVE, input).await.unwrap_err();
    assert!(!state.lock().unwrap().commands.iter().any(|cmd| cmd.starts_with("APPEND ")));
    c.call(SAVE, review(&c, &original).await).await.unwrap();
    assert_eq!(state.lock().unwrap().last, 11);
    k.shutdown().await;
}

#[tokio::test]
async fn lost_multipart_append_blocks_other_drafts_even_after_restart() {
    let (k, state, mut req) = fixture(Autonomy::Prepare).await;
    let c = testkit::owner(&k);
    let mut original = req.clone();
    c.call(SAVE, review(&c, &original).await).await.unwrap();
    let selected = pin(&c, "Quote.txt", b"42").await;
    keep(&c, &mut req, true, json!([selected])).await;
    let input = review(&c, &req).await;
    state.lock().unwrap().mode = "lost";
    assert_eq!(c.call(SAVE, input.clone()).await.unwrap_err().code, Code::Uncertain);
    let home = testkit::power_cut(&k).home(&k).await;
    let k = testkit::open(home, Clock::manual(testkit::START), modules(Autonomy::Prepare));
    let c = testkit::owner(&k);
    state.lock().unwrap().commands.clear();
    c.call(SAVE, input).await.unwrap_err();
    original["reply"]["text"] = json!("Something else");
    c.call(REVIEW, original).await.unwrap_err();
    c.call(REVIEW, read_only(&req)).await.unwrap_err();
    assert!(state.lock().unwrap().commands.is_empty());
    assert_eq!(state.lock().unwrap().copies.keys().copied().collect::<Vec<_>>(), [9, 11, 12]);
    k.shutdown().await;
}

#[tokio::test]
async fn withholding_while_waiting_for_continuation_stops_every_byte() {
    let (k, state, mut req) = fixture(Autonomy::Prepare).await;
    let c = testkit::owner(&k);
    let file = pin(&c, "Quote.txt", b"42").await;
    keep(&c, &mut req, false, json!([file])).await;
    let input = review(&c, &req).await;
    let store = chausar_files::store::Store::new(k.clone());
    let ws = c.workspace().unwrap().to_owned();
    let id = file["id"].as_str().unwrap().to_owned();
    state.lock().unwrap().before_literal = Some(Box::new(move || {
        store.mark(&ws, &id, false, &[], Some("private")).unwrap();
    }));
    assert_eq!(c.call(SAVE, input).await.unwrap_err().code, Code::Conflict);
    assert!(state.lock().unwrap().before_literal.is_none());
    assert_eq!(state.lock().unwrap().last, 10);
    c.call(REVIEW, req.clone()).await.unwrap_err();
    // The server had only a byte count. No uncertain write blocks inspection.
    assert!(c.call(REVIEW, read_only(&req)).await.unwrap()["previous"].is_null());
    k.shutdown().await;
}

#[tokio::test]
async fn fresh_review_of_same_files_reuses_receipt_and_only_the_same_editor_can_be_newer() {
    let (k, state, mut req) = fixture(Autonomy::Prepare).await;
    let c = testkit::owner(&k);
    let first = pin(&c, "Rates.txt", b"one").await;
    keep(&c, &mut req, true, json!([first])).await;
    let receipt = c.call(SAVE, review(&c, &req).await).await.unwrap();
    let shown = c.call(REVIEW, req.clone()).await.unwrap();
    assert_eq!(shown["comparison"], "same");
    let confirmed = json!({"request":req,"review":shown["review"]});
    assert_eq!(c.call(SAVE, confirmed).await.unwrap(), receipt);
    assert_eq!(state.lock().unwrap().last, 11);

    // Same letter and filename, different bytes. No reliance on a clock tick.
    let second = pin(&c, "Rates.txt", b"two").await;
    keep(&c, &mut req, true, json!([second])).await;
    let shown = c.call(REVIEW, req.clone()).await.unwrap();
    assert_eq!(shown["comparison"], "local_newer");
    assert!(shown["previous_files"][0]["pin"].is_null());
    keep(&c, &mut req, false, json!([second])).await;
    assert_eq!(c.call(REVIEW, req).await.unwrap()["comparison"], "unknown");
    assert_eq!(state.lock().unwrap().last, 11);
    k.shutdown().await;
}
