//! Exercise the real queue with the server's paired-device grants and an offline model.
use chausar_agents::Agents;
use chausar_kernel::{Actor, Code, Ctx, Role, rusqlite::params, testkit};
use chausar_providers::testkit::{Scripted, module};
use serde_json::{Value, json};
use std::sync::Arc;

const CANCEL: &str = "messages.queue_cancel";

async fn op(c: &Ctx, name: &str, input: Value) -> Value {
    c.call(name, input).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

async fn paused() -> (Ctx, Ctx, Ctx, Value, Arc<Scripted>) {
    let brain = Scripted::echo();
    let k = testkit::kernel(vec![
        Box::new(module(brain.clone())),
        Box::new(Agents),
        Box::new(chausar_server::ServerModule::default()),
    ])
    .await;
    let owner = testkit::owner(&k);
    let ws = owner.workspace().unwrap();
    owner
        .write(|tx| {
            for (id, role) in [("dev_tablet", "owner"), ("dev_phone", "member")] {
                tx.execute(
                    "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
                 VALUES(?1,?1,?2,?1,0,?3)",
                    params![id, role, json!([ws]).to_string()],
                )?;
            }
            Ok(())
        })
        .unwrap();
    let tablet = owner.clone().with_device(Some("dev_tablet"), true);
    let phone = k
        .ctx(Actor::Person { device_id: "dev_phone".into(), role: Role::Member }, Some(ws))
        .with_device(Some("dev_phone"), true);
    let id = op(&owner, "conversations.create", json!({"title":"Proofs"})).await["id"].clone();
    op(&owner, "conversations.pause", json!({"id":id})).await;
    (owner, tablet, phone, id, brain)
}

async fn enqueue(c: &Ctx, chat: &Value, text: &str) -> Value {
    let sent = op(c, "messages.send", json!({"conversation_id":chat,"text":text})).await;
    assert_eq!(sent["delivery"], "queued");
    sent["message_id"].clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_paired_owner_edit_survives_stale_and_unconditional_removal_and_delivers_once() {
    let (owner, tablet, phone, chat, brain) = paused().await;
    let other = enqueue(&owner, &chat, "Withdraw this").await;
    let id = enqueue(&owner, &chat, "First draft").await;
    let waiting = json!({"id":id,"seen":{"state":"waiting","text":"First draft"}});
    let held = json!({"id":id,"seen":{"state":"held","text":"First draft"}});
    op(&tablet, "messages.queue_hold", waiting.clone()).await;
    let queue = json!({"conversation_id":chat});
    let reordered =
        op(&owner, "messages.queue_reorder", json!({"conversation_id":chat,"ids":[id,other]})).await;
    assert_eq!(reordered[0]["id"], id);
    assert_eq!(reordered[0]["state"], "held");
    for request in [json!({"id":id}), waiting.clone(), held.clone()] {
        let err = owner.call(CANCEL, request).await.unwrap_err();
        assert_eq!(err.code, Code::Conflict);
        assert!(err.message.contains("being edited"));
    }
    assert_eq!(phone.call(CANCEL, held.clone()).await.unwrap_err().code, Code::Denied);
    assert_eq!(op(&owner, "messages.queue", queue.clone()).await, reordered);
    op(&owner, CANCEL, json!({"id":other})).await;
    let mut save = held.clone();
    save["text"] = json!("Approved draft");
    let saved = op(&tablet, "messages.queue_edit", save.clone()).await;
    assert_eq!(saved[0]["state"], "waiting");
    assert_eq!(saved[0]["text"], "Approved draft");
    for stale in [held, waiting] {
        assert_eq!(owner.call(CANCEL, stale).await.unwrap_err().code, Code::Conflict);
    }
    assert!(brain.seen().is_empty());
    op(&owner, "conversations.resume", json!({"id":chat})).await;
    testkit::eventually("edited message delivered", || !brain.seen().is_empty()).await;
    assert_eq!(op(&owner, "messages.queue", queue).await, json!([]));
    assert_eq!(tablet.call("messages.queue_edit", save).await.unwrap_err().code, Code::NotAllowedNow);
    assert_eq!(brain.seen().len(), 1);
    assert!(brain.seen()[0].text().contains("Approved draft"));
    owner.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_owner_can_remove_a_members_message_after_release_and_revocation_still_retires_holds() {
    let (owner, tablet, phone, chat, brain) = paused().await;
    let id = enqueue(&phone, &chat, "Check spelling").await;
    op(&phone, "messages.queue_hold", json!({"id":id})).await;
    let held = json!({"id":id,"seen":{"text":"Check spelling","state":"held"}});
    assert_eq!(tablet.call(CANCEL, held.clone()).await.unwrap_err().code, Code::Conflict);
    assert_eq!(owner.call("messages.queue_release", held.clone()).await.unwrap_err().code, Code::Denied);
    op(&phone, "messages.queue_release", held).await;
    op(&tablet, CANCEL, json!({"id":id,"seen":{"text":"Check spelling","state":"waiting"}})).await;

    let next = enqueue(&phone, &chat, "Old device").await;
    op(&phone, "messages.queue_hold", json!({"id":next})).await;
    op(&owner, "devices.revoke", json!({"id":"dev_phone"})).await;
    assert!(phone.call("messages.queue_edit", json!({"id":next,"text":"Too late"})).await.is_err());
    op(&owner, "conversations.resume", json!({"id":chat})).await;
    assert_eq!(op(&owner, "messages.queue", json!({"conversation_id":chat})).await, json!([]));
    assert!(brain.seen().is_empty());
    owner.k.shutdown().await;
}
