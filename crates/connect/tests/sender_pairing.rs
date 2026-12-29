//! Handing a sender's direct chat to an agent with a one-time code, through the real poller and the
//! real webhook. The bot, the numbers and the people are invented and served here.

mod common;
#[path = "sender_pairing/confirmation.rs"]
mod confirmation;
#[path = "sender_pairing/groups.rs"]
mod groups;

use axum::extract::{Path, State};
use axum::routing::post;
use chausar_connect::connector::Inbound;
use chausar_connect::{Connect, connection};
use chausar_kernel::kernel::Role;
use chausar_kernel::{Actor, Code, Ctx, Error, Kernel, Migration, Module, Op, Setup, testkit};
use common::*;
use hmac::{KeyInit, Mac};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// Agents as the agents module keeps them, as far as pairing looks.
struct Team;
impl Module for Team {
    fn name(&self) -> &'static str {
        "pairing_team"
    }
    fn migrations(&self) -> Vec<Migration> {
        vec![Migration {
            module: "pairing_team",
            version: 1,
            sql: "CREATE TABLE agents(id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, state TEXT NOT NULL, hidden INTEGER NOT NULL) STRICT;",
        }]
    }
    fn register(&self, s: &mut Setup) {
        groups::register_fixture(s);
        s.ops.add(Op::read("agents.get", "Look up an agent"), |c: Ctx, i: Value| async move {
            c.read(|db| {
                Ok::<_, Error>(db.query_row(
                    "SELECT workspace_id, state, hidden FROM agents WHERE id=?",
                    [i["id"].as_str().unwrap_or_default()],
                    |r| {
                        Ok(json!({ "id": i["id"], "workspace_id": r.get::<_, String>(0)?,
                            "state": r.get::<_, String>(1)?, "hidden": r.get::<_, i64>(2)? != 0 }))
                    },
                )?)
            })
        });
    }
}

type Updates = Arc<Mutex<Vec<Value>>>;

async fn bot(
    State(u): State<Updates>,
    Path((token, method)): Path<(String, String)>,
    body: axum::Json<Value>,
) -> axum::Json<Value> {
    let result = match method.as_str() {
        "getUpdates" => {
            let from = body["offset"].as_i64().unwrap_or(0);
            let all = u.lock().unwrap().clone();
            Value::Array(all.into_iter().filter(|x| x["update_id"].as_i64().unwrap() >= from).collect())
        }
        _ if token == "bot234567:second" => {
            json!({ "id": 43, "is_bot": true, "first_name": "Print bot", "username": "print_bot" })
        }
        _ => json!({ "id": 42, "is_bot": true, "first_name": "Shop bot", "username": "shop_bot" }),
    };
    axum::Json(json!({ "ok": true, "result": result }))
}

struct Shop {
    k: Kernel,
    ws: String,
    updates: Updates,
    connection: String,
}

async fn shop() -> Shop {
    let updates = Updates::default();
    let url =
        serve(axum::Router::new().route("/{bot}/{method}", post(bot)).with_state(updates.clone())).await;
    let k =
        testkit::kernel(vec![Box::new(Connect::default()), Box::new(Team), Box::new(Outreach::default())])
            .await;
    let ws = testkit::first_workspace(&k);
    k.db()
        .write(|tx| {
            for (id, ws, state) in [
                ("old", ws.as_str(), "active"),
                ("new", ws.as_str(), "active"),
                ("away", ws.as_str(), "archived"),
                ("foreign", "elsewhere", "active"),
            ] {
                tx.execute("INSERT INTO agents VALUES(?,?,?,0)", [id, ws, state])?;
            }
            Ok(())
        })
        .unwrap();
    let connection = connect(
        &testkit::owner(&k),
        "telegram",
        json!({ "token": "123456:test-token" }),
        json!({ "base_url": url, "long_poll_seconds": 0, "poll_seconds": 5, "timeout_seconds": 5 }),
    )
    .await;
    Shop { k, ws, updates, connection }
}

