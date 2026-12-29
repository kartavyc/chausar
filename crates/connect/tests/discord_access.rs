//! The real adapter, poller, operations and review job against a synthetic Discord Gateway.
mod common;

use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::IntoResponse;
use axum::routing::get;
use chausar_connect::{Connect, connection};
use chausar_kernel::{Actor, Code, Ctx, Error, Kernel, Migration, Module, Op, Setup, testkit};
use common::{connect, serve};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::sync::{Notify, broadcast};

struct Reviews(Arc<Pause>);
#[derive(Default)]
struct Pause {
    reached: Notify,
    release: Notify,
    rejected: Notify,
}

impl Module for Reviews {
    fn name(&self) -> &'static str {
        "discord_fixture"
    }
    fn migrations(&self) -> Vec<Migration> {
        vec![Migration { module: "discord_fixture", version: 1, sql:
            "CREATE TABLE agents(id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, state TEXT NOT NULL, hidden INTEGER NOT NULL) STRICT;
             CREATE TABLE discord_fixture_reviews(key TEXT PRIMARY KEY, body TEXT NOT NULL) STRICT;" }]
    }
    fn register(&self, setup: &mut Setup) {
        let pause = self.0.clone();
        setup.ops.add(Op::write("agents.ask", "Review a fixture message"), move |c: Ctx, i: Value| {
            let pause = pause.clone();
            async move {
                assert!(matches!(&c.actor, Actor::Workflow { .. }));
                assert_eq!(i["tools"], json!([]));
                assert_eq!(i["context"]["untrusted"], true);
                let hold = i["context"]["text"] == "race review";
                if hold {
                    pause.reached.notify_one();
                    pause.release.notified().await;
                }
                let result = c.write(|tx| {
                    let key = i["key"].as_str().unwrap();
                    tx.execute("INSERT INTO discord_fixture_reviews VALUES(?,?)", [key, &i.to_string()])?;
                    Ok::<_, Error>(json!({"run_id":key}))
                });
                if hold && matches!(&result, Err(e) if e.code == Code::Conflict) {
                    pause.rejected.notify_one();
                }
                result
            }
        });
    }
}

struct Gateway {
    events: broadcast::Sender<Value>,
    next: AtomicU64,
}

async fn transmit(socket: &mut WebSocket, packet: Value) -> bool {
    socket.send(Message::Text(packet.to_string().into())).await.is_ok()
}

async fn gateway(State(gateway): State<Arc<Gateway>>, upgrade: WebSocketUpgrade) -> impl IntoResponse {
    upgrade.on_upgrade(move |mut socket| async move {
        let mut events = gateway.events.subscribe();
        if !transmit(&mut socket, json!({"op":10,"d":{"heartbeat_interval":800}})).await {
            return;
        }
        let Some(Ok(Message::Text(auth))) = socket.recv().await else { return };
        let auth: Value = serde_json::from_str(&auth).unwrap();
        assert_eq!(auth["d"]["token"], "fixture-discord-token");
        assert_eq!(auth["op"], 2);
        assert_eq!(auth["d"]["intents"], (1 << 0) | (1 << 9) | (1 << 12));
        if !transmit(
            &mut socket,
            json!({"op":0,"s":1,"t":"READY","d":{
                "session_id":"fixture-session","resume_gateway_url":"wss://gateway.discord.gg/",
                "guilds":[{"id":"301"},{"id":"302"}],"user":{"id":"900"}
            }}),
        )
        .await
        {
            return;
        }
        loop {
            tokio::select! {
                packet = events.recv() => {
                    let Ok(packet) = packet else { return };
                    if !transmit(&mut socket, packet).await { return; }
                }
                packet = socket.recv() => {
                    let Some(Ok(Message::Text(text))) = packet else { return };
                    let heartbeat: Value = serde_json::from_str(&text).unwrap();
                    assert_eq!(heartbeat["op"], 1);
                    if !transmit(&mut socket, json!({"op":11})).await { return; }
                }
            }
        }
    })
}

struct Fixture {
    k: Kernel,
    c: Ctx,
    connection: String,
    gateway: Arc<Gateway>,
    pause: Arc<Pause>,
}

impl Fixture {
    async fn new() -> Self {
        let gateway_state = Arc::new(Gateway { events: broadcast::channel(64).0, next: AtomicU64::new(1) });
        let url = serve(
            axum::Router::new()
                .route("/users/@me", get(async || axum::Json(json!({"id":"900","username":"Fixture Bot"}))))
                .route("/gateway", get(gateway))
                .with_state(gateway_state.clone()),
        )
        .await;
        let pause = Arc::new(Pause::default());
        let k = testkit::kernel(vec![Box::new(Connect::default()), Box::new(Reviews(pause.clone()))]).await;
        let c = testkit::owner(&k);
        c.write(|tx| {
            for agent in ["guild-reviewer", "dm-reviewer"] {
                tx.execute("INSERT INTO agents VALUES(?,?,'active',0)", [agent, c.workspace()?])?;
            }
            Ok(())
        })
        .unwrap();
        let connection = connect(
            &c,
            "discord",
            json!({"token":"fixture-discord-token"}),
            json!({"base_url":url,"poll_seconds":5}),
        )
        .await;
        Self { k, c, connection, gateway: gateway_state, pause }
    }

    async fn bot(&self) -> Value {
        self.c.call("inbox.discord_access", json!({})).await.unwrap()[0].clone()
    }
    async fn set_mode(&self, enabled: bool) {
        let bot = self.bot().await;
        self.c
            .call(
                "inbox.discord_access_mode",
                json!({"connection_id":self.connection,
            "revision":bot["revision"],"enabled":enabled}),
            )
            .await
            .unwrap();
    }
    async fn enable(&self) {
        assert_eq!(self.bot().await["enabled"], false);
        self.set_mode(true).await;
        self.wait_cursor(1).await;
    }
    fn read<T>(
        &self,
        f: impl FnOnce(&chausar_kernel::rusqlite::Connection) -> chausar_kernel::Result<T>,
    ) -> T {
        self.c.read(f).unwrap()
    }
    fn count(&self, sql: &str) -> i64 {
        self.read(|db| Ok(db.query_row(sql, [], |r| r.get(0))?))
    }
    async fn wait_cursor(&self, seq: u64) {
        testkit::eventually("Discord cursor commit", || {
            self.k.clock().advance(10);
            self.read(|db| connection::cursor(db, &self.connection))
                .is_some_and(|v| v["session"]["seq"].as_u64().is_some_and(|n| n >= seq))
        })
        .await;
    }
    fn event(&self, kind: &str, data: Value) -> u64 {
        let seq = self.gateway.next.fetch_add(1, Ordering::Relaxed) + 1;
        self.gateway.events.send(json!({"op":0,"s":seq,"t":kind,"d":data})).unwrap();
        seq
    }
    fn message(
        &self,
        id: &str,
        guild: Option<&str>,
        channel: &str,
        sender: &str,
        text: &str,
        ping: bool,
    ) -> u64 {
        self.k.clock().advance(2);
        let ts = chrono::DateTime::from_timestamp_millis(self.k.now()).unwrap().to_rfc3339();
        self.event("MESSAGE_CREATE", json!({
            "id":id,"guild_id":guild,"channel_id":channel,"timestamp":ts,"type":0,"author":{"id":sender},
            "content":text,"mentions":if ping { json!([{"id":"900"}]) } else { json!([]) },
            "referenced_message":{"content":"never any history"},
            "attachments":if text == "allowed direct" { json!([{ "filename":"sample.txt", "size":10,
                "content_type":"text/plain","url":"https://files.example.invalid/private-url" }]) } else { json!([]) }
        }))
    }
    async fn decide(&self, grant: &Value, decision: Value) -> chausar_kernel::Result<Value> {
        self.c
            .call(
                "inbox.discord_access_decide",
                json!({"connection_id":self.connection,
            "grant_id":grant["id"],"scope":grant["scope"],"decision":decision}),
            )
            .await
    }
    async fn grant(&self, guild: Option<&str>) -> Value {
        self.bot().await["grants"]
            .as_array()
            .unwrap()
            .iter()
            .find(|g| g["scope"]["guild_id"] == json!(guild))
            .unwrap()
            .clone()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn guild_and_direct_reviews_require_exact_current_two_party_consent() {
    let f = Fixture::new().await;
    f.enable().await;
    let remote = testkit::owner(&f.k).with_remote_origin(true);
    assert_eq!(remote.call("inbox.discord_access", json!({})).await.unwrap_err().code, Code::Denied);
    f.message("101", Some("301"), "201", "401", "<@900> unapproved guild", true);
    f.message("102", None, "202", "401", "unapproved direct", false);
    f.message("103", Some("301"), "201", "401", "<@900> chausar allow review", false);
    let seq = f.message("104", Some("301"), "201", "401", "<@900> chausar allow review", true);
    f.wait_cursor(seq).await;
    assert_eq!(f.count("SELECT count(*) FROM inbox_messages"), 0);
    assert_eq!(f.bot().await["grants"].as_array().unwrap().len(), 1);
    let old = f.grant(Some("301")).await;
    let approve = json!({"action":"approve","agent_id":"guild-reviewer"});
    f.decide(&old, approve.clone()).await.unwrap();
    assert_eq!(f.decide(&old, approve).await.unwrap_err().code, Code::Conflict);

    f.message("105", Some("301"), "203", "401", "<@900> other channel", true);
    f.message("106", Some("302"), "201", "401", "<@900> other guild", true);
    f.message("107", Some("301"), "201", "402", "<@900> other sender", true);
    f.message("108", Some("301"), "201", "401", "unaddressed guild chatter", false);
    f.message("109", Some("301"), "201", "401", "<@900> allowed mention", true);
    f.message("109", Some("301"), "201", "401", "<@900> duplicate content", true);
    let seq = f.message("110", None, "202", "401", "chausar allow review", false);
    f.wait_cursor(seq).await;
    assert_eq!(f.count("SELECT count(*) FROM inbox_messages"), 1);
    let dm = f.grant(None).await;
    f.decide(&dm, json!({"action":"approve","agent_id":"dm-reviewer"})).await.unwrap();
    let seq = f.message("111", None, "202", "401", "allowed direct", false);
    f.wait_cursor(seq).await;
    testkit::eventually("two scoped reviews", || {
        f.count("SELECT count(*) FROM discord_fixture_reviews") == 2
    })
    .await;
    let reviews = f.read(|db| {
        let mut q =
            db.prepare("SELECT body FROM discord_fixture_reviews ORDER BY json_extract(body,'$.agent_id')")?;
        Ok(q.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?)
    });
    let direct: Value = serde_json::from_str(&reviews[0]).unwrap();
    let guild: Value = serde_json::from_str(&reviews[1]).unwrap();
    assert_eq!(direct["agent_id"], "dm-reviewer");
    assert_eq!(direct["context"]["text"], "allowed direct");
    assert_eq!(direct["context"]["files"], json!([{"name":"sample.txt","mime":"text/plain","size":10}]));
    assert_eq!(guild["agent_id"], "guild-reviewer");
    assert_eq!(guild["context"]["text"], "allowed mention");
    assert_eq!(f.count("SELECT count(*) FROM inbox_threads WHERE group_chat=1"), 1);
    assert_eq!(f.count("SELECT count(*) FROM inbox_threads WHERE group_chat=0"), 1);
    assert_eq!(f.count("SELECT count(*) FROM events WHERE topic='inbox' AND kind='received'"), 0);
    assert_eq!(
        f.count("SELECT count(*) FROM jobs WHERE kind='inbox.discord_review' AND payload LIKE '%allowed %'"),
        0
    );
    let grant = f.grant(Some("301")).await;
    let seq = f.message("112", Some("301"), "201", "401", "<@900> race review", true);
    f.wait_cursor(seq).await;
    tokio::time::timeout(Duration::from_secs(15), f.pause.reached.notified()).await.unwrap();
    f.decide(&grant, json!({"action":"revoke"})).await.unwrap();
    f.pause.release.notify_one();
    tokio::time::timeout(Duration::from_secs(15), f.pause.rejected.notified()).await.unwrap();
    f.message("113", Some("301"), "201", "401", "<@900> after owner revoke", true);
    f.message("114", None, "202", "401", "chausar stop", false);
    let seq = f.message("115", None, "202", "401", "after sender revoke", false);
    f.wait_cursor(seq).await;
    assert_eq!(f.count("SELECT count(*) FROM inbox_messages"), 3);
    assert_eq!(f.count("SELECT count(*) FROM discord_fixture_reviews"), 2);
    assert!(f.bot().await["grants"].as_array().unwrap().is_empty());
    f.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_gateway_guild_removal_ends_only_that_guilds_access() {
    let f = Fixture::new().await;
    f.enable().await;
    f.message("101", Some("301"), "201", "401", "<@900> chausar allow review", true);
    let seq = f.message("102", Some("302"), "202", "401", "<@900> chausar allow review", true);
    f.wait_cursor(seq).await;
    for guild in ["301", "302"] {
        f.decide(&f.grant(Some(guild)).await, json!({"action":"approve","agent_id":"guild-reviewer"}))
            .await
            .unwrap();
    }
    f.event("GUILD_DELETE", json!({"id":"302","unavailable":true}));
    f.event("GUILD_DELETE", json!({"id":"301"}));
    f.message("103", Some("301"), "201", "401", "<@900> removed guild", true);
    let seq = f.message("104", Some("302"), "202", "401", "<@900> other guild still approved", true);
    f.wait_cursor(seq).await;
    assert_eq!(f.count("SELECT count(*) FROM inbox_messages"), 1);
    assert_eq!(f.bot().await["grants"].as_array().unwrap().len(), 1);
    assert_eq!(f.grant(Some("302")).await["agent_id"], "guild-reviewer");
    f.k.shutdown().await;
}

const ACTIVE: &str =
    "SELECT count(*) FROM jobs WHERE kind='connect.poll' AND state IN ('queued','running','waiting')";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn enabling_replaces_a_stopped_poll_before_the_runner_settles_it() {
    use chausar_kernel::NewJob;
    use chausar_kernel::job::{self, JobEvent, JobMachine, JobState};

    let f = Fixture::new().await;
    assert_eq!(f.count("SELECT count(*) FROM jobs WHERE kind='connect.poll'"), 0);

    // Recreate a no-channel job from before the upgrade, held exactly between
    // the adapter returning None and the runner recording Done.
    let old =
        f.c.write(|tx| {
            let key = format!("poll:{}", f.connection);
            let id = tx.enqueue(
                NewJob::new(f.c.workspace()?, "connect.poll", json!({"connection_id":f.connection}))
                    .dedupe(&key)
                    .lane(&key),
            )?;
            tx.advance::<JobMachine>(&id, JobEvent::Claim, None)?;
            Ok(id)
        })
        .unwrap();
    let hub = common::hub(&f.k);
    let row = f.read(|db| connection::get(db, f.c.workspace()?, &f.connection));
    let conn = hub.conn(&f.c, row).unwrap();
    assert!(hub.connector("discord").unwrap().0.poll(&conn, None).await.unwrap().is_none());

    f.set_mode(true).await;
    assert_eq!(f.read(|db| job::get(db, &old)).state, JobState::Cancelled);
    f.set_mode(true).await;
    chausar_connect::poll::schedule_all(&f.k).unwrap();
    assert_eq!(f.count(ACTIVE), 1);
    testkit::eventually("Gateway without advancing the clock", || {
        f.read(|db| connection::cursor(db, &f.connection)).is_some_and(|v| v["session"]["seq"] == 1)
    })
    .await;
    assert_eq!(f.k.now(), testkit::START);
    assert_eq!(f.gateway.events.receiver_count(), 1);
    f.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disabling_closes_the_gateway_and_discards_its_uncommitted_batch() {
    let f = Fixture::new().await;
    f.set_mode(true).await;
    testkit::eventually("first Gateway", || f.gateway.events.receiver_count() == 1).await;
    f.message("101", None, "202", "401", "chausar allow review", false);
    f.set_mode(false).await;
    assert_eq!(f.count(ACTIVE), 0);
    f.set_mode(true).await;
    testkit::eventually("new Gateway", || {
        f.read(|db| connection::cursor(db, &f.connection)).is_some_and(|v| v["session"]["seq"] == 1)
    })
    .await;
    assert_eq!(f.count(ACTIVE), 1);
    assert_eq!(f.gateway.events.receiver_count(), 1);
    assert!(f.bot().await["grants"].as_array().unwrap().is_empty());
    f.set_mode(false).await;
    chausar_connect::poll::schedule_all(&f.k).unwrap();
    testkit::eventually("Gateway closed", || f.gateway.events.receiver_count() == 0).await;
    assert_eq!(f.count(ACTIVE), 0);
    assert!(f.read(|db| connection::cursor(db, &f.connection)).is_none());
    f.k.shutdown().await;
}
