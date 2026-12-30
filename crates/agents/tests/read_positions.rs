//! A shared chat has one history, but each reader has their own place in it.
mod common;
use chausar_kernel::{Actor, Code, Ctx, Role};
use chausar_providers::testkit::Scripted;
use common::*;
use serde_json::json;
use std::time::Duration;

const READ: &str = "conversations.read";

fn member(d: &Desk, device: &str) -> Ctx {
    d.owner().with_actor(Actor::Person { device_id: device.into(), role: Role::Member })
}

async fn counts(c: &Ctx, chat: &str, messages: u64, answers: u64) {
    let get = c.call("conversations.get", json!({"id":chat})).await.unwrap();
    assert_eq!(get["unread"], messages);
    let agent = &get["agent_ids"][0];
    let list = c.call("conversations.list", json!({"agent_id":agent})).await.unwrap();
    assert_eq!(list.as_array().unwrap().iter().find(|row| row["id"] == chat).unwrap()["unread"], messages);
    let lead = c.call("agents.lead", json!({})).await.unwrap();
    assert_eq!(lead["unread"], answers);
    let get = c.call("agents.get", json!({"id":agent})).await.unwrap();
    assert_eq!(get["unread"], answers);
    let list = c.call("agents.list", json!({})).await.unwrap();
    assert_eq!(list.as_array().unwrap().iter().find(|row| row["id"] == *agent).unwrap()["unread"], answers);
}

async fn send(c: &Ctx, chat: &str, words: &str) -> String {
    let sent = c.call("messages.send", json!({"conversation_id":chat,"text":words})).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let run = c.call("runs.get", json!({"id":sent["run_id"]})).await.unwrap();
            if run["state"] == "done" {
                break;
            }
            assert!(matches!(run["state"].as_str(), Some("checking" | "queued" | "working")), "{run}");
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .unwrap();
    text(&sent, "message_id")
}

