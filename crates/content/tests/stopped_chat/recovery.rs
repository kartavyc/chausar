//! A provider URL and a preview link may both expire. The paid result is already a
//! library asset. Follow the chat card through the same operations as the desktop.
use super::*;
use chausar_kernel::{DAY, MINUTE};
use chausar_server::Routes;

async fn download(k: &Kernel, link: &Value) -> (StatusCode, Vec<u8>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}{}", listener.local_addr().unwrap(), link["url"].as_str().unwrap());
    let app = chausar_files::FileRoutes.routes(k);
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let r = reqwest::get(url).await.unwrap();
    let result = (r.status(), r.bytes().await.unwrap().to_vec());
    server.abort();
    let _ = server.await;
    result
}

// Use the real agent tool and its persisted approval card, including the bindings
// checked by approvedMedia in the desktop. The approval stores only the queued
// generation, so the chat has to look up the current order to find its assets.
async fn chat_order(d: &Desk, chat: &str) -> Option<Value> {
    let messages = d.ok("messages.list", json!({"conversation_id":chat})).await;
    for message in messages.as_array().unwrap() {
        for part in message["parts"].as_array().unwrap() {
            if part["type"] == "card" && part["kind"] == "approval" {
                let approval = d.ok("approvals.get", json!({"id":part["id"]})).await;
                assert_eq!(approval["tool"], "content.generate");
                assert_eq!(approval["workspace_id"], message["workspace_id"]);
                assert_eq!(approval["actor"]["kind"], "agent");
                assert_eq!(approval["actor"]["agent_id"], message["sender"]["agent_id"]);
                assert_eq!(approval["actor"]["run_id"], message["run_id"]);
                return Some(approval);
            }
        }
    }
    None
}

