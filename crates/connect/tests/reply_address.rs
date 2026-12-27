//! Gmail's thread identifier is not an email address. A contact may have several
//! addresses but a reply and its scheduled follow-up were reviewed for one only.
mod common;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chausar_connect::{connection, connector::Inbound, inbox};
use chausar_kernel::{Code, Ctx, Kernel, testkit};
use common::{Outreach, eventually, gmail, kernel};
use serde_json::{Value, json};
use std::sync::Arc;

const OLDER: &str = "personal@example.test";
const ORIGINAL: &str = "work@example.test";

async fn setup() -> (Kernel, Arc<gmail::G>, String) {
    let (g, url) = gmail::fixture().await;
    let k = kernel(Some(Outreach::default())).await;
    let id = gmail::sign_in(&k, "gmail", &url).await;
    // These tests file messages through ingest directly. The fixture only
    // models one history poll and we jump many hours on the test clock.
    k.db().write(|tx| Ok(tx.execute("DELETE FROM jobs WHERE kind='connect.poll'", [])?)).unwrap();
    (k, g, id)
}

async fn thread(c: &Ctx, id: &Value) -> Value {
    c.call("inbox.thread", json!({"id":id})).await.unwrap()
}

async fn received(k: &Kernel, conn: &str, from: &str, external: &str) -> Value {
    let ws = testkit::first_workspace(k);
    let id = k
        .db()
        .write(|tx| {
            let account = connection::get(tx, &ws, conn)?;
            let mail = Inbound {
                external_id: format!("m-{external}"),
                thread: external.into(),
                from: from.into(),
                text: "Could you send the quote?".into(),
                subject: Some("Quote".into()),
                sent_at: tx.now,
                ..Default::default()
            };
            let filed = inbox::ingest::file(tx, &account, &[mail])?;
            Ok(inbox::message(tx, &ws, &filed.new_messages[0])?.thread_id)
        })
        .unwrap();
    // The timer must not mistake this initial message for a subsequent reply.
    k.clock().advance(1000);
    let view = thread(&testkit::owner(k), &json!(id)).await;
    assert_eq!(view["reply_to"], from);
    assert!(view["route"].is_string());
    view
}

async fn schedule(c: &Ctx, view: &Value) -> Value {
    let follow = c
        .call(
            "inbox.follow_up",
            json!({
                "thread_id":view["thread"]["id"],"text":"Any more questions?",
                "after_hours":1,"route":view["route"]
            }),
        )
        .await
        .unwrap();
    assert_eq!(follow["state"], "waiting");
    follow
}

async fn stopped(k: &Kernel, follow: &Value, g: &gmail::G) {
    let c = testkit::owner(k);
    let row = || {
        let view = futures::executor::block_on(thread(&c, &follow["thread_id"]));
        view["follow_ups"].as_array().unwrap().iter().find(|f| f["id"] == follow["id"]).unwrap().clone()
    };
    k.clock().advance(3_601_000);
    eventually("the scheduled reply to stop", || row()["state"] != "waiting").await;
    let final_row = row();
    assert_eq!(final_row["state"], "stopped", "{final_row}");
    assert_ne!(final_row["note"], "They replied.");
    assert!(g.sent.lock().unwrap().is_empty());
}

async fn reject_old_review(c: &Ctx, old: &Value) {
    let id = &old["thread"]["id"];
    let route = &old["route"];
    for op in ["inbox.send", "inbox.draft", "inbox.follow_up"] {
        let mut input = json!({"thread_id":id,"text":"Only for this address","route":route});
        if op == "inbox.follow_up" {
            input["after_hours"] = json!(1);
        } else {
            input["key"] = json!(format!("stale-{op}"));
        }
        let error = c.call(op, input).await.unwrap_err();
        assert_eq!(error.code, Code::NotAllowedNow, "{op} {error:?}");
    }
}

fn only_original(g: &gmail::G) {
    let sent = g.sent.lock().unwrap();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["threadId"], "t-1");
    let mail = String::from_utf8(URL_SAFE_NO_PAD.decode(sent[0]["raw"].as_str().unwrap()).unwrap()).unwrap();
    let to = mail.lines().find(|line| line.starts_with("To:")).unwrap();
    assert_eq!(to, format!("To: <{ORIGINAL}>"));
    assert!(!mail.contains(OLDER), "{mail}");
}

