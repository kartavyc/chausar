//! Only local captures. No credentials, external services or real mailbox.
mod common;

use base64::Engine;
use chausar_connect::connection::secret_name;
use chausar_kernel::{Autonomy, Code, Module, Secret, Setup, testkit};
use common::*;
use serde_json::{Value, json};

fn draft() -> Value {
    json!({"to":"one@example.test; two@example.test", "cc":"team@example.test",
        "bcc":"blind@example.test, private@example.test", "subject":"Estimate",
        "text":"Please review.", "key":"review-1"})
}

#[tokio::test]
async fn direct_gmail_checks_every_role_and_sends_only_the_reviewed_submission() {
    let k = kernel(None).await;
    let (fixture, url) = gmail::fixture().await;
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "desk");
    let account = ready_connection(&k, "gmail", "office@example.test");
    *fixture.token.lock().unwrap() = "fixture".into();
    owner
        .write(|tx| {
            tx.execute(
                "UPDATE connections SET config=json_object('base_url',?) WHERE id=?",
                [&url, &account],
            )?;
            k.vault().put(tx, &secret_name(&account, "access_token"), &Secret::new("fixture"))?;
            Ok(())
        })
        .unwrap();

    let input = draft();
    let asked = agent.call("gmail.send", input.clone()).await.unwrap_err();
    assert_eq!(asked.code, Code::ApprovalRequired, "{asked:?}");
    let id = asked.data.unwrap()["approval_id"].clone();
    let review = owner.call("approvals.get", json!({"id":id})).await.unwrap();
    let f = &review["facts"];
    assert_eq!(f["recipient"], "one@example.test");
    assert_eq!(
        f["recipients"],
        json!(["two@example.test", "team@example.test", "blind@example.test", "private@example.test"])
    );
    assert_eq!(f["account"], "office@example.test");
    let lines = f["shown"].as_array().unwrap();
    for (label, field) in
        [("To", "to"), ("Cc", "cc"), ("Bcc", "bcc"), ("Subject", "subject"), ("Message", "text")]
    {
        let matches: Vec<_> = lines.iter().filter(|line| line["label"] == label).collect();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0]["text"], input[field]);
        assert_ne!(matches[0]["written"], true);
    }
    for (field, value) in [("bcc", "elsewhere@example.test"), ("text", "Different"), ("subject", "New price")]
    {
        let mut edited = input.clone();
        edited[field] = json!(value);
        let e = owner
            .call("approvals.answer", json!({"id":id,"approve":true,"seen":f["bound"],"input":edited}))
            .await
            .unwrap_err();
        assert_eq!(e.code, Code::Conflict, "{e:?}");
    }
    // The same set of people in different roles changes what others can see.
    let mut swap = input.clone();
    swap["cc"] = input["bcc"].clone();
    swap["bcc"] = input["cc"].clone();
    assert_ne!(agent.facts("gmail.send", &swap).await.unwrap().1.content.unwrap(), f["content"]);
    assert!(fixture.sent.lock().unwrap().is_empty());
    owner.call("approvals.answer", json!({"id":id,"approve":true,"seen":f["bound"]})).await.unwrap();
    testkit::eventually("approved Gmail request", || !fixture.sent.lock().unwrap().is_empty()).await;
    let body = fixture.sent.lock().unwrap()[0].clone();
    assert_eq!(body.as_object().unwrap().len(), 1);
    let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(body["raw"].as_str().unwrap()).unwrap();
    let msg = mail_parser::MessageParser::default().parse(&raw).unwrap();
    for (field, recipients) in [("to", msg.to()), ("cc", msg.cc()), ("bcc", msg.bcc())] {
        let actual = recipients.unwrap().mailboxes().map(|a| a.address().unwrap()).collect::<Vec<_>>();
        let approved = input[field].as_str().unwrap().split([',', ';']).map(str::trim).collect::<Vec<_>>();
        assert_eq!(actual, approved);
    }
    assert_eq!(msg.from().unwrap().first().unwrap().address(), Some("office@example.test"));
    assert_eq!(msg.subject(), Some("Estimate"));
    assert_eq!(msg.body_text(0).unwrap().trim(), "Please review.");
    // Neither the body nor any other header contains a blind recipient.
    for blind in ["blind@example.test", "private@example.test"] {
        assert_eq!(String::from_utf8_lossy(&raw).matches(blind).count(), 1);
    }
    testkit::eventually("confirmed receipt", || {
        k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT count(*) FROM receipts WHERE state='confirmed' AND tool='gmail.send'",
                    [],
                    |r| r.get::<_, i32>(0),
                )?)
            })
            .unwrap()
            == 1
    })
    .await;
    owner.call("gmail.send", input.clone()).await.unwrap();
    assert_eq!(owner.call("gmail.send", swap).await.unwrap_err().code, Code::Conflict);
    assert_eq!(fixture.sent.lock().unwrap().len(), 1);

    // A different provider identity can have the same address and label.
    let mut next = draft();
    next["key"] = json!("another");
    let asked = agent.call("gmail.send", next).await.unwrap_err();
    let id = asked.data.unwrap()["approval_id"].clone();
    let seen = testkit::seen(&id);
    owner
        .write(|tx| {
            tx.execute(
                "UPDATE connections SET account=json_set(account,'$.id','replacement') WHERE id=?",
                [&account],
            )?;
            Ok(())
        })
        .unwrap();
    assert_eq!(
        owner.call("approvals.answer", json!({"id":id,"approve":true,"seen":seen})).await.unwrap_err().code,
        Code::Conflict
    );
    assert_eq!(fixture.sent.lock().unwrap().len(), 1);
    k.shutdown().await;
}

