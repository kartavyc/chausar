//! Telegram against a local fixture of the Bot API, through the whole inbox: sign-in, long polling
//! with a repeated update, reply with a stable key, outreach preflight, rate limit, timeout after
//! send, STOP handling and follow-ups.

mod common;
#[path = "telegram_inbox/restart.rs"]
mod restart;

use axum::extract::{Path, State};
use axum::routing::post;
use chausar_kernel::{Code, testkit};
use common::*;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Bot {
    updates: Mutex<Vec<Value>>,
    sent: Mutex<Vec<Value>>,
}

const TOKEN: &str = "123456:test-token";

async fn method(
    State(b): State<Arc<Bot>>,
    Path((bot, m)): Path<(String, String)>,
    body: axum::Json<Value>,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    if bot != format!("bot{TOKEN}") {
        return (
            axum::http::StatusCode::UNAUTHORIZED,
            axum::Json(json!({"ok": false, "error_code": 401, "description": "Unauthorized"})),
        )
            .into_response();
    }
    let ok = |v: Value| axum::Json(json!({ "ok": true, "result": v })).into_response();
    match m.as_str() {
        "getMe" => ok(json!({ "id": 42, "is_bot": true, "first_name": "Shop bot", "username": "shop_bot" })),
        "getUpdates" => {
            let offset = body["offset"].as_i64().unwrap_or(0);
            let all = b.updates.lock().unwrap().clone();
            ok(Value::Array(all.into_iter().filter(|u| u["update_id"].as_i64().unwrap() >= offset).collect()))
        }
        "sendMessage" => {
            let text = body["text"].as_str().unwrap_or_default();
            if text.contains("slow down") {
                return (axum::http::StatusCode::TOO_MANY_REQUESTS, axum::Json(json!({"ok": false, "error_code": 429, "description": "Too Many Requests: retry after 7", "parameters": {"retry_after": 7}}))).into_response();
            }
            b.sent.lock().unwrap().push(body.0.clone());
            if text.contains("hang up") {
                // Accepted, then the connection drops before the answer arrives.
                tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
            }
            let n = b.sent.lock().unwrap().len() as i64;
            ok(
                json!({ "message_id": 1000 + n, "chat": { "id": body["chat_id"].as_str().and_then(|s| s.parse::<i64>().ok()).unwrap_or(0) }, "date": 1 }),
            )
        }
        _ => (
            axum::http::StatusCode::NOT_FOUND,
            axum::Json(json!({"ok": false, "error_code": 404, "description": "Not Found"})),
        )
            .into_response(),
    }
}

fn update(id: i64, chat: i64, text: &str) -> Value {
    json!({ "update_id": id, "message": { "message_id": id * 10, "date": 1_767_587_000, "text": text,
        "chat": { "id": chat, "type": "private" }, "from": { "id": chat, "first_name": "Asha", "last_name": "Rao" } } })
}

async fn setup(outreach: Option<Outreach>) -> (chausar_kernel::Kernel, Arc<Bot>, String) {
    let bot = Arc::new(Bot::default());
    let url = serve(axum::Router::new().route("/{bot}/{method}", post(method)).with_state(bot.clone())).await;
    let k = kernel(outreach).await;
    let ctx = testkit::owner(&k);
    let id = connect(
        &ctx,
        "telegram",
        json!({ "token": TOKEN }),
        json!({ "base_url": url, "long_poll_seconds": 0, "poll_seconds": 5, "timeout_seconds": 2 }),
    )
    .await;
    (k, bot, id)
}

async fn threads(k: &chausar_kernel::Kernel) -> Vec<Value> {
    testkit::owner(k).call("inbox.threads", json!({})).await.unwrap().as_array().cloned().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn messages_arrive_once_and_replies_send_once() {
    let out = Outreach::default();
    let (k, bot, _) = setup(Some(out.clone())).await;
    let ctx = testkit::owner(&k);
    // The same update delivered twice (Telegram resends until the offset moves).
    bot.updates
        .lock()
        .unwrap()
        .extend([update(1, 777, "Do you deliver on Sunday?"), update(1, 777, "Do you deliver on Sunday?")]);
    let mut found = vec![];
    for _ in 0..200 {
        // Each time round: the look before this one may still have been going on.
        k.clock().advance(10_000);
        found = threads(&k).await;
        if !found.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(found.len(), 1, "{found:?}");
    let t = &found[0];
    assert_eq!(t["person_name"], "Asha Rao");
    let thread_id = t["id"].as_str().unwrap().to_string();
    let view = ctx.call("inbox.thread", json!({ "id": thread_id })).await.unwrap();
    assert_eq!(view["messages"].as_array().unwrap().len(), 1, "duplicate delivery filed once");
    assert_eq!(view["untrusted"], true);

    // Reply, then repeat with the same key: one message leaves.
    let input = json!({ "thread_id": thread_id, "text": "Yes, until 2 pm.", "key": "reply-1" });
    let first = ctx.call("inbox.send", input.clone()).await.unwrap();
    assert_eq!(first["state"], "sent", "{first}");
    let again = ctx.call("inbox.send", input).await.unwrap();
    assert_eq!(again["message"]["id"], first["message"]["id"]);
    assert_eq!(bot.sent.lock().unwrap().len(), 1);
    assert_eq!(bot.sent.lock().unwrap()[0]["chat_id"], "777");
    assert_eq!(sent_events(&k), 1, "one sent event for one confirmed message");
    let pre = out.named("outreach.preflight");
    assert_eq!(pre.len(), 1, "checked once at the moment of sending");
    assert_eq!(pre[0]["channel"], "telegram");

    // Outreach refuses: nothing leaves, and the reasons come back.
    let e = ctx
        .call("inbox.send", json!({ "thread_id": thread_id, "text": "this is blocked", "key": "reply-2" }))
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::Denied, "{e:?}");
    assert_eq!(bot.sent.lock().unwrap().len(), 1);

    // Rate limited: a clear error with the wait, nothing recorded as sent.
    let e = ctx
        .call("inbox.send", json!({ "thread_id": thread_id, "text": "please slow down", "key": "reply-3" }))
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::RateLimited, "{e:?}");

    // The machines have no dead ends.
    for m in k.machines() {
        assert!(m.audit().is_empty(), "{}: {:?}", m.name, m.audit());
    }
    k.shutdown().await;
}

