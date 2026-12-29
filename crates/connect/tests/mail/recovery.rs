use super::{Box_, Code, Outreach, connect, imap, kernel, smtp, testkit};
use serde_json::{Value, json};
use std::sync::Arc;

fn credentials(ip: u16, sp: u16) -> Value {
    json!({"address":"shop@example.test", "imap_host":"127.0.0.1", "imap_port":ip.to_string(),
        "smtp_host":"127.0.0.1", "smtp_port":sp.to_string(), "password":"app-pass"})
}

#[tokio::test]
async fn check_verifies_outgoing_login_without_an_envelope_and_repair_rechecks_it() {
    let b = Arc::new(Box_::default());
    let (ip, sp) = (imap(b.clone()).await, smtp(b.clone()).await);
    let k = kernel(None).await;
    let c = testkit::owner(&k);
    let values = credentials(ip, sp);
    *b.refuse_login.lock().unwrap() = true;
    let id = connect(&c, "mail", values.clone(), json!({"plain":true})).await;
    let checked = c.call("connections.test", json!({"id":id})).await.unwrap();
    assert_eq!(checked["state"], "expired", "{checked}");
    assert_eq!(checked["problem"], "The SMTP server refused the sign-in.");
    c.call("connections.repair", json!({"id":id})).await.unwrap();
    *b.refuse_login.lock().unwrap() = false;
    let mut repaired = values;
    repaired["username"] = json!("shop@example.test");
    c.call("connections.finish", json!({"connection_id":id,"values":repaired})).await.unwrap();
    let checked = c.call("connections.test", json!({"id":id})).await.unwrap();
    assert_eq!(checked["state"], "ready");
    assert!(checked["problem"].is_null());
    assert!(b.envelope.lock().unwrap().is_empty());
    assert!(b.received.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn rejects_invalid_server_settings_before_signing_in() {
    let k = kernel(None).await;
    let c = testkit::owner(&k);
    for (key, value) in [
        ("smtp_port", "0"),
        ("imap_port", "993x"),
        ("smtp_port", "65536"),
        ("address", "shop@example.test,other@example.test"),
        ("smtp_host", "not a hostname"),
    ] {
        let mut values = credentials(1, 1);
        values[key] = json!(value);
        let step =
            c.call("connections.start", json!({"connector":"mail","config":{"plain":true}})).await.unwrap();
        let err = c
            .call("connections.finish", json!({"connection_id":step["connection_id"],"values":values}))
            .await
            .unwrap_err();
        assert_eq!(err.code, Code::InvalidInput, "{key}: {err:?}");
    }
    k.shutdown().await;
}

#[tokio::test]
async fn draft_pins_file_bytes_type_and_mail_servers_even_if_the_address_stays_the_same() {
    let b = Arc::new(Box_::default());
    let (ip, sp) = (imap(b.clone()).await, smtp(b.clone()).await);
    let k = kernel(Some(Outreach::default())).await;
    let c = testkit::owner(&k);
    let id = connect(&c, "mail", credentials(ip, sp), json!({"plain":true})).await;
    let input = json!({"channel":"mail","from":{"connection_id":id,"account_id":"shop@example.test"},
        "to":"client@example.test","text":"Review this proof.","key":"proof",
        "attachments":[{"name":"proof.txt","mime":"text/plain","base64":"YWJj"}]});
    let draft = c.call("inbox.draft", input.clone()).await.unwrap();
    assert_eq!(c.call("inbox.draft", input.clone()).await.unwrap()["id"], draft["id"]);
    for (field, change) in [("base64", "ZGVm"), ("mime", "application/pdf")] {
        let mut altered = input.clone();
        altered["attachments"][0][field] = json!(change);
        let e = c.call("inbox.send", altered).await.unwrap_err();
        assert_eq!(e.code, Code::InvalidInput);
        assert_eq!(e.data.unwrap()["differs"], "attachments");
    }
    c.write(|tx| {
        tx.execute(
            "UPDATE connections SET config=json_set(config,'$.username','new-login') WHERE id=?",
            [&id],
        )?;
        Ok(())
    })
    .unwrap();
    let e = c.call("inbox.send", json!({"draft_id":draft["id"],"key":"proof"})).await.unwrap_err();
    assert_eq!(e.code, Code::Conflict);
    assert!(b.envelope.lock().unwrap().is_empty());
    assert!(b.received.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn reconnecting_the_same_address_cannot_repeat_an_uncertain_message_under_a_new_key() {
    let b = Arc::new(Box_::default());
    *b.drop_after_data.lock().unwrap() = true;
    let (ip, sp) = (imap(b.clone()).await, smtp(b.clone()).await);
    let k = kernel(Some(Outreach::default())).await;
    let c = testkit::owner(&k);
    let first = connect(&c, "mail", credentials(ip, sp), json!({"plain":true})).await;
    let input = |id: &str, key: &str| {
        json!({"channel":"mail","from":{"connection_id":id},
        "to":"reader@example.test","subject":"Proof","text":"Check this proof.","key":key})
    };
    assert_eq!(c.call("inbox.send", input(&first, "one")).await.unwrap_err().code, Code::Uncertain);
    c.call("connections.remove", json!({"id":first})).await.unwrap();
    let next = connect(&c, "mail", credentials(ip, sp), json!({"plain":true})).await;
    assert_ne!(first, next);
    let repeated = c.call("inbox.send", input(&next, "two")).await.unwrap_err();
    assert_eq!(repeated.code, Code::Conflict, "{repeated:?}");
    assert!(repeated.message.contains("Check Sent"));
    assert_eq!(b.received.lock().unwrap().len(), 1);
    k.shutdown().await;
}

#[tokio::test]
async fn a_checkpoint_cannot_be_used_by_a_different_login_on_the_same_server() {
    let b = Arc::new(Box_::default());
    let (ip, sp) = (imap(b.clone()).await, smtp(b.clone()).await);
    let k = kernel(None).await;
    let c = testkit::owner(&k);
    let values = credentials(ip, sp);
    let id = connect(&c, "mail", values.clone(), json!({"plain":true})).await;
    let checkpoint = || c.read(|db| chausar_connect::connection::cursor(db, &id)).unwrap();
    testkit::eventually("first IMAP checkpoint", || checkpoint().is_some()).await;
    let original = checkpoint().unwrap();
    assert!(original["imap_account"].is_string());
    assert!(!original.to_string().contains("shop@example.test"));
    c.call("connections.repair", json!({"id":id})).await.unwrap();
    let mut different = values.clone();
    different["username"] = json!("other-login");
    let err = c.call("connections.finish", json!({"connection_id":id,"values":different})).await.unwrap_err();
    assert_eq!(err.code, Code::AuthRequired);
    assert_eq!(checkpoint(), Some(original.clone()));
    c.call("connections.repair", json!({"id":id})).await.unwrap();
    let mut repaired = values;
    repaired["username"] = json!("shop@example.test");
    let ok = c.call("connections.finish", json!({"connection_id":id,"values":repaired})).await.unwrap();
    assert_eq!(ok["connection"]["state"], "ready");
    assert_eq!(checkpoint(), Some(original));
    assert!(b.received.lock().unwrap().is_empty());
    k.shutdown().await;
}
