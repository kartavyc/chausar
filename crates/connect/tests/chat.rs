//! Slack and Discord against local stand-ins of their wire formats: sign-in, posting (with a thread
//! and a repeat key), their refusals, and receiving (Slack's Socket Mode, Discord's channel reads).

mod common;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use chausar_kernel::{Code, Kernel, testkit};
use common::*;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Slack {
    posted: Mutex<Vec<Value>>,
    acks: Mutex<Vec<String>>,
    revoked: Mutex<bool>,
    addr: Mutex<String>,
}
type S = State<Arc<Slack>>;

fn bearer(h: &HeaderMap) -> String {
    h.get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .trim_start_matches("Bearer ")
        .into()
}

async fn slack_api(
    State(s): S,
    Path(method): Path<String>,
    h: HeaderMap,
    body: axum::Json<Value>,
) -> axum::Json<Value> {
    let token = bearer(&h);
    let ok_bot = token == "xoxb-test" && !*s.revoked.lock().unwrap();
    axum::Json(match method.as_str() {
        "auth.test" if ok_bot => {
            json!({ "ok": true, "team": "Weavers Guild", "team_id": "T01", "user_id": "U0BOT" })
        }
        "auth.test" if token == "other-team" => {
            json!({"ok":true,"team":"Other studio","team_id":"T02","user_id":"U0BOT"})
        }
        "auth.test" => json!({ "ok": false, "error": "invalid_auth" }),
        "chat.postMessage" if !ok_bot => json!({ "ok": false, "error": "token_revoked" }),
        "chat.postMessage" => match body["channel"].as_str() {
            Some("C0SLOW") => json!({ "ok": false, "error": "ratelimited" }),
            Some("C0GONE") => json!({ "ok": false, "error": "channel_not_found" }),
            Some(ch) => {
                s.posted.lock().unwrap().push(body.0.clone());
                json!({ "ok": true, "channel": ch, "ts": "1767587500.000200",
                    "message": { "text": body["text"], "thread_ts":body["thread_ts"] } })
            }
            None => json!({ "ok": false, "error": "invalid_arguments" }),
        },
        "apps.connections.open" if token == "xapp-test" => {
            json!({ "ok": true, "url": format!("ws://{}/socket", s.addr.lock().unwrap()) })
        }
        _ => json!({ "ok": false, "error": "not_authed" }),
    })
}

async fn socket(State(s): S, ws: WebSocketUpgrade) -> impl IntoResponse {
    ws.on_upgrade(move |mut sock: WebSocket| async move {
        let event = |id: &str, ev: Value| json!({ "type": "events_api", "envelope_id": id, "payload": { "team_id":"T01", "authorizations":[{"team_id":"T01","user_id":"U0BOT","is_bot":true}], "event": ev } });
        let mut foreign = event("e5", json!({"type":"message","channel":"D0ASHA","channel_type":"im","user":"U0ASHA","text":"Another team","ts":"1767587462.000100"}));
        foreign["payload"]["team_id"] = json!("T02");
        let mut other_bot = foreign.clone();
        other_bot["envelope_id"] = json!("e6");
        other_bot["payload"]["team_id"] = json!("T01");
        other_bot["payload"]["authorizations"][0]["user_id"] = json!("OTHER");
        let frames = [
            json!({ "type": "hello" }),
            event("e1", json!({ "type": "message", "channel": "D0ASHA", "channel_type": "im", "user": "U0ASHA", "text": "Do you ship to Pune?", "ts": "1767587450.000100" })),
            // The bot's own post and an edit are not new messages.
            event("e2", json!({ "type": "message", "channel": "D0ASHA", "channel_type": "im", "bot_id": "B01", "text": "Yes", "ts": "1767587451.000100" })),
            event("e3", json!({ "type": "message", "subtype": "message_changed", "channel": "D0ASHA", "channel_type": "im", "ts": "1767587452.000100" })),
            event("e4", json!({ "type": "app_mention", "channel": "C0SHOP", "channel_type": "channel", "user": "U0RAVI", "text": "<@U0BOT> what are the hours?", "ts": "1767587460.000300", "thread_ts": "1767587400.000100" })),
            foreign,
            other_bot,
            event("e7", json!({ "type":"message","channel":"C0SHOP","user":"U0RAVI","text":"<@U0BOT> what are the hours?", "ts":"1767587460.000300","thread_ts":"1767587400.000100" })),
            event("e8", json!({ "type":"message","channel":"D0ASHA","channel_type":"channel","user":"U0ASHA","text":"Conflicting privacy","ts":"1767587463.000100" })),
            event("e9", json!({ "type":"message","channel":"C0SHOP","user":"U0BOT","text":"Own reply","ts":"1767587464.000100" })),
            json!({ "type": "disconnect", "reason": "refresh_requested" }),
        ];
        for f in frames {
            if sock.send(Message::Text(f.to_string().into())).await.is_err() {
                return;
            }
        }
        // Every envelope must be acknowledged on the same socket.
        while let Some(Ok(Message::Text(t))) = sock.recv().await {
            if let Ok(v) = serde_json::from_str::<Value>(&t) {
                s.acks.lock().unwrap().push(v["envelope_id"].as_str().unwrap_or_default().into());
            }
        }
    })
}

