use super::*;
use crate::ServerModule;
use chausar_kernel::{Actor, Clock, testkit};

#[test]
fn newest_output_fits_even_with_unicode_escapes_and_large_options() {
    for prefix in ["ज".repeat(LIMIT), "\0".repeat(LIMIT), "\n".repeat(LIMIT)] {
        let view = json!({"id":"run_test", "output":format!("old{prefix}new"), "status":"needs_input",
            "options":["x".repeat(MAX_BODY)], "question":"Choose", "revision":"reviewed",
            "callback_secret":"private", "actor":"private"});
        let bytes = payload("delivery", &view).unwrap();
        assert!(bytes.len() <= MAX_BODY);
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert!(!body.to_string().contains("private"));
        assert_eq!(body["type"], "task.settled");
        assert_eq!(body["id"], "delivery");
        assert_eq!(body["task"]["revision"], "reviewed");
        assert_eq!(body["truncated"], true);
        let text = body["task"]["output"].as_str().unwrap();
        assert!(text.len() <= LIMIT && text.ends_with("new") && !text.contains("old"));
    }
    let view = json!({"id":"run_test","status":"completed","output":"a".repeat(LIMIT)});
    let body: Value = serde_json::from_slice(&payload("delivery", &view).unwrap()).unwrap();
    assert_eq!(body["task"], view);
    assert_eq!(body["truncated"], false);
}

#[test]
fn repeated_questions_and_terminal_states_have_distinct_opaque_ids() {
    let mut task = Snapshot {
        run: serde_json::from_value(json!({
            "id":"run_test","workspace_id":"ws_test","conversation_id":"chat_test",
            "actor":Actor::Owner,"agent_id":"agt_test","turn":1,"created_at":1,"updated_at":1,
            "waiting":[],"state":"blocked"
        }))
        .unwrap(),
        question: Some(json!({"id":"qst_first","text":"Which?"})),
        view: json!({"status":"needs_input","question":"Which?"}),
    };
    let first = delivery_id("grant", &task);
    task.run.updated_at += 1;
    assert_eq!(first, delivery_id("grant", &task));
    assert_ne!(first, delivery_id("other_grant", &task));
    task.question = Some(json!({"id":"qst_second","text":"Which?"}));
    assert_ne!(first, delivery_id("grant", &task));
    let mut ids = std::collections::BTreeSet::new();
    for status in ["needs_input", "completed", "failed", "cancelled"] {
        task.view["status"] = json!(status);
        assert!(ids.insert(delivery_id("grant", &task)));
    }
    assert!(!ids.contains(&first));
}

#[test]
fn signature_binds_timestamp_secret_and_exact_bytes() {
    let a = Secret::new("fixture-a");
    let b = Secret::new("fixture-b");
    let signed = signature(&a, b"{}", 42);
    assert!(signed.starts_with("t=42,v1="));
    assert_ne!(signed, signature(&b, b"{}", 42));
    assert_ne!(signed, signature(&a, b"{ }", 42));
    assert_ne!(signed, signature(&a, b"{}", 43).replacen("43", "42", 1));
}

#[tokio::test]
async fn receipt_survives_restart_and_only_proven_failures_retry() {
    let clock = Clock::manual(testkit::START);
    let home = testkit::temp_home();
    let open = || testkit::open(home.clone(), clock.clone(), vec![Box::new(ServerModule::default())]);
    let k = open();
    let ws = testkit::first_workspace(&k);
    let ctx = k.ctx(Actor::system(super::super::JOB), Some(&ws));
    let key = "task_callback:fixture";
    let first = attempt(&ctx, key, "fixture", || async { rejected() }).await.unwrap();
    assert_eq!(first, Some(testkit::START + 30 * SECOND));
    k.shutdown().await;
    drop(ctx);
    drop(k);

    let k = open();
    let ctx = k.ctx(Actor::system(super::super::JOB), Some(&ws));
    async fn never() -> Dispatch {
        panic!("must not repeat")
    }
    assert_eq!(attempt(&ctx, key, "fixture", never).await.unwrap(), first);
    clock.advance(30 * SECOND);
    let confirmed = || async { Dispatch::Confirmed(json!({})) };
    assert_eq!(attempt(&ctx, key, "fixture", confirmed).await.unwrap(), None);
    assert_eq!(attempt(&ctx, key, "fixture", never).await.unwrap(), None);
    let receipts = ctx.read(|db| external::list(db, &ws, None, 10)).unwrap();
    assert_eq!(receipts.len(), 1);
    assert_eq!(receipts[0].attempts, 2);
    assert_eq!(receipts[0].request, json!({"id":"fixture"}));

    let other = "task_callback:unclear";
    let unknown = || async { Dispatch::Unknown(UNCONFIRMED.into()) };
    assert!(attempt(&ctx, other, "unclear", unknown).await.unwrap().is_some());
    clock.advance(DAY);
    assert!(attempt(&ctx, other, "unclear", never).await.unwrap().is_some());
    k.shutdown().await;
}
