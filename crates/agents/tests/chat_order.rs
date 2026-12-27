//! Conversation ordering is applied before the limit, using the active reader's counts.
mod common;
use chausar_kernel::{Actor, Ctx, Role};
use chausar_providers::testkit::Scripted;
use common::*;
use serde_json::{Value, json};

async fn page_ids(reader: &Ctx, channel: &str, order: &str) -> Vec<String> {
    let mut ids = vec![];
    let mut before = Value::Null;
    loop {
        let rows = reader
            .call(
                "conversations.list",
                json!({"channel_id":channel,"include_archived":true,"limit":1,
                    "history":{"order":order,"before":before}}),
            )
            .await
            .unwrap();
        let Some(row) = rows.as_array().unwrap().first() else { break };
        let id = id(row);
        assert!(!ids.contains(&id), "duplicate row in {order}: {id}");
        before = json!({"id":id,"last_at":row["last_at"],"created_at":row["created_at"],
            "pinned":row["pinned"],"unread":row["state"]!="archived" && row["unread"].as_u64().unwrap()>0});
        ids.push(id);
    }
    ids
}

#[tokio::test(flavor = "multi_thread")]
async fn pins_and_reader_specific_unread_discussions_cross_page_boundaries() {
    let d = Desk::new(Scripted::echo()).await;
    let (a, b) = (d.agent("Asha").await, d.agent("Ravi").await);
    let channel = id(&d.ok("conversations.create", json!({"agent_ids":[a,b]})).await);
    let discuss = async |title: &str| {
        id(&d.ok("conversations.discuss", json!({"channel_id":channel,"title":title})).await)
    };
    let oldest = discuss("Early plan").await;
    let unread = discuss("Questions").await;
    let seen = discuss("Member caught up").await;
    let newest = discuss("Newest plan").await;
    let pinned = discuss("Pinned notes").await;
    let archived = discuss("Past plan").await;
    let member = d.owner().with_actor(Actor::Person { device_id: "dev_reader".into(), role: Role::Member });
    for chat in [&unread, &seen, &archived] {
        let sent = d.say(chat, "Please check this plan.").await;
        d.until(&text(&sent, "run_id"), "done").await;
    }
    member.call("conversations.read", json!({"id":seen})).await.unwrap();
    d.ok("conversations.update", json!({"id":pinned,"pinned":true})).await;
    d.ok("conversations.archive", json!({"id":archived})).await;
    d.k.db()
        .write(|tx| {
            for (id, created, last) in [
                (&oldest, 10, 70),
                (&unread, 20, 30),
                (&seen, 30, 40),
                (&newest, 40, 80),
                (&pinned, 50, 55),
                (&archived, 60, 65),
            ] {
                tx.execute(
                    "UPDATE conversations SET created_at=?2,last_at=?3 WHERE id=?1",
                    (id, created, last),
                )?;
            }
            Ok(())
        })
        .unwrap();

    let owner = d.owner();
    let recent = [&pinned, &newest, &oldest, &archived, &seen, &unread];
    let legacy = d.ok("conversations.list", json!({"channel_id":channel,"include_archived":true})).await;
    assert_eq!(legacy.as_array().unwrap().iter().map(id).collect::<Vec<_>>(), recent.map(|id| id.to_owned()));
    for (order, expected) in [
        ("recent", recent),
        ("created", [&pinned, &oldest, &unread, &seen, &newest, &archived]),
        ("unread_first", [&pinned, &seen, &unread, &newest, &oldest, &archived]),
        ("unread_group", [&pinned, &seen, &unread, &oldest, &newest, &archived]),
    ] {
        assert_eq!(page_ids(&owner, &channel, order).await, expected.map(|id| id.to_owned()), "{order}");
    }
    assert_eq!(
        page_ids(&member, &channel, "unread_group").await,
        [&pinned, &unread, &oldest, &seen, &newest, &archived].map(|id| id.to_owned()),
    );
    let other = id(&d.ok("workspaces.create", json!({"name":"Elsewhere","kind":"business"})).await);
    let elsewhere = d.k.ctx(Actor::Owner, Some(&other));
    assert_eq!(page_ids(&elsewhere, &channel, "unread_first").await, Vec::<String>::new());
}
