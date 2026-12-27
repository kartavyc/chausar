//! What code checks before anything goes (advert, AI, the client's lines, Instagram's public
//! address), the list to post by hand, and a client's account used for that client only.

mod common;

use chausar_kernel::{Autonomy, Code};
use common::*;
use serde_json::{Value, json};

async fn approve_err(w: &World, p: &Value) -> chausar_kernel::Error {
    w.owner
        .call(
            "social.approve",
            json!({ "post_ids": [p["id"]], "seen": { p["id"].as_str().unwrap(): p["seen"] } }),
        )
        .await
        .unwrap_err()
}

#[tokio::test(flavor = "multi_thread")]
async fn code_checks_the_advert_the_ai_label_and_the_clients_lines() {
    let w = world(Autonomy::Prepare).await;
    let pic = picture(&w.owner, "Posts/a.png", b"png bytes").await;
    let at = w.k.now() + HOUR;
    let mk = |text: &str, ad: bool, ai: bool, lines: Value| {
        let owner = w.owner.clone();
        let (page, pic, text) = (w.page.clone(), pic.clone(), text.to_string());
        async move {
            owner
                .call("social.schedule", json!({ "channel": "facebook_page", "connection_id": page, "file_id": pic, "alt_text": "A flat", "text": text, "ad": ad, "ai_made": ai, "lines": lines, "due_at": at }))
                .await
                .unwrap()
        }
    };
    // An advert that does not say so; #adventure is not #ad.
    let a = mk("Sale this weekend #adventure", true, false, json!([])).await;
    let e = approve_err(&w, &a).await;
    assert_eq!(e.code, Code::InvalidInput);
    assert!(e.message.contains("advert"), "{e:?}");
    // The picture is made with AI and the words do not say so.
    let b = mk("Our new show flat", false, true, json!([])).await;
    assert!(approve_err(&w, &b).await.message.contains("made with AI"));
    // The client's line is not there.
    let c = mk("Open house", false, false, json!(["RERA MH/12345"])).await;
    assert!(approve_err(&w, &c).await.message.contains("RERA MH/12345"));
    // All three said right: it can be approved.
    let ok = mk("Open house #ad. Made with AI. RERA MH/12345", true, true, json!(["RERA MH/12345"])).await;
    w.owner
        .call(
            "social.approve",
            json!({ "post_ids": [ok["id"]], "seen": { ok["id"].as_str().unwrap(): ok["seen"] } }),
        )
        .await
        .unwrap();
    // Taking the advert mark out of the words after the yes takes the yes back.
    let ch = w
        .owner
        .call("social.change", json!({ "id": ok["id"], "text": "Open house. Made with AI. RERA MH/12345" }))
        .await
        .unwrap();
    assert_eq!(ch["state"], "needs_yes");
    // A picture has to have words for people who cannot see it.
    let no_alt = w.owner.call("social.schedule", json!({ "channel": "facebook_page", "connection_id": w.page, "file_id": pic, "text": "Hello", "due_at": at })).await.unwrap();
    assert!(approve_err(&w, &no_alt).await.message.contains("description"));
    // Nothing of that went out.
    for _ in 0..20 {
        w.k.clock().advance(600_000);
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    }
    assert!(w.meta.up().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn instagram_says_honestly_what_it_needs_and_the_post_goes_by_hand_until_it_exists() {
    let w = world(Autonomy::Prepare).await;
    let pic = picture(&w.owner, "Posts/ig.jpg", b"jpeg bytes").await;
    // `.jpg` is a JPEG; the stand-in only checks the address.
    let at = w.k.now() + HOUR;
    let ch = w.owner.call("social.channels", json!({})).await.unwrap();
    let ig = ch["channels"].as_array().unwrap().iter().find(|c| c["id"] == "instagram").unwrap();
    assert!(ig["says"].as_str().unwrap().contains("public web address"), "{ig}");
    assert!(ig["needs"].as_str().unwrap().contains("Meta app"), "{ig}");
    let p = w.owner.call("social.schedule", json!({ "channel": "instagram", "connection_id": w.ig, "file_id": pic, "alt_text": "A flat", "text": "Open house", "due_at": at })).await.unwrap();
    let e = approve_err(&w, &p).await;
    assert!(
        e.message.contains("public web address") && e.message.contains("no")
            || e.message.contains("has none"),
        "{e:?}"
    );
    assert!(w.meta.up().is_empty());
    // The same post, without an account, is on today's list with its file and words ready.
    let by_hand = w.owner.call("social.schedule", json!({ "channel": "instagram", "file_id": pic, "alt_text": "A flat", "text": "Open house", "due_at": at })).await.unwrap();
    w.k.clock().advance(2 * HOUR);
    let today = w.owner.call("social.today", json!({})).await.unwrap();
    let item =
        today.as_array().unwrap().iter().find(|i| i["post"]["id"] == by_hand["id"]).expect("on the list");
    assert_eq!(item["post"]["file"]["path"], "Posts/ig.jpg");
    assert_eq!(item["post"]["text"], "Open house");
    assert!(
        item["steps"].as_array().unwrap().iter().any(|s| s.as_str().unwrap().contains("Open the file")),
        "{item}"
    );
    // No yes is needed or taken for a post nobody's account will send.
    assert!(approve_err(&w, &by_hand).await.message.contains("by hand"));
    // The person marks it done: their word, shown as their word.
    let done = w
        .owner
        .call("social.done", json!({ "id": by_hand["id"], "link": "https://www.example.test/p/1" }))
        .await
        .unwrap();
    assert_eq!(done["state"], "done");
    assert_eq!(done["done_how"], "said by a person");
    assert_eq!(done["done_by"], "owner");
    let today = w.owner.call("social.today", json!({})).await.unwrap();
    assert!(today.as_array().unwrap().iter().all(|i| i["post"]["id"] != by_hand["id"]));
    // With an address of their own, Instagram posts through the stand-in once.
    let with_url = w.owner.call("social.schedule", json!({ "channel": "instagram", "connection_id": w.ig, "file_id": pic, "alt_text": "A flat", "text": "Open house", "public_url": "https://pics.mehta.example/flat.jpg", "due_at": w.k.now() + HOUR })).await.unwrap();
    w.owner.call("social.approve", json!({ "post_ids": [with_url["id"]], "seen": { with_url["id"].as_str().unwrap(): with_url["seen"] } })).await.unwrap();
    advance_until(&w.k, "instagram", || w.meta.up().len() == 1).await;
    assert!(
        w.meta.log.lock().unwrap().iter().any(|l| l.contains("/media https://pics.mehta.example/flat.jpg"))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_clients_account_is_used_for_that_client_only() {
    let w = world(Autonomy::Prepare).await;
    let ty = json!({ "name": "client", "title": "client", "plural": "clients", "title_field": "name", "fields": [{ "key": "name", "title": "Name", "kind": "text" }] });
    w.owner.call("objects.type_save", ty).await.unwrap();
    let mk = |n: &str| {
        let o = w.owner.clone();
        let n = n.to_string();
        async move {
            o.call("objects.create", json!({ "type": "client", "fields": { "name": n } })).await.unwrap()["id"].as_str().unwrap().to_string()
        }
    };
    let (acme, beta) = (mk("Acme").await, mk("Beta").await);
    w.owner
        .call("connections.belongs", json!({ "id": w.page, "to": { "type": "client", "id": acme } }))
        .await
        .unwrap();
    let at = w.k.now() + HOUR;
    // For Beta, from Acme's page: refused at once.
    let e = w.owner.call("social.schedule", json!({ "channel": "facebook_page", "connection_id": w.page, "about_id": beta, "text": "Hello", "due_at": at })).await.unwrap_err();
    assert_eq!(e.code, Code::Denied, "{e:?}");
    // With no client named: refused too.
    let e = w
        .owner
        .call(
            "social.schedule",
            json!({ "channel": "facebook_page", "connection_id": w.page, "text": "Hello", "due_at": at }),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::InvalidInput, "{e:?}");
    // For Acme: fine. Then the account is handed to Beta before the moment of posting: nothing goes.
    let p = w.owner.call("social.schedule", json!({ "channel": "facebook_page", "connection_id": w.page, "about_id": acme, "text": "Hello Acme", "due_at": at })).await.unwrap();
    w.owner
        .call(
            "social.approve",
            json!({ "post_ids": [p["id"]], "seen": { p["id"].as_str().unwrap(): p["seen"] } }),
        )
        .await
        .unwrap();
    w.owner
        .call("connections.belongs", json!({ "id": w.page, "to": { "type": "client", "id": beta } }))
        .await
        .unwrap();
    w.k.clock().advance(2 * HOUR);
    for _ in 0..40 {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        if state_of(&w.owner, p["id"].as_str().unwrap()).await["state"] != "ready" {
            break;
        }
    }
    assert!(w.meta.up().is_empty(), "another client's account posts nothing");
    let p = state_of(&w.owner, p["id"].as_str().unwrap()).await;
    assert_eq!(p["state"], "failed", "{p}");
    assert!(p["note"].as_str().unwrap().contains("not posted"), "{p}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_manual_destination_keeps_the_picture_checks_and_never_authorizes_a_send() {
    let w = world(Autonomy::Prepare).await;
    let c = &w.owner;
    let id = picture(c, "Posts/clinic.png", b"workshop poster").await;
    let request = json!({"channel":"linkedin","file_id":id,"text":"Book a seat","alt_text":"An invitation","due_at":w.k.now()+HOUR});
    let draft = c.call("social.schedule", request.clone()).await.unwrap();
    assert_eq!(draft["file"]["id"], id);
    assert!(draft["connection_id"].is_null());
    assert_eq!(approve_err(&w, &draft).await.code, Code::NotAllowedNow);
    assert!(c.call("social.change", json!({"id":draft["id"],"connection_id":w.page})).await.is_err());
    assert!(c.call("social.get", json!({"id":draft["id"]})).await.unwrap()["connection_id"].is_null());
    for mark in
        [json!({"id":id,"withheld":"Check consent"}), json!({"id":id,"draft":true,"missing":["caption"]})]
    {
        c.call("files.mark", mark).await.unwrap();
        assert_eq!(c.call("social.schedule", request.clone()).await.unwrap_err().code, Code::NotAllowedNow);
    }
    c.call("files.mark", json!({"id":id})).await.unwrap();
    c.call("files.remove", json!({"path":"Posts/clinic.png"})).await.unwrap();
    assert!(c.call("social.schedule", request).await.is_err());
    assert!(w.meta.up().is_empty());
}