/// The checks passed, then they said stop before the request was made.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_after_the_checks_still_holds_the_message() {
    let out = Outreach::default();
    let (k, bot, _) = setup(Some(out.clone())).await;
    let ctx = testkit::owner(&k);
    let e = ctx
        .call("inbox.send", json!({ "to": "666000", "channel": "telegram", "text": "Hello", "key": "late" }))
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::Denied, "{e:?}");
    assert_eq!(out.named("outreach.preflight").len(), 1, "the earlier checks had passed");
    assert!(bot.sent.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn without_outreach_nothing_is_sent() {
    let (k, bot, _) = setup(None).await;
    let ctx = testkit::owner(&k);
    let e = ctx
        .call("inbox.send", json!({ "to": "777", "channel": "telegram", "text": "Hello", "key": "cold-1" }))
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::Missing, "{e:?}");
    assert!(bot.sent.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_opts_out_and_cancels_follow_ups() {
    let out = Outreach::default();
    let (k, bot, _) = setup(Some(out.clone())).await;
    let ctx = testkit::owner(&k);
    bot.updates.lock().unwrap().push(update(1, 555, "Hi, price list please"));
    advance_until(&k, "first message", || {
        k.db()
            .read(|c| Ok(c.query_row("SELECT count(*) FROM inbox_messages", [], |r| r.get::<_, i64>(0))?))
            .unwrap()
            == 1
    })
    .await;
    let t = threads(&k).await[0]["id"].as_str().unwrap().to_string();
    let f = ctx
        .call(
            "inbox.follow_up",
            json!({ "thread_id": t, "text": "Did you get the list?", "after_hours": 48 }),
        )
        .await
        .unwrap();
    assert_eq!(f["state"], "waiting");
    bot.updates.lock().unwrap().push(update(2, 555, "STOP"));
    advance_until(&k, "opt-out", || !out.named("consent.record").is_empty()).await;
    let c = &out.named("consent.record")[0];
    assert_eq!(c["granted"], false);
    assert_eq!(c["address"], "555");
    assert_eq!(c["evidence"]["given_by"], "person", "they wrote it themselves");
    testkit::eventually("suppressed", || !out.named("suppression.add").is_empty()).await;
    assert_eq!(out.named("suppression.add")[0]["channel"], "telegram", "a chat id is not a phone number");
    let view = ctx.call("inbox.thread", json!({ "id": t })).await.unwrap();
    assert_eq!(view["follow_ups"][0]["state"], "stopped", "{view}");
    assert!(view["person"]["opted_out_at"].is_number());
    // Time passes: the follow-up never goes out.
    k.clock().advance(49 * 3_600_000);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(bot.sent.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_send_that_loses_its_answer_is_uncertain_not_repeated() {
    let out = Outreach::default();
    let (k, bot, _) = setup(Some(out)).await;
    let ctx = testkit::owner(&k);
    // Make the client give up quickly.
    let e = tokio::time::timeout(
        std::time::Duration::from_secs(90),
        ctx.call(
            "inbox.send",
            json!({ "to": "999", "channel": "telegram", "text": "please hang up", "key": "u-1" }),
        ),
    )
    .await
    .expect("the HTTP timeout ends the call")
    .unwrap_err();
    assert_eq!(e.code, Code::Uncertain, "{e:?}");
    let again = ctx
        .call(
            "inbox.send",
            json!({ "to": "999", "channel": "telegram", "text": "please hang up", "key": "u-1" }),
        )
        .await
        .unwrap_err();
    assert_eq!(again.code, Code::Uncertain);
    assert_eq!(bot.sent.lock().unwrap().len(), 1, "never sent twice");
    assert_eq!(sent_events(&k), 0, "no sent event while it is unclear");
    k.shutdown().await;
}

fn sent_events(k: &chausar_kernel::Kernel) -> i64 {
    k.db()
        .read(|c| {
            Ok(c.query_row("SELECT count(*) FROM events WHERE topic='inbox' AND kind='sent'", [], |r| {
                r.get(0)
            })?)
        })
        .unwrap()
}

async fn waiting() -> (chausar_kernel::Kernel, Arc<Bot>, Value, Value) {
    let (k, bot, _) = setup(Some(Outreach::default())).await;
    bot.updates.lock().unwrap().push(update(1, 555, "Is Tuesday free?"));
    advance_until(&k, "first message", || {
        k.db()
            .read(|c| Ok(c.query_row("SELECT count(*) FROM inbox_messages", [], |r| r.get::<_, i64>(0))?))
            .unwrap()
            == 1
    })
    .await;
    let t = threads(&k).await[0]["id"].clone();
    let sent = testkit::owner(&k)
        .call("inbox.send", json!({"thread_id":t,"text":"Does ten work?","key":"watch-1"}))
        .await
        .unwrap();
    let message = sent["message"]["id"].clone();
    assert!(message.is_string());
    assert_eq!(threads(&k).await[0]["waiting_on"], message);
    (k, bot, t, message)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shared_reminder_tracks_one_message_without_sending_or_overwriting_another_device() {
    let (k, bot, t, m) = waiting().await;
    let c = testkit::owner(&k);
    let due = k.now() + 3_600_000;
    let set = json!({"thread_id":t,"waiting_on":m,"at":due});
    assert!(c.call("inbox.remind", json!({"thread_id":t,"waiting_on":m,"at":k.now()})).await.is_err());
    c.call("inbox.remind", set.clone()).await.unwrap();
    assert!(c.call("inbox.remind", set.clone()).await.is_err());
    let watched = c.call("inbox.threads", json!({"reminders":true,"search":"Tuesday"})).await.unwrap();
    assert_eq!(watched[0]["remind_at"], due);
    c.call("inbox.remind", json!({"thread_id":t,"waiting_on":m,"previous":due})).await.unwrap();
    assert!(threads(&k).await[0]["remind_at"].is_null());
    c.call("inbox.remind", set.clone()).await.unwrap();
    k.clock().advance(3_600_001);
    assert_eq!(bot.sent.lock().unwrap().len(), 1);
    c.call(
        "inbox.follow_up",
        json!({"thread_id":t,"waiting_on":m,"text":"Still interested?","after_hours":8}),
    )
    .await
    .unwrap();
    c.call("inbox.send", json!({"thread_id":t,"text":"Here is an updated time","key":"watch-2"}))
        .await
        .unwrap();
    assert!(threads(&k).await[0]["remind_at"].is_null());
    assert!(c.call("inbox.remind", json!({"thread_id":t,"waiting_on":m,"at":k.now()+60_000})).await.is_err());
    let view = c.call("inbox.thread", json!({"id":t})).await.unwrap();
    assert_eq!(view["follow_ups"][0]["state"], "stopped");
    c.call(
        "inbox.remind",
        json!({"thread_id":t,"waiting_on":view["thread"]["waiting_on"],"at":k.now()+60_000}),
    )
    .await
    .unwrap();
    c.call("inbox.close", json!({"thread_id":t})).await.unwrap();
    assert!(threads(&k).await[0]["remind_at"].is_null());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reply_during_quiet_hours_cancels_both_the_reminder_and_the_send() {
    let (k, bot, t, m) = waiting().await;
    let c = testkit::owner(&k);
    c.call("inbox.settings_save", json!({"quiet_from":0,"quiet_to":23,"active_minutes":1})).await.unwrap();
    k.clock().advance(3 * 3_600_000);
    let due = k.now() + 60_000;
    c.call("inbox.remind", json!({"thread_id":t,"waiting_on":m,"at":due})).await.unwrap();
    let ask = json!({"thread_id":t,"waiting_on":m,"text":"Still interested?","at":due});
    c.call("inbox.follow_up", ask.clone()).await.unwrap();
    assert!(c.call("inbox.follow_up", ask).await.is_err());
    k.clock().advance(60_001);
    testkit::eventually("follow-up is held", || {
        k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM jobs WHERE kind='inbox.follow_up' AND state='waiting')",
                    [],
                    |r| r.get(0),
                )?)
            })
            .unwrap()
    })
    .await;
    bot.updates.lock().unwrap().push(update(2, 555, "Yes, see you then."));
    advance_until(&k, "reply", || {
        k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM inbox_threads WHERE state='open' AND remind_at IS NULL)",
                    [],
                    |r| r.get(0),
                )?)
            })
            .unwrap()
    })
    .await;
    assert!(
        c.call(
            "inbox.follow_up",
            json!({"thread_id":t,"waiting_on":m,"at":k.now()+60_000,"text":"Outdated"})
        )
        .await
        .is_err()
    );
    k.clock().advance(25 * 3_600_000);
    let view = c.call("inbox.thread", json!({"id":t})).await.unwrap();
    assert_eq!(view["follow_ups"][0]["state"], "stopped");
    assert_eq!(view["messages"].as_array().unwrap().len(), 3);
    assert_eq!(bot.sent.lock().unwrap().len(), 1);
    k.shutdown().await;
}
