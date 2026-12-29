use super::{Box_, Outreach, connect, imap, smtp};
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Kernel, Module, Role, Setup, testkit};
use serde_json::{Value, json};
use std::sync::Arc;

struct Level(Autonomy);
#[async_trait::async_trait]
impl Module for Level {
    fn name(&self) -> &'static str {
        "cc_policy"
    }
    fn register(&self, s: &mut Setup) {
        let level = self.0;
        s.autonomy(move |_, _, _| Ok(level));
    }
}

async fn fixture(level: Autonomy) -> (Kernel, Arc<Box_>, Outreach, Value) {
    let b = Arc::new(Box_::default());
    let (ip, sp) = (imap(b.clone()).await, smtp(b.clone()).await);
    let checks = Outreach::default();
    let k = testkit::kernel(vec![
        Box::new(chausar_files::FilesModule::default()),
        Box::new(chausar_connect::Connect::default()),
        Box::new(checks.clone()),
        Box::new(Level(level)),
    ])
    .await;
    let c = testkit::owner(&k);
    let values = json!({"address":"shop@example.test","imap_host":"127.0.0.1","imap_port":ip.to_string(),
        "smtp_host":"127.0.0.1","smtp_port":sp.to_string(),"password":"app-pass"});
    let id = connect(&c, "mail", values, json!({"plain":true})).await;
    let row = c.call("connections.get", json!({"id":id})).await.unwrap();
    let input = json!({"channel":"mail","to":"reader@example.test","from":{"connection_id":id,"account_id":"shop@example.test"},
        "subject":"Order","text":"Please check the order.","key":"letter",
        "owner_cc":{"addresses":"buyer@example.test, clerk@example.test","mailbox_updated_at":row["updated_at"]}});
    (k, b, checks, input)
}

async fn save(c: &Ctx, input: &Value) -> Value {
    let draft = c.call("inbox.draft", input.clone()).await.unwrap();
    let mut send = json!({"key":"reviewed","draft_id":draft["id"],"thread_id":draft["thread_id"],
        "route":draft["meta"]["reply_route"],"reply_revision":draft["meta"]["reply_revision"],
        "text":draft["text"],"subject":draft["subject"],"owner_cc":draft["meta"]["owner_cc"],
        "expect":draft["meta"]["expect"],"files":draft["meta"]["files"]});
    send["owner_cc"]["review"] = draft["meta"]["cc_review"].clone();
    send
}

#[tokio::test]
async fn only_the_owner_can_review_the_saved_letter_and_every_recipient_is_checked() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let (k, b, checks, input) = fixture(level).await;
        let c = testkit::owner(&k);
        for invalid in [
            "",
            "reader@EXAMPLE.test",
            "a@example.test,A@example.test",
            "bad",
            "a@example.test\r\nBcc: b@example.test",
            "a@example.test,,b@example.test",
        ] {
            let mut bad = input.clone();
            bad["owner_cc"]["addresses"] = json!(invalid);
            c.call("inbox.draft", bad).await.unwrap_err();
        }
        c.call("inbox.send", input.clone()).await.unwrap_err();
        let send = save(&c, &input).await;
        assert_eq!(save(&c, &input).await, send);
        for other in [
            testkit::agent(&k, "desk"),
            c.clone().with_remote_origin(true),
            c.clone().with_actor(Actor::Person { device_id: "device".into(), role: Role::Member }),
        ] {
            other.call("inbox.draft", input.clone()).await.unwrap_err();
            other.call("inbox.send", send.clone()).await.unwrap_err();
            let view = other.call("inbox.thread", json!({"id":send["thread_id"]})).await;
            if let Ok(v) = view {
                assert!(!v.to_string().contains("buyer@example.test"));
            }
        }
        assert!(c.call("approvals.list", json!({})).await.unwrap().as_array().unwrap().is_empty());
        for path in ["/text", "/subject", "/owner_cc/review", "/owner_cc/addresses", "/route"] {
            let mut changed = send.clone();
            *changed.pointer_mut(path).unwrap() = json!("elsewhere@example.test");
            c.call("inbox.send", changed).await.unwrap_err();
        }
        c.call("inbox.send", json!({"draft_id":send["draft_id"],"key":"other"})).await.unwrap_err();
        chausar_connect::inbox::send::dispatch(&c, send["draft_id"].as_str().unwrap()).await.unwrap_err();
        assert!(b.envelope.lock().unwrap().is_empty());
        let facts = c.facts("inbox.send", &send).await.unwrap().1;
        assert_eq!(facts.recipients, ["buyer@example.test", "clerk@example.test"]);
        let delivered = c.call("inbox.send", send.clone()).await.unwrap();
        assert_eq!(delivered["state"], "sent");
        assert_eq!(
            c.call("inbox.send", send.clone()).await.unwrap()["message"]["receipt_id"],
            delivered["message"]["receipt_id"]
        );
        let checks = checks.named("outreach.preflight");
        assert_eq!(checks.len(), 1);
        assert_eq!(checks[0]["to"], "reader@example.test");
        assert_eq!(checks[0]["copies"], json!(["buyer@example.test", "clerk@example.test"]));
        assert_eq!(
            *b.envelope.lock().unwrap(),
            ["<reader@example.test>", "<buyer@example.test>", "<clerk@example.test>"]
        );
        assert_eq!(b.received.lock().unwrap().len(), 1);
        k.shutdown().await;
    }
}

