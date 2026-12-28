use super::*;

pub(super) const REVIEW: &str = "inbox.whatsapp_review";
pub(super) const SEND: &str = "inbox.whatsapp_reply";

pub(super) async fn send_text(
    State(m): State<Arc<Mock>>,
    headers: HeaderMap,
    Json(input): Json<Value>,
) -> Json<Value> {
    m.check(headers, input["session"].as_str().unwrap());
    m.posts.lock().unwrap().push(input.clone());
    if m.pause_post.load(Ordering::SeqCst) {
        m.entered.notify_one();
        m.resume.notified().await;
    }
    Json(m.response.lock().unwrap().clone().unwrap_or_else(|| {
        json!({
            "id":format!("true_{CHAT}_sent"),"fromMe":true,"from":PHONE,"to":CHAT,
            "body":input["text"],"hasMedia":false,"private":"private-provider-answer"
        })
    }))
}

pub(super) async fn import(c: &Ctx, m: &Mock, id: &str, external: &str) -> Value {
    c.k.clock().advance(2 * SECOND);
    *m.messages.lock().unwrap() = vec![json!({
        "id":external,"fromMe":false,"from":CHAT,"to":PHONE,"hasMedia":false,
        "timestamp":c.k.now()/SECOND-1,"body":"When can I collect my order?"
    })];
    assert_eq!(c.call(IMPORT, json!({"id":id,"chat":CHAT})).await.unwrap()["added"], 1);
    let list = c.call("inbox.threads", json!({"connection_id":id})).await.unwrap();
    c.call("inbox.thread", json!({"id":list[0]["id"]})).await.unwrap()
}

pub(super) fn request(view: &Value, text: &str) -> Value {
    json!({"thread_id":view["thread"]["id"],"reply_revision":view["reply_revision"],"text":text})
}

#[tokio::test]
async fn only_the_reviewed_direct_text_leaves_and_its_echo_is_not_a_manual_reply() {
    let (m, port) = server().await;
    let outreach = common::Outreach::default();
    let k = common::kernel(Some(outreach.clone())).await;
    let c = testkit::owner(&k);
    let id = start(&c, &port).await;
    link(&c, &m, &id).await;
    let view = import(&c, &m, &id, "first").await;
    let tid = &view["thread"]["id"];
    let text = "This afternoon.\nPlease bring the slip.";
    let input = request(&view, text);
    let review = c.call(REVIEW, input.clone()).await.unwrap();
    assert_eq!(review["from"], "+12025550101");
    assert_eq!(review["to"], "+12025550102");
    assert_eq!(review["text"], text);
    assert!(view["route"].is_null());
    assert!(c.call(SEND, input).await.is_err());
    for (field, value) in [
        ("from", "+12025550103"),
        ("to", "123456@g.us"),
        ("text", "Other words"),
        ("thread_id", "another"),
        ("review", "guess"),
        ("reply_revision", "older"),
        ("key", "different"),
        ("attachments", "file"),
    ] {
        let mut changed = review.clone();
        changed[field] = json!(value);
        assert!(c.call(SEND, changed).await.is_err(), "{field}");
    }
    let blocked = c.call(REVIEW, request(&view, "blocked")).await.unwrap();
    assert_eq!(c.call(SEND, blocked).await.unwrap_err().code, Code::Denied);
    assert!(c.call("inbox.send", json!({"thread_id":tid,"key":"generic","text":text})).await.is_err());
    assert!(m.posts.lock().unwrap().is_empty());
    m.expect_sent.store(true, Ordering::SeqCst);
    let (first, duplicate) = tokio::join!(c.call(SEND, review.clone()), c.call(SEND, review.clone()));
    let sent = first.as_ref().or(duplicate.as_ref()).unwrap();
    assert_eq!(sent["delivery"], "sent");
    assert!(sent["receipt_id"].is_string());
    for result in [&first, &duplicate] {
        match result {
            Ok(message) => assert_eq!(message["receipt_id"], sent["receipt_id"]),
            Err(e) => assert_eq!(e.code, Code::Uncertain, "{e:?}"),
        }
    }
    assert_eq!(c.call(SEND, review).await.unwrap()["receipt_id"], sent["receipt_id"]);
    assert_eq!(
        *m.posts.lock().unwrap(),
        vec![json!({
            "session":m.names.lock().unwrap()[0],"chatId":CHAT,"text":text,"linkPreview":false
        })]
    );
    let calls = outreach.named("outreach.preflight");
    assert_eq!(calls.last().unwrap()["to"], "+12025550102");
    assert_eq!(calls.last().unwrap()["from"]["connection_id"], id);
    let receipts = c.call("receipts.list", json!({})).await.unwrap();
    let receipt = receipts.as_array().unwrap().iter().find(|r| r["id"] == sent["receipt_id"]).unwrap();
    assert_eq!(receipt["state"], "confirmed");
    assert_eq!(receipt["attempts"], 1);
    for private in [KEY, "private-provider-answer", "This afternoon.", "true_"] {
        assert!(!receipt.to_string().contains(private));
    }
    k.clock().advance(5 * SECOND);
    m.expect_sent.store(true, Ordering::SeqCst);
    *m.messages.lock().unwrap() = vec![
        json!({"id":format!("true_{CHAT}_sent"),"from":PHONE,"to":CHAT,"fromMe":true,"hasMedia":false,"body":text,"timestamp":testkit::START/SECOND+2}),
        json!({"id":"manual","from":PHONE,"to":CHAT,"fromMe":true,"hasMedia":false,"body":"After lunch","timestamp":testkit::START/SECOND+3}),
        json!({"id":"next","from":CHAT,"fromMe":false,"hasMedia":false,"body":"Great","timestamp":testkit::START/SECOND+4}),
        json!({"id":"quoted","from":CHAT,"fromMe":false,"hasMedia":false,"body":"Which slip?","timestamp":testkit::START/SECOND+5,"replyTo":{"id":"sent","participant":PHONE}}),
    ];
    let both = json!({"id":id,"chat":CHAT,"include_sent":true});
    assert_eq!(c.call(IMPORT, both).await.unwrap(), json!({"added":3,"duplicates":1,"complete":true}));
    let thread = c.call("inbox.thread", json!({"id":tid})).await.unwrap();
    let messages = &thread["messages"];
    assert_eq!(messages[2]["author"], "linked_device");
    assert_eq!(messages[3]["meta"]["reply_to_message_id"], messages[2]["id"]);
    assert_eq!(messages[4]["meta"]["reply_to_message_id"], sent["id"]);
    assert_eq!(messages[4]["meta"]["reply_basis"], "quoted");
    k.shutdown().await;
}