#[tokio::test(flavor = "multi_thread")]
async fn readers_never_clear_one_anothers_badges_or_publish_their_position() {
    // The worker verifies the author again before starting a member's turn.
    let d = Desk::with_member(Scripted::echo(), "dev_a").await;
    d.owner()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
                 SELECT 'dev_b','Reader B','member','synthetic-b',0,workspaces FROM devices WHERE id='dev_a'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let chat = d.chat().await;
    let first = send(&d.owner(), &chat, "Owner message").await;
    let (a, b) = (member(&d, "dev_a"), member(&d, "dev_b"));
    counts(&d.owner(), &chat, 1, 1).await;
    counts(&a, &chat, 2, 1).await;
    let latest = id(&d.ok("messages.list", json!({"conversation_id":chat})).await[0]);
    let exact = json!({"id":chat,"message_id":latest,"advance_only":true});
    assert_eq!(a.call(READ, exact.clone()).await.unwrap()["unread"], 0);
    counts(&d.owner(), &chat, 1, 1).await;
    counts(&b, &chat, 2, 1).await;
    let second = send(&a, &chat, "Message from A").await;
    // A late automatic mark for the original message cannot rewind past the
    // first answer, nor accidentally clear the answer that just arrived.
    let slow = json!({"id":chat,"message_id":first,"advance_only":true});
    assert_eq!(a.call(READ, slow.clone()).await.unwrap()["unread"], 1);
    counts(&a, &chat, 1, 1).await;
    counts(&b, &chat, 4, 2).await;
    counts(&d.owner(), &chat, 3, 2).await;
    d.ok(READ, exact).await;
    d.ok(READ, slow).await;
    counts(&d.owner(), &chat, 2, 1).await;
    let full = json!({"id":chat});
    b.call(READ, full.clone()).await.unwrap();
    // Explicit unread still moves backwards when the reader asks for it.
    assert_eq!(
        b.call(READ, json!({"id":chat,"message_id":second,"unread":true})).await.unwrap()["unread"],
        2
    );
    d.ok(READ, full).await;
    let d = d.restart().await;
    counts(&d.owner(), &chat, 0, 0).await;
    counts(&member(&d, "dev_a"), &chat, 1, 1).await;
    counts(&member(&d, "dev_b"), &chat, 2, 1).await;
    let reads: i64 = d
        .owner()
        .read(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM events WHERE topic='conversations' AND kind='read'",
                [],
                |row| row.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(reads, 0);
    d.owner().write(|tx| chausar_agents::conversation::remove(tx, &chat)).unwrap();
    let left: i64 = d
        .owner()
        .read(|db| Ok(db.query_row("SELECT count(*) FROM conversation_reads", [], |row| row.get(0))?))
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn positions_are_bound_to_the_exact_chat_and_workspace() {
    let d = Desk::new(Scripted::echo()).await;
    let chat = d.chat().await;
    let other = d.chat().await;
    let first = send(&d.owner(), &chat, "First chat").await;
    let second = send(&d.owner(), &other, "Other chat").await;
    let remote = id(&d.ok("workspaces.create", json!({"name":"Separate shop","kind":"business"})).await);
    let elsewhere = d.k.ctx(Actor::Owner, Some(&remote));
    let foreign = id(&elsewhere.call("conversations.create", json!({})).await.unwrap());
    let third = send(&elsewhere, &foreign, "Other workspace").await;
    let reader = member(&d, "dev_a");
    for mark in [&second, &third] {
        assert_eq!(
            reader.call(READ, json!({"id":chat,"message_id":mark})).await.unwrap_err().code,
            Code::NotFound
        );
    }
    assert_eq!(
        reader.call(READ, json!({"id":foreign,"message_id":third})).await.unwrap_err().code,
        Code::NotFound
    );
    assert_eq!(
        reader.call(READ, json!({"id":chat,"advance_only":true})).await.unwrap_err().code,
        Code::InvalidInput
    );
    assert_eq!(
        reader
            .call(READ, json!({"id":chat,"message_id":first,"unread":true,"advance_only":true}))
            .await
            .unwrap_err()
            .code,
        Code::InvalidInput
    );
    let viewer = d.owner().with_actor(Actor::Person { device_id: "dev_viewer".into(), role: Role::Viewer });
    assert_eq!(viewer.call(READ, json!({"id":chat})).await.unwrap_err().code, Code::Denied);
    counts(&reader, &chat, 2, 2).await;
    reader.call(READ, json!({"id":other})).await.unwrap();
    counts(&reader, &chat, 2, 1).await;
    counts(&elsewhere, &foreign, 1, 1).await;
    counts(&d.owner(), &chat, 1, 2).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_queued_message_becomes_unread_only_after_delivery_and_a_branch_starts_read_for_its_creator() {
    let d = Desk::new(Scripted::echo()).await;
    let chat = d.chat().await;
    d.ok("conversations.pause", json!({"id":chat})).await;
    let waiting = d.say(&chat, "Pending").await;
    let a = member(&d, "dev_a");
    counts(&a, &chat, 0, 0).await;
    let resumed = d.ok("conversations.resume", json!({"id":chat})).await;
    d.until(&id(&resumed["active"][0]), "done").await;
    counts(&a, &chat, 2, 1).await;
    a.call(READ, json!({"id":chat,"message_id":waiting["message_id"],"advance_only":true})).await.unwrap();
    counts(&a, &chat, 1, 1).await;
    let branch = a.call("conversations.branch", json!({"id":chat})).await.unwrap();
    assert_eq!(branch["unread"], 0);
    counts(&a, &id(&branch), 0, 1).await;
    counts(&d.owner(), &id(&branch), 1, 2).await;
    counts(&member(&d, "dev_new"), &id(&branch), 2, 2).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn filtered_chats_attribute_unread_replies_to_the_author_for_each_reader() {
    let d = Desk::new(Scripted::echo()).await;
    let (a, b) = (d.agent("Asha").await, d.agent("Bela").await);
    let group = id(&d.ok("conversations.create", json!({"agent_ids":[a,b]})).await);
    let side = id(&d.ok("conversations.create", json!({"parent_id":group,"agent_ids":[a]})).await);
    send(&d.owner(), &side, "Check the cover").await;
    d.ok("conversations.update", json!({"id":side,"agent_ids":[b]})).await;
    let teammate = member(&d, "dev_reader");
    for agent in [&b, &a] {
        let sent = d.ok("messages.send", json!({"conversation_id":group,"text":"Review","to":[agent]})).await;
        d.until(&text(&sent, "run_id"), "done").await;
        if agent == &b {
            teammate.call(READ, json!({"id":group})).await.unwrap();
        }
    }

    let filter = json!({"agent_id":b});
    let owner = d.ok("conversations.list", filter.clone()).await;
    let chats = owner.as_array().unwrap();
    let shared = chats.iter().find(|c| c["id"] == group).unwrap();
    assert_eq!(shared["preview_sender"]["agent_id"], a);
    assert_eq!(shared["unread_from_agent"], b);
    let reassigned = chats.iter().find(|c| c["id"] == side).unwrap();
    assert_eq!(reassigned["unread"], 1);
    assert!(reassigned.get("unread_from_agent").is_none());

    let other = teammate.call("conversations.list", filter.clone()).await.unwrap();
    let shared = other.as_array().unwrap().iter().find(|c| c["id"] == group).unwrap();
    assert!(shared["unread"].as_u64().unwrap() > 0);
    assert!(shared.get("unread_from_agent").is_none());
    let system = d.owner().with_actor(Actor::system("fixture"));
    let rows = system.call("conversations.list", filter.clone()).await.unwrap();
    assert!(rows.as_array().unwrap().iter().all(|row| row.get("unread_from_agent").is_none()));
    assert_eq!(d.ok("conversations.list", filter).await, owner);
    assert_eq!(d.ok("agents.get", json!({"id":b})).await["unread"], 1);
    assert_eq!(teammate.call("agents.get", json!({"id":b})).await.unwrap()["unread"], 0);
}
