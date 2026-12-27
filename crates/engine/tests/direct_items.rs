//! Workspace links in direct chats never become a way around either item's access rules.
use chausar_kernel::{Actor, Role, rusqlite::params, testkit};
use chausar_providers::testkit::{Scripted, answer};
use serde_json::{Value, json};

#[tokio::test]
async fn a_workspace_link_is_specific_to_a_pair_and_revision_and_never_copies_the_item() {
    let mut modules = chausar_engine::modules();
    modules.retain(|m| m.name() != "providers");
    modules.push(Box::new(chausar_providers::testkit::module(Scripted::new([answer("Ready")]))));
    let k = testkit::kernel(modules).await;
    let personal = testkit::owner(&k);
    let room = personal.call("workspaces.create", json!({"kind":"business","name":"Studio"})).await.unwrap();
    let ws = room["id"].as_str().unwrap();
    k.db().write(|tx| {
        for id in ["mina", "hari"] {
            tx.execute("INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES(?1,?1,'member',?1,0,?2)",
                params![id, json!([ws]).to_string()])?;
        }
        Ok(())
    }).unwrap();
    let user =
        |device: &str| k.ctx(Actor::Person { role: Role::Member, device_id: device.to_owned() }, Some(ws));
    let owner = k.ctx(Actor::Owner, Some(ws));
    let a = user("mina");
    let b = user("hari");
    let me = a.call("direct.people", json!({})).await.unwrap()["me"].clone();
    let them = b.call("direct.people", json!({})).await.unwrap()["me"].clone();
    let ab = json!({"me":me,"peer":them});
    let ba = json!({"me":them,"peer":me});
    let chat = a.call("conversations.create", json!({"kind":"group","title":"Review"})).await.unwrap();
    let sent = a
        .call("messages.send", json!({"conversation_id":chat["id"],"text":"Private draft text"}))
        .await
        .unwrap();
    let id = &sent["message_id"];
    let msg = a.call("messages.get", json!({"id":id})).await.unwrap();
    let message =
        json!({"kind":"message","conversation_id":chat["id"],"message_id":id,"updated_at":msg["updated_at"]});
    let write = |n: u8, target: &Value| json!({"pair":ab,"client_id":format!("share-message-case-{n}"),"text":"Please review","target":target});
    let open = |seq: u8| json!({"pair":ba,"seq":seq});
    let first = write(1, &message);
    assert_eq!(a.call("direct.share", first.clone()).await.unwrap()["seq"], 1);
    assert_eq!(a.call("direct.share", first.clone()).await.unwrap()["seq"], 1);
    assert_eq!(b.call("direct.resolve", open(1)).await.unwrap(), message);
    let lead = owner.call("agents.lead", json!({})).await.unwrap();
    owner.call("devices.set_agents", json!({"id":"hari","workspace_id":ws,"agents":{}})).await.unwrap();
    assert_eq!(b.call("direct.resolve", open(1)).await.unwrap_err().code, chausar_kernel::Code::NotFound);
    owner
        .call(
            "devices.set_agents",
            json!({"id":"hari","workspace_id":ws,"agents":{(lead["id"].as_str().unwrap()):"view"}}),
        )
        .await
        .unwrap();
    assert_eq!(b.call("direct.resolve", open(1)).await.unwrap(), message);
    owner.call("devices.set_agents", json!({"id":"hari","workspace_id":ws,"agents":null})).await.unwrap();
    assert!(owner.call("direct.resolve", open(1)).await.is_err());
    assert!(personal.call("direct.share", first.clone()).await.is_err());
    let other = owner.call("conversations.create", json!({})).await.unwrap();
    let mut swapped = message.clone();
    swapped["conversation_id"] = other["id"].clone();
    assert!(a.call("direct.share", write(2, &swapped)).await.is_err());
    let mut forged = first.clone();
    forged["target"]["url"] = json!("https://example.invalid/");
    assert!(a.call("direct.share", forged).await.is_err());
    // Even a same-clock edit cannot retarget the original message.
    let edited = a.call("messages.edit", json!({"id":id,"text":"Replacement words"})).await.unwrap();
    assert_ne!(edited["updated_at"], msg["updated_at"]);
    assert!(b.call("direct.resolve", open(1)).await.is_err());
    assert!(a.call("direct.share", write(2, &message)).await.is_err());

    let doc = json!({"title":"Operational targets","pages":[{"title":"Revenue","widgets":[{"kind":"text","title":"Internal memo"}]}]});
    let board = owner.call("dashboards.save", doc.clone()).await.unwrap();
    let board_ref = |v: &Value| json!({"kind":"dashboard","dashboard_id":v["id"],"page_id":v["pages"][0]["id"],"version":v["version"]});
    let link = board_ref(&board);
    assert!(a.call("direct.share", write(1, &link)).await.is_err());
    let mut missing = link.clone();
    missing["page_id"] = json!("missing");
    assert!(a.call("direct.share", write(2, &missing)).await.is_err());
    let elsewhere = personal.call("dashboards.save", doc).await.unwrap();
    let mut foreign = write(2, &board_ref(&elsewhere));
    foreign["pair"] = json!({"me":owner.call("direct.people",json!({})).await.unwrap()["me"],"peer":them});
    assert!(owner.call("direct.share", foreign).await.is_err());
    assert_eq!(a.call("direct.share", write(2, &link)).await.unwrap()["seq"], 2);
    assert_eq!(b.call("direct.resolve", open(2)).await.unwrap(), link);
    let history = b.call("direct.page", json!({"pair":ba})).await.unwrap();
    assert_eq!(history["lines"][0]["shared"], "message");
    assert_eq!(history["lines"][1]["shared"], "dashboard");
    for secret in [
        "Private draft text",
        "Replacement words",
        "Internal memo",
        "Operational targets",
        id.as_str().unwrap(),
        board["id"].as_str().unwrap(),
    ] {
        assert!(!history.to_string().contains(secret));
    }
    let next = owner
        .call(
            "dashboards.save",
            json!({"id":board["id"],"version":board["version"],"title":"Revised","pages":board["pages"]}),
        )
        .await
        .unwrap();
    assert!(b.call("direct.resolve", open(2)).await.is_err());
    assert!(a.call("direct.share", write(3, &link)).await.is_err());
    assert_eq!(a.call("direct.share", write(3, &board_ref(&next))).await.unwrap()["seq"], 3);
    owner.call("dashboards.archive", json!({"id":next["id"]})).await.unwrap();
    assert!(b.call("direct.resolve", open(3)).await.is_err());
    k.shutdown().await;
}
