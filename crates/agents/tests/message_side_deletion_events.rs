//! Exercise the same event filter used by live and replaying paired clients.
use chausar_agents::{
    Agents,
    message::{self, NewMessage},
    types::{Part, Sender},
};
use chausar_kernel::{Actor, Code, Ctx, Role, testkit};
use chausar_providers::testkit::Scripted;
use rusqlite::params;
use serde_json::{Value, json};

async fn ok(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

fn message(c: &Ctx, chat: &str, text: &str) -> String {
    c.write(|tx| {
        message::insert(
            tx,
            NewMessage::new(c.workspace()?, chat, &Sender::of(&c.actor), vec![Part::text(text)]),
        )
    })
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deletion_refreshes_only_the_allowed_readers_after_the_rows_are_gone() {
    let k = testkit::kernel(vec![
        Box::new(chausar_providers::testkit::module(Scripted::echo())),
        Box::new(Agents),
        Box::new(chausar_server::ServerModule::default()),
    ])
    .await;
    let owner = testkit::owner(&k);
    let ws = owner.workspace().unwrap();
    k.db().write(|tx| {
        tx.execute("UPDATE workspaces SET kind='business' WHERE id=?", [ws])?;
        for (device, workspaces) in [("reader", json!([ws])), ("peer", json!([ws])), ("outsider", json!([]))] {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES(?1,?1,'member',?1,0,?2)",
                params![device, workspaces.to_string()],
            )?;
        }
        Ok(())
    }).unwrap();
    let person =
        |device: &str| k.ctx(Actor::Person { device_id: device.into(), role: Role::Member }, Some(ws));
    let reader = person("reader");
    let peer = person("peer");
    let outsider = person("outsider");
    let agent = ok(&owner, "agents.lead", json!({})).await["id"].as_str().unwrap().to_string();
    for device in ["reader", "peer"] {
        ok(
            &owner,
            "devices.set_agents",
            json!({"id":device,"workspace_id":ws,"agents":{(agent.clone()):"chat"}}),
        )
        .await;
    }
    let parent = ok(&owner, "conversations.create", json!({"agent_ids":[agent]})).await;
    let parent = parent["id"].as_str().unwrap();
    let source = message(&reader, parent, "Shared fixture source");
    let revision = ok(&reader, "messages.get", json!({"id":source})).await["updated_at"].clone();
    let side = ok(&reader, "conversations.open_message_side", json!({
        "id":parent,"message_id":source,"expected_updated_at":revision,"agent_id":agent,"title":"Private fixture title",
    })).await;
    let side_id = side["id"].as_str().unwrap();
    let transcript = message(&reader, side_id, "Private fixture transcript");
    let links = json!({"id":parent});
    assert_eq!(ok(&reader, "conversations.message_sides", links.clone()).await, json!([side]));
    assert_eq!(ok(&peer, "conversations.message_sides", links.clone()).await, json!([]));
    let panel = json!({"conversation_id":side_id});
    assert_eq!(ok(&reader, "messages.list", panel.clone()).await[0]["id"], transcript);
    assert_eq!(
        peer.call("messages.remove", json!({"id":transcript})).await.unwrap_err().code,
        Code::NotFound
    );
    assert_eq!(peer.call("messages.remove", json!({"id":source})).await.unwrap_err().code, Code::Denied);

    let cursor = k.db().last_seq().unwrap();
    ok(&reader, "messages.remove", json!({"id":source})).await;
    let batch = k.db().events_after(cursor, 100).unwrap();
    let deletion = |topic, id| {
        batch.iter().find(|e| e.topic == topic && e.kind == "deleted" && e.entity_id == id).unwrap()
    };
    let side_event = deletion("conversations", side_id);
    let source_event = deletion("messages", source.as_str());
    let visible = |who: &Ctx, event: &chausar_kernel::Event| {
        k.event_for(&who.actor, &k.theirs(&who.actor, Some(ws)).unwrap(), event.clone())
    };
    assert!(visible(&reader, side_event).is_some());
    assert!(visible(&reader, source_event).is_some());
    assert!(visible(&peer, side_event).is_none());
    assert!(visible(&peer, source_event).is_some());
    assert!(visible(&outsider, side_event).is_none());
    assert!(visible(&outsider, source_event).is_none());
    assert!(!side_event.data.to_string().contains("Private fixture"));
    assert!(!source_event.data.to_string().contains(side_id));
    assert_eq!(ok(&reader, "conversations.message_sides", links).await, json!([]));
    assert_eq!(
        reader.call("conversations.get", json!({"id":side_id})).await.unwrap_err().code,
        Code::NotFound
    );
    assert_eq!(reader.call("messages.list", panel).await.unwrap_err().code, Code::NotFound);
    assert_eq!(reader.call("messages.get", json!({"id":transcript})).await.unwrap_err().code, Code::NotFound);

    ok(&owner, "devices.set_agents", json!({"id":"reader","workspace_id":ws,"agents":{}})).await;
    assert!(visible(&reader, side_event).is_none());
    assert!(visible(&reader, source_event).is_none());
    k.shutdown().await;
}
