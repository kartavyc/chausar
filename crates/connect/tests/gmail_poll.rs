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
