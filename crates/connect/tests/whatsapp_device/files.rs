use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use chausar_kernel::{Kernel, MINUTE, Module, Op, Setup};
use send::{REVIEW, SEND};

const CAPTION: &str = "Here is the collection slip.";
const PATH: &str = "Orders/Slip.txt";
const CONTENT: &str = "Order 42";

pub(super) async fn send_file(
    State(m): State<Arc<Mock>>,
    headers: HeaderMap,
    Json(input): Json<Value>,
) -> Json<Value> {
    m.check(headers, input["session"].as_str().unwrap());
    m.posts.lock().unwrap().push(input.clone());
    Json(m.response.lock().unwrap().clone().unwrap_or_else(|| {
        json!({
            "id":format!("true_{CHAT}_document"),"fromMe":true,"from":PHONE,"to":CHAT,
            "body":input["caption"],"hasMedia":true,"media":null,"private":"private-provider-answer"
        })
    }))
}

#[derive(Clone, Default)]
struct PausedFileRead {
    entered: Arc<Notify>,
    resume: Arc<Notify>,
}

#[async_trait::async_trait]
impl Module for PausedFileRead {
    fn name(&self) -> &'static str {
        "paused_file_read"
    }

    fn register(&self, s: &mut Setup) {
        s.ops.retain(|name| name != "files.read");
        let pause = self.clone();
        s.ops.add(Op::read("files.read", "Read a file"), move |c: Ctx, i: Value| {
            let pause = pause.clone();
            async move {
                let ws = c.workspace()?;
                let store = chausar_files::Store::new(c.k.clone());
                let file = store.find(ws, i["id"].as_str(), None)?;
                assert_eq!(i, json!({"id":file.id,"version":file.version,"encoding":"base64"}));
                let bytes = store.read_bytes(ws, &file, Some(file.version), file.size)?;
                pause.entered.notify_one();
                pause.resume.notified().await;
                Ok(json!({"file":file,"base64":STANDARD.encode(bytes)}))
            }
        });
    }
}

fn modules() -> Vec<Box<dyn Module>> {
    vec![
        Box::new(chausar_connect::Connect::default()),
        Box::new(chausar_files::FilesModule::default()),
        Box::new(chausar_server::ServerModule::default()),
        Box::new(common::Outreach::default()),
    ]
}

async fn kernel(pause: Option<PausedFileRead>) -> Kernel {
    let mut modules = modules();
    if let Some(pause) = pause {
        modules.push(Box::new(pause));
    }
    testkit::kernel(modules).await
}

pub(super) async fn request(c: &Ctx, view: &Value) -> Value {
    let file = c.call("files.write", json!({"path":PATH,"text":CONTENT})).await.unwrap();
    let mut request = send::request(view, CAPTION);
    request["attachment"] = json!({"id":file["id"],"path":file["path"],"name":file["name"],"version":file["version"],"sha256":file["sha256"]});
    request
}

