mod common;

use chausar_kernel::{Actor, Code, Role};
use chausar_providers::testkit::{Scripted, answer};
use common::*;
use serde_json::{Value, json};

const LIST: &str = "conversations.cart";
const SET: &str = "conversations.cart_quantity";
const PRODUCTS: &str = "messages.products";
const BODY: &str = r#"[{"title":"Fern lamp","price":"₹800","href":"https://store.example/fern","images":["https://localhost/hidden","https://photo.example/fern.png"]},{"title":"Oak lamp","in_stock":false}]"#;

async fn reply(d: &Desk, chat: &str) -> Value {
    let run = text(&d.say(chat, "Compare the lamps.").await, "run_id");
    d.until(&run, "done").await;
    let rows = d.ok("messages.list", json!({"conversation_id": chat})).await;
    rows.as_array().unwrap().iter().find(|m| m["sender"]["kind"] == "agent").unwrap().clone()
}

fn origin(chat: &str, m: &Value, line: u32) -> Value {
    json!({"conversation_id": chat, "message_id": m["id"], "updated_at": m["updated_at"],
        "part": m["parts"].as_array().unwrap().iter().position(|p| p["type"] == "text").unwrap(),
        "line": line})
}

fn qty(source: &Value, expected_quantity: u32, quantity: u32) -> Value {
    json!({"source":source,"expected_quantity":expected_quantity,"quantity":quantity})
}

#[tokio::test]
async fn a_cart_keeps_each_readers_quantities_after_restart() {
    let d = Desk::new(Scripted::new([answer(&format!("Here are two options.\n\n```products\n{BODY}\n```"))]))
        .await;
    let chat = d.chat().await;
    let other = d.chat().await;
    let m = reply(&d, &chat).await;
    let block = origin(&chat, &m, 3);
    let products = d.ok(PRODUCTS, json!({"block": block, "text": BODY})).await;
    let fern = &products[0]["source"];
    let oak = &products[1]["source"];
    assert_eq!(products[0]["photo_hosts"], json!(["photo.example"]));
    assert!(!products.to_string().contains("https://photo.example"));
    assert_eq!(products[1]["in_stock"], false);
    assert_eq!(d.ok(SET, qty(fern, 0, 2)).await[0]["quantity"], 2);
    assert_eq!(d.ok(SET, qty(fern, 0, 2)).await[0]["quantity"], 2);
    assert_eq!(d.owner().call(SET, qty(fern, 0, 3)).await.unwrap_err().code, Code::Conflict);
    assert_eq!(d.owner().call(SET, qty(fern, 0, 100)).await.unwrap_err().code, Code::InvalidInput);
    assert_eq!(d.owner().call(SET, qty(oak, 0, 1)).await.unwrap_err().code, Code::InvalidInput);
    assert_eq!(d.ok(LIST, json!({"conversation_id":other})).await, json!([]));

    let member_id = Actor::Person { device_id: "dev_reader".into(), role: Role::Member };
    let member = d.owner().with_actor(member_id.clone());
    let list = json!({"conversation_id":chat});
    assert_eq!(member.call(LIST, list.clone()).await.unwrap(), json!([]));
    assert_eq!(member.call(SET, qty(fern, 0, 4)).await.unwrap()[0]["quantity"], 4);
    assert_eq!(d.ok(LIST, list.clone()).await[0]["quantity"], 2);
    let paired_owner = d.owner().with_device(Some("dev_paired_owner"), true);
    assert_eq!(paired_owner.call(LIST, list.clone()).await.unwrap(), json!([]));
    assert_eq!(paired_owner.call(SET, qty(fern, 0, 1)).await.unwrap()[0]["quantity"], 1);

    let d = d.restart().await;
    assert_eq!(d.ok(LIST, list.clone()).await[0]["quantity"], 2);
    assert_eq!(d.owner().with_actor(member_id).call(LIST, list.clone()).await.unwrap()[0]["quantity"], 4);
    assert_eq!(
        d.owner().with_device(Some("dev_paired_owner"), true).call(LIST, list).await.unwrap()[0]["quantity"],
        1
    );
    assert_eq!(d.ok(SET, qty(fern, 2, 0)).await, json!([]));
}

#[tokio::test]
async fn a_cart_and_photo_require_the_exact_product_reply() {
    let d = Desk::new(Scripted::new([answer(&format!(
        "````text\n```products\n{BODY}\n```\n````\n\n```products\n{BODY}\n```"
    ))]))
    .await;
    let chat = d.chat().await;
    let another = d.chat().await;
    let m = reply(&d, &chat).await;
    let block = origin(&chat, &m, 7);
    let nested = origin(&chat, &m, 2);
    let owner = d.owner();
    assert_eq!(
        owner.call(PRODUCTS, json!({"block":nested,"text":BODY})).await.unwrap_err().code,
        Code::NotFound
    );
    assert_eq!(
        owner.call(PRODUCTS, json!({"block":block,"text":"[]"})).await.unwrap_err().code,
        Code::Conflict
    );
    let products = d.ok(PRODUCTS, json!({"block":block,"text":BODY})).await;
    let fern = &products[0]["source"];
    let mut other_thread = fern.clone();
    other_thread["block"]["conversation_id"] = json!(another);
    let mut wrong_item = fern.clone();
    wrong_item["item"] = json!(99);
    for forged in [&other_thread, &wrong_item] {
        assert_eq!(owner.call(SET, qty(forged, 0, 1)).await.unwrap_err().code, Code::NotFound);
    }
    let mut forged_version = fern.clone();
    forged_version["version"] = json!("wrong");
    assert_eq!(owner.call(SET, qty(&forged_version, 0, 1)).await.unwrap_err().code, Code::Conflict);
    let agent =
        owner.clone().with_actor(Actor::Agent { agent_id: id(&d.lead().await), run_id: "run_test".into() });
    assert_eq!(agent.call(SET, qty(fern, 0, 1)).await.unwrap_err().code, Code::Denied);
    let viewer =
        owner.clone().with_actor(Actor::Person { device_id: "dev_viewer".into(), role: Role::Viewer });
    assert_eq!(viewer.call(SET, qty(fern, 0, 1)).await.unwrap_err().code, Code::Denied);
    let photo = "messages.product_photo";
    assert_eq!(owner.call(photo, json!({"source":fern,"photo":1})).await.unwrap_err().code, Code::NotFound);
    assert_eq!(
        owner
            .call(photo, json!({"source":fern,"photo":0,"url":"https://localhost/forged"}))
            .await
            .unwrap_err()
            .code,
        Code::InvalidInput
    );

    d.ok(SET, qty(fern, 0, 1)).await;
    d.k.db().write(|tx| {
        // Even if a part was replaced in the same millisecond, the old ref cannot resolve the new item.
        let body = json!({"type":"text","text":format!("\n\n\n\n\n\n```products\n{}\n```", BODY.replace("Fern lamp", "New lamp"))});
        tx.execute(
            "UPDATE message_parts SET body=? WHERE message_id=? AND body->>'$.type'='text'",
            chausar_kernel::rusqlite::params![body.to_string(), m["id"].as_str().unwrap()],
        )?;
        Ok(())
    }).unwrap();
    assert_eq!(d.ok(LIST, json!({"conversation_id":chat})).await, json!([]));
    assert_eq!(owner.call(SET, qty(fern, 0, 1)).await.unwrap_err().code, Code::Conflict);
    assert_eq!(owner.call(photo, json!({"source":fern,"photo":0})).await.unwrap_err().code, Code::Conflict);
}