pub struct Level(pub Autonomy);
#[async_trait::async_trait]
impl Module for Level {
    fn name(&self) -> &'static str {
        "test_level"
    }
    fn register(&self, s: &mut Setup) {
        let level = self.0;
        s.autonomy(move |_, _, _| Ok(level));
    }
}

#[tokio::test]
async fn blind_copies_obey_deny_rules_and_cannot_hide_in_other_fields() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let k = testkit::kernel(vec![Box::new(chausar_connect::Connect::default()), Box::new(Level(level))])
            .await;
        let owner = testkit::owner(&k);
        let agent = testkit::agent(&k, "desk");
        ready_connection(&k, "gmail", "desk@example.test");
        owner.call("permissions.save",json!({"policy":{"title":"No copies","rule":"deny","scope":{"recipients":["private@example.test"]}}})).await.unwrap();
        let e = agent.call("gmail.send", draft()).await.unwrap_err();
        assert_eq!(e.code, Code::Denied, "{level:?}: {e:?}");
        for (field, value) in [
            ("bcc", json!(["list@example.test"])),
            ("bcc", json!("a@example.test,,b@example.test")),
            ("bcc", json!("TEAM@example.test")),
            ("bcc", json!("Private <private@example.test>")),
            ("bcc", json!("a@example.test\r\nTo: b@example.test")),
            ("to", json!("one@example.test other@example.test")),
            ("cc", json!("mailto:other@example.test")),
            ("subject", json!("hello\r\nBcc: new@example.test")),
        ] {
            let mut bad = draft();
            bad[field] = value;
            let e = agent.call("gmail.send", bad).await.unwrap_err();
            assert_eq!(e.code, Code::InvalidInput, "{field}: {e:?}");
        }
        for op in ["inbox.send", "inbox.draft"] {
            for bad in [
                json!({"to":"one@example.test","bcc":"private@example.test"}),
                json!({"to":"one@example.test;private@example.test"}),
            ] {
                let mut input = json!({"channel":"gmail","key":"not-sent","text":"Hello"});
                input.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
                assert_eq!(agent.call(op, input).await.unwrap_err().code, Code::InvalidInput, "{op} {bad}");
            }
        }
        assert_eq!(owner.call("approvals.list", json!({})).await.unwrap(), json!([]));
        k.shutdown().await;
    }
}

#[tokio::test]
async fn a_changed_saved_gmail_draft_cannot_use_the_original_review() {
    let k = kernel(Some(Outreach::default())).await;
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "desk");
    let connection = ready_connection(&k, "gmail", "desk@example.test");
    // This fixture has no credential, and even its route ends on this computer.
    owner
        .write(|tx| {
            tx.execute(
                "UPDATE connections SET config=json_object('base_url','http://127.0.0.1:1') WHERE id=?",
                [&connection],
            )?;
            Ok(())
        })
        .unwrap();
    let draft = owner
        .call(
            "inbox.draft",
            json!({
                "channel":"gmail","to":"team@example.test","subject":"Order","text":"Original","key":"saved"
            }),
        )
        .await
        .unwrap();
    let input = json!({"draft_id":draft["id"],"key":"saved"});
    let asked = agent.call("inbox.send", input).await.unwrap_err();
    assert_eq!(asked.code, Code::ApprovalRequired);
    let id = asked.data.unwrap()["approval_id"].clone();
    let seen = testkit::seen(&id);
    owner
        .write(|tx| {
            tx.execute(
                "UPDATE inbox_messages SET text='Changed' WHERE id=?",
                [draft["id"].as_str().unwrap()],
            )?;
            Ok(())
        })
        .unwrap();
    let refused =
        owner.call("approvals.answer", json!({"id":id,"approve":true,"seen":seen})).await.unwrap_err();
    assert_eq!(refused.code, Code::Conflict);
    assert_eq!(
        owner
            .read(|db| Ok(db.query_row("SELECT count(*) FROM receipts", [], |r| r.get::<_, i32>(0))?))
            .unwrap(),
        0
    );
    k.shutdown().await;
}
