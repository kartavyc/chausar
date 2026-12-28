//! Delegated operations can pause after admission. Exercise both sides of dispatch
//! with a local callback in place of a connector.

use chausar_kernel::external::{self, Dispatch, ReceiptState};
use chausar_kernel::{Code, Ctx, Error, testkit};
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use tokio::sync::oneshot;

fn guarded(c: Ctx, allowed: &Arc<AtomicBool>) -> Ctx {
    let allowed = allowed.clone();
    c.with_write_check(move |_| {
        if allowed.load(SeqCst) { Ok(()) } else { Err(Error::new(Code::Denied, "Permission withdrawn.")) }
    })
}

#[tokio::test]
async fn admission_and_an_earlier_action_do_not_authorize_the_next_one() {
    let k = testkit::kernel(vec![]).await;
    let allowed = Arc::new(AtomicBool::new(true));
    let c = guarded(testkit::agent(&k, "worker"), &allowed);
    let (entered, holding) = oneshot::channel();
    let (resume, wait) = oneshot::channel();
    let work = async {
        c.write(|_| Ok(())).unwrap();
        c.before_acting().unwrap();
        entered.send(()).unwrap();
        wait.await.unwrap();
        assert_eq!(c.before_acting().unwrap_err().code, Code::Denied);
        let error = c
            .external("demo.send", "held", "Held sample", json!({}), || async {
                panic!("Revoked operation reached dispatch")
            })
            .await
            .unwrap_err();
        assert_eq!(error.code, Code::Denied);
    };
    tokio::join!(work, async {
        holding.await.unwrap();
        allowed.store(false, SeqCst);
        resume.send(()).unwrap();
    });
    let ws = testkit::first_workspace(&k);
    assert!(c.read(|db| external::list(db, &ws, None, 10)).unwrap().is_empty());
}

#[tokio::test]
async fn permission_lost_while_preparing_an_intent_records_failure_without_dispatch() {
    let k = testkit::kernel(vec![]).await;
    let checks = Arc::new(AtomicUsize::new(0));
    let c = testkit::agent(&k, "worker").with_write_check(move |_| {
        if checks.fetch_add(1, SeqCst) == 0 { Ok(()) } else { Err(Error::new(Code::Denied, "Removed.")) }
    });
    let error = c
        .external("demo.send", "delayed", "Delayed sample", json!({}), || async {
            panic!("The permission changed during preparation")
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, Code::Denied);
    let ws = testkit::first_workspace(&k);
    let receipts = c.read(|db| external::list(db, &ws, None, 10)).unwrap();
    assert_eq!(receipts.len(), 1);
    assert_eq!(receipts[0].state, ReceiptState::Failed);
    assert_eq!(receipts[0].attempts, 1);
}

#[tokio::test]
async fn withdrawing_a_grant_during_dispatch_preserves_the_outcome_without_replaying_it() {
    let k = testkit::kernel(vec![]).await;
    let allowed = Arc::new(AtomicBool::new(true));
    let c = guarded(testkit::agent(&k, "worker"), &allowed);
    let receipt = c
        .external("demo.send", "sent", "Sent sample", json!({}), || async {
            allowed.store(false, SeqCst);
            Dispatch::Confirmed(json!({"reference":"confirmed"}))
        })
        .await
        .unwrap();
    assert_eq!(receipt.state, ReceiptState::Confirmed);
    let retry = || {
        c.external("demo.send", "sent", "Sent sample", json!({}), || async {
            panic!("An already sent action was repeated")
        })
    };
    assert_eq!(retry().await.unwrap_err().code, Code::Denied);
    allowed.store(true, SeqCst);
    let saved = retry().await.unwrap();
    assert_eq!(saved.id, receipt.id);
    assert_eq!(saved.state, ReceiptState::Confirmed);
    assert_eq!(saved.attempts, 1);
}
