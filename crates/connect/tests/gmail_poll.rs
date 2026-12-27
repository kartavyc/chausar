//! Synthetic Gmail and clock only. Check the durable poll, not a mocked cursor write.
mod common;

use chausar_kernel::{Kernel, testkit};
use common::{gmail::*, kernel};
use serde_json::{Value, json};
use std::sync::atomic::Ordering;
use std::time::Duration;

async fn until(k: &Kernel, mut condition: impl FnMut() -> bool) {
    for _ in 0..600 {
        if condition() {
            return;
        }
        k.clock().advance(61000);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("Gmail test poll did not complete");
}

fn cursor(k: &Kernel, id: &str) -> Value {
    k.db().read(|db| chausar_connect::connection::cursor(db, id)).unwrap().unwrap_or(Value::Null)
}

#[tokio::test(flavor = "multi_thread")]
async fn expired_history_restarts_once_keeps_warning_and_receives_new_mail_once() {
    let (g, url) = fixture().await;
    g.expire_once.store(true, Ordering::SeqCst);
    g.history.lock().unwrap().push("after-restart".into());
    let k = kernel(Some(Default::default())).await;
    let id = sign_in(&k, "gmail", &url).await;
    until(&k, || cursor(&k, &id)["history_id"] == "201").await;
    assert!(g.starts.lock().unwrap().starts_with(&["100".to_owned(), "200".to_owned()]));
    let ctx = testkit::owner(&k);
    let first = ctx.call("connections.gmail_status", json!({})).await.unwrap();
    assert_eq!(first[0]["connection_id"], id);
    assert!(first[0]["gap_at"].is_i64());
    assert!(!first.to_string().contains("owner@example.test"));
    assert!(!first.to_string().contains("history_id"));
    let prior = first[0]["checked_at"].as_i64().unwrap();
    until(&k, || cursor(&k, &id)["checked_at"].as_i64().unwrap_or_default() > prior).await;
    let next = ctx.call("connections.gmail_status", json!({})).await.unwrap();
    assert_eq!(next[0]["gap_at"], first[0]["gap_at"]);
    let count = k
        .db()
        .read(|db| Ok(db.query_row("SELECT COUNT(*) FROM inbox_messages", [], |r| r.get::<_, i64>(0))?))
        .unwrap();
    assert_eq!(count, 1);
    assert!(testkit::agent(&k, "reader").call("connections.gmail_status", json!({})).await.is_err());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn disconnect_during_message_fetch_cannot_restore_history_or_file_that_reply() {
    let (g, url) = fixture().await;
    g.block_message.store(true, Ordering::SeqCst);
    g.history.lock().unwrap().push("too-late".into());
    let k = kernel(Some(Default::default())).await;
    let id = sign_in(&k, "gmail", &url).await;
    until(&k, || !g.block_message.load(Ordering::SeqCst)).await;
    g.message_ready.notified().await;
    let ctx = testkit::owner(&k);
    ctx.call("connections.remove", json!({"id":id})).await.unwrap();
    g.release.notify_one();
    let finished = "SELECT NOT EXISTS(SELECT 1 FROM jobs WHERE kind='connect.poll'
                     AND state IN ('queued','running','waiting'))";
    until(&k, || k.db().read(|db| Ok(db.query_row(finished, [], |r| r.get::<_, bool>(0))?)).unwrap()).await;
    assert!(cursor(&k, &id).is_null());
    assert_eq!(ctx.call("connections.gmail_status", json!({})).await.unwrap(), json!([]));
    assert_eq!(ctx.call("inbox.threads", json!({})).await.unwrap(), json!([]));
    assert!(g.sent.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_first_setup_leaves_one_pending_google_account() {
    let k = kernel(None).await;
    let c = testkit::owner(&k);
    let (a, b) = tokio::join!(
        c.call("connections.start", json!({"connector":"gmail"})),
        c.call("connections.start", json!({"connector":"gmail"}))
    );
    let (ok, other) = if a.is_ok() { (a, b) } else { (b, a) };
    let step = ok.unwrap();
    assert_eq!(other.unwrap_err().code, chausar_kernel::Code::Conflict);
    assert_eq!(
        c.call("connections.list", json!({"connector":"gmail"})).await.unwrap().as_array().unwrap().len(),
        1
    );
    c.call("connections.remove", json!({"id":step["connection_id"]})).await.unwrap();
    c.call("connections.start", json!({"connector":"gmail"})).await.unwrap();
    k.shutdown().await;
}

const CHECK: &str = "connections.gmail_check";

// Wait for setup without advancing the test clock. The next scheduled page
// cannot race a deliberate manual check unless the test advances the clock.
async fn mailbox() -> (Kernel, std::sync::Arc<G>, String) {
    let (g, url) = fixture().await;
    let k = kernel(Some(Default::default())).await;
    let id = sign_in(&k, "gmail", &url).await;
    testkit::eventually("first Gmail check", || cursor(&k, &id)["history_id"] == "100").await;
    (k, g, id)
}

fn received(k: &Kernel) -> i64 {
    k.db()
        .read(|db| {
            Ok(db.query_row(
                "SELECT COUNT(*) FROM events WHERE topic='inbox' AND kind='received'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn unavailable_mail_does_not_lose_later_replies_and_each_is_announced_once() {
    let (k, g, id) = mailbox().await;
    let c = testkit::owner(&k);
    g.message_errors.lock().unwrap().insert("gone".into(), axum::http::StatusCode::NOT_FOUND);
    *g.history.lock().unwrap() = vec!["gone".into(), "gone".into(), "good".into()];
    let first = c.call(CHECK, json!({"id":id})).await.unwrap();
    assert_eq!(first["unavailable"], 1);
    assert_eq!(first["new_messages"], 1);
    assert_eq!(first["duplicates"], 0);
    assert_eq!(first["started"], false);
    assert_eq!(first["more"], false);
    assert!(first["gap_at"].is_null());
    assert!(first["checked_at"].is_i64());
    assert!(!first.to_string().contains("example.test"));
    assert_eq!(cursor(&k, &id)["history_id"], "101");
    *g.history.lock().unwrap() = vec!["good".into()];
    let repeated = c.call(CHECK, json!({"id":id})).await.unwrap();
    assert_eq!(repeated["duplicates"], 1);
    assert_eq!(repeated["new_messages"], 0);
    assert_eq!(repeated["unavailable"], 0);
    assert_eq!(received(&k), 1);
    *g.history.lock().unwrap() = vec!["another".into()];
    *g.next_page.lock().unwrap() = Some(vec!["last".into()]);
    let earlier = c.call(CHECK, json!({"id":id})).await.unwrap();
    assert_eq!(earlier["more"], true);
    assert_eq!(earlier["checked_at"], first["checked_at"]);
    testkit::eventually("continued page", || received(&k) == 3).await;
    assert!(cursor(&k, &id)["page"].is_null());
    let rows = c.call("connections.gmail_status", json!({})).await.unwrap();
    assert_eq!(rows[0]["unavailable"], 1);
    assert!(rows[0]["unavailable_at"].is_i64());
    assert!(rows[0]["gap_at"].is_null());
    assert!(g.sent.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_scheduled_check_and_a_manual_check_cannot_both_file_the_same_page() {
    let (k, g, id) = mailbox().await;
    g.block_message.store(true, Ordering::SeqCst);
    g.history.lock().unwrap().push("busy".into());
    k.clock().advance(61000);
    tokio::time::timeout(Duration::from_secs(10), g.message_ready.notified()).await.unwrap();
    let c = testkit::owner(&k);
    let e = c.call(CHECK, json!({"id":id})).await.unwrap_err();
    assert_eq!(e.code, chausar_kernel::Code::Conflict);
    assert_eq!(g.starts.lock().unwrap().len(), 1);
    g.release.notify_one();
    testkit::eventually("scheduled receipt", || received(&k) == 1).await;
    assert_eq!(c.call(CHECK, json!({"id":id})).await.unwrap()["new_messages"], 0);
    assert_eq!(received(&k), 1);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn manual_check_respects_disconnect_and_concurrent_cursor_changes() {
    for revoke in [false, true] {
        let (k, g, id) = mailbox().await;
        let c = testkit::owner(&k);
        g.block_message.store(true, Ordering::SeqCst);
        g.history.lock().unwrap().push("stale".into());
        let input = json!({"id":id});
        let other = c.clone();
        let task = tokio::spawn(async move { other.call(CHECK, input).await });
        tokio::time::timeout(Duration::from_secs(10), g.message_ready.notified()).await.unwrap();
        if revoke {
            c.call("connections.remove", json!({"id":id})).await.unwrap();
        } else {
            k.db()
                .write(|tx| chausar_connect::connection::set_cursor(tx, &id, &json!({"history_id":"200"})))
                .unwrap();
        }
        g.release.notify_one();
        assert!(task.await.unwrap().is_err());
        if revoke {
            assert!(cursor(&k, &id).is_null());
        } else {
            assert_eq!(cursor(&k, &id)["history_id"], "200");
        }
        assert_eq!(received(&k), 0);
        assert!(c.call("inbox.threads", json!({})).await.unwrap().as_array().unwrap().is_empty());
        k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn throttle_blocks_manual_and_scheduled_attempts_without_partial_filing() {
    let (k, g, id) = mailbox().await;
    let c = testkit::owner(&k);
    *g.history.lock().unwrap() = vec!["first".into(), "slow".into()];
    g.message_errors.lock().unwrap().insert("slow".into(), axum::http::StatusCode::TOO_MANY_REQUESTS);
    let before = cursor(&k, &id);
    for _ in 0..2 {
        let error = c.call(CHECK, json!({"id":id})).await.unwrap_err();
        assert_eq!(error.code, chausar_kernel::Code::RateLimited);
    }
    let deadline = k.now() + 180000;
    assert_eq!(c.call("connections.gmail_status", json!({})).await.unwrap()[0]["retry_at"], deadline);
    assert_eq!(cursor(&k, &id)["history_id"], before["history_id"]);
    assert_eq!(cursor(&k, &id)["checked_at"], before["checked_at"]);
    g.message_errors.lock().unwrap().clear();
    k.clock().advance(61000);
    let waiting =
        "SELECT EXISTS(SELECT 1 FROM jobs WHERE kind='connect.poll' AND state='queued' AND run_at=?)";
    testkit::eventually("paused job", || {
        k.db().read(|db| Ok(db.query_row(waiting, [deadline], |r| r.get(0))?)).unwrap()
    })
    .await;
    assert_eq!(received(&k), 0);
    assert_eq!(g.starts.lock().unwrap().len(), 1);
    k.clock().advance(120000);
    testkit::eventually("automatic retry", || received(&k) == 2).await;
    assert_eq!(g.starts.lock().unwrap().len(), 2);
    assert!(cursor(&k, &id)["retry_at"].is_null());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unavailable_sign_in_and_auth_failure_are_not_deleted_mail() {
    let (k, g, id) = mailbox().await;
    let c = testkit::owner(&k);
    let before = cursor(&k, &id);
    *g.history.lock().unwrap() = vec!["valid".into(), "locked".into()];
    g.message_errors.lock().unwrap().insert("locked".into(), axum::http::StatusCode::UNAUTHORIZED);
    g.token_unavailable.store(true, Ordering::SeqCst);
    assert_eq!(c.call(CHECK, json!({"id":id})).await.unwrap_err().code, chausar_kernel::Code::Unavailable);
    assert_eq!(cursor(&k, &id), before);
    g.token_unavailable.store(false, Ordering::SeqCst);
    assert_eq!(c.call(CHECK, json!({"id":id})).await.unwrap_err().code, chausar_kernel::Code::AuthRequired);
    assert_eq!(c.call("connections.get", json!({"id":id})).await.unwrap()["state"], "expired");
    assert_eq!(cursor(&k, &id), before);
    assert_eq!(received(&k), 0);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_owner_of_this_workspace_can_refresh_a_direct_gmail_account() {
    use chausar_kernel::{Actor, Autonomy, Reach, Role};
    let (k, g, id) = mailbox().await;
    let c = testkit::owner(&k);
    let input = json!({"id":id});
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let actor = Actor::Workflow {
            workflow_id: "w".into(),
            run_id: "r".into(),
            step: None,
            reach: Some(Reach { autonomy: level, agents: vec!["reader".into()], tools: None, author: None }),
        };
        assert!(k.ctx(actor, c.workspace().ok()).call(CHECK, input.clone()).await.is_err());
    }
    for role in [Role::Member, Role::Viewer] {
        assert!(
            k.ctx(Actor::Person { device_id: "guest".into(), role }, c.workspace().ok())
                .call(CHECK, input.clone())
                .await
                .is_err()
        );
    }
    assert!(testkit::agent(&k, "reader").call(CHECK, input.clone()).await.is_err());
    assert!(k.ctx(Actor::Owner, Some("other")).call(CHECK, input).await.is_err());
    let other =
        c.call("connections.start", json!({"connector":"gcal"})).await.unwrap()["connection_id"].clone();
    assert!(c.call(CHECK, json!({"id":other})).await.is_err());
    k.db()
        .write(|tx| {
            tx.execute("UPDATE connections SET orphaned=1 WHERE id=?", [&id])?;
            Ok(())
        })
        .unwrap();
    assert!(c.call(CHECK, json!({"id":id})).await.is_err());
    assert!(g.starts.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn label_names_are_for_display_and_the_event_uses_provider_ids() {
    let (k, g, id) = mailbox().await;
    let c = testkit::owner(&k);
    assert!(c.call("gmail.labels", json!({"connection_id":id,"account_id":"different"})).await.is_err());
    let choices = c
        .call("tools.call", json!({"name":"gmail.labels","input":{"connection_id":id,"account_id":"g-1"}}))
        .await
        .unwrap();
    assert_eq!(choices["account_id"], "g-1");
    assert_eq!(choices["labels"][0], json!({"id":"Label_7","name":"Quotes","type":"user"}));
    *g.history.lock().unwrap() = vec!["labeled".into()];
    c.call(CHECK, json!({"id":id})).await.unwrap();
    let event = c
        .read(|db| {
            Ok(db.query_row("SELECT data FROM events WHERE topic='inbox' AND kind='received'", [], |r| {
                r.get::<_, String>(0)
            })?)
        })
        .unwrap();
    let event: Value = serde_json::from_str(&event).unwrap();
    assert_eq!(event["folder_ids"], json!(["INBOX", "Label_7"]));
    assert_eq!(event["automatic"], true);
    let identity = c
        .read(|db| {
            Ok(db.query_row(
                "SELECT identity_id FROM inbox_messages WHERE id = ?",
                [event["message_id"].as_str().unwrap()],
                |row| row.get::<_, String>(0),
            )?)
        })
        .unwrap();
    assert_eq!(event["identity_id"], identity);
    k.shutdown().await;
}
