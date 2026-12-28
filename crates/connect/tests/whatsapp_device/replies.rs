use super::*;

fn text(id: &str, at: i64, sent: bool, body: &str) -> Value {
    let (from, to) = if sent { (PHONE, CHAT) } else { (CHAT, PHONE) };
    json!({"id":id, "from":from, "to":to, "body":body, "fromMe":sent,
           "hasMedia":false, "timestamp":testkit::START/SECOND+at})
}

#[tokio::test]
async fn a_single_import_can_add_linked_context_without_replaying_received_or_overriding_quotes() {
    let (m, port) = server().await;
    let k = common::kernel(None).await;
    let c = testkit::owner(&k);
    let id = start(&c, &port).await;
    link(&c, &m, &id).await;
    k.clock().advance(10 * SECOND);
    let mut quoted = text("quoted", 5, false, "The earlier one");
    quoted["replyTo"] = json!({"id":"original", "participant":PHONE, "body":"private quoted copy"});
    *m.messages.lock().unwrap() = vec![
        quoted,
        text("follow", 4, false, "That works"),
        text("latest", 3, true, "Stop messaging this fictional address"),
        text(&format!("true_{CHAT}_original"), 2, true, "Private linked text"),
        text("first", 1, false, "When?"),
    ];
    let input = json!({"id":id,"chat":CHAT});
    let both = json!({"id":id,"chat":CHAT,"include_sent":true});
    assert_eq!(c.call(IMPORT, input.clone()).await.unwrap()["added"], 3);
    let rows = c.call("inbox.threads", json!({"channel":ID})).await.unwrap();
    let thread = json!({"id":rows[0]["id"]});
    let before = c.call("inbox.thread", thread.clone()).await.unwrap();
    assert!(!before.to_string().contains("Private linked text"));
    assert!(!before.to_string().contains("private quoted copy"));
    assert!(before["messages"][1]["meta"]["reply_to_message_id"].is_null());

    m.expect_sent.store(true, Ordering::SeqCst);
    assert_eq!(
        c.call(IMPORT, both.clone()).await.unwrap(),
        json!({"added":2,"duplicates":3,"complete":true})
    );
    assert_eq!(c.call(IMPORT, both).await.unwrap(), json!({"added":0,"duplicates":5,"complete":true}));
    let view = c.call("inbox.thread", thread.clone()).await.unwrap();
    let messages = view["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 5);
    assert_eq!(messages[1]["text"], "Private linked text");
    for item in [&messages[1], &messages[2]] {
        assert_eq!(item["direction"], "out");
        assert_eq!(item["author"], "linked_device");
        assert_eq!(item["meta"]["untrusted"], true);
        assert!(item["delivery"].is_null());
    }
    assert_eq!(messages[3]["meta"]["reply_to_message_id"], messages[2]["id"]);
    assert_eq!(messages[3]["meta"]["reply_basis"], "preceding");
    assert_eq!(messages[4]["meta"]["reply_to_message_id"], messages[1]["id"]);
    assert_eq!(messages[4]["meta"]["reply_basis"], "quoted");
    assert!(view["route"].is_null());
    assert_eq!(view["thread"]["unread"], 3);
    assert!(view["person"]["opted_out_at"].is_null());
    assert_eq!(c.call("approvals.list", json!({})).await.unwrap(), json!([]));
    k.db().read(|db| {
        let count = |sql| db.query_row(sql, [], |r| r.get::<_,i64>(0));
        assert_eq!(count("SELECT count(*) FROM inbox_outbox")?, 0);
        assert_eq!(count("SELECT count(*) FROM events WHERE topic='inbox' AND kind='linked_context_added'")?, 1);
        assert_eq!(count("SELECT count(*) FROM events WHERE topic='inbox' AND kind='received'")?, 3);
        assert_eq!(count("SELECT count(*) FROM events WHERE data LIKE '%Private linked text%' OR data LIKE '%Stop messaging%'")?, 0);
        Ok(())
    }).unwrap();

    // A later incoming-only check can use context already imported, without new sent texts.
    m.expect_sent.store(false, Ordering::SeqCst);
    *m.messages.lock().unwrap() = vec![text("hidden", 6, true, "Do not share"), text("next", 7, false, "OK")];
    assert_eq!(c.call(IMPORT, input).await.unwrap()["added"], 1);
    let again = c.call("inbox.thread", thread).await.unwrap();
    assert!(!again.to_string().contains("Do not share"));
    assert_eq!(again["messages"][5]["meta"]["reply_to_message_id"], messages[2]["id"]);
    k.shutdown().await;
}

#[tokio::test]
async fn only_verified_direct_text_can_anchor_a_reply_and_ambiguous_quotes_or_times_stay_unlinked() {
    let (m, port) = server().await;
    let k = common::kernel(None).await;
    let c = testkit::owner(&k);
    let id = start(&c, &port).await;
    link(&c, &m, &id).await;
    k.clock().advance(10 * SECOND);
    m.expect_sent.store(true, Ordering::SeqCst);
    let mut items = vec![
        text("old", 0, true, "Excluded"),
        text("future", 11, true, "Excluded"),
        text("one", 1, true, "One"),
        text("two", 3, true, "Two"),
        text("three", 3, true, "Three"),
        text("same", 3, false, "Same second"),
        text("tie", 4, false, "Tied candidates"),
    ];
    for (key, val) in [
        ("to", json!("12025550103@c.us")),
        ("from", json!("12025550103@c.us")),
        ("to", Value::Null),
        ("to", json!("123456@g.us")),
        ("participant", json!(PHONE)),
        ("id", json!("true_123456@g.us_other")),
        ("chatId", json!("123456@g.us")),
        ("hasMedia", json!(true)),
    ] {
        let mut bad = text(&format!("bad{}", items.len()), 2, true, "Excluded");
        bad[key] = val;
        items.push(bad);
    }
    for quote in [
        json!({"id":"missing"}),
        json!({"body":"Excluded"}),
        json!({"id":"one","chatId":"123456@g.us"}),
        json!({"id":"one","participant":CHAT}),
        json!({"id":"two"}),
    ] {
        let mut reply = text(&format!("reply{}", items.len()), 2, false, "No match");
        reply["replyTo"] = quote;
        items.push(reply);
    }
    *m.messages.lock().unwrap() = items;
    let chats = c.call(CHATS, json!({"id":id})).await.unwrap();
    assert_eq!(chats["chats"].as_array().unwrap().len(), 1);
    let both = json!({"id":id,"chat":CHAT,"include_sent":true});
    assert_eq!(c.call(IMPORT, both).await.unwrap()["added"], 10);
    let rows = c.call("inbox.threads", json!({})).await.unwrap();
    let view = c.call("inbox.thread", json!({"id":rows[0]["id"]})).await.unwrap();
    assert!(!view.to_string().contains("Excluded"));
    for m in view["messages"].as_array().unwrap() {
        assert!(m["meta"]["reply_to_message_id"].is_null());
    }
    k.shutdown().await;
}
