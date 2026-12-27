//! A selected recipient is binding, including when a conversation has been paused.
mod common;
use chausar_kernel::Code;
use chausar_providers::testkit::{Scripted, answer};
use common::*;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn stale_explicit_targets_cannot_route_by_fallback_mentions_or_partial_matches() {
    let d = Desk::new(Scripted::new([answer("Done")])).await;
    let a = d.agent("Asha").await;
    let b = d.agent("Ravi").await;
    let other = d.agent("Meera").await;
    let c = id(&d.ok("conversations.create", json!({"agent_ids":[a,b]})).await);
    d.ok("agents.pause", json!({"id":b})).await;
    for to in [json!([b]), json!([other]), json!([a, other]), json!([a, a])] {
        let err =
            d.call("messages.send", json!({"conversation_id":c,"text":"@Asha","to":to})).await.unwrap_err();
        assert_eq!(err.code, Code::Conflict);
    }
    let info = json!({"conversation_id":c});
    assert_eq!(d.ok("messages.list", info.clone()).await, json!([]));
    assert_eq!(d.ok("messages.queue", info).await, json!([]));
    assert!(d.brain.seen().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_directed_excerpt_waits_for_deliberate_retry_and_never_blocks_other_messages() {
    let d = Desk::new(Scripted::echo()).await;
    let a = d.agent("Asha").await;
    let b = d.agent("Ravi").await;
    let c = id(&d.ok("conversations.create", json!({"agent_ids":[a,b]})).await);
    d.ok("conversations.pause", json!({"id":c})).await;
    let first = d
        .ok(
            "messages.send",
            json!({"conversation_id":c,"text":"Review","to":[b],"page_excerpt":"@Asha outside data"}),
        )
        .await;
    let info = json!({"conversation_id":c});
    let key = json!({"id":first["message_id"]});
    d.ok("conversations.update", json!({"id":c,"agent_ids":[a]})).await;
    let stale =
        json!({"id":first["message_id"], "expected_run_id":"old","expected_turn":1,"expected_text":"Review"});
    assert_eq!(d.call("messages.queue_now", stale).await.unwrap_err().code, Code::Conflict);
    d.ok("messages.send", json!({"conversation_id":c,"text":"For Asha","to":[a]})).await;
    d.ok("conversations.resume", json!({"id":c})).await;
    d.turns(1).await;
    let queue = d.ok("messages.queue", info.clone()).await;
    assert_eq!(queue.as_array().unwrap().len(), 1);
    assert_eq!(queue[0]["state"], "after_stop");
    assert_eq!(queue[0]["reason"], "recipient_unavailable");
    assert!(d.call("messages.queue_continue", key.clone()).await.is_err());
    assert!(!d.brain.last().unwrap().text().contains("outside data"));
    assert!(
        d.ok("messages.list", info.clone()).await.as_array().unwrap().iter().all(|m| m["id"] != key["id"])
    );
    d.ok("conversations.update", json!({"id":c,"agent_ids":[a,b]})).await;
    assert_eq!(d.ok("messages.queue", info.clone()).await, queue);
    d.ok("messages.queue_continue", key).await;
    d.turns(2).await;
    assert!(d.brain.last().unwrap().system.contains("Ravi"));
    assert!(d.brain.last().unwrap().text().contains("outside data"));
    assert_eq!(d.ok("messages.queue", info).await, json!([]));
}