#[tokio::test]
async fn a_reviewed_document_leaves_once_with_its_exact_caption_and_bytes() {
    let (m, port) = server().await;
    let k = kernel(None).await;
    let c = testkit::owner(&k);
    let id = start(&c, &port).await;
    link(&c, &m, &id).await;
    let view = send::import(&c, &m, &id, "first").await;
    let input = request(&c, &view).await;
    let review = c.call(REVIEW, input.clone()).await.unwrap();
    assert_eq!(review["attachment"], json!({"revision":input["attachment"],"mime":"text/plain","size":8}));
    assert_eq!(review["from"], "+12025550101");
    assert_eq!(review["to"], "+12025550102");
    assert_eq!(review["text"], CAPTION);
    assert!(!review.to_string().contains(CONTENT));
    assert!(c.call(SEND, input).await.is_err());
    for (path, value) in [
        ("/attachment", Value::Null),
        ("/attachment/revision/version", json!(2)),
        ("/attachment/revision/sha256", json!("0".repeat(64))),
        ("/attachment/mime", json!("image/png")),
        ("/attachment/size", json!(9)),
        ("/text", json!("New caption")),
    ] {
        let mut changed = review.clone();
        *changed.pointer_mut(path).unwrap() = value;
        assert_eq!(c.call(SEND, changed).await.unwrap_err().code, Code::Conflict, "{path}");
    }
    let mut no_review = review.clone();
    no_review["review"] = json!("guess");
    assert_eq!(c.call(SEND, no_review).await.unwrap_err().code, Code::Conflict);
    assert!(m.posts.lock().unwrap().is_empty());
    m.expect_sent.store(true, Ordering::SeqCst);
    let sent = c.call(SEND, review.clone()).await.unwrap();
    assert_eq!(sent["delivery"], "sent");
    assert_eq!(sent["attachments"], json!([{"name":"Slip.txt","mime":"text/plain","size":8}]));
    assert_eq!(c.call(SEND, review).await.unwrap()["receipt_id"], sent["receipt_id"]);
    assert_eq!(
        *m.posts.lock().unwrap(),
        vec![json!({
            "session":m.names.lock().unwrap()[0],"chatId":CHAT,"caption":CAPTION,
            "file":{"mimetype":"text/plain","filename":"Slip.txt","data":"T3JkZXIgNDI="}
        })]
    );
    let receipts = c.call("receipts.list", json!({})).await.unwrap();
    let receipt = receipts.as_array().unwrap().iter().find(|r| r["id"] == sent["receipt_id"]).unwrap();
    for private in [CAPTION, CONTENT, "Slip.txt", "T3JkZXIgNDI=", "private-provider-answer"] {
        assert!(!receipt.to_string().contains(private));
    }
    // When a new question shares its second with our document, the already
    // confirmed echo can be recognized without importing or fetching media.
    k.clock().advance(2 * SECOND);
    m.expect_sent.store(false, Ordering::SeqCst);
    let at = testkit::START / SECOND + 2;
    m.messages.lock().unwrap().extend([
        json!({"id":format!("true_{CHAT}_document"),"fromMe":true,"from":PHONE,"to":CHAT,
            "body":CAPTION,"hasMedia":true,"timestamp":at}),
        json!({"id":"next","fromMe":false,"from":CHAT,"to":PHONE,
            "body":"Where is the shop?","hasMedia":false,"timestamp":at}),
    ]);
    assert_eq!(c.call(IMPORT, json!({"id":id,"chat":CHAT})).await.unwrap()["added"], 1);
    let updated = c.call("inbox.thread", json!({"id":view["thread"]["id"]})).await.unwrap();
    let next = c.call(REVIEW, send::request(&updated, "On Market Street.")).await.unwrap();
    // History now starts one second later than the original import window.
    *m.linked.lock().unwrap() = Some(testkit::START + SECOND);
    m.expect_sent.store(true, Ordering::SeqCst);
    assert_eq!(c.call(SEND, next).await.unwrap()["delivery"], "sent");
    k.shutdown().await;
}