#[tokio::test]
async fn changed_draft_mailbox_or_workspace_attachment_stops_before_smtp() {
    let (k, b, _, mut input) = fixture(Autonomy::Prepare).await;
    let c = testkit::owner(&k);
    let f = c.call("files.write", json!({"path":"quote.txt","text":"one"})).await.unwrap();
    input["files"] = json!([f["id"]]);
    input["expect"] =
        json!([{"id":f["id"],"name":f["name"],"version":f["version"],"path":f["path"],"sha256":f["sha256"]}]);
    let send = save(&c, &input).await;
    c.call("files.write", json!({"path":"quote.txt","text":"two"})).await.unwrap();
    assert_eq!(c.call("inbox.send", send).await.unwrap_err().code, Code::Conflict);
    input["files"] = json!([]);
    input["expect"] = json!([]);
    input["key"] = json!("second");
    let send = save(&c, &input).await;
    c.write(|tx|{
        tx.execute("UPDATE inbox_messages SET meta=json_set(meta,'$.owner_cc.addresses','hidden@example.test') WHERE id=?",[send["draft_id"].as_str().unwrap()])?;
        Ok(())
    }).unwrap();
    c.call("inbox.send", send).await.unwrap_err();
    input["key"] = json!("third");
    let send = save(&c, &input).await;
    c.write(|tx| {
        tx.execute(
            "UPDATE connections SET config=json_set(config,'$.username','different') WHERE id=?",
            [input["from"]["connection_id"].as_str().unwrap()],
        )?;
        Ok(())
    })
    .unwrap();
    assert_eq!(c.call("inbox.send", send).await.unwrap_err().code, Code::Conflict);
    assert!(b.envelope.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn quiet_hours_keep_the_confirmed_copies_and_do_not_repeat_the_send() {
    let (k, b, _, input) = fixture(Autonomy::Prepare).await;
    let c = testkit::owner(&k);
    c.call("inbox.settings_save", json!({"quiet_from":0,"quiet_to":23})).await.unwrap();
    let send = save(&c, &input).await;
    let pending = c.call("inbox.send", send).await.unwrap();
    assert_eq!(pending["state"], "queued");
    assert!(b.envelope.lock().unwrap().is_empty());
    k.clock().advance(pending["scheduled_for"].as_i64().unwrap() - k.now() + 1000);
    testkit::eventually("queued copies", || !b.received.lock().unwrap().is_empty()).await;
    assert_eq!(b.envelope.lock().unwrap().len(), 3);
    assert_eq!(b.received.lock().unwrap().len(), 1);
    k.shutdown().await;
}

#[tokio::test]
async fn an_uncertain_attachment_stays_private_and_is_not_resent() {
    let (k, b, _, mut input) = fixture(Autonomy::Prepare).await;
    let c = testkit::owner(&k);
    *b.drop_after_data.lock().unwrap() = true;
    let f = c.call("files.write", json!({"path":"quote.txt","text":"April quote"})).await.unwrap();
    input["files"] = json!([f["id"]]);
    input["expect"] =
        json!([{"id":f["id"],"name":f["name"],"version":f["version"],"path":f["path"],"sha256":f["sha256"]}]);
    let send = save(&c, &input).await;
    assert_eq!(c.call("inbox.send", send.clone()).await.unwrap_err().code, Code::Uncertain);
    assert_eq!(c.call("inbox.send", send.clone()).await.unwrap_err().code, Code::Uncertain);
    let remote = c.clone().with_remote_origin(true);
    let receipts = remote.call("receipts.list", json!({})).await.unwrap();
    assert!(!receipts.to_string().contains("buyer@example.test"));
    assert!(!receipts.to_string().contains("quote.txt"));
    assert_eq!(
        remote.call("inbox.check_sent", json!({"message_id":send["draft_id"]})).await.unwrap_err().code,
        Code::Denied
    );
    let mine = c.call("receipts.list", json!({})).await.unwrap();
    assert!(mine.to_string().contains("buyer@example.test"));
    let raw = b.received.lock().unwrap().clone();
    assert_eq!(raw.len(), 1);
    assert!(raw[0].contains("quote.txt"));
    assert!(raw[0].contains("Please check the order."));
    k.shutdown().await;
}

#[tokio::test]
async fn swapping_to_and_cc_after_lost_ack_stops_before_a_second_receipt() {
    let (k, b, _, mut input) = fixture(Autonomy::Prepare).await;
    let c = testkit::owner(&k);
    input["owner_cc"]["addresses"] = json!("buyer@example.test");
    *b.drop_after_data.lock().unwrap() = true;
    let original = save(&c, &input).await;
    assert_eq!(c.call("inbox.send", original).await.unwrap_err().code, Code::Uncertain);
    input["key"] = json!("another");
    input["to"] = json!("buyer@example.test");
    input["owner_cc"]["addresses"] = json!("READER@example.test");
    let mut swapped = save(&c, &input).await;
    swapped["key"] = json!("another-review");
    assert_eq!(c.call("inbox.send", swapped).await.unwrap_err().code, Code::Conflict);
    assert_eq!(b.received.lock().unwrap().len(), 1);
    assert_eq!(
        c.read(|db| Ok(db
            .query_row("SELECT count(*) FROM receipts WHERE tool='mail.send'", [], |r| r
                .get::<_, i64>(0))?))
            .unwrap(),
        1
    );
    k.shutdown().await;
}

#[tokio::test]
async fn connector_checks_the_envelope_but_review_and_confirmed_replay_bind_headers() {
    let (k, b, _, input) = fixture(Autonomy::Prepare).await;
    let c = testkit::owner(&k);
    let letter = json!({"connection_id":input["from"]["connection_id"],"to":"reader@example.test",
        "cc":"buyer@example.test","bcc":"desk@example.test","text":"An update","key":"initial"});
    let mut swapped = json!({"connection_id":input["from"]["connection_id"],"to":"DESK@example.test",
        "cc":"reader@example.test; buyer@example.test","text":"An update","key":"initial"});
    assert_ne!(
        c.facts("mail.send", &letter).await.unwrap().1.content,
        c.facts("mail.send", &swapped).await.unwrap().1.content
    );
    *b.drop_after_data.lock().unwrap() = true;
    assert_eq!(c.call("mail.send", letter).await.unwrap_err().code, Code::Uncertain);
    swapped["key"] = json!("second");
    *b.drop_after_data.lock().unwrap() = false;
    assert_eq!(c.call("mail.send", swapped.clone()).await.unwrap_err().code, Code::Conflict);
    assert_eq!(b.received.lock().unwrap().len(), 1);
    swapped["cc"] = json!("else@example.test");
    let receipt = c.call("mail.send", swapped.clone()).await.unwrap();
    assert_eq!(c.call("mail.send", swapped.clone()).await.unwrap(), receipt);
    swapped["to"] = json!("else@example.test");
    swapped["cc"] = json!("DESK@example.test");
    assert_eq!(c.call("mail.send", swapped).await.unwrap_err().code, Code::Conflict);
    assert_eq!(b.received.lock().unwrap().len(), 2);
    k.shutdown().await;
}