#[derive(Default)]
struct Discord {
    posted: Mutex<Vec<Value>>,
    nonces: Mutex<Vec<String>>,
    reads: Mutex<Vec<HashMap<String, String>>>,
}
type D = State<Arc<Discord>>;

fn bot_ok(h: &HeaderMap) -> bool {
    h.get("authorization").and_then(|v| v.to_str().ok()) == Some("Bot discord-test")
}

async fn d_me(h: HeaderMap) -> (StatusCode, axum::Json<Value>) {
    if !bot_ok(&h) {
        return (StatusCode::UNAUTHORIZED, axum::Json(json!({ "message": "401: Unauthorized", "code": 0 })));
    }
    (StatusCode::OK, axum::Json(json!({ "id": "900", "username": "shop-bot", "bot": true })))
}

async fn d_post(
    State(d): D,
    Path(ch): Path<String>,
    h: HeaderMap,
    body: axum::Json<Value>,
) -> (StatusCode, axum::Json<Value>) {
    if !bot_ok(&h) {
        return (StatusCode::UNAUTHORIZED, axum::Json(json!({ "message": "401: Unauthorized", "code": 0 })));
    }
    if ch == "403" {
        return (StatusCode::FORBIDDEN, axum::Json(json!({ "message": "Missing Access", "code": 50001 })));
    }
    assert_eq!(body["allowed_mentions"], json!({ "parse": [] }), "never pings everyone");
    if let Some(n) = body["nonce"].as_str() {
        assert_eq!(body["enforce_nonce"], true);
        let mut seen = d.nonces.lock().unwrap();
        if seen.iter().any(|x| x == n) {
            // Discord returns the original message for a repeated nonce.
            return (StatusCode::OK, axum::Json(json!({ "id": "7001", "channel_id": ch })));
        }
        seen.push(n.into());
    }
    d.posted.lock().unwrap().push(body.0.clone());
    (StatusCode::OK, axum::Json(json!({ "id": "7001", "channel_id": ch, "content": body["content"] })))
}