#[tokio::test]
async fn a_stop_during_file_read_prevents_dispatch_and_retry() {
    let (m, port) = server().await;
    let pause = PausedFileRead::default();
    let k = kernel(Some(pause.clone())).await;
    let c = testkit::owner(&k);
    let id = start(&c, &port).await;
    link(&c, &m, &id).await;
    let view = send::import(&c, &m, &id, "first").await;
    let input = request(&c, &view).await;
    let review = c.call(REVIEW, input).await.unwrap();
    m.expect_sent.store(true, Ordering::SeqCst);
    let sending = c.call(SEND, review.clone());
    tokio::pin!(sending);
    tokio::select! {
        _ = pause.entered.notified() => (),
        result = &mut sending => panic!("send finished before reading the file: {result:?}"),
    }
    // The STOP exists only on the bridge while the numbered read is still pending.
    m.messages.lock().unwrap().push(json!({
        "id":"late-stop","fromMe":false,"from":CHAT,"to":PHONE,"hasMedia":false,
        "timestamp":k.now()/SECOND,"body":"STOP"
    }));
    pause.resume.notify_one();
    let blocked = sending.await.unwrap_err();
    assert_eq!(blocked.code, Code::Denied);
    assert!(m.posts.lock().unwrap().is_empty());

    let read_thread = json!({"id":view["thread"]["id"]});
    let current = c.call("inbox.thread", read_thread.clone()).await.unwrap();
    assert!(current["person"]["opted_out_at"].is_number());
    let messages = current["messages"].as_array().unwrap();
    assert!(messages.iter().any(|m| m["direction"] == "in" && m["text"] == "STOP"));
    let outgoing = messages.iter().find(|m| m["direction"] == "out").unwrap();
    assert_eq!(outgoing["delivery"], "failed");
    assert!(outgoing["external_id"].is_null());
    let receipts = c.call("receipts.list", json!({})).await.unwrap();
    let receipt = receipts.as_array().unwrap().iter().find(|r| r["tool"] == SEND).unwrap();
    assert_eq!(receipt["request"]["message_id"], outgoing["id"]);
    assert_eq!(receipt["state"], "failed");
    assert_eq!(receipt["attempts"], 1);
    assert!(receipt["response"].is_null());
    let retry = tokio::select! {
        _ = pause.entered.notified() => panic!("retry tried to read the file"),
        result = c.call(SEND, review) => result,
    };
    assert_eq!(retry.unwrap_err().code, Code::Denied);
    assert_eq!(c.call("receipts.list", json!({})).await.unwrap(), receipts);
    assert_eq!(c.call("inbox.thread", read_thread).await.unwrap()["messages"], current["messages"]);
    assert!(m.posts.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn file_versions_sharing_marks_and_review_expiry_win_over_in_flight_checks() {
    let (m, port) = server().await;
    let k = kernel(None).await;
    let c = testkit::owner(&k);
    let id = start(&c, &port).await;
    link(&c, &m, &id).await;
    let view = send::import(&c, &m, &id, "first").await;
    let input = request(&c, &view).await;
    let review = c.call(REVIEW, input.clone()).await.unwrap();
    m.expect_sent.store(true, Ordering::SeqCst);
    let bad = json!({"id":input["attachment"]["id"],"withheld":"Private"});
    let clear = json!({"id":input["attachment"]["id"]});
    for mutation in ["restriction", "expiry"] {
        let current = c.call(REVIEW, input.clone()).await.unwrap();
        m.pause_history.store(true, Ordering::SeqCst);
        let mutate = async {
            m.entered.notified().await;
            if mutation == "restriction" {
                c.call("files.mark", bad.clone()).await.unwrap();
            } else {
                k.clock().advance(10 * MINUTE);
            }
            m.resume.notify_one();
        };
        let (result, ()) = tokio::join!(c.call(SEND, current), mutate);
        assert_eq!(result.unwrap_err().code, Code::Conflict, "{mutation}");
        if mutation == "restriction" {
            assert!(c.call(REVIEW, input.clone()).await.is_err());
            c.call("files.mark", clear.clone()).await.unwrap();
        }
    }
    assert!(c.call(SEND, review).await.is_err());
    let current = c.call(REVIEW, input.clone()).await.unwrap();
    m.pause_history.store(true, Ordering::SeqCst);
    let mutate = async {
        m.entered.notified().await;
        // Even an identical rewrite increments the version if it follows another version's bytes.
        c.call("files.write", json!({"path":PATH,"text":"Changed slip"})).await.unwrap();
        c.call("files.write", json!({"path":PATH,"text":CONTENT})).await.unwrap();
        m.resume.notify_one();
    };
    let (result, ()) = tokio::join!(c.call(SEND, current), mutate);
    assert_eq!(result.unwrap_err().code, Code::Conflict);
    assert!(c.call(REVIEW, input).await.is_err());
    assert!(m.posts.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn revoked_paired_owner_grant_and_a_recent_stop_prevent_a_document_send() {
    let (m, port) = server().await;
    let k = kernel(None).await;
    let c = testkit::owner(&k);
    let id = start(&c, &port).await;
    link(&c, &m, &id).await;
    let view = send::import(&c, &m, &id, "first").await;
    let input = request(&c, &view).await;
    c.write(|tx| {
        tx.execute(
            "INSERT INTO devices(id,name,role,token_hash,created_at) VALUES('test_owner','Test owner','owner','test',?)",
            [tx.now],
        )?;
        Ok(())
    })
    .unwrap();
    let paired = c.clone().with_device(Some("test_owner"), true);
    let reviewed = paired.call(REVIEW, input.clone()).await.unwrap();
    assert_eq!(c.call(SEND, reviewed.clone()).await.unwrap_err().code, Code::Conflict);
    m.expect_sent.store(true, Ordering::SeqCst);
    m.pause_history.store(true, Ordering::SeqCst);
    let revoke = async {
        m.entered.notified().await;
        c.write(|tx| {
            tx.execute("UPDATE devices SET revoked_at=? WHERE id='test_owner'", [tx.now])?;
            Ok(())
        })
        .unwrap();
        m.resume.notify_one();
    };
    let (result, ()) = tokio::join!(paired.call(SEND, reviewed), revoke);
    assert_eq!(result.unwrap_err().code, Code::Denied);
    assert_eq!(paired.call(REVIEW, input.clone()).await.unwrap_err().code, Code::Denied);
    let thread = json!({"id":view["thread"]["id"]});
    assert!(c.call("inbox.thread", thread.clone()).await.unwrap()["person"]["opted_out_at"].is_null());
    let reviewed = c.call(REVIEW, input).await.unwrap();
    let mut stop = m.messages.lock().unwrap()[0].clone();
    stop["id"] = json!("caption-stop");
    stop["body"] = json!("बंद करें।");
    stop["hasMedia"] = json!(true);
    m.messages.lock().unwrap().push(stop);
    assert_eq!(c.call(SEND, reviewed.clone()).await.unwrap_err().code, Code::Denied);
    let view = c.call("inbox.thread", thread).await.unwrap();
    assert!(view["person"]["opted_out_at"].is_number());
    assert!(
        view["messages"].as_array().unwrap().iter().any(|m| m["direction"] == "in" && m["text"] == "बंद करें।")
    );
    m.messages.lock().unwrap().truncate(1);
    assert_eq!(c.call(SEND, reviewed).await.unwrap_err().code, Code::Denied);
    assert!(m.posts.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn a_text_echo_cannot_confirm_a_document_and_no_fallback_or_retry_runs() {
    ambiguous_document_response(json!({
        "id":format!("true_{CHAT}_document"),"fromMe":true,"from":PHONE,"to":CHAT,
        "body":CAPTION,"hasMedia":false
    }))
    .await;
}

#[tokio::test]
async fn a_group_chat_id_cannot_confirm_a_direct_document_even_when_the_number_matches() {
    ambiguous_document_response(json!({
        "id":format!("true_{CHAT}_document"),"fromMe":true,"from":PHONE,"to":CHAT,
        "body":CAPTION,"hasMedia":true,"chatId":"12025550102@g.us"
    }))
    .await;
}

async fn ambiguous_document_response(response: Value) {
    let (m, port) = server().await;
    let k = kernel(None).await;
    let c = testkit::owner(&k);
    let id = start(&c, &port).await;
    link(&c, &m, &id).await;
    let view = send::import(&c, &m, &id, "first").await;
    let input = request(&c, &view).await;
    let reviewed = c.call(REVIEW, input).await.unwrap();
    *m.response.lock().unwrap() = Some(response);
    m.expect_sent.store(true, Ordering::SeqCst);
    let first = c.call(SEND, reviewed.clone()).await.unwrap_err();
    assert_eq!(first.code, Code::Uncertain);
    let receipt = first.data.unwrap()["receipt_id"].clone();
    assert!(receipt.is_string());
    // Even a working bridge cannot resolve the first attempt by sending again.
    *m.response.lock().unwrap() = None;
    let second = c.call(SEND, reviewed.clone()).await.unwrap_err();
    assert_eq!(second.code, Code::Uncertain);
    assert_eq!(second.data.unwrap()["receipt_id"], receipt);
    let home = testkit::power_cut(&k).home(&k).await;
    let reopened = testkit::open(home, k.clock().clone(), modules());
    reopened.start().await.unwrap();
    let owner = testkit::owner(&reopened);
    let replay = owner.call(SEND, reviewed).await.unwrap_err();
    assert_eq!(replay.code, Code::Uncertain);
    assert_eq!(replay.data.unwrap()["receipt_id"], receipt);
    let thread = owner.call("inbox.thread", json!({"id":view["thread"]["id"]})).await.unwrap();
    let outgoing = &thread["messages"][1];
    assert_eq!(outgoing["delivery"], "uncertain");
    assert_eq!(outgoing["receipt_id"], receipt);
    assert!(outgoing["external_id"].is_null());
    assert_eq!(m.posts.lock().unwrap().len(), 1);
    assert_eq!(m.posts.lock().unwrap()[0]["chatId"], CHAT);
    assert!(m.posts.lock().unwrap()[0]["file"].is_object());
    reopened.shutdown().await;
}
