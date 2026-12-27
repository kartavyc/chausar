use super::*;
use chausar_kernel::{MINUTE, Ms, rusqlite::params};
use std::time::Duration;

fn edited(message: &Value, at: Ms, text: &str) -> Value {
    let at = chrono::DateTime::from_timestamp_millis(at).unwrap().to_rfc3339();
    let mut edit = message.clone();
    edit["lastModifiedDateTime"] = json!(at);
    edit["lastEditedDateTime"] = json!(at);
    edit["body"]["content"] = json!(text);
    edit
}

async fn poll_through(k: &Kernel, c: &Ctx, connection_id: &str, at: Ms) {
    common::advance_until(k, "Teams to commit the poll checkpoint", || {
        c.read(|db| {
            let checked: Option<Ms> = db.query_row(
                "SELECT json_extract(cursor,'$.checked_at') FROM connections WHERE id=?",
                [connection_id],
                |r| r.get(0),
            )?;
            Ok(checked.is_some_and(|checked| checked >= at))
        })
        .unwrap()
    })
    .await;
}

fn review_input(thread: &Value, text: &str) -> Value {
    json!({
        "thread_id":thread["thread"]["id"], "reply_revision":thread["reply_revision"], "text":text,
    })
}

#[tokio::test]
async fn a_same_id_edit_outside_the_creation_window_requires_review_of_the_current_message() {
    let (k, c, g, _) = fixture().await;
    let (id, step) = start(&c).await;
    callback(step).await;
    let historical = incoming("history", PEER, k.now() - SECOND, "Before enrollment");
    sync(&c, &id, true).await;
    let created_at = k.now() + SECOND;
    let original = incoming("new", PEER, created_at, "Please confirm Tuesday.");
    *g.messages.lock().unwrap() = vec![original.clone()];
    receive(&k, &c).await;
    poll_through(&k, &c, &id, created_at + 6 * MINUTE).await;
    let before = view(&c).await;
    let stale_request = review_input(&before, "Tuesday works.");
    let stale_proof = c.call(REVIEW, stale_request.clone()).await.unwrap();
    let at = k.now() + SECOND;
    let update = edited(&original, at, "Please confirm Friday.");
    *g.messages.lock().unwrap() = vec![
        update.clone(),
        update.clone(),
        edited(&historical, at, "An edit to a chat sent before enrollment"),
    ];
    poll_through(&k, &c, &id, at).await;

    let after = view(&c).await;
    assert_eq!(inbound_count(&c), 1);
    assert_eq!(after["messages"][0]["id"], before["messages"][0]["id"]);
    assert_eq!(after["messages"][0]["text"], "Please confirm Friday.");
    assert_eq!(after["thread"]["unread"], before["thread"]["unread"]);
    assert_ne!(after["reply_revision"], before["reply_revision"]);
    assert_eq!(c.call(REVIEW, stale_request).await.unwrap_err().code, Code::Conflict);
    assert_eq!(c.call(REPLY, stale_proof).await.unwrap_err().code, Code::Conflict);
    assert!(g.sends.lock().unwrap().is_empty());

    // A later poll sees the same edit in the overlap, with no new message or revision.
    poll_through(&k, &c, &id, k.now() + SECOND).await;
    assert_eq!(view(&c).await["reply_revision"], after["reply_revision"]);
    assert_eq!(inbound_count(&c), 1);
    *g.messages.lock().unwrap() = vec![update];
    let fresh = c.call(REVIEW, review_input(&after, "Friday works.")).await.unwrap();
    assert_eq!(c.call(REPLY, fresh).await.unwrap()["delivery"], "sent");
    assert_eq!(
        *g.sends.lock().unwrap(),
        vec![json!({"body":{"contentType":"text","content":"Friday works."}})]
    );
    k.shutdown().await;
}