#[tokio::test]
async fn missing_bridge_guards_new_messages_and_changed_or_revoked_accounts_prevent_dispatch() {
    let (m, port) = server().await;
    let k = common::kernel(Some(common::Outreach::default())).await;
    let c = testkit::owner(&k);
    let id = start(&c, &port).await;
    link(&c, &m, &id).await;
    let view = import(&c, &m, &id, "first").await;
    let old = c.call(REVIEW, request(&view, "Tomorrow")).await.unwrap();
    let next = import(&c, &m, &id, "second").await;
    assert!(c.call(SEND, old).await.is_err());
    let review = c.call(REVIEW, request(&next, "Tomorrow")).await.unwrap();
    m.status.lock().unwrap()["config"] = Value::Null;
    assert_eq!(c.call(SEND, review.clone()).await.unwrap_err().code, Code::NotAllowedNow);
    m.status("WORKING", Some("12025550104@c.us"));
    assert_eq!(c.call(SEND, review.clone()).await.unwrap_err().code, Code::AuthRequired);
    assert_eq!(c.call("connections.get", json!({"id":id})).await.unwrap()["state"], "expired");
    assert!(c.call(SEND, review).await.is_err());
    assert!(m.posts.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn revoking_while_the_bridge_checks_identity_wins() {
    let (m, port) = server().await;
    let k = common::kernel(Some(common::Outreach::default())).await;
    let c = testkit::owner(&k);
    let id = start(&c, &port).await;
    link(&c, &m, &id).await;
    let view = import(&c, &m, &id, "first").await;
    let review = c.call(REVIEW, request(&view, "Tomorrow")).await.unwrap();
    m.pause.store(true, Ordering::SeqCst);
    let revoke = async {
        m.entered.notified().await;
        c.call("connections.remove", json!({"id":id})).await.unwrap();
        m.resume.notify_one();
    };
    let (result, ()) = tokio::join!(c.call(SEND, review), revoke);
    assert!(result.is_err());
    assert!(m.posts.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn an_incomplete_answer_blocks_retries_even_after_relinking_until_the_owner_checks() {
    let (m, port) = server().await;
    let k = common::kernel(Some(common::Outreach::default())).await;
    let c = testkit::owner(&k);
    let id = start(&c, &port).await;
    link(&c, &m, &id).await;
    let view = import(&c, &m, &id, "first").await;
    let review = c.call(REVIEW, request(&view, "Tomorrow")).await.unwrap();
    *m.response.lock().unwrap() = Some(json!({"id":"unverified","body":"private-provider-answer"}));
    m.expect_sent.store(true, Ordering::SeqCst);
    let error = c.call(SEND, review.clone()).await.unwrap_err();
    assert_eq!(error.code, Code::Uncertain);
    let receipt = error.data.unwrap()["receipt_id"].clone();
    let original = json!({"id":view["thread"]["id"]});
    let thread = c.call("inbox.thread", original.clone()).await.unwrap();
    assert_eq!(thread["messages"][1]["delivery"], "uncertain");
    assert_eq!(thread["messages"][1]["receipt_id"], receipt);
    assert_eq!(c.call(SEND, review.clone()).await.unwrap_err().data.unwrap()["receipt_id"], receipt);
    c.call("connections.remove", json!({"id":id})).await.unwrap();
    let new = start(&c, &port).await;
    link(&c, &m, &new).await;
    m.expect_sent.store(false, Ordering::SeqCst);
    let latest = import(&c, &m, &new, "new").await;
    assert!(c.call(SEND, review).await.is_err());
    let again = c.call(REVIEW, request(&latest, "Tomorrow")).await.unwrap();
    let err = c.call(SEND, again).await.unwrap_err();
    assert_eq!(err.code, Code::Uncertain);
    assert_eq!(err.data.unwrap()["receipt_id"], receipt);
    assert_eq!(m.posts.lock().unwrap().len(), 1);
    c.call("receipts.settle", json!({"id":receipt,"happened":true})).await.unwrap();
    testkit::eventually("owner decision mirrored to outbox", || {
        k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT state FROM inbox_outbox WHERE receipt_id=?",
                    [receipt.as_str().unwrap()],
                    |r| r.get::<_, String>(0),
                )? == "sent")
            })
            .unwrap()
    })
    .await;
    assert_eq!(m.posts.lock().unwrap().len(), 1);
    k.shutdown().await;
}