#[tokio::test(flavor = "multi_thread")]
async fn merging_into_an_older_contact_keeps_each_gmail_recipient_and_requires_a_new_review() {
    let (k, g, conn) = setup().await;
    let c = testkit::owner(&k);
    let older = received(&k, &conn, OLDER, "older-thread").await;
    let work = received(&k, &conn, ORIGINAL, "t-1").await;
    let id = &work["thread"]["id"];
    let follow = schedule(&c, &work).await;
    let saved = c
        .call(
            "inbox.draft",
            json!({
                "thread_id":id,"text":"Old draft","route":work["route"],"key":"before"
            }),
        )
        .await
        .unwrap();
    c.call("inbox.merge", json!({"person_id":work["person"]["id"],"into":older["person"]["id"]}))
        .await
        .unwrap();

    let fresh = thread(&c, id).await;
    assert_eq!(fresh["person"]["id"], older["person"]["id"]);
    assert_eq!(thread(&c, &older["thread"]["id"]).await["reply_to"], OLDER);
    assert_eq!(fresh["reply_to"], ORIGINAL);
    assert!(fresh["route"].is_string());
    assert_ne!(fresh["route"], work["route"]);
    reject_old_review(&c, &work).await;
    // Re-opening an old draft cannot bless its old destination silently.
    assert!(c.call("inbox.send", json!({"draft_id":saved["id"],"key":"before"})).await.is_err());
    stopped(&k, &follow, &g).await;

    let input = json!({"thread_id":id,"text":"Here is the quote.","route":fresh["route"],"key":"reviewed"});
    let (_, facts) = testkit::agent(&k, "sales").facts("inbox.send", &input).await.unwrap();
    assert_eq!(facts.recipient.as_deref(), Some(ORIGINAL));
    let result = c.call("inbox.send", input).await.unwrap();
    assert_eq!(result["state"], "sent");
    only_original(&g);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn reconnecting_the_same_row_to_a_different_gmail_account_invalidates_pending_replies() {
    let (k, g, conn) = setup().await;
    let c = testkit::owner(&k);
    let work = received(&k, &conn, ORIGINAL, "t-1").await;
    let follow = schedule(&c, &work).await;
    // A reconnect can preserve the local connection id while changing its owner.
    k.db()
        .write(|tx| {
            let edited = tx.execute(
                "UPDATE connections SET account=json_set(account,
            '$.id','new-id','$.email','other@example.test') WHERE id=?",
                [&conn],
            )?;
            assert_eq!(edited, 1);
            Ok(())
        })
        .unwrap();
    let fresh = thread(&c, &work["thread"]["id"]).await;
    assert_eq!(fresh["reply_to"], ORIGINAL);
    assert!(fresh["route"].is_string());
    assert_ne!(fresh["route"], work["route"]);
    reject_old_review(&c, &work).await;
    stopped(&k, &follow, &g).await;
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn changing_only_the_senders_display_name_still_delivers_the_scheduled_reply() {
    let (k, g, conn) = setup().await;
    let c = testkit::owner(&k);
    let work = received(&k, &conn, ORIGINAL, "t-1").await;
    schedule(&c, &work).await;
    k.db()
        .write(|tx| {
            Ok(tx.execute(
                "UPDATE connections SET account=json_set(account,'$.name','New display name') WHERE id=?",
                [&conn],
            )?)
        })
        .unwrap();
    let id = &work["thread"]["id"];
    assert_eq!(thread(&c, id).await["route"], work["route"]);
    k.clock().advance(3_601_000);
    eventually("the scheduled reply to go", || {
        futures::executor::block_on(thread(&c, id))["follow_ups"][0]["state"] != "waiting"
    })
    .await;
    assert_eq!(thread(&c, id).await["follow_ups"][0]["state"], "sent");
    only_original(&g);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_follow_up_from_before_routes_were_recorded_needs_a_fresh_review() {
    let (k, g, conn) = setup().await;
    let c = testkit::owner(&k);
    let work = received(&k, &conn, ORIGINAL, "t-1").await;
    let follow = schedule(&c, &work).await;
    // Old rows get NULL on migration. Today's recipient is no evidence of
    // which account or address the owner had approved at the time.
    k.db()
        .write(|tx| {
            let edited = tx.execute(
                "UPDATE inbox_followups SET route=NULL WHERE id=?",
                [follow["id"].as_str().unwrap()],
            )?;
            assert_eq!(edited, 1);
            Ok(())
        })
        .unwrap();
    stopped(&k, &follow, &g).await;
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn mail_held_for_quiet_hours_with_a_missing_or_changed_route_stops_visibly() {
    for reason in ["legacy", "merge"] {
        let (k, g, conn) = setup().await;
        let c = testkit::owner(&k);
        let older = received(&k, &conn, OLDER, "older-thread").await;
        let work = received(&k, &conn, ORIGINAL, "t-1").await;
        let thread_id = &work["thread"]["id"];
        c.call("inbox.settings_save", json!({"quiet_from":0,"quiet_to":23,"active_minutes":1}))
            .await
            .unwrap();
        k.clock().advance(120_000);
        let queued = c
            .call(
                "inbox.send",
                json!({
                    "thread_id":thread_id,"text":"Quote for tomorrow","route":work["route"],"key":"quiet"
                }),
            )
            .await
            .unwrap();
        assert_eq!(queued["state"], "queued");
        let id = queued["message"]["id"].as_str().unwrap();
        if reason == "legacy" {
            k.db()
                .write(|tx| {
                    let edited = tx.execute(
                        "UPDATE inbox_messages SET meta=json_remove(meta,'$.reply_route') WHERE id=?",
                        [id],
                    )?;
                    assert_eq!(edited, 1);
                    Ok(())
                })
                .unwrap();
        } else {
            c.call("inbox.merge", json!({"person_id":work["person"]["id"],"into":older["person"]["id"]}))
                .await
                .unwrap();
        }
        let due = queued["scheduled_for"].as_i64().unwrap();
        k.clock().advance(due - k.now() + 1);
        eventually("the quiet-hours dispatcher to finish", || {
            k.db()
                .read(|db| {
                    Ok(db.query_row(
                        "SELECT EXISTS(SELECT 1 FROM jobs WHERE kind='inbox.dispatch'
                  AND json_extract(payload,'$.message_id')=? AND state='done')",
                        [id],
                        |row| row.get(0),
                    )?)
                })
                .unwrap()
        })
        .await;
        let after = thread(&c, thread_id).await;
        let msg = after["messages"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap();
        assert_eq!(msg["delivery"], "discarded", "{reason}: {msg}");
        assert!(msg["scheduled_for"].is_null(), "{reason}: {msg}");
        assert!(msg["error"].as_str().is_some_and(|reason| !reason.is_empty()));
        assert!(g.sent.lock().unwrap().is_empty());
        k.shutdown().await;
    }
}