async fn approve(d: &Desk, chat: &str) -> String {
    d.ok("messages.send", json!({"conversation_id":chat,"text":"Make the market lights"})).await;
    let request = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Some(a) = chat_order(d, chat).await {
                break a;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .unwrap();
    let id = &request["id"];
    assert_eq!(request["state"], "pending");
    assert_eq!(d.provider.requests.load(Ordering::SeqCst), 0);
    d.ok("approvals.answer", json!({"id":id,"seen":testkit::seen(id),"approve":true})).await;
    let result =
        || d.k.db().read(|db| chausar_kernel::approval::get(db, id.as_str().unwrap())).unwrap().result;
    testkit::eventually("approved order", || result().is_some()).await;
    result().unwrap()["generation"]["id"].as_str().unwrap().to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn paid_chat_image_and_video_reopen_locally_for_three_full_days_after_delivery() {
    for (kind, expected) in [("image", picture()), ("video", CLIP.to_vec())] {
        let mut input = json!({"kind":kind,"prompt":"Market lights","provider":"fal","confirm_cost":true});
        if kind == "video" {
            input["model"] = json!("fal-ai/fixture/text-to-video");
        }
        let brain = Scripted::new([call("content.generate", input), answer("Asked.")]);
        brain.then([answer("The order was accepted.")]);
        let d = Desk::new(brain).await;
        let chat = d.chat().await;
        let generation = approve(&d, &chat).await;
        let submitted = d.order(&generation, &["submitted"]).await;
        let receipt = d.ok("receipts.get", json!({"id":submitted["receipt_id"]})).await;
        assert_eq!(receipt["state"], "confirmed");
        assert_eq!(receipt["attempts"], 1);
        // The provider accepts the order well before it delivers the bytes.
        d.clock.advance(30 * MINUTE);
        d.provider.end("fal_1", "COMPLETED");
        let done = d.order(&generation, &["done"]).await;
        let amount = json!({"currency":"USD","minor":2});
        assert_eq!(done["charge"], json!({"source":"provider","amount":amount}));
        assert_eq!(done["receipt_id"], receipt["id"]);
        let asset = &done["asset_ids"][0];
        let saved = d.ok("content.asset_get", json!({"id":asset})).await;
        let delivered = saved["asset"]["created_at"].as_i64().unwrap();
        assert!(delivered >= receipt["updated_at"].as_i64().unwrap() + 30 * MINUTE);
        assert_eq!(saved["asset"]["kind"], kind);
        assert_eq!(saved["asset"]["sha256"], chausar_content::store::sha256(&expected));
        assert_eq!(saved["asset"]["provenance"]["generation_id"], generation);

        d.provider.expired.store(true, Ordering::SeqCst);
        let requests = d.provider.requests.load(Ordering::SeqCst);
        let old = d.ok("content.asset_link", json!({"id":asset,"minutes":2})).await;
        assert_eq!(download(&d.k, &old).await, (StatusCode::OK, expected.clone()));
        d.clock.advance(old["expires_at"].as_i64().unwrap() - d.k.now());
        assert_eq!(download(&d.k, &old).await.0, StatusCode::UNAUTHORIZED);
        let d = d.restart().await;
        for offset in [3 * DAY - 1, 3 * DAY, 3 * DAY + 1] {
            d.clock.advance(delivered + offset - d.k.now());
            assert_eq!(d.k.now(), delivered + offset);
            let approval = chat_order(&d, &chat).await.unwrap();
            assert_eq!(approval["state"], "done");
            assert_eq!(approval["result"]["needs_confirmation"], false);
            let placed = &approval["result"]["generation"];
            assert_eq!(placed["id"], generation);
            let current = d.ok("content.generation_get", json!({"id":placed["id"]})).await;
            assert_eq!(current, done);
            let fresh =
                d.ok("content.asset_link", json!({"id":current["asset_ids"][0],"download":true})).await;
            assert_ne!(fresh["url"], old["url"]);
            assert_eq!(download(&d.k, &fresh).await, (StatusCode::OK, expected.clone()));
        }
        assert_eq!(
            owner(&d.k).call("content.generation_resume", json!({"id":generation})).await.unwrap_err().code,
            Code::Conflict
        );
        assert_eq!(d.ok("content.generations", json!({})).await, json!([done]));
        assert_eq!(d.ok("receipts.list", json!({})).await, json!([receipt]));
        assert_eq!(d.ok("content.spend", json!({})).await["actual"], json!([amount]));
        assert_eq!(d.provider.orders(), ["Market lights"]);
        assert_eq!(d.provider.requests.load(Ordering::SeqCst), requests);
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn unsupported_unconfirmed_and_declined_requests_leave_nothing_to_recover() {
    let d = Desk::new(hanging()).await;
    let chat = d.chat().await;
    let agent = d.working(&chat).await;
    let mut input = json!({"kind":"image","provider":"fal","prompt":"Market lights"});
    assert_eq!(d.ok("content.generate", input.clone()).await["needs_confirmation"], true);
    let unsupported =
        json!({"kind":"video","provider":"openai_images","prompt":"Market lights","confirm_cost":true});
    assert_eq!(owner(&d.k).call("content.generate", unsupported).await.unwrap_err().code, Code::InvalidInput);
    input["confirm_cost"] = json!(true);
    let ask = agent.call("content.generate", input).await.unwrap_err();
    assert_eq!(ask.code, Code::ApprovalRequired);
    let approval = &ask.data.unwrap()["approval_id"];
    d.ok("approvals.answer", json!({"id":approval,"seen":testkit::seen(approval),"approve":false})).await;
    d.ok("runs.stop", json!({"conversation_id":chat})).await;
    assert!(d.notices(&chat).await.is_empty());
    assert_eq!(d.ok("content.generations", json!({})).await, json!([]));
    assert_eq!(d.ok("receipts.list", json!({})).await, json!([]));
    assert_eq!(d.ok("content.assets", json!({})).await["total"], 0);
    assert_eq!(d.provider.requests.load(Ordering::SeqCst), 0);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paid_card_cannot_recover_another_workspaces_asset_or_revive_removed_work() {
    let d = Desk::new(hanging()).await;
    let chat = d.chat().await;
    let generation = order(&d.working(&chat).await, "fal", "Tea garden").await;
    d.order(&generation, &["submitted"]).await;
    d.ok("runs.stop", json!({"conversation_id":chat})).await;
    d.provider.end("fal_1", "COMPLETED");
    let done = d.order(&generation, &["done"]).await;
    let requests = d.provider.requests.load(Ordering::SeqCst);
    let asset = &done["asset_ids"][0];
    let link = d.ok("content.asset_link", json!({"id":asset})).await;
    let other = d.ok("workspaces.create", json!({"kind":"business","name":"Other studio"})).await;
    let elsewhere = d.k.ctx(Actor::Owner, other["id"].as_str());
    for (op, id) in
        [("content.generation_get", &done["id"]), ("content.asset_get", asset), ("content.asset_link", asset)]
    {
        assert_eq!(elsewhere.call(op, json!({"id":id})).await.unwrap_err().code, Code::NotFound);
    }
    drop(elsewhere);

    d.ok("content.asset_archive", json!({"id":asset})).await;
    assert_eq!(download(&d.k, &link).await.0, StatusCode::NOT_FOUND);
    assert!(owner(&d.k).call("content.asset_link", json!({"id":asset})).await.is_err());
    // Simulate a missing library record while the blob and an old card still exist.
    // There is no permanent-delete operation in the library.
    d.k.db()
        .write(|tx| {
            tx.execute("DELETE FROM content_assets WHERE id=?", [asset.as_str().unwrap()])?;
            Ok(())
        })
        .unwrap();
    let d = d.restart().await;
    d.clock.advance(DAY);
    let messages = d.notices(&chat).await;
    let card = messages.iter().flatten().find(|p| p["kind"] == "asset").unwrap();
    assert_eq!(&card["id"], asset);
    for op in ["content.asset_get", "content.asset_link", "content.asset_restore"] {
        assert_eq!(owner(&d.k).call(op, json!({"id":card["id"]})).await.unwrap_err().code, Code::NotFound);
    }
    assert_eq!(d.ok("content.assets", json!({"include_archived":true})).await["total"], 0);
    assert_eq!(d.provider.requests.load(Ordering::SeqCst), requests);
    d.k.shutdown().await;
}
