mod common;

use chausar_kernel::{Actor, Code, Role};
use chausar_providers::testkit::{Scripted, Step, answer};
use common::*;
use serde_json::{Value, json};

fn request(chat: &str) -> Value {
    json!({"conversation_id":chat, "request_id":uuid::Uuid::new_v4().to_string(), "text":"Check the order."})
}

#[tokio::test(flavor = "multi_thread")]
async fn one_direct_request_survives_concurrent_retry_completion_and_restart() {
    let d = Desk::new(Scripted::echo()).await;
    let chat = d.chat().await;
    let input = request(&chat);
    let (sent, retry) =
        tokio::join!(d.ok("messages.send", input.clone()), d.ok("messages.send", input.clone()));
    assert_eq!(sent, retry);
    assert_eq!(sent["delivery"], "started");
    d.until(&text(&sent, "run_id"), "done").await;
    let d = d.restart().await;
    assert_eq!(d.ok("messages.send", input.clone()).await, sent);
    for (field, value) in [
        ("text", json!("Different words.")),
        ("mode", json!("queue")),
        ("to", json!([id(&d.lead().await)])),
        ("spoken", json!(true)),
    ] {
        let mut changed = input.clone();
        changed[field] = value;
        assert_eq!(d.call("messages.send", changed).await.unwrap_err().code, Code::Conflict);
    }
    assert_eq!(d.brain.seen().len(), 1);
    let history = d.ok("messages.list", json!({"conversation_id":chat})).await;
    assert_eq!(history.as_array().unwrap().len(), 2);
    d.ok("messages.remove", json!({"id":sent["message_id"]})).await;
    assert_eq!(d.call("messages.send", input.clone()).await.unwrap_err().code, Code::Conflict);
    let next = d.say(&chat, input["text"].as_str().unwrap()).await;
    d.until(&text(&next, "run_id"), "done").await;
    let again = d.say(&chat, input["text"].as_str().unwrap()).await;
    assert_ne!(again["message_id"], next["message_id"]);
    d.until(&text(&again, "run_id"), "done").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn queued_direct_receipt_belongs_to_the_writer_and_chat_and_requires_current_access() {
    let d = Desk::with_member(Scripted::echo(), "dev_mina").await;
    let chat = d.chat().await;
    let other = d.chat().await;
    for id in [&chat, &other] {
        d.ok("conversations.pause", json!({"id":id})).await;
    }
    let mut input = request(&chat);
    input["mode"] = json!("queue");
    input["to"] = json!([id(&d.lead().await)]);
    let mut malformed = input.clone();
    malformed["request_id"] = json!("not-a-uuid");
    assert_eq!(d.call("messages.send", malformed).await.unwrap_err().code, Code::InvalidInput);
    let sent = d.ok("messages.send", input.clone()).await;
    assert_eq!(sent["delivery"], "queued");
    assert_eq!(d.ok("messages.send", input.clone()).await, sent);
    let mut elsewhere = input.clone();
    elsewhere["conversation_id"] = json!(other);
    assert_ne!(d.ok("messages.send", elsewhere).await["message_id"], sent["message_id"]);
    let member = d.owner().with_actor(Actor::Person { role: Role::Member, device_id: "dev_mina".into() });
    let theirs = member.call("messages.send", input.clone()).await.unwrap();
    assert_ne!(theirs["message_id"], sent["message_id"]);
    assert_eq!(member.call("messages.send", input.clone()).await.unwrap(), theirs);
    d.k.db()
        .write(|tx| {
            tx.execute("UPDATE devices SET revoked_at=1 WHERE id='dev_mina'", [])?;
            Ok(())
        })
        .unwrap();
    assert!(member.call("messages.send", input.clone()).await.is_err());
    d.ok("messages.queue_cancel", json!({"id":sent["message_id"]})).await;
    assert_eq!(d.call("messages.send", input).await.unwrap_err().code, Code::Conflict);
    assert!(d.brain.seen().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_direct_correction_is_offered_once_and_its_old_queue_row_cannot_revive_it() {
    let d = Desk::new(Scripted::new([Step::AwaitSteer, answer("Done.")])).await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Begin.").await, "run_id");
    d.turns(1).await;
    let mut input = request(&chat);
    input["mode"] = json!("steer");
    let sent = d.ok("messages.send", input.clone()).await;
    assert_eq!(sent["delivery"], "steered");
    d.until(&run, "done").await;
    assert_eq!(d.ok("messages.send", input.clone()).await, sent);
    assert_eq!(d.brain.last().unwrap().steered.len(), 1);
    d.ok("messages.remove", json!({"id":sent["message_id"]})).await;
    assert_eq!(d.call("messages.send", input).await.unwrap_err().code, Code::Conflict);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paired_owner_cannot_recover_the_host_receipt_or_replay_after_revocation() {
    let d = Desk::with_member(Scripted::echo(), "dev_mina").await;
    let chat = d.chat().await;
    d.ok("conversations.pause", json!({"id":chat})).await;
    d.k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
             VALUES('dev_phone','Phone','owner','synthetic_phone',0,'[]')",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let mut input = request(&chat);
    input["text"] = json!("Long direct message. ".repeat(1_100));
    let host = d.ok("messages.send", input.clone()).await;
    let paired = d.owner().with_device(Some("dev_phone"), true);
    let sent = paired.call("messages.send", input.clone()).await.unwrap();
    assert_ne!(sent["message_id"], host["message_id"]);
    assert_eq!(paired.call("messages.send", input.clone()).await.unwrap(), sent);
    d.k.db()
        .write(|tx| {
            tx.execute("UPDATE devices SET revoked_at=1 WHERE id='dev_phone'", [])?;
            Ok(())
        })
        .unwrap();
    assert!(paired.call("messages.send", input.clone()).await.is_err());
    assert!(d.owner().with_paired(true).call("messages.send", input.clone()).await.is_err());
    assert_eq!(d.ok("messages.send", input).await, host);
}
