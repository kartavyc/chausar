//! Reply review and recovery through the real operation, kernel receipt and loopback bot API.
use super::*;
use chausar_kernel::{MINUTE, external::ReceiptState};
use std::time::Duration;

async fn live() -> (Kernel, Ctx, Script, Value) {
    let (k, c, s, meeting) = setup().await;
    let visit = c.call("meetings.join", approved(&c, &meeting).await).await.unwrap();
    s.state("in_call_recording", json!([]));
    s.answer(StatusCode::OK, json!({}));
    (k, c, s, json!({"id":visit["id"]}))
}

async fn draft(c: &Ctx, id: &Value, message: &str) -> Value {
    let status = c.call("meetings.status", id.clone()).await.unwrap();
    json!({"id":id["id"],"participant":status["reply_review"],"message":message})
}

async fn reviewed(c: &Ctx, draft: &Value) -> Value {
    let review = c.call("meetings.review_reply", draft.clone()).await.unwrap();
    json!({"id":draft["id"],"review":review,"message":draft["message"],"confirm_everyone":true})
}

async fn started(pause: &PendingRead) {
    tokio::time::timeout(Duration::from_secs(10), pause.started.notified()).await.unwrap();
}

#[tokio::test]
async fn a_pending_send_expires_during_a_real_status_read() {
    let (k, c, s, id) = live().await;
    let draft = draft(&c, &id, REPLY).await;
    let send = reviewed(&c, &draft).await;
    let pause = Arc::new(PendingRead::default());
    *s.pause.lock().unwrap() = Some(pause.clone());
    let expire = async {
        started(&pause).await;
        k.clock().advance(5 * MINUTE);
        pause.resume.notify_one();
    };
    let (result, _) = tokio::join!(c.call("meetings.reply", send.clone()), expire);
    assert_eq!(result.unwrap_err().code, Code::Conflict);
    let reads = s.reads();
    assert_eq!(c.call("meetings.reply", send).await.unwrap_err().code, Code::Conflict);
    assert_eq!(s.reads(), reads);
    assert_eq!(s.count(), 1);
    let fresh = reviewed(&c, &draft).await;
    assert_eq!(c.call("meetings.reply", fresh).await.unwrap()["submitted"], true);
    assert_eq!(s.count(), 2);
    k.shutdown().await;
}

#[tokio::test]
async fn a_leave_attempt_invalidates_an_in_flight_review_even_if_later_settled_not_done() {
    let (k, c, s, id) = live().await;
    let draft = draft(&c, &id, REPLY).await;
    let send = reviewed(&c, &draft).await;
    let pause = Arc::new(PendingRead::default());
    *s.pause.lock().unwrap() = Some(pause.clone());
    let leave = async {
        started(&pause).await;
        s.answer(StatusCode::BAD_GATEWAY, json!({}));
        let err = c.call("meetings.leave", id.clone()).await.unwrap_err();
        assert_eq!(err.code, Code::Uncertain);
        c.call("receipts.settle", json!({"id":err.data.unwrap()["receipt_id"],"happened":false}))
            .await
            .unwrap();
        pause.resume.notify_one();
    };
    let (result, _) = tokio::join!(c.call("meetings.reply", send.clone()), leave);
    assert_eq!(result.unwrap_err().code, Code::Conflict);
    assert_eq!(c.call("meetings.reply", send).await.unwrap_err().code, Code::Conflict);
    assert_eq!(s.count(), 2);
    assert_eq!(s.post(1).0, format!("/api/v1/bot/{BOT}/leave_call/"));
    k.shutdown().await;
}

