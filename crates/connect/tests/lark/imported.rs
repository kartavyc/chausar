use super::*;
use chausar_server::transfer::{self, pack};

#[tokio::test]
async fn a_reconnected_chat_waits_for_imported_reply_review() {
    reconnect_after_import(false).await;
}

#[tokio::test]
async fn an_older_import_with_a_missing_source_receipt_also_blocks_replies() {
    reconnect_after_import(true).await;
}

async fn reconnect_after_import(legacy: bool) {
    let (source, original, callbacks) = fixture().await;
    let original_owner = testkit::owner(&source);
    let ws = original_owner.workspace().unwrap();
    let id = connect(&original_owner, "lark").await;
    let url = format!("{callbacks}/hooks/connect/lark/{id}");
    assert_eq!(callback(&url, event(1, "Hello")).await.status(), StatusCode::OK);
    let old_view = view(&original_owner, &id).await;
    let review = original_owner.call(REVIEW, draft(&old_view, "Possibly sent")).await.unwrap();
    original.mismatched_chat.store(true, Ordering::SeqCst);
    let error = original_owner.call(SEND, review).await.unwrap_err();
    assert_eq!(error.code, Code::Uncertain);
    let pending = view(&original_owner, &id).await;
    let message = pending["messages"].as_array().unwrap().iter().find(|m| m["direction"] == "out").unwrap();
    let message_id = message["id"].as_str().unwrap();
    let receipt = message["receipt_id"].as_str().unwrap();
    let old_thread = old_view["thread"]["id"].as_str().unwrap();
    original_owner.call("connections.remove", json!({"id":id})).await.unwrap();

    let file = source.home().root().join("reply.chausar");
    pack::export(&source, ws, None, &file).unwrap();
    let (target, provider, callbacks) = fixture().await;
    let target_owner = testkit::owner(&target);
    let file_id = transfer::receive_file(&target, &file).unwrap();
    assert_eq!(
        target_owner.call("transfer.import", json!({"file_id":file_id})).await.unwrap()["moving"],
        false
    );
    if legacy {
        // Recreate the persisted row from an installation that imported before receipt links
        // were stripped. Its local transfer record exists, but its provider receipt does not.
        target
            .db()
            .write(|tx| {
                tx.execute(
                    "UPDATE inbox_outbox SET state='sending', receipt_id=? WHERE id=?",
                    [receipt, message_id],
                )?;
                tx.execute(
                    "UPDATE inbox_messages SET meta=json_remove(meta,'$.imported_send_review') WHERE id=?",
                    [message_id],
                )?;
                Ok(())
            })
            .unwrap();
    }
    let owner = target.ctx(Actor::Owner, Some(ws));
    let imported = owner.call("inbox.thread", json!({"id":old_thread})).await.unwrap();
    let record = imported["messages"].as_array().unwrap().iter().find(|m| m["id"] == message_id).unwrap();
    assert_eq!(record["delivery"], "uncertain");
    assert_eq!(record["meta"]["imported_send_review"], 1);
    assert!(record["receipt_id"].is_null());

    let waking = owner.call("transfer.waking", json!({"workspace_id":ws})).await.unwrap();
    owner.call("transfer.wake", json!({"workspace_id":ws,"seen":waking["content"]})).await.unwrap();
    let replacement = connect(&owner, "lark").await;
    let url = format!("{callbacks}/hooks/connect/lark/{replacement}");
    assert_eq!(callback(&url, event(2, "Please confirm")).await.status(), StatusCode::OK);
    let blocked = view(&owner, &replacement).await;
    assert_ne!(blocked["thread"]["id"], old_thread);
    assert_eq!(blocked["draft_block"], "delivery_pending");
    let new_thread = &blocked["thread"]["id"];
    let text = "A fresh reply";
    assert_eq!(owner.call(REVIEW, draft(&blocked, text)).await.unwrap_err().code, Code::Conflict);

    // Also exercise SEND with a valid review that predates the delivery block.
    let saved_state = if legacy { "sending" } else { "uncertain" };
    let set_test_state = |state: &str| {
        target
            .db()
            .write(|tx| {
                tx.execute("UPDATE inbox_outbox SET state=? WHERE id=?", [state, message_id])?;
                Ok(())
            })
            .unwrap()
    };
    set_test_state("failed");
    let open = view(&owner, &replacement).await;
    let stale_review = owner.call(REVIEW, draft(&open, text)).await.unwrap();
    set_test_state(saved_state);
    assert_eq!(owner.call(SEND, stale_review).await.unwrap_err().code, Code::Conflict);
    assert!(provider.posts.lock().unwrap().is_empty());

    let mut other_chat = event(3, "Another chat with the bot");
    *other_chat.pointer_mut("/event/message/chat_id").unwrap() = json!("oc_unrelated");
    assert_eq!(callback(&url, other_chat).await.status(), StatusCode::OK);
    let rows = threads(&owner, &replacement).await;
    let other = rows.as_array().unwrap().iter().find(|t| &t["id"] != new_thread).unwrap();
    let other_view = owner.call("inbox.thread", json!({"id":other["id"]})).await.unwrap();
    owner.call(REVIEW, draft(&other_view, "Different chat")).await.unwrap();

    let another_account = connect(&owner, "feishu").await;
    let url = format!("{callbacks}/hooks/connect/lark/{another_account}");
    assert_eq!(callback(&url, event(4, "Another account")).await.status(), StatusCode::OK);
    owner.call(REVIEW, draft(&view(&owner, &another_account).await, "Different account")).await.unwrap();

    let other_workspace = connect(&target_owner, "lark").await;
    let url = format!("{callbacks}/hooks/connect/lark/{other_workspace}");
    assert_eq!(callback(&url, event(5, "Another workspace")).await.status(), StatusCode::OK);
    target_owner
        .call(REVIEW, draft(&view(&target_owner, &other_workspace).await, "Different workspace"))
        .await
        .unwrap();

    let sent = !legacy;
    let settled = owner
        .call("inbox.settle_imported_reply", json!({"message_id":message_id,"sent":sent}))
        .await
        .unwrap();
    assert_eq!(settled["delivery"], if sent { "sent" } else { "failed" });
    assert!(settled["receipt_id"].is_null());
    assert!(provider.posts.lock().unwrap().is_empty());
    let resumed = owner.call("inbox.thread", json!({"id":new_thread})).await.unwrap();
    assert!(resumed["draft_block"].is_null());
    let review = owner.call(REVIEW, draft(&resumed, text)).await.unwrap();
    assert_eq!(owner.call(SEND, review).await.unwrap()["delivery"], "sent");
    assert_eq!(provider.posts.lock().unwrap().len(), 1);
    target.shutdown().await;
    source.shutdown().await;
}
