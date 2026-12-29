//! Reviewed copies through the actual inbox, outreach and loopback SMTP.
use super::*;

async fn reviewed() -> (Ctx, Server, Value, Value) {
    let k = testkit::kernel(vec![Box::new(Connect::default()), Box::new(chausar_outreach::Outreach)]).await;
    let c = testkit::owner(&k);
    let server = Server::default();
    let id = connect(&c, server.clone(), DESK).await;
    let row = c.call("connections.get", json!({"id":id})).await.unwrap();
    let letter = json!({"channel":"mail","to":CUSTOMER,"from":{"connection_id":id,"account_id":DESK},
        "subject":SUBJECT,"text":"Please check the order.","key":"letter",
        "owner_cc":{"addresses":"buyer@shop.test","mailbox_updated_at":row["updated_at"]}});
    let draft = c.call("inbox.draft", letter).await.unwrap();
    let mut send = json!({"key":"reviewed","draft_id":draft["id"],"thread_id":draft["thread_id"],
        "route":draft["meta"]["reply_route"],"reply_revision":draft["meta"]["reply_revision"],
        "text":draft["text"],"subject":draft["subject"],"owner_cc":draft["meta"]["owner_cc"],
        "expect":draft["meta"]["expect"],"files":draft["meta"]["files"]});
    send["owner_cc"]["review"] = draft["meta"]["cc_review"].clone();
    (c, server, id, send)
}

#[tokio::test]
async fn a_reviewed_copy_takes_every_place_or_none() {
    let (c, server, id, send) = reviewed().await;
    let counted = || {
        c.read(|db| Ok(db.query_row("SELECT count(*) FROM outreach_sends", [], |r| r.get::<_, i64>(0))?))
            .unwrap()
    };
    c.call("outreach.limits_save", json!({"daily":1})).await.unwrap();
    let error = c.call("inbox.send", send.clone()).await.unwrap_err();
    assert_eq!(error.code, Code::Denied, "{error:?}");
    assert_eq!(error.data.unwrap()["blocks"][0]["code"], "limit_day");
    assert!(server.lock().unwrap().envelope.is_empty());
    assert_eq!(counted(), 0);
    let single = json!({"channel":"mail","to":"different@shop.test","from":{"connection_id":id},
        "subject":SUBJECT,"text":"Ready for pickup.","key":"only"});
    assert_eq!(c.call("inbox.send", single).await.unwrap()["state"], "sent");
    assert_eq!(counted(), 1);
    c.call("outreach.limits_save", json!({"daily":3})).await.unwrap();
    c.call("suppression.add", json!({"value":"buyer@shop.test","reason":"stop"})).await.unwrap();
    let error = c.call("inbox.send", send.clone()).await.unwrap_err();
    assert_eq!(error.data.unwrap()["blocks"][0]["code"], "suppressed");
    assert_eq!(counted(), 1);
    c.call("suppression.remove", json!({"value":"buyer@shop.test","reason":"requested again"}))
        .await
        .unwrap();
    assert_eq!(c.call("inbox.send", send.clone()).await.unwrap()["state"], "sent");
    assert_eq!(c.call("inbox.send", send).await.unwrap()["state"], "sent");
    assert_eq!(server.lock().unwrap().submissions.len(), 2);
    assert_eq!(counted(), 3);
    c.k.shutdown().await;
}

#[tokio::test]
async fn held_copies_count_only_at_dispatch_and_follow_the_same_receipt() {
    let (c, server, id, send) = reviewed().await;
    let check = json!({"channel":"mail","to":CUSTOMER,"copies":["buyer@shop.test"],
        "from":{"connection_id":id},"text":"Please check the order."});
    assert_eq!(c.call("outreach.preflight", check).await.unwrap_err().code, Code::InvalidInput);
    c.call("outreach.limits_save", json!({"domain_daily":1})).await.unwrap();
    let error = c.call("inbox.send", send.clone()).await.unwrap_err();
    assert_eq!(error.data.unwrap()["blocks"][0]["code"], "limit_domain");
    c.call("outreach.limits_save", json!({"domain_daily":2})).await.unwrap();
    c.call("inbox.settings_save", json!({"quiet_from":0,"quiet_to":23})).await.unwrap();
    server.lock().unwrap().lose_ack = true;
    let pending = c.call("inbox.send", send).await.unwrap();
    assert_eq!(pending["state"], "queued");
    assert!(server.lock().unwrap().envelope.is_empty());
    assert_eq!(c.call("outreach.health", json!({})).await.unwrap()["sent_today"], 0);
    c.k.clock().advance(pending["scheduled_for"].as_i64().unwrap() - c.k.now() + 1000);
    let uncertain = || {
        c.read(|db| {
            Ok(db
                .query_row("SELECT id FROM receipts WHERE tool='mail.send' AND state='uncertain'", [], |r| {
                    r.get::<_, String>(0)
                })
                .ok())
        })
        .unwrap()
    };
    testkit::eventually("SMTP acknowledgement lost", || uncertain().is_some()).await;
    assert_eq!(c.call("outreach.health", json!({})).await.unwrap()["sent_today"], 2);
    c.call("receipts.settle", json!({"id":uncertain().unwrap(),"happened":false})).await.unwrap();
    assert_eq!(c.call("outreach.health", json!({})).await.unwrap()["sent_today"], 0);
    assert_eq!(server.lock().unwrap().submissions.len(), 1);
    c.k.shutdown().await;
}

#[tokio::test]
async fn a_refused_letter_must_fit_the_remaining_limit_when_retried() {
    let (c, server, id, send) = reviewed().await;
    c.call("outreach.limits_save", json!({"daily":2})).await.unwrap();
    server.lock().unwrap().reject_data = true;
    let rejection = c.call("inbox.send", send.clone()).await.unwrap_err();
    assert_eq!(rejection.code, Code::InvalidInput);
    assert_eq!(c.call("outreach.health", json!({})).await.unwrap()["sent_today"], 0);
    server.lock().unwrap().reject_data = false;
    let single = json!({"channel":"mail","to":"different@shop.test","from":{"connection_id":id},
        "subject":SUBJECT,"text":"Ready for pickup.","key":"only"});
    assert_eq!(c.call("inbox.send", single).await.unwrap()["state"], "sent");
    let attempts = server.lock().unwrap().envelope.len();
    let error = c.call("inbox.send", send.clone()).await.unwrap_err();
    assert_eq!(error.data.unwrap()["blocks"][0]["code"], "limit_day");
    assert_eq!(server.lock().unwrap().envelope.len(), attempts);
    assert_eq!(c.call("outreach.health", json!({})).await.unwrap()["sent_today"], 1);
    c.call("outreach.limits_save", json!({"daily":3})).await.unwrap();
    assert_eq!(c.call("inbox.send", send).await.unwrap()["state"], "sent");
    assert_eq!(c.call("outreach.health", json!({})).await.unwrap()["sent_today"], 3);
    c.k.shutdown().await;
}