#[tokio::test]
async fn a_cancelled_post_blocks_rewording_and_requires_a_fresh_review_after_settlement() {
    let (k, c, s, id) = live().await;
    let draft = draft(&c, &id, REPLY).await;
    let send = reviewed(&c, &draft).await;
    let mut reworded = draft.clone();
    reworded["message"] = json!("The paper planets arrive next Tuesday.");
    let second = reviewed(&c, &reworded).await;
    let sending = testkit::owner(&k);
    let pause = Arc::new(PendingRead::default());
    *s.pause_post.lock().unwrap() = Some(pause.clone());
    let stop = async {
        started(&pause).await;
        sending.cancel.cancel();
    };
    let (result, _) = tokio::join!(sending.call("meetings.reply", send.clone()), stop);
    assert_eq!(result.unwrap_err().code, Code::Cancelled);
    pause.resume.notify_one();
    assert_eq!(s.count(), 2);
    assert_eq!(
        s.post(1),
        (format!("/api/v1/bot/{BOT}/send_chat_message/"), json!({"to":"everyone","message":REPLY}))
    );
    let first = c.call("meetings.reply", send.clone()).await.unwrap_err();
    assert_eq!(first.code, Code::Uncertain);
    let receipt = first.data.unwrap()["receipt_id"].clone();
    for (op, request) in [("meetings.reply", second.clone()), ("meetings.review_reply", reworded)] {
        let err = c.call(op, request).await.unwrap_err();
        assert_eq!(err.code, Code::Uncertain);
        assert_eq!(err.data.unwrap()["receipt_id"], receipt);
    }
    let saved = c.read(|db| chausar_kernel::external::get(db, receipt.as_str().unwrap())).unwrap();
    assert_eq!(saved.state, ReceiptState::Uncertain);
    assert!(!in_db(&k, REPLY));
    c.call("receipts.settle", json!({"id":receipt,"happened":false,"attempt":saved.attempts})).await.unwrap();
    for stale in [send, second] {
        assert_eq!(c.call("meetings.reply", stale).await.unwrap_err().code, Code::Conflict);
    }
    assert_eq!(s.count(), 2);
    let fresh = reviewed(&c, &draft).await;
    assert_eq!(c.call("meetings.reply", fresh.clone()).await.unwrap()["submitted"], true);
    assert_eq!(c.call("meetings.reply", fresh).await.unwrap()["submitted"], false);
    assert_eq!(s.count(), 3);
    k.shutdown().await;
}

#[tokio::test]
async fn the_same_room_and_words_need_a_new_review_on_reconnect() {
    let (k, c, s, meeting) = setup().await;
    let visit = c.call("meetings.join", approved(&c, &meeting).await).await.unwrap();
    s.state("in_call_recording", json!([]));
    let first_id = json!({"id":visit["id"]});
    let first_draft = draft(&c, &first_id, REPLY).await;
    let old = reviewed(&c, &first_draft).await;
    s.state("call_ended", json!([]));
    assert_eq!(c.call("meetings.status", first_id).await.unwrap()["phase"], "left");
    s.answer(StatusCode::CREATED, json!({"id":NEXT}));
    let next = c.call("meetings.join", approved(&c, &meeting).await).await.unwrap();
    let next_id = json!({"id":next["id"]});
    s.state("in_call_recording", json!([]));
    s.status.lock().unwrap()["id"] = json!(NEXT);
    let mut transplanted = old.clone();
    transplanted["id"] = next["id"].clone();
    for send in [old, transplanted] {
        assert_eq!(c.call("meetings.reply", send).await.unwrap_err().code, Code::Conflict);
    }
    assert_eq!(s.count(), 2);
    let fresh = reviewed(&c, &draft(&c, &next_id, REPLY).await).await;
    s.answer(StatusCode::OK, json!({}));
    assert_eq!(c.call("meetings.reply", fresh).await.unwrap()["submitted"], true);
    assert_eq!(s.post(2).0, format!("/api/v1/bot/{NEXT}/send_chat_message/"));
    k.shutdown().await;
}

#[tokio::test]
async fn restoring_the_workspace_does_not_restore_a_reply_approval() {
    let (k, c, s, id) = live().await;
    let draft = draft(&c, &id, REPLY).await;
    let send = reviewed(&c, &draft).await;
    let ws = c.workspace().unwrap();
    c.call("workspaces.archive", json!({"id":ws})).await.unwrap();
    c.call("workspaces.restore", json!({"id":ws})).await.unwrap();
    assert_eq!(c.call("meetings.reply", send.clone()).await.unwrap_err().code, Code::Conflict);
    assert_eq!(c.call("meetings.reply", send).await.unwrap_err().code, Code::Conflict);
    assert_eq!(s.count(), 1);
    let fresh = reviewed(&c, &draft).await;
    assert_eq!(c.call("meetings.reply", fresh.clone()).await.unwrap()["submitted"], true);
    assert_eq!(c.call("meetings.reply", fresh).await.unwrap()["submitted"], false);
    assert_eq!(s.count(), 2);
    k.shutdown().await;
}
