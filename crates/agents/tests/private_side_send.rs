//! A saved side chat keeps its recipient while the original conversation changes.
mod common;

use chausar_agents::message::{self, NewMessage};
use chausar_agents::types::{Part, Sender};
use chausar_kernel::{Actor, Clock, Code, Role, testkit};
use chausar_providers::testkit::{Scripted, answer};
use common::{Desk, World, id, modules, text};
use serde_json::json;
use std::sync::Arc;

#[tokio::test(flavor = "multi_thread")]
async fn reopened_side_uses_its_original_agent_and_requires_both_chat_grants() {
    let home = testkit::temp_home();
    let clock = Clock::manual(testkit::START);
    let brain = Scripted::new([answer("Check the paper grain.")]);
    let world = Arc::new(World::default());
    let mut all = modules(&brain, &world);
    all.push(Box::new(chausar_server::ServerModule::default()));
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.unwrap();
    let ws = testkit::first_workspace(&k);
    k.db()
        .write(|tx| {
            tx.execute("UPDATE workspaces SET kind='business' WHERE id=?", [&ws])?;
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
                 VALUES('Anya','Anya','member','anya-fixture',0,?1)",
                [json!([ws]).to_string()],
            )?;
            Ok(())
        })
        .unwrap();
    let d = Desk { k, home, clock, brain, world };
    let member = d.k.ctx(Actor::Person { device_id: "Anya".into(), role: Role::Member }, Some(&ws));
    let a = id(&d.lead().await);
    let b = d.agent("Second reviewer").await;
    let parent = id(&d.ok("conversations.create", json!({"agent_ids":[a]})).await);
    let anchor = d
        .owner()
        .write(|tx| {
            message::insert(
                tx,
                NewMessage::new(&ws, &parent, &Sender::Owner, vec![Part::text("Review the printed proof.")]),
            )
        })
        .unwrap();
    let source = d.ok("messages.get", json!({"id":anchor})).await;
    let side = id(&member
        .call(
            "conversations.open_message_side",
            json!({"id":parent,"message_id":anchor,"agent_id":a,"title":"Proof detail",
                "expected_updated_at":source["updated_at"]}),
        )
        .await
        .unwrap());
    let send = json!({"conversation_id":side,"expected_agents":[a],"text":"What should I check?"});
    let tier = |agents| json!({"id":"Anya","workspace_id":ws,"agents":agents});

    let group = d.ok("conversations.update", json!({"id":parent,"agent_ids":[a,b]})).await;
    assert_eq!(group["kind"], "group");
    d.ok("devices.set_agents", tier(json!({(a.clone()):"chat"}))).await;
    assert_eq!(member.call("messages.send", send.clone()).await.unwrap_err().code, Code::NotFound);

    for grants in
        [json!({(a.clone()):"chat",(b.clone()):"view"}), json!({(a.clone()):"view",(b.clone()):"chat"})]
    {
        d.ok("devices.set_agents", tier(grants)).await;
        assert_eq!(member.call("messages.send", send.clone()).await.unwrap_err().code, Code::Denied);
    }

    d.ok("devices.set_agents", tier(json!({(a.clone()):"chat",(b.clone()):"chat"}))).await;
    let links = member.call("conversations.message_sides", json!({"id":parent})).await.unwrap();
    assert_eq!(id(&links[0]), side);
    let reopened = member.call("conversations.get", json!({"id":side})).await.unwrap();
    assert_eq!(reopened["agent_ids"], json!([a]));
    assert_eq!(
        member
            .call("messages.send", json!({"conversation_id":side,"to":[b],"text":"Switch recipients"}))
            .await
            .unwrap_err()
            .code,
        Code::Conflict
    );
    assert_eq!(d.call("messages.send", send.clone()).await.unwrap_err().code, Code::NotFound);
    assert_eq!(member.call("messages.list", json!({"conversation_id":side})).await.unwrap(), json!([]));

    let sent = member.call("messages.send", send.clone()).await.unwrap();
    let run_id = text(&sent, "run_id");
    testkit::eventually("the private reply completes", || {
        d.k.db()
            .read(|db| {
                let (state, agent) =
                    db.query_row("SELECT state,agent_id FROM runs WHERE id=?", [&run_id], |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                    })?;
                Ok(state == "done" && agent == a)
            })
            .unwrap()
    })
    .await;
    assert!(d.heard().contains("Review the printed proof."));
    assert!(d.brain.last().unwrap().tools.is_empty());
    assert_eq!(d.ok("messages.list", json!({"conversation_id":parent})).await.as_array().unwrap().len(), 1);

    // Removing a seat alone does not revoke access checks for the parent's history.
    d.ok("conversations.update", json!({"id":parent,"agent_ids":[a]})).await;
    d.ok("devices.set_agents", tier(json!({(a.clone()):"chat"}))).await;
    assert_eq!(member.call("messages.send", send).await.unwrap_err().code, Code::NotFound);
    d.k.shutdown().await;
}