#[tokio::test]
async fn a_group_or_an_opt_out_cannot_use_the_direct_review() {
    let (m, port) = server().await;
    let k = common::kernel(Some(common::Outreach::default())).await;
    let c = testkit::owner(&k);
    let id = start(&c, &port).await;
    link(&c, &m, &id).await;
    let view = import(&c, &m, &id, "first").await;
    let tid = view["thread"]["id"].as_str().unwrap();
    let input = request(&view, "Tomorrow");
    let review = c.call(REVIEW, input.clone()).await.unwrap();
    // Even a malformed workspace with a group flagged as direct is refused.
    for (group, destination) in [(true, CHAT), (false, "12025550102@g.us"), (false, "12025550102@lid")] {
        c.write(|tx| {
            tx.execute(
                "UPDATE inbox_threads SET group_chat=?, external_thread=? WHERE id=?",
                chausar_kernel::rusqlite::params![group, destination, tid],
            )?;
            Ok(())
        })
        .unwrap();
        let changed = c.call("inbox.thread", json!({"id":tid})).await.unwrap();
        assert!(c.call(REVIEW, request(&changed, "Tomorrow")).await.is_err());
        assert!(c.call(SEND, review.clone()).await.is_err());
    }
    c.write(|tx| {
        tx.execute("UPDATE inbox_threads SET group_chat=0, external_thread=? WHERE id=?", [CHAT, tid])?;
        Ok(())
    })
    .unwrap();
    k.clock().advance(SECOND);
    *m.messages.lock().unwrap() = vec![json!({"from":CHAT,"fromMe":false,"hasMedia":false,
        "body":"STOP","timestamp":k.now()/SECOND,"id":"stop"})];
    c.call(IMPORT, json!({"id":id,"chat":CHAT})).await.unwrap();
    let stopped = c.call("inbox.thread", json!({"id":tid})).await.unwrap();
    assert!(stopped["person"]["opted_out_at"].is_number());
    assert!(c.call(REVIEW, request(&stopped, "Tomorrow")).await.is_err());
    assert!(c.call(SEND, review).await.is_err());
    assert!(m.posts.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn losing_the_caller_after_the_post_keeps_the_uncertain_receipt() {
    let (m, port) = server().await;
    let k = common::kernel(Some(common::Outreach::default())).await;
    let c = testkit::owner(&k);
    let id = start(&c, &port).await;
    link(&c, &m, &id).await;
    let view = import(&c, &m, &id, "first").await;
    let review = c.call(REVIEW, request(&view, "Tomorrow")).await.unwrap();
    m.expect_sent.store(true, Ordering::SeqCst);
    m.pause_post.store(true, Ordering::SeqCst);
    tokio::select! {
        _ = m.entered.notified() => (),
        result = c.call(SEND,review.clone()) => panic!("unexpected completion {result:?}"),
    }
    m.resume.notify_one();
    let error = c.call(SEND, review).await.unwrap_err();
    assert_eq!(error.code, Code::Uncertain);
    let receipt = error.data.unwrap()["receipt_id"].as_str().unwrap().to_owned();
    testkit::eventually("interrupted send retains its receipt", || {
        k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM inbox_outbox WHERE state='uncertain' AND receipt_id=?)",
                    [&receipt],
                    |r| r.get::<_, bool>(0),
                )?)
            })
            .unwrap()
    })
    .await;
    assert_eq!(m.posts.lock().unwrap().len(), 1);
    k.shutdown().await;
}