#[tokio::test]
async fn a_stop_edit_updates_consent_once_and_a_later_edit_preserves_the_opt_out() {
    let outreach = common::Outreach::default();
    let (k, c, g, _) = fixture_with(outreach.clone()).await;
    let (id, step) = start(&c).await;
    callback(step).await;
    sync(&c, &id, true).await;
    let original = incoming("new", PEER, k.now() + SECOND, "Can you help?");
    *g.messages.lock().unwrap() = vec![original.clone()];
    receive(&k, &c).await;
    let checked = review(&c).await;
    let at = k.now() + SECOND;
    let stop = edited(&original, at, "STOP");
    *g.messages.lock().unwrap() = vec![stop.clone(), stop];
    poll_through(&k, &c, &id, at).await;

    let stopped = view(&c).await;
    assert_eq!(stopped["messages"][0]["text"], "STOP");
    assert_eq!(stopped["draft_block"], "no_contact");
    assert!(stopped["person"]["opted_out_at"].is_number());
    assert!(c.call(REPLY, checked).await.is_err());
    assert!(review_blocked(&c).await);
    let at = k.now() + SECOND;
    *g.messages.lock().unwrap() = vec![edited(&original, at, "A different message")];
    poll_through(&k, &c, &id, at).await;
    let current = view(&c).await;
    assert_eq!(current["messages"][0]["text"], "A different message");
    assert_eq!(current["person"]["opted_out_at"], stopped["person"]["opted_out_at"]);
    assert_eq!(current["draft_block"], "no_contact");
    assert_eq!(inbound_count(&c), 1);
    common::advance_until(&k, "Teams opt-out to reach outreach", || {
        !outreach.named("suppression.add").is_empty()
    })
    .await;
    let consent = outreach.named("consent.record");
    assert_eq!(consent.len(), 1);
    assert_eq!(consent[0]["granted"], false);
    assert_eq!(consent[0]["address"], PEER);
    assert_eq!(consent[0]["evidence"]["text"], "STOP");
    assert_eq!(outreach.named("suppression.add").len(), 1);
    assert!(g.sends.lock().unwrap().is_empty());
    k.shutdown().await;
}

fn paired_owner(c: &Ctx, id: &str) -> Ctx {
    c.write(|tx| {
        tx.execute(
            "INSERT INTO devices(id,name,role,token_hash,created_at) VALUES(?,?,'owner',?,?)",
            params![id, id, format!("fixture-{id}"), tx.now],
        )?;
        Ok(())
    })
    .unwrap();
    c.clone().with_device(Some(id), true)
}

#[tokio::test]
async fn a_paired_owner_review_is_bound_to_the_grant_and_a_revocation_wins_during_graph_checks() {
    let (k, c, g, _) = fixture().await;
    let (id, step) = start(&c).await;
    callback(step).await;
    sync(&c, &id, true).await;
    *g.messages.lock().unwrap() = vec![incoming("new", PEER, k.now() + SECOND, "Can you help?")];
    receive(&k, &c).await;
    let paired = paired_owner(&c, "fixture_owner");
    let other = paired_owner(&c, "other_owner");
    let input = review_input(&view(&c).await, "Thanks for the note.");
    let checked = paired.call(REVIEW, input.clone()).await.unwrap();
    assert_eq!(c.call(REPLY, checked.clone()).await.unwrap_err().code, Code::Conflict);
    assert_eq!(other.call(REPLY, checked.clone()).await.unwrap_err().code, Code::Conflict);

    c.call(
        "devices.set_role",
        json!({"id":"fixture_owner","role":"member","workspaces":[c.workspace().unwrap()]}),
    )
    .await
    .unwrap();
    c.call("devices.set_role", json!({"id":"fixture_owner","role":"owner"})).await.unwrap();
    assert_eq!(paired.call(REPLY, checked).await.unwrap_err().code, Code::Conflict);
    let checked = paired.call(REVIEW, input.clone()).await.unwrap();
    g.pause_chat.store(true, Ordering::SeqCst);
    let revoke = async {
        tokio::time::timeout(Duration::from_secs(5), g.entered.notified()).await.unwrap();
        c.call("devices.revoke", json!({"id":"fixture_owner"})).await.unwrap();
        g.release.notify_one();
    };
    let (sent, ()) = tokio::join!(paired.call(REPLY, checked), revoke);
    assert_eq!(sent.unwrap_err().code, Code::Denied);
    assert_eq!(paired.call(REVIEW, input.clone()).await.unwrap_err().code, Code::Denied);
    assert!(g.sends.lock().unwrap().is_empty());

    // Re-enabling an already enrolled account holds the same lock that a
    // reviewed send takes after claiming its receipt, without changing the route.
    let checked = other.call(REVIEW, input).await.unwrap();
    g.pause_account.store(true, Ordering::SeqCst);
    let enrollment = {
        let c = c.clone();
        tokio::spawn(async move { sync(&c, &id, true).await })
    };
    tokio::time::timeout(Duration::from_secs(5), g.account_entered.notified()).await.unwrap();
    let revoke = async {
        testkit::eventually("Teams receipt waiting for the connection lock", || {
            c.read(|db| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM receipts WHERE tool=? AND state='sending')",
                    [REPLY],
                    |r| r.get(0),
                )?)
            })
            .unwrap()
        })
        .await;
        c.call("devices.revoke", json!({"id":"other_owner"})).await.unwrap();
        g.release_account.notify_one();
    };
    let (sent, ()) = tokio::join!(other.call(REPLY, checked), revoke);
    assert_eq!(sent.unwrap_err().code, Code::Denied);
    assert_eq!(enrollment.await.unwrap()["enabled"], true);
    assert!(g.sends.lock().unwrap().is_empty());
    k.shutdown().await;
}