impl Shop {
    fn owner(&self) -> Ctx {
        testkit::owner(&self.k)
    }
    fn count(&self, sql: &str) -> i64 {
        self.k.db().read(|c| Ok(c.query_row(sql, [], |r| r.get(0))?)).unwrap()
    }
    /// One Telegram message, all the way through the poller. The clock hardly moves, so a code's
    /// ten minutes are spent only where a test says so.
    async fn arrives(&self, chat: i64, from: i64, text: &str) -> i64 {
        self.telegram_message(chat, from, text, json!({})).await
    }
    async fn telegram_message(&self, chat: i64, from: i64, text: &str, extra: Value) -> i64 {
        let n = {
            let mut u = self.updates.lock().unwrap();
            let n = u.len() as i64 + 1;
            let kind = if chat < 0 { "group" } else { "private" };
            u.push(
                json!({ "update_id": n, "message": { "message_id": n, "date": 1_767_587_000, "text": text,
                "chat": { "id": chat, "type": kind, "title": "Neighbours" },
                "from": { "id": from, "first_name": "Asha" } } }),
            );
            u.last_mut().unwrap()["message"]
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            n
        };
        let account = self.k.db().read(|db| connection::get(db, &self.ws, &self.connection)).unwrap();
        let source = chausar_connect::inbox::ingest::source(&account);
        let filed =
            format!("SELECT count(*) FROM inbox_seen WHERE source='{source}' AND external_id='{chat}:{n}'");
        eventually("the message", || {
            self.k
                .db()
                .write(|tx| {
                    Ok(tx.execute(
                        "UPDATE jobs SET run_at=?1 WHERE kind='connect.poll' AND state='queued' AND run_at>?1",
                        [tx.now],
                    )?)
                })
                .unwrap();
            self.k.clock().advance(1);
            self.count(&filed) == 1
        })
        .await;
        n
    }
    async fn reply(&self, who: i64, parent: i64, words: &str) -> i64 {
        let reply = self.updates.lock().unwrap()[(parent - 1) as usize]["message"].clone();
        self.telegram_message(who, who, words, json!({"reply_to_message": reply})).await
    }
    async fn status(&self, who: i64) -> Value {
        let id = self.thread(who).await["id"].clone();
        self.owner().call("inbox.pairing", json!({"thread_id": id})).await.unwrap()
    }
    async fn thread(&self, chat: i64) -> Value {
        let all = self.owner().call("inbox.threads", json!({})).await.unwrap();
        let id = chat.to_string();
        all.as_array()
            .unwrap()
            .iter()
            .find(|t| t["external_thread"] == id.as_str() && t["connection_id"] == self.connection)
            .cloned()
            .unwrap()
    }
    async fn agent(&self, chat: i64) -> Value {
        self.thread(chat).await["assigned_agent"].clone()
    }
    async fn give(&self, chat: i64, agent: &str) {
        let id = self.thread(chat).await["id"].clone();
        self.owner().call("inbox.assign", json!({ "thread_id": id, "agent_id": agent })).await.unwrap();
    }
    /// The input a screen would send for this chat now.
    async fn asking(&self, chat: i64, agent: &str) -> Value {
        let id = self.thread(chat).await["id"].clone();
        let view = self.owner().call("inbox.thread", json!({ "id": id })).await.unwrap();
        json!({ "thread_id": id, "reply_revision": view["reply_revision"], "agent_id": agent })
    }
    async fn code(&self, chat: i64, agent: &str) -> String {
        let made = self.owner().call("inbox.pair_start", self.asking(chat, agent).await).await.unwrap();
        made["code"].as_str().unwrap().to_string()
    }
    /// Neither the code nor its secret part is anywhere in the database: messages, events, jobs.
    fn nowhere(&self, code: &str) {
        let secret = code.strip_prefix("CHAUSAR-").unwrap();
        assert!(!in_db(&self.k, secret) && !in_db(&self.k, &secret.to_lowercase()), "the code was kept");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sender_moves_their_own_chat_and_groups_stay_where_they_were() {
    let s = shop().await;
    s.arrives(777, 777, "Do you deliver?").await;
    s.arrives(-50, 777, "@shop_bot hello all").await;
    s.give(777, "old").await;
    s.give(-50, "old").await;
    let direct = s.thread(777).await["id"].clone();
    s.owner()
        .call("inbox.follow_up", json!({ "thread_id": direct, "text": "Still there?", "after_hours": 48 }))
        .await
        .unwrap();
    let messages = s.count("SELECT count(*) FROM inbox_messages");

    let code = s.code(777, "new").await;
    let status = s.owner().call("inbox.pairing", json!({ "thread_id": direct })).await.unwrap();
    assert_eq!((&status["available"], &status["agent_id"]), (&json!(true), &json!("new")));
    assert!(!status.to_string().contains(&code[8..]), "a code is shown once");
    assert_eq!(s.agent(777).await, "old", "nothing moves until the sender agrees");

    let parent = s.arrives(777, 777, &format!("/start {}", code.to_lowercase())).await;
    assert_eq!(s.agent(777).await, "old");
    assert_eq!(s.count("SELECT count(*) FROM inbox_telegram_pairs"), 0);
    assert_eq!(s.status(777).await["awaiting_confirmation"], true);
    assert_eq!(s.status(777).await["expires_at"], status["expires_at"]);
    s.reply(777, parent, "Confirm pairing").await;
    assert_eq!(s.agent(777).await, "new");
    assert_eq!(s.agent(-50).await, "old", "the group keeps its agent, and the new one gets no group");
    assert_eq!(s.count("SELECT count(*) FROM inbox_messages"), messages, "a code is not a message");
    let view = s.owner().call("inbox.thread", json!({ "id": direct })).await.unwrap();
    assert_eq!(view["follow_ups"][0]["state"], "stopped");
    let status = s.owner().call("inbox.pairing", json!({ "thread_id": direct })).await.unwrap();
    assert!(status["agent_id"].is_null());

    // The same code again, after the owner took the chat back.
    s.give(777, "old").await;
    s.arrives(777, 777, &code).await;
    assert_eq!(s.agent(777).await, "old", "a code works once");
    s.nowhere(&code);

    // Both conversations go on, each with its own agent.
    s.arrives(777, 777, "Thanks").await;
    s.arrives(-50, 777, "@shop_bot thanks").await;
    assert_eq!(s.count("SELECT count(*) FROM inbox_threads"), 2);
    assert_eq!(s.agent(-50).await, "old");
    s.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_code_said_by_anyone_else_or_anywhere_else_changes_nothing_and_stops_working() {
    let s = shop().await;
    s.arrives(777, 777, "Hello").await;
    s.arrives(888, 888, "Hello").await;
    s.give(777, "old").await;

    // Another sender, a group, and a sentence. Each time the right person then tries it.
    for (chat, from, words) in [(888, 888, ""), (-50, 777, ""), (777, 777, "Here it is: ")] {
        let code = s.code(777, "new").await;
        s.arrives(chat, from, &format!("{words}{code}")).await;
        s.arrives(777, 777, &code).await;
        assert!(s.status(777).await["agent_id"].is_null());
        assert_eq!(s.agent(777).await, "old", "said in {chat} by {from}");
        s.nowhere(&code);
    }
    assert!(s.agent(888).await.is_null());

    // A copy brought in by an import does not prove who wrote it.
    let code = s.code(777, "new").await;
    let account = s.k.db().read(|c| connection::get(c, &s.ws, &s.connection)).unwrap();
    let copy = Inbound {
        external_id: "copy".into(),
        thread: "777".into(),
        from: "777".into(),
        text: code.clone(),
        ..Default::default()
    };
    chausar_connect::poll::receive(&s.owner(), &account, &[copy], None).unwrap();
    s.arrives(777, 777, &code).await;
    assert!(s.status(777).await["agent_id"].is_null());
    assert_eq!(s.agent(777).await, "old");
    s.nowhere(&code);
    s.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_code_ends_with_what_it_was_made_for() {
    let s = shop().await;
    s.arrives(777, 777, "Hello").await;
    s.give(777, "old").await;
    let id = s.thread(777).await["id"].clone();
    let sql = |q: &'static str| s.k.db().write(|tx| Ok(tx.execute(q, [])?)).unwrap();

    let replaced = s.code(777, "new").await;
    let cancelled = s.code(777, "new").await;
    s.arrives(777, 777, &replaced).await;
    assert_eq!(s.agent(777).await, "old", "replaced by a newer code");
    s.owner().call("inbox.pair_cancel", json!({ "thread_id": id })).await.unwrap();
    s.arrives(777, 777, &cancelled).await;
    assert!(s.status(777).await["agent_id"].is_null());
    assert_eq!(s.agent(777).await, "old", "cancelled");

    let late = s.code(777, "new").await;
    s.k.clock().advance(10 * 60_000);
    s.arrives(777, 777, &late).await;
    assert!(s.status(777).await["agent_id"].is_null());
    assert_eq!(s.agent(777).await, "old", "out of time");

    let stale = s.code(777, "new").await;
    s.owner().call("inbox.assign", json!({ "thread_id": id, "agent_id": null })).await.unwrap();
    s.arrives(777, 777, &stale).await;
    assert!(s.status(777).await["agent_id"].is_null());
    assert!(s.agent(777).await.is_null(), "someone else changed who handles it");

    let gone = s.code(777, "new").await;
    sql("UPDATE agents SET state='archived' WHERE id='new'");
    s.arrives(777, 777, &gone).await;
    assert!(s.status(777).await["agent_id"].is_null());
    assert!(s.agent(777).await.is_null(), "the agent was put away");
    sql("UPDATE agents SET state='active' WHERE id='new'");

    let forgotten = s.code(777, "new").await;
    sql("UPDATE inbox_people SET forgotten_at=1");
    s.arrives(777, 777, &forgotten).await;
    assert!(s.status(777).await["agent_id"].is_null());
    assert!(s.agent(777).await.is_null(), "they asked to be forgotten");
    sql("UPDATE inbox_people SET forgotten_at=NULL");

    // The same address under two chats of one account: whose route it is cannot be told.
    let unclear = s.code(777, "new").await;
    sql("INSERT INTO inbox_threads SELECT 'thr_twin',workspace_id,channel,connection_id,'778',subject,person_id,
         group_chat,assigned_agent,state,last_inbound_at,last_message_at,unread,created_at,updated_at,waiting_on,
         remind_at,reply_identity FROM inbox_threads WHERE external_thread='777'");
    s.arrives(777, 777, &unclear).await;
    assert!(s.status(777).await["agent_id"].is_null());
    assert!(s.agent(777).await.is_null(), "ambiguous");
    sql("DELETE FROM inbox_threads WHERE id='thr_twin'");

    let last = s.code(777, "new").await;
    let parent = s.arrives(777, 777, &last).await;
    s.reply(777, parent, "जोड़ने की पुष्टि करें").await;
    assert_eq!(s.agent(777).await, "new", "a fresh code still works after all of that");
    for code in [replaced, cancelled, late, stale, gone, forgotten, unclear, last] {
        s.nowhere(&code);
    }
    s.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_owner_makes_a_code_for_a_known_sender_and_an_agent_here() {
    let s = shop().await;
    s.arrives(777, 777, "Hello").await;
    s.arrives(-50, 777, "@shop_bot hello").await;
    s.give(777, "old").await;
    let ask = s.asking(777, "new").await;

    let agent = Actor::Agent { agent_id: "new".into(), run_id: "run".into() };
    let member = Actor::Person { device_id: "phone".into(), role: Role::Member };
    for actor in [agent, member, Actor::system("inbox")] {
        let c = s.k.ctx(actor, Some(&s.ws));
        for (op, input) in [
            ("inbox.pair_start", ask.clone()),
            ("inbox.pair_cancel", json!({ "thread_id": ask["thread_id"] })),
            ("inbox.pairing", json!({ "thread_id": ask["thread_id"] })),
        ] {
            assert!(c.call(op, input).await.is_err(), "{op}");
        }
    }
    let elsewhere = s.k.ctx(Actor::Owner, Some("elsewhere"));
    assert!(elsewhere.call("inbox.pair_start", ask.clone()).await.is_err());

    let with = |k: &str, v: &str| {
        let mut i = ask.clone();
        i[k] = json!(v);
        i
    };
    for agent in ["foreign", "away", "old"] {
        assert!(s.owner().call("inbox.pair_start", with("agent_id", agent)).await.is_err(), "{agent}");
    }
    let e = s.owner().call("inbox.pair_start", with("reply_revision", "older")).await.unwrap_err();
    assert_eq!(e.code, Code::Conflict);
    let e = s.owner().call("inbox.pair_start", s.asking(-50, "new").await).await.unwrap_err();
    assert_eq!(e.code, Code::NotAllowedNow, "a group is nobody's own chat");
    let group = json!({ "thread_id": s.thread(-50).await["id"] });
    assert_eq!(s.owner().call("inbox.pairing", group).await.unwrap()["available"], false);

    // The code cannot be passed on inside Chausar, where it would be kept or shown to a model.
    let code = s.code(777, "new").await;
    let words = format!("Send us {code}");
    let id = &ask["thread_id"];
    for (op, input) in [
        ("inbox.draft", json!({ "thread_id": id, "text": words, "key": "d" })),
        ("inbox.follow_up", json!({ "thread_id": id, "text": words, "after_hours": 1 })),
    ] {
        assert_eq!(s.owner().call(op, input).await.unwrap_err().code, Code::InvalidInput, "{op}");
    }
    s.nowhere(&code);
    s.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signed_whatsapp_message_proves_the_sender_and_a_forged_one_does_not() {
    let s = shop().await;
    let graph = serve(axum::Router::new().fallback(|| async {
        axum::Json(json!({ "verified_name": "Cafe", "display_phone_number": "+91 90000 00000" }))
    }))
    .await;
    let id = connect(
        &s.owner(),
        "whatsapp",
        json!({ "token": "EAAtest", "phone_number_id": "1550", "business_account_id": "9001",
            "app_secret": "app-secret", "verify_token": "my phrase" }),
        json!({ "base_url": graph }),
    )
    .await;
    let hooks = serve(chausar_server::Routes::routes(&chausar_connect::wire::Hooks, &s.k)).await;
    let hook = format!("{hooks}/hooks/connect/whatsapp/{id}");
    let http = reqwest::Client::new();
    let deliver = |line: &str, n: u32, secret: &'static str, text: String, context: Value| {
        let body = json!({ "entry": [{ "changes": [{ "field": "messages", "value": { "metadata": {"phone_number_id":line}, "messages": [{
            "from": "919811100000", "id": format!("wamid.in{n}"), "timestamp": "1767587000", "type": "text",
            "context": context, "text": { "body": text } }] } }] }] })
        .to_string();
        let mut m = hmac::Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()).unwrap();
        m.update(body.as_bytes());
        let sig = format!("sha256={}", hex::encode(m.finalize().into_bytes()));
        let call = http.post(&hook).header("x-hub-signature-256", sig).body(body);
        async move { call.send().await.unwrap().status().as_u16() }
    };
    let post = |n, secret, text, context| deliver("1550", n, secret, text, context);
    assert_eq!(post(1, "app-secret", "Table for two?".into(), Value::Null).await, 200);
    let row = s.owner().call("inbox.threads", json!({ "channel": "whatsapp" })).await.unwrap()[0].clone();
    let chat = json!({ "id": row["id"] });
    let view = s.owner().call("inbox.thread", chat.clone()).await.unwrap();
    let ask = json!({ "thread_id": row["id"], "reply_revision": view["reply_revision"], "agent_id": "new" });
    let wrong = s.owner().call("inbox.pair_start", ask.clone()).await.unwrap();
    let wrong = wrong["code"].as_str().unwrap().to_string();
    assert_eq!(post(8, "app-secret", wrong.clone(), Value::Null).await, 200);
    assert_eq!(
        deliver("9999", 9, "app-secret", "Confirm pairing".into(), json!({"id":"wamid.in8"})).await,
        200
    );
    assert!(
        s.owner().call("inbox.thread", chat.clone()).await.unwrap()["thread"]["assigned_agent"].is_null()
    );
    s.nowhere(&wrong);
    let made = s.owner().call("inbox.pair_start", ask).await.unwrap();
    let code = made["code"].as_str().unwrap().to_string();

    assert_eq!(post(2, "other", code.clone(), Value::Null).await, 403);
    let agent = |v: Value| v["thread"]["assigned_agent"].clone();
    assert!(agent(s.owner().call("inbox.thread", chat.clone()).await.unwrap()).is_null());
    // Meta delivers it twice.
    for _ in 0..2 {
        assert_eq!(post(3, "app-secret", code.clone(), Value::Null).await, 200);
    }
    let input = json!({"thread_id":row["id"]});
    assert_eq!(s.owner().call("inbox.pairing", input.clone()).await.unwrap()["awaiting_confirmation"], true);
    let context = json!({"id":"wamid.in3", "from":"919811100000", "quoted":{"body":code}});
    assert_eq!(post(4, "other", "Confirm pairing".into(), context.clone()).await, 403);
    let mut forwarded = context.clone();
    forwarded["forwarded"] = json!(true);
    assert_eq!(post(5, "app-secret", "Confirm pairing".into(), forwarded).await, 200);
    assert_eq!(post(6, "app-secret", "Confirm pairing".into(), json!({"id":"wamid.in1"})).await, 200);
    let before = s.owner().call("inbox.thread", chat.clone()).await.unwrap();
    assert!(agent(before.clone()).is_null());
    assert_eq!(before["messages"].as_array().unwrap().len(), 3);
    assert_eq!(s.owner().call("inbox.pairing", input).await.unwrap()["awaiting_confirmation"], true);
    for _ in 0..2 {
        assert_eq!(post(7, "app-secret", "Confirm pairing".into(), context.clone()).await, 200);
    }
    let after = s.owner().call("inbox.thread", chat).await.unwrap();
    assert_eq!(after["messages"], before["messages"]);
    assert_eq!(agent(after), "new");
    assert_eq!(
        s.count("SELECT count(*) FROM events WHERE kind='assigned' AND json_extract(data,'$.by')='sender'"),
        1
    );
    s.nowhere(&code);
    s.k.shutdown().await;
}