async fn d_read(
    State(d): D,
    Path(ch): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> axum::Json<Value> {
    d.reads.lock().unwrap().push(q.clone());
    let msg = |id: &str, author: Value, text: &str, mentions: Value| json!({ "id": id, "channel_id": ch, "guild_id": "G1", "author": author, "content": text, "timestamp": "2026-01-05T04:31:00.000000+00:00", "mentions": mentions });
    let ravi = json!({ "id": "301", "username": "ravi", "global_name": "Ravi" });
    axum::Json(match q.get("after").map(String::as_str) {
        // Newest first, as Discord returns them.
        None => json!([msg("5001", ravi.clone(), "old news", json!([]))]),
        Some("5001") => json!([
            msg(
                "5003",
                json!({ "id": "900", "username": "shop-bot", "bot": true }),
                "our own reply",
                json!([])
            ),
            msg("5002", ravi, "<@900> are you open Sunday?", json!([{ "id": "900" }])),
        ]),
        Some(_) => json!([]),
    })
}

async fn inbox_count(k: &Kernel) -> i64 {
    k.db()
        .read(|c| Ok(c.query_row("SELECT count(*) FROM inbox_messages", [], |r| r.get::<_, i64>(0))?))
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn slack_posts_refuses_clearly_and_receives_over_socket_mode() {
    let s = Arc::new(Slack::default());
    let url = serve(
        axum::Router::new()
            .route("/api/{method}", post(slack_api))
            .route("/socket", get(socket))
            .with_state(s.clone()),
    )
    .await;
    *s.addr.lock().unwrap() = url.trim_start_matches("http://").into();
    let k = kernel(Some(Outreach::default())).await;
    let owner = testkit::owner(&k);
    let config = json!({ "base_url": format!("{url}/api"), "long_poll_seconds": 1, "poll_seconds": 5 });

    let step =
        owner.call("connections.start", json!({ "connector": "slack", "config": config })).await.unwrap();
    let e = owner
        .call("connections.finish", json!({ "connection_id": step["connection_id"], "values": { "token": "xoxb-wrong", "app_token": "xapp-test" } }))
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::AuthRequired, "{e:?}");
    let id =
        connect(&owner, "slack", json!({ "token": "xoxb-test", "app_token": "xapp-test" }), config).await;
    let c = owner.call("connections.get", json!({ "id": id })).await.unwrap();
    assert_eq!(c["account"]["name"], "Weavers Guild", "{c}");

    // A post, and a reply in a thread given as channel:ts.
    let r = owner.call("slack.send", json!({ "to": "C0SHOP", "text": "New stock is in" })).await.unwrap();
    assert_eq!(r["id"], "C0SHOP:1767587500.000200");
    owner
        .call(
            "slack.send",
            json!({ "to": "C0SHOP", "thread": "C0SHOP:1767587400.000100", "text": "Ten to six" }),
        )
        .await
        .unwrap();
    let posted = s.posted.lock().unwrap().clone();
    assert_eq!(posted[1]["thread_ts"], "1767587400.000100");
    assert_eq!(posted[1]["channel"], "C0SHOP");

    for thread in ["C0OTHER:1767587400.000100", "D0ASHA"] {
        assert!(
            owner
                .call("slack.send", json!({"to":"C0SHOP","thread":thread,"text":"No rerouting"}))
                .await
                .is_err()
        );
    }
    assert_eq!(s.posted.lock().unwrap().len(), 2);
    let e = owner.call("slack.send", json!({ "to": "C0SLOW", "text": "x" })).await.unwrap_err();
    assert_eq!(e.code, Code::RateLimited, "{e:?}");
    let e = owner.call("slack.send", json!({ "to": "C0GONE", "text": "x" })).await.unwrap_err();
    assert_eq!(e.code, Code::NotFound, "{e:?}");
    assert!(e.recovery.unwrap_or_default().contains("/invite"));

    // Receiving: the direct message and the mention arrive; the bot's own post and an edit do not.
    k.clock().advance(10_000);
    testkit::eventually("slack messages", || futures::executor::block_on(inbox_count(&k)) == 2).await;
    testkit::eventually("acknowledged", || s.acks.lock().unwrap().len() >= 9).await;
    let threads = owner.call("inbox.threads", json!({})).await.unwrap();
    let texts: Vec<String> = threads
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["last_text"].as_str().or(t["preview"].as_str()).unwrap_or_default().to_string())
        .collect();
    assert!(texts.iter().any(|t| t.contains("Pune")), "{threads}");

    // A reviewed inbox reply keeps the root timestamp. A repeated click
    // returns its receipt, without a second post.
    let group = threads.as_array().unwrap().iter().find(|t| t["group_chat"] == true).unwrap();
    assert_eq!(group["external_thread"], "C0SHOP:1767587400.000100");
    let group = &group["id"];
    let view = owner.call("inbox.thread", json!({"id":group})).await.unwrap();
    let reply = json!({"thread_id":group,"route":view["route"],"text":"Open on Friday","key":"shop-hours"});
    for _ in 0..2 {
        let sent = owner.call("inbox.send", reply.clone()).await.unwrap();
        assert_eq!(sent["state"], "sent");
    }
    {
        let posts = s.posted.lock().unwrap();
        assert_eq!(posts.len(), 3);
        assert_eq!(posts[2]["channel"], "C0SHOP");
        assert_eq!(posts[2]["thread_ts"], "1767587400.000100");
    }

    // A token revoked later: the connection asks for repair.
    *s.revoked.lock().unwrap() = true;
    let e = owner.call("slack.send", json!({ "to": "C0SHOP", "text": "x" })).await.unwrap_err();
    assert_eq!(e.code, Code::AuthRequired, "{e:?}");
    let c = owner.call("connections.get", json!({ "id": id })).await.unwrap();
    assert_eq!(c["state"], "expired", "{c}");
    owner.call("connections.repair", json!({"id":id})).await.unwrap();
    let wrong = owner
        .call(
            "connections.finish",
            json!({
                "connection_id":id, "values":{"token":"other-team","app_token":"xapp-test"}
            }),
        )
        .await
        .unwrap_err();
    assert_eq!(wrong.code, Code::AuthRequired);
    let original = owner.call("connections.get", json!({"id":id})).await.unwrap();
    assert_eq!(original["account"]["id"], "T01:U0BOT");
    assert_eq!(original["state"], "expired");
    assert_eq!(s.posted.lock().unwrap().len(), 3);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn discord_posts_once_and_reads_only_new_messages_from_others() {
    let d = Arc::new(Discord::default());
    let url = serve(
        axum::Router::new()
            .route("/users/@me", get(d_me))
            .route("/channels/{ch}/messages", post(d_post).get(d_read))
            .with_state(d.clone()),
    )
    .await;
    let k = kernel(Some(Outreach::default())).await;
    let owner = testkit::owner(&k);
    let config = json!({ "base_url": url, "channels": "800", "poll_seconds": 5 });
    let step =
        owner.call("connections.start", json!({ "connector": "discord", "config": config })).await.unwrap();
    let e = owner
        .call("connections.finish", json!({ "connection_id": step["connection_id"], "values": { "token": "nope", "channels": "800" } }))
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::AuthRequired, "{e:?}");
    connect(&owner, "discord", json!({ "token": "discord-test", "channels": "800" }), config).await;

    let redirected = owner
        .call(
            "discord.send",
            json!({
                "to":"800", "thread":"900", "text":"No rerouting"
            }),
        )
        .await
        .unwrap_err();
    assert_eq!(redirected.code, Code::InvalidInput);
    assert!(d.posted.lock().unwrap().is_empty());

    let send = json!({ "to": "800", "text": "Open Sunday 10 to 2", "key": "sun-1" });
    let r = owner.call("discord.send", send.clone()).await.unwrap();
    assert_eq!(r["id"], "7001");
    // The same key twice: Discord's nonce makes the second a no-op.
    owner
        .call(
            "discord.send",
            json!({ "to": "800", "text": "Open Sunday 10 to 2", "key": "sun-1", "connection_id": null }),
        )
        .await
        .ok();
    assert_eq!(d.posted.lock().unwrap().len(), 1, "posted once");
    let e = owner.call("discord.send", json!({ "to": "403", "text": "x" })).await.unwrap_err();
    assert_ne!(e.code, Code::Internal, "a refused channel is explained: {e:?}");

    // First read only records the place; the next brings Ravi's message, not the bot's own.
    k.clock().advance(10_000);
    testkit::eventually("first read", || !d.reads.lock().unwrap().is_empty()).await;
    k.clock().advance(10_000);
    testkit::eventually("discord message", || futures::executor::block_on(inbox_count(&k)) == 1).await;
    let reads = d.reads.lock().unwrap().clone();
    assert!(reads.iter().any(|q| q.get("after").map(String::as_str) == Some("5001")), "{reads:?}");
    k.shutdown().await;
}
