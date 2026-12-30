//! Hold individual Bot API responses so the order of repair, polling and delivery is explicit.
use super::*;
use axum::Json;
use axum::extract::Query;
use axum::routing::get;
use chausar_connect::connection;
use chausar_kernel::{Ctx, Kernel};
use std::collections::HashMap;
use std::time::Duration;
use tokio::sync::{Notify, mpsc, oneshot};

const ROTATED: &str = "123456:rotated";

struct Poll {
    bot: String,
    offset: i64,
    answer: oneshot::Sender<Value>,
}

struct Services {
    polls: mpsc::UnboundedSender<Poll>,
    sent: Mutex<Vec<(String, Value)>>,
    sending: Notify,
    reject_send: Notify,
    discord_started: Notify,
    release_discord: Notify,
}

async fn telegram(
    State(s): State<Arc<Services>>,
    Path((bot, method)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let result = match method.as_str() {
        "getMe" => json!({"id":42,"first_name":"Shop","username":"shop_bot"}),
        "getUpdates" => {
            let (answer, response) = oneshot::channel();
            s.polls.send(Poll { bot, offset: body["offset"].as_i64().unwrap(), answer }).unwrap();
            return Json(response.await.unwrap());
        }
        "sendMessage" => {
            if body["text"] == "Delayed fixture" {
                s.sending.notify_one();
                s.reject_send.notified().await;
                return Json(json!({"ok":false,"error_code":401}));
            }
            s.sent.lock().unwrap().push((bot, body));
            json!({"message_id":901,"chat":{"id":777}})
        }
        _ => panic!("unexpected method {method}"),
    };
    Json(json!({"ok":true,"result":result}))
}

async fn discord(State(s): State<Arc<Services>>, Query(q): Query<HashMap<String, String>>) -> Json<Value> {
    match q.get("after").map(String::as_str) {
        None => Json(json!([{"id":"50","channel_id":"7"}])),
        Some("50") => {
            s.discord_started.notify_one();
            s.release_discord.notified().await;
            Json(json!([{"id":"51","channel_id":"7","author":{"id":"99","bot":true}}]))
        }
        Some("51") => Json(json!([])),
        other => panic!("unexpected Discord cursor {other:?}"),
    }
}

async fn fixture() -> (String, Arc<Services>, mpsc::UnboundedReceiver<Poll>) {
    let (polls, requests) = mpsc::unbounded_channel();
    let s = Arc::new(Services {
        polls,
        sent: Default::default(),
        sending: Notify::new(),
        reject_send: Notify::new(),
        discord_started: Notify::new(),
        release_discord: Notify::new(),
    });
    let url = serve(
        axum::Router::new()
            .route("/{bot}/{method}", post(telegram))
            .route("/users/@me", get(async || Json(json!({"id":"99","username":"Shop"}))))
            .route("/channels/7/messages", get(discord))
            .with_state(s.clone()),
    )
    .await;
    (url, s, requests)
}

async fn next(polls: &mut mpsc::UnboundedReceiver<Poll>, token: &str, offset: i64) -> oneshot::Sender<Value> {
    let poll = tokio::time::timeout(Duration::from_secs(30), polls.recv()).await.unwrap().unwrap();
    assert_eq!(poll.bot, format!("bot{token}"));
    assert_eq!(poll.offset, offset);
    poll.answer
}

async fn settled(k: &Kernel) {
    testkit::eventually("poll responses committed", || {
        k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT NOT EXISTS(SELECT 1 FROM jobs WHERE kind='connect.poll' AND state='running')",
                    [],
                    |r| r.get(0),
                )?)
            })
            .unwrap()
    })
    .await;
}

fn cursor(k: &Kernel, id: &str) -> Value {
    k.db().read(|db| connection::cursor(db, id)).unwrap().unwrap_or(Value::Null)
}

