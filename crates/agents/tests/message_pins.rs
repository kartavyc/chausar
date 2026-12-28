//! The room's visible pin limit holds across writers and legacy data.
mod common;

use chausar_agents::message::{NewMessage, insert};
use chausar_agents::types::{Part, Sender};
use chausar_kernel::{Actor, Clock, Code, Ctx, Result, Role, forget::GONE, testkit};
use chausar_providers::testkit::Scripted;
use common::{Desk, World, id, modules};
use serde_json::{Value, json};
use std::sync::Arc;

fn seed(desk: &Desk, chat: &str, parts: Vec<Part>, pinned: bool) -> String {
    let owner = desk.owner();
    desk.k
        .db()
        .write(|tx| {
            let id = insert(tx, NewMessage::new(owner.workspace()?, chat, &Sender::Owner, parts))?;
            if pinned {
                tx.execute("UPDATE messages SET pinned=1 WHERE id=?", [&id])?;
            }
            Ok(id)
        })
        .unwrap()
}

async fn pin(ctx: &Ctx, id: &str, pinned: bool) -> Result<Value> {
    ctx.call("messages.pin", json!({"id":id,"pinned":pinned})).await
}

async fn pins(ctx: &Ctx, chat: &str, before: Option<&str>, limit: u32) -> Vec<String> {
    let rows = ctx
        .call("messages.list", json!({"conversation_id":chat,"pinned":true,"before":before,"limit":limit}))
        .await
        .unwrap();
    rows.as_array().unwrap().iter().map(id).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn two_writes_race_for_the_last_slot_and_only_one_gets_it() {
    let desk = Desk::new(Scripted::echo()).await;
    let owner = desk.owner();
    let chat = desk.chat().await;
    let other = desk.chat().await;
    let add = |chat, text| seed(&desk, chat, vec![Part::text(text)], false);
    let other_pin = add(&other, "Another room");
    pin(&owner, &other_pin, true).await.unwrap();
    let first = add(&chat, "First pin");
    for msg in std::iter::once(first.clone()).chain((1..19).map(|_| add(&chat, "Saved note"))) {
        assert_eq!(pin(&owner, &msg, true).await.unwrap()["pinned"], true);
    }

    let last = [add(&chat, "Last choice A"), add(&chat, "Last choice B")];
    let start = Arc::new(tokio::sync::Barrier::new(2));
    let [a, b] = last.clone().map(|id| {
        let (owner, start) = (owner.clone(), start.clone());
        tokio::spawn(async move {
            start.wait().await;
            pin(&owner, &id, true).await
        })
    });
    let results = [a.await.unwrap(), b.await.unwrap()];
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    let loser = results.iter().position(|r| r.is_err()).unwrap();
    assert_eq!(results[loser].as_ref().unwrap_err().code, Code::Conflict);
    assert_eq!(pins(&owner, &chat, None, 60).await.len(), 20);
    assert_eq!(pin(&owner, &last[1 - loser], true).await.unwrap()["pinned"], true);
    assert_eq!(pin(&owner, &last[loser], false).await.unwrap()["pinned"], false);
    desk.ok("messages.remove", json!({"id":first})).await;
    pin(&owner, &last[loser], true).await.unwrap();
    assert_eq!(pins(&owner, &chat, None, 60).await.len(), 20);
    assert_eq!(pins(&owner, &other, None, 60).await, [other_pin]);
}

#[tokio::test]
async fn old_pins_can_be_paged_and_unpinned_while_erased_pins_release_capacity() {
    let desk = Desk::new(Scripted::echo()).await;
    let owner = desk.owner();
    let chat = desk.chat().await;
    let old: Vec<_> = (0..22).map(|_| seed(&desk, &chat, vec![Part::text("Old note")], true)).collect();
    let erased = seed(&desk, &chat, vec![Part::note(GONE)], true);
    let empty = seed(&desk, &chat, vec![], true);
    let new = seed(&desk, &chat, vec![Part::text("New note")], false);
    let recent = pins(&owner, &chat, None, 20).await;
    assert_eq!(recent, old[2..].iter().rev().cloned().collect::<Vec<_>>());
    assert_eq!(
        pins(&owner, &chat, recent.last().map(String::as_str), 20).await,
        [old[1].clone(), old[0].clone()]
    );
    assert_eq!(pin(&owner, &old[0], true).await.unwrap()["pinned"], true);
    assert_eq!(pin(&owner, &new, true).await.unwrap_err().code, Code::Conflict);
    for id in &old[..2] {
        assert_eq!(pin(&owner, id, false).await.unwrap()["pinned"], false);
        assert_eq!(pin(&owner, &new, true).await.unwrap_err().code, Code::Conflict);
    }
    pin(&owner, &old[2], false).await.unwrap();
    assert_eq!(pin(&owner, &new, true).await.unwrap()["pinned"], true);
    let visible = pins(&owner, &chat, None, 60).await;
    assert_eq!(visible[0], new);
    assert_eq!(&visible[1..], old[3..].iter().rev().cloned().collect::<Vec<_>>().as_slice());
    for id in [erased, empty] {
        assert_eq!(desk.ok("messages.get", json!({"id":id})).await["pinned"], true);
        assert_eq!(pin(&owner, &id, false).await.unwrap()["pinned"], false);
        assert_eq!(pin(&owner, &id, true).await.unwrap_err().code, Code::NotFound);
    }
}

#[tokio::test]
async fn the_cap_includes_team_pins_but_the_model_projection_cannot_read_or_mutate_them() {
    let (home, clock, brain, world) =
        (testkit::temp_home(), Clock::manual(testkit::START), Scripted::echo(), Arc::new(World::default()));
    let mut all = modules(&brain, &world);
    all.push(Box::new(chausar_server::ServerModule::default()));
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.unwrap();
    let workspace = testkit::first_workspace(&k);
    k.db()
        .write(|tx| {
            tx.execute("UPDATE workspaces SET kind='business' WHERE id=?", [&workspace])?;
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
                 VALUES('viewer','Test viewer','viewer','viewer',0,?)",
                [json!([workspace]).to_string()],
            )?;
            Ok(())
        })
        .unwrap();
    let desk = Desk { k, home, clock, brain, world };
    let owner = desk.owner();
    let chat = id(&desk.ok("conversations.create", json!({"kind":"group"})).await);
    let team =
        seed(&desk, &chat, vec![Part::TeamPost { text: "Team note".into(), attachments: vec![] }], false);
    pin(&owner, &team, true).await.unwrap();
    for _ in 0..19 {
        seed(&desk, &chat, vec![Part::text("Regular note")], true);
    }
    let new = seed(&desk, &chat, vec![Part::text("Next note")], false);
    assert_eq!(pin(&owner, &new, true).await.unwrap_err().code, Code::Conflict);
    let model = desk.k.ctx(Actor::system("test pin visibility"), owner.workspace().ok());
    let visible = pins(&model, &chat, None, 60).await;
    assert_eq!(visible.len(), 19);
    assert!(!visible.contains(&team));
    for pinned in [true, false] {
        assert_eq!(pin(&model, &team, pinned).await.unwrap_err().code, Code::NotFound);
    }
    let viewer =
        desk.k.ctx(Actor::Person { device_id: "viewer".into(), role: Role::Viewer }, Some(&workspace));
    assert!(pins(&viewer, &chat, None, 60).await.contains(&team));
    assert_eq!(pin(&viewer, &team, false).await.unwrap_err().code, Code::Denied);
    let other = desk.ok("workspaces.create", json!({"name":"Other workspace","kind":"personal"})).await;
    let outside = desk.k.ctx(Actor::Owner, other["id"].as_str());
    assert_eq!(pin(&outside, &team, false).await.unwrap_err().code, Code::NotFound);
    assert!(pins(&owner, &chat, None, 60).await.contains(&team));
    assert!(desk.brain.seen().is_empty());
}
