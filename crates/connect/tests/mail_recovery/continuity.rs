use super::*;

#[tokio::test]
async fn text_only_copy_checks_the_source_and_empty_destination_together_and_keeps_both_after_restart() {
    let (k, c, _, id, v) = fixture(Autonomy::Prepare).await;
    let original = named(&v, "1");
    let target = named(&v, "2");
    let empty = read(&c, &target).await;
    let mut first = variant(&original, &read(&c, &original).await["version"], "Original", "first");
    first["reply"]["subject"] = json!("Prior quote");
    first["reply"]["files"] =
        json!([{"id":"old","name":"old.csv","path":"Prices/old.csv","version":3,"sha256":"e".repeat(64)}]);
    let saved = c.call(KEEP, first.clone()).await.unwrap();
    let mut copy = variant(&target, &empty["version"], "नया दाम", "copy");
    copy["copy_text_from"] = saved["version"].clone();
    for (field, value) in [
        ("text", json!("Other text")),
        ("key", json!("first")),
        ("files", first["reply"]["files"].clone()),
        ("subject", first["reply"]["subject"].clone()),
    ] {
        let mut changed = copy.clone();
        changed["reply"][field] = value;
        c.call(KEEP, changed).await.unwrap_err();
    }
    let mut foreign = target.clone();
    foreign["login"] = json!("b".repeat(64));
    let mut wrong = copy.clone();
    wrong["editor"] = foreign.clone();
    wrong["version"] = read(&c, &foreign).await["version"].clone();
    c.call(KEEP, wrong).await.unwrap_err();
    let mut updated = first.clone();
    updated["version"] = saved["version"].clone();
    updated["reply"]["key"] = json!("new-key");
    updated["reply"]["subject"] = json!("New subject, same words");
    let current = c.call(KEEP, updated.clone()).await.unwrap();
    assert_eq!(c.call(KEEP, copy.clone()).await.unwrap_err().code, Code::Conflict);
    assert!(read(&c, &target).await.get("reply").is_none());
    copy["copy_text_from"] = current["version"].clone();
    let done = c.call(KEEP, copy.clone()).await.unwrap();
    let mut overwrite = copy.clone();
    overwrite["version"] = done["version"].clone();
    overwrite["reply"]["key"] = json!("replace");
    c.call(KEEP, overwrite.clone()).await.unwrap_err();
    overwrite.as_object_mut().unwrap().remove("reply");
    c.call(KEEP, overwrite).await.unwrap_err();
    let home = testkit::power_cut(&k).home(&k).await;
    let k = testkit::open(home, Clock::manual(testkit::START), modules(Autonomy::Prepare));
    let c = testkit::owner(&k);
    assert_eq!(read(&c, &original).await["reply"], updated["reply"]);
    assert_eq!(read(&c, &target).await["reply"], copy["reply"]);
    assert_eq!(view(&c, &id).await["messages"], v["messages"]);
    assert_eq!(c.call("receipts.list", json!({})).await.unwrap(), json!([]));
    k.shutdown().await;
}

#[tokio::test]
async fn changing_the_mailbox_behind_the_same_address_keeps_the_original_outbox_draft_bound() {
    let (k, c, account, id, v) = fixture(Autonomy::Prepare).await;
    let from = &v["mail_sender"];
    assert_eq!(from["email"], "desk@example.test");
    assert_eq!(from["account_id"], "desk@example.test");
    assert!(from["updated_at"].is_number());
    let draft = c
        .call(
            "inbox.draft",
            json!({"thread_id":id, "route":v["route"], "reply_revision":v["reply_revision"],
        "text":"Please check the updated estimate.", "key":"saved"}),
        )
        .await
        .unwrap();
    assert_eq!(draft["meta"]["mail_binding"], from["binding"]);
    c.write(|tx| {
        tx.execute(
            "UPDATE connections SET config=json_set(config,'$.username','second@example.test') WHERE id=?",
            [&account],
        )?;
        Ok(())
    })
    .unwrap();
    let changed = view(&c, &id).await;
    assert_eq!(changed["route"], v["route"]);
    assert_eq!(changed["mail_sender"]["email"], from["email"]);
    assert_ne!(changed["mail_sender"]["binding"], from["binding"]);
    assert_ne!(changed["mail_edit"], v["mail_edit"]);
    let saved = changed["messages"].as_array().unwrap().iter().find(|m| m["id"] == draft["id"]).unwrap();
    assert_eq!(saved["delivery"], "draft");
    assert_eq!(saved["meta"]["mail_binding"], from["binding"]);
    assert!(!changed.to_string().contains("second@example.test"));
    c.call("inbox.mail_recovery", editor(&v)).await.unwrap_err();
    assert!(read(&c, &editor(&changed)).await.get("reply").is_none());
    assert_eq!(c.call("receipts.list", json!({})).await.unwrap(), json!([]));
    k.shutdown().await;
}