async fn rotate(ctx: &Ctx, id: &str) {
    ctx.call("connections.repair", json!({"id":id})).await.unwrap();
    let result =
        ctx.call("connections.finish", json!({"connection_id":id,"values":{"token":ROTATED}})).await.unwrap();
    assert_eq!(result["connection"]["state"], "ready");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_token_rejection_cannot_expire_a_repaired_bot() {
    for code in [401, 404] {
        let (url, _, mut polls) = fixture().await;
        let k = kernel(None).await;
        let ctx = testkit::owner(&k);
        let id = connect(&ctx, "telegram", json!({"token":TOKEN}), json!({"base_url":url})).await;
        let old = next(&mut polls, TOKEN, 0).await;
        rotate(&ctx, &id).await;
        let refused = json!({"ok":false,"error_code":code});
        old.send(refused.clone()).unwrap();
        settled(&k).await;
        let bot = ctx.call("connections.get", json!({"id":id})).await.unwrap();
        assert_eq!(bot["state"], "ready", "late {code}");
        assert!(bot["problem"].is_null());

        // The same refusal for the current poll still requires sign-in.
        k.clock().advance(5000);
        next(&mut polls, ROTATED, 0).await.send(refused).unwrap();
        settled(&k).await;
        assert_eq!(ctx.call("connections.get", json!({"id":id})).await.unwrap()["state"], "expired");
        k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn telegram_resumes_alongside_discord_and_replays_file_once() {
    let (url, services, mut polls) = fixture().await;
    let old = kernel(Some(Outreach::default())).await;
    let ctx = testkit::owner(&old);
    let config = json!({"base_url":url,"poll_seconds":5});
    let id = connect(&ctx, "telegram", json!({"token":TOKEN}), config.clone()).await;
    let other = connect(&ctx, "discord", json!({"token":"fixture","channels":"7"}), config).await;
    let first = update(10, 777, "Before restart");
    next(&mut polls, TOKEN, 0).await.send(json!({"ok":true,"result":[first]})).unwrap();
    testkit::eventually("both starting positions", || {
        cursor(&old, &id)["offset"] == 11 && cursor(&old, &other)["7"] == "50"
    })
    .await;
    settled(&old).await;
    let thread = threads(&old).await[0]["id"].clone();

    let home = testkit::power_cut(&old).home(&old).await;
    let k = testkit::open(
        home,
        old.clock().clone(),
        vec![Box::new(chausar_connect::Connect::default()), Box::new(Outreach::default())],
    );
    k.clock().advance(5000);
    k.start().await.unwrap();
    let ctx = testkit::owner(&k);

    // Both durable jobs have reached the wire. Repair while the old long poll is outstanding.
    let stale = next(&mut polls, TOKEN, 11).await;
    tokio::time::timeout(Duration::from_secs(30), services.discord_started.notified()).await.unwrap();
    rotate(&ctx, &id).await;
    services.release_discord.notify_one();
    stale.send(json!({"ok":true,"result":[update(900, 888, "Late page")]})).unwrap();
    settled(&k).await;
    assert_eq!(cursor(&k, &other), json!({"7":"51"}));
    assert_eq!(cursor(&k, &id), json!({"offset":11}));
    assert_eq!(threads(&k).await.len(), 1);

    k.clock().advance(5000);
    let second = update(11, 777, "After restart");
    next(&mut polls, ROTATED, 11).await.send(json!({"ok":true,"result":[first,second,second]})).unwrap();
    settled(&k).await;
    assert_eq!(cursor(&k, &id), json!({"offset":12}));
    let reply = json!({"thread_id":thread,"text":"Received","key":"restart-reply"});
    let sent = ctx.call("inbox.send", reply.clone()).await.unwrap();
    assert_eq!(sent["state"], "sent");
    assert_eq!(ctx.call("inbox.send", reply).await.unwrap()["message"]["id"], sent["message"]["id"]);
    assert_eq!(
        *services.sent.lock().unwrap(),
        vec![(format!("bot{ROTATED}"), json!({"chat_id":"777","text":"Received"}))]
    );
    assert_eq!(sent_events(&k), 1);

    // A successful send is insufficient. The next update must reach the same conversation.
    k.clock().advance(5000);
    next(&mut polls, ROTATED, 12)
        .await
        .send(json!({"ok":true,"result":[update(12,777,"One more")]}))
        .unwrap();
    settled(&k).await;
    assert_eq!(cursor(&k, &id), json!({"offset":13}));
    let view = ctx.call("inbox.thread", json!({"id":thread})).await.unwrap();
    assert_eq!(view["thread"]["connection_id"], id);
    let mut incoming: Vec<_> = view["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["direction"] == "in")
        .map(|m| m["external_id"].as_str().unwrap())
        .collect();
    incoming.sort_unstable();
    assert_eq!(incoming, ["777:100", "777:110", "777:120"]);
    let received: i64 = k
        .db()
        .read(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM events WHERE topic='inbox' AND kind='received'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(received, 3);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_page_cannot_roll_back_a_newer_cursor() {
    let (url, _, mut polls) = fixture().await;
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let id = connect(&ctx, "telegram", json!({"token":TOKEN}), json!({"base_url":url})).await;
    let old = next(&mut polls, TOKEN, 0).await;
    // Model another worker committing a newer position while the request is on the wire.
    k.db().write(|tx| connection::set_cursor(tx, &id, &json!({"offset":30}))).unwrap();
    old.send(json!({"ok":true,"result":[update(10,777,"Stale")]})).unwrap();
    settled(&k).await;
    assert_eq!(cursor(&k, &id), json!({"offset":30}));
    assert!(threads(&k).await.is_empty());
    k.clock().advance(5000);
    next(&mut polls, TOKEN, 30).await.send(json!({"ok":true,"result":[update(30,777,"Current")]})).unwrap();
    settled(&k).await;
    assert_eq!(cursor(&k, &id), json!({"offset":31}));
    assert_eq!(threads(&k).await.len(), 1);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rejected_reply_cannot_expire_the_bot_that_replaced_it() {
    let (url, services, mut polls) = fixture().await;
    let k = kernel(Some(Outreach::default())).await;
    let ctx = testkit::owner(&k);
    let id = connect(&ctx, "telegram", json!({"token":TOKEN}), json!({"base_url":url})).await;
    next(&mut polls, TOKEN, 0).await.send(json!({"ok":true,"result":[update(10,777,"Hello")]})).unwrap();
    settled(&k).await;
    let thread = threads(&k).await[0]["id"].clone();
    for (key, repair) in [("old", true), ("current", false)] {
        let sender = ctx.clone();
        let args = json!({"thread_id":thread,"text":"Delayed fixture","key":key});
        let sending = tokio::spawn(async move { sender.call("inbox.send", args).await });
        tokio::time::timeout(Duration::from_secs(10), services.sending.notified()).await.unwrap();
        if repair {
            // The clock stays fixed, so timestamps alone cannot distinguish the two sign-ins.
            rotate(&ctx, &id).await;
        }
        services.reject_send.notify_one();
        assert_eq!(sending.await.unwrap().unwrap_err().code, Code::AuthRequired);
        let bot = ctx.call("connections.get", json!({"id":id})).await.unwrap();
        assert_eq!(bot["state"], if repair { "ready" } else { "expired" });
        assert_eq!(sent_events(&k), 0);
    }
    k.shutdown().await;
}
