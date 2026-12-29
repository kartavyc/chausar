use super::{Box_, connect, imap, kernel, smtp};
use chausar_kernel::{Code, testkit};
use serde_json::json;
use std::sync::Arc;

#[tokio::test]
async fn an_approved_smtp_send_reports_the_confirmed_receipt_or_an_uncertain_delivery() {
    for lost_ack in [false, true] {
        let mailbox = Arc::new(Box_::default());
        *mailbox.drop_after_data.lock().unwrap() = lost_ack;
        let (sp, ip) = (smtp(mailbox.clone()).await, imap(mailbox.clone()).await);
        let k = kernel(None).await;
        let owner = testkit::owner(&k);
        let agent = testkit::agent(&k, "desk");
        let account = connect(
            &owner,
            "mail",
            json!({"address":"shop@example.test", "imap_host":"127.0.0.1", "imap_port":ip.to_string(),
                "smtp_host":"127.0.0.1", "smtp_port":sp.to_string(), "password":"app-pass"}),
            json!({"plain":true}),
        )
        .await;
        let input = json!({"connection_id":account, "to":"orders@example.test", "cc":"clerk@example.test",
            "subject":"Order receipt", "text":"The order is ready.\n\nExample Dispatch", "key":"one-order"});
        let asked = agent.call("mail.send", input.clone()).await.unwrap_err();
        assert_eq!(asked.code, Code::ApprovalRequired);
        let id = &asked.data.as_ref().unwrap()["approval_id"];
        let pending = owner.call("approvals.get", json!({"id":id})).await.unwrap();
        assert_eq!(pending["state"], "pending");
        let lines = pending["facts"]["shown"].as_array().unwrap();
        for (label, value) in [
            ("From", "Email (IMAP and SMTP) (shop@example.test)"),
            ("To", "orders@example.test"),
            ("Cc", "clerk@example.test"),
            ("Subject", "Order receipt"),
            ("Message", input["text"].as_str().unwrap()),
        ] {
            assert!(
                lines.iter().any(|line| line["label"] == label && line["text"] == value),
                "expected {label} to show {value:?}, got {lines:?}"
            );
        }
        let answer = json!({"id":id,"approve":true,"seen":pending["facts"]["bound"]});
        assert!(agent.call("approvals.answer", answer.clone()).await.is_err());
        assert!(mailbox.envelope.lock().unwrap().is_empty());
        assert!(mailbox.received.lock().unwrap().is_empty());
        owner.call("approvals.answer", answer).await.unwrap();
        testkit::eventually("agent SMTP result", || {
            k.db()
                .read(|db| chausar_kernel::approval::get(db, id.as_str().unwrap()))
                .unwrap()
                .result
                .is_some()
        })
        .await;
        let approval = agent.call("approvals.get", json!({"id":id})).await.unwrap();
        assert_eq!(approval["tool"], "mail.send");
        let result = &approval["result"];
        let receipt_id = if lost_ack {
            assert_eq!(approval["state"], "failed");
            assert_eq!(result["code"], "uncertain");
            let retry = owner.call("mail.send", input.clone()).await.unwrap_err();
            assert_eq!(retry.code, Code::Uncertain);
            assert_eq!(retry.data.unwrap()["receipt_id"], result["data"]["receipt_id"]);
            let mut changed = input.clone();
            changed["key"] = json!("fresh-key");
            changed["message_id"] = json!("<other@example.test>");
            changed["to"] = json!("ORDERS@example.test");
            let duplicate = owner.call("mail.send", changed).await.unwrap_err();
            assert_eq!(duplicate.code, Code::Conflict);
            assert!(duplicate.message.contains("Check Sent"));
            &result["data"]["receipt_id"]
        } else {
            assert_eq!(approval["state"], "done");
            assert_eq!(owner.call("mail.send", input.clone()).await.unwrap(), *result);
            &result["receipt_id"]
        };
        let receipt = owner.call("receipts.get", json!({"id":receipt_id})).await.unwrap();
        assert_eq!(receipt["state"], if lost_ack { "uncertain" } else { "confirmed" });
        assert_eq!(receipt["attempts"], 1);
        assert_eq!(*mailbox.envelope.lock().unwrap(), ["<orders@example.test>", "<clerk@example.test>"]);
        let submissions = mailbox.received.lock().unwrap().clone();
        assert_eq!(submissions.len(), 1);
        let message = mail_parser::MessageParser::default().parse(submissions[0].as_bytes()).unwrap();
        assert_eq!(message.from().and_then(|from| from.first()?.address()), Some("shop@example.test"));
        assert_eq!(message.subject(), input["subject"].as_str());
        let body = message.body_text(0).unwrap();
        assert_eq!(body.replace("\r\n", "\n").trim_end(), input["text"].as_str().unwrap());
        if !lost_ack {
            let id = result["id"].as_str().unwrap().trim_matches(['<', '>']);
            assert_eq!(message.message_id(), Some(id));
            assert_eq!(receipt["response"]["id"], result["id"]);
            assert_eq!(receipt["response"]["thread"], result["thread"]);
        }
        k.shutdown().await;
    }
}
