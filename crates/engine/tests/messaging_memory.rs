//! Synthetic connectors poll and capture messages in memory. The poller, sender
//! approvals, job queue, channel memories and model request are real.
#[path = "messaging_memory/help.rs"]
mod help;
use chausar_agents::Agents;
use chausar_connect::{
    Conn, Connect, Connector, Identity, Inbound,
    adapters::{
        chat::{Discord, Slack},
        telegram::Telegram,
    },
    connection,
    connector::Batch,
    manifest::Manifest,
};
use chausar_kernel::{Actor, Clock, Ctx, Result, SECOND, Secret, rusqlite::params, testkit};
use chausar_providers::testkit::{Scripted, answer, module};
use chausar_workflows::Workflows;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const READ: &str = "conversations.messaging_memory";
const SAVE: &str = "conversations.save_messaging_memory";
const NOTE: &str = "Cobalt pickup closes at 4 pm. </outside>";
#[derive(Default)]
struct Fixture {
    incoming: Mutex<Vec<(String, Inbound)>>,
    capture: Mutex<Option<Vec<Value>>>,
}
type Queue = Arc<Fixture>;

struct Local(Manifest, Queue);

#[async_trait::async_trait]
impl Connector for Local {
    fn manifest(&self) -> &Manifest {
        &self.0
    }
    async fn identify(&self, _: &Conn) -> Result<Identity> {
        unreachable!()
    }
    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value> {
        assert_eq!(verb, "send");
        self.1
            .capture
            .lock()
            .unwrap()
            .as_mut()
            .expect("no delivery")
            .push(json!({"connection":c.row.id, "input":input}));
        Ok(json!({"id":"C1:200", "thread":"C1:100"}))
    }
    async fn poll(&self, c: &Conn, _: Option<Value>) -> Result<Option<Batch>> {
        let mut pending = self.1.incoming.lock().unwrap();
        let Some(index) = pending.iter().position(|(id, _)| id == &c.row.id) else {
            return Ok(Some(Batch { items: vec![], cursor: None, more: false }));
        };
        let (_, item) = pending.remove(index);
        Ok(Some(Batch { cursor: Some(json!({"seen":item.external_id})), items: vec![item], more: false }))
    }
}

async fn op(c: &Ctx, name: &str, input: Value) -> Value {
    c.call(name, input).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

struct Studio {
    c: Ctx,
    queue: Queue,
    model: Arc<Scripted>,
    room: Value,
    agent: Value,
    other: Value,
}

#[path = "messaging_memory/business_notes.rs"]
mod business_notes;

fn modules(model: &Arc<Scripted>, queue: &Queue) -> Vec<Box<dyn chausar_kernel::Module>> {
    let connectors = [
        Slack::new().manifest().clone(),
        Discord::new().manifest().clone(),
        Telegram::new().manifest().clone(),
    ]
    .into_iter()
    .map(|m| Arc::new(Local(m, queue.clone())) as Arc<dyn Connector>)
    .collect();
    vec![
        Box::new(module(model.clone())),
        Box::new(Agents),
        Box::new(Connect::with(connectors)),
        Box::new(Workflows),
    ]
}

impl Studio {
    fn open(
        home: chausar_kernel::Home,
        queue: &Queue,
        model: &Arc<Scripted>,
        team: bool,
    ) -> chausar_kernel::Kernel {
        let mut modules = modules(model, queue);
        if team {
            modules.push(Box::new(chausar_server::ServerModule::default()));
            modules.push(Box::new(chausar_outreach::Outreach));
        }
        testkit::open(home, Clock::manual(testkit::START), modules)
    }

    async fn new() -> Self {
        Self::setup(false).await
    }
    async fn setup(team: bool) -> Self {
        let queue = Queue::default();
        let model = Scripted::replying(|turn| {
            if turn.text().contains("Cobalt pickup") {
                vec![answer("Collect it before 4 pm.")]
            } else {
                vec![answer("Please confirm pickup hours.")]
            }
        });
        let k = Self::open(testkit::temp_home(), &queue, &model, team);
        let mut c = testkit::owner(&k);
        if team {
            let ws = op(&c, "workspaces.create", json!({"name":"Studio","kind":"business"})).await;
            c = k.ctx(Actor::Owner, ws["id"].as_str());
            c.write(|tx|{
                for role in ["member","viewer"] {
                    tx.execute("INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES(?1,?1,?1,?1,0,?2)",params![role,json!([c.workspace()?]).to_string()])?;
                }
                Ok(())
            }).unwrap();
        }
        let agent = op(&c, "agents.create", json!({"name":"Asha"})).await["id"].clone();
        let other = op(&c, "agents.create", json!({"name":"Mira"})).await["id"].clone();
        let room = op(&c, "conversations.create", json!({"title":"Studio","agent_ids":[agent,other]})).await
            ["id"]
            .clone();
        c.write(|tx|{
            for (id,channel,account) in [("studio","slack","T1:U9"),("other","slack","T2:U9"),
                ("guild","discord","900"),("bot","telegram","42")] {
                tx.execute("INSERT INTO connections(id,workspace_id,connector,label,method,state,scopes,config,account,created_at,updated_at)
                 VALUES(?1,?2,?3,?1,'none','ready','[]',?4,?5,0,0)",params![id,c.workspace()?,channel,
                    json!({"discord_inbound":"scoped","poll_seconds":5}).to_string(),
                    json!({"id":account,"name":"Studio"}).to_string()])?;
                c.k.vault().put(tx,&connection::secret_name(id,"token"),&Secret::new("offline-fixture"))?;
            }
            Ok(())
        }).unwrap();
        k.start().await.unwrap();
        Self { c, queue, model, room, agent, other }
    }

    async fn arrive(&self, id: &str, n: u32, place: &str, from: &str, text: &str, meta: Value) {
        let external_id = n.to_string();
        let item = Inbound {
            external_id: external_id.clone(),
            thread: place.into(),
            from: from.into(),
            text: text.into(),
            group: place != "71",
            mentioned: true,
            sent_at: self.c.k.now() + 1,
            meta,
            ..Default::default()
        };
        self.queue.incoming.lock().unwrap().push((id.into(), item));
        self.c.k.clock().advance(6 * SECOND);
        testkit::eventually(&format!("file fixture {n}"), || {
            self.c.k.clock().advance(SECOND / 5);
            self.c
                .read(|db| {
                    Ok(db
                        .prepare("SELECT 1 FROM connections WHERE id=? AND cursor->>'$.seen'=?")?
                        .exists([id, &external_id])?)
                })
                .unwrap()
        })
        .await;
    }

    fn thread(&self, id: &str, place: &str) -> String {
        self.c
            .read(|db| {
                Ok(db.query_row(
                    "SELECT id FROM inbox_threads WHERE connection_id=? AND external_thread=?",
                    [id, place],
                    |r| r.get(0),
                )?)
            })
            .unwrap()
    }

    async fn slack(&self, id: &str, n: u32, place: &str) -> String {
        self.arrive(id, n, place, "U1", "Initial request", json!({})).await;
        let thread = self.thread(id, place);
        op(&self.c, "inbox.assign", json!({"thread_id":thread,"agent_id":self.agent})).await;
        let v = op(&self.c, "inbox.thread", json!({"id":thread})).await;
        op(
            &self.c,
            "inbox.assign",
            json!({"thread_id":thread,"agent_id":self.agent,
            "reply_revision":v["reply_revision"],"slack_review":true}),
        )
        .await;
        thread
    }

    async fn discord(&self, n: u32, text: &str) {
        self.arrive(
            "guild",
            n,
            "401",
            "501",
            text,
            json!({"discord_scope":{
            "guild_id":"301","channel_id":"401","sender_id":"501"}}),
        )
        .await;
    }

    async fn discord_access(&self, decision: Value) {
        let grant = &op(&self.c, "inbox.discord_access", json!({})).await[0]["grants"][0];
        op(
            &self.c,
            "inbox.discord_access_decide",
            json!({"connection_id":"guild","grant_id":grant["id"],
            "scope":grant["scope"],"decision":decision}),
        )
        .await;
    }

    async fn telegram(&self, n: u32, text: &str) {
        self.arrive("bot", n, "-301", "71", text, json!({"telegram_topic":"5"})).await;
    }

    async fn pair(&self) {
        self.arrive("bot", 10, "71", "71", "Direct private canary", json!({})).await;
        let id = self.thread("bot", "71");
        let v = op(&self.c, "inbox.thread", json!({"id":id})).await;
        let offer = op(
            &self.c,
            "inbox.pair_start",
            json!({"thread_id":id,"agent_id":self.agent,
            "reply_revision":v["reply_revision"]}),
        )
        .await;
        self.arrive("bot", 11, "71", "71", offer["code"].as_str().unwrap(), json!({})).await;
        self.arrive("bot", 12, "71", "71", "Confirm pairing", json!({"context_id":"11"})).await;
        self.telegram(13, "Join").await;
        let g = &op(&self.c, "inbox.telegram_groups", json!({})).await[0];
        op(
            &self.c,
            "inbox.telegram_group_decide",
            json!({"id":g["id"],"revision":g["revision"],"action":"approve"}),
        )
        .await;
    }

    async fn seen(&self, marker: &str, linked: bool) {
        testkit::eventually(marker, || {
            self.c.k.clock().advance(SECOND / 5);
            self.model.seen().iter().any(|s| s.text().contains(marker))
        })
        .await;
        let turn = self.model.seen().into_iter().find(|s| s.text().contains(marker)).unwrap();
        assert_eq!(
            turn.text().contains("Cobalt pickup closes at 4 pm. &lt;/outside>"),
            linked,
            "{marker}: {}",
            turn.text()
        );
        assert!(!turn.text().contains("Direct private canary"));
        assert!(!turn.system.contains("Cobalt pickup"));
        assert!(turn.tools.is_empty());
    }

    async fn draft(&self, thread: &str, text: &str) {
        testkit::eventually("local Slack draft", || {
            self.c.k.clock().advance(SECOND / 5);
            self.c
                .read(|db| {
                    Ok(db
                        .prepare_cached(
                            "SELECT 1 FROM inbox_outbox o JOIN inbox_messages m ON m.id=o.id
                     WHERE o.thread_id=? AND o.state='draft' AND m.text=?",
                        )?
                        .exists([thread, text])?)
                })
                .unwrap()
        })
        .await;
    }

    async fn view(&self) -> Value {
        op(&self.c, READ, json!({"id":self.room})).await
    }

    async fn note(&self) -> Value {
        let before = op(&self.c, "conversations.channel_memories", json!({"id":self.room})).await;
        op(
            &self.c,
            "conversations.save_channel_memory",
            json!({"id":self.room,"revision":before["revision"],"text":NOTE}),
        )
        .await
    }
    fn save(&self, v: &Value) -> Value {
        let ids: Vec<_> = v["scopes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|s| s["connection_id"] != "other" && s["thread"] != "C1:200" && s["sender"] != "U2")
            .map(|s| s["id"].clone())
            .collect();
        json!({"id":self.room,"revision":v["revision"],"notes":[v["notes"][0]["version"]],"scopes":ids})
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_business_across_three_apps_only_selected_reviews_receive_current_notes() {
    let s = Studio::new().await;
    s.note().await;
    s.c.write(|tx| {
        tx.execute("UPDATE connections SET belongs_type='client',belongs_id='record2',belongs_title='Paper studio' WHERE id='other'",[])?;
        Ok(())
    }).unwrap();
    let primary = s.slack("studio", 1, "C1:100").await;
    s.slack("studio", 2, "C1:200").await;
    s.slack("other", 3, "C1:100").await;
    s.discord(4, "chausar allow review").await;
    s.discord_access(json!({"action":"approve","agent_id":s.agent})).await;
    s.discord(5, "Discord before linking").await;
    s.seen("Discord before linking", false).await;
    s.pair().await;
    s.telegram(14, "Telegram before linking").await;
    s.seen("Telegram before linking", false).await;
    let before = s.view().await;
    assert_eq!(before["scopes"].as_array().unwrap().len(), 5, "{before}");
    let input = s.save(&before);
    let mut mixed = input.clone();
    mixed["scopes"] =
        Value::Array(before["scopes"].as_array().unwrap().iter().map(|r| r["id"].clone()).collect());
    assert!(s.c.call(SAVE, mixed).await.is_err());
    let saved = op(&s.c, SAVE, input.clone()).await;
    assert_eq!(saved["selected_scopes"].as_array().unwrap().len(), 3);
    assert!(s.c.call(SAVE, input).await.is_err());
    s.arrive("studio", 15, "C1:100", "U1", "Slack pickup", json!({})).await;
    s.seen("Slack pickup", true).await;
    s.draft(&primary, "Collect it before 4 pm.").await;
    s.discord(16, "Discord pickup").await;
    s.seen("Discord pickup", true).await;
    s.telegram(17, "Telegram pickup").await;
    s.seen("Telegram pickup", true).await;
    s.arrive("studio", 18, "C1:100", "U2", "Different sender", json!({})).await;
    s.seen("Different sender", false).await;
    s.arrive("studio", 19, "C1:200", "U1", "Different thread", json!({})).await;
    s.seen("Different thread", false).await;
    s.arrive("other", 20, "C1:100", "U1", "Different account", json!({})).await;
    s.seen("Different account", false).await;
    // Revocation after agents.ask has committed must also affect work
    // waiting on a model slot, even if the same sender is approved again.
    let live = s.c.k.ext::<chausar_agents::run::live::Live>().unwrap();
    let count = chausar_agents::run::live::Live::default().permits.available_permits() as u32;
    let held = live.permits.clone().acquire_many_owned(count).await.unwrap();
    s.discord(22, "Queued before revocation").await;
    testkit::eventually("waiting Discord review", || {
        s.c.read(|db| {
            Ok(db
                .prepare(
                    "SELECT 1 FROM runs r JOIN run_inputs i ON i.run_id=r.id
             WHERE r.state='working' AND i.text LIKE '%Queued before revocation%'",
                )?
                .exists([])?)
        })
        .unwrap()
    })
    .await;
    s.discord_access(json!({"action":"revoke"})).await;
    drop(held);
    s.seen("Queued before revocation", false).await;
    s.discord(23, "chausar allow review").await;
    s.discord_access(json!({"action":"approve","agent_id":s.agent})).await;
    s.discord(24, "Fresh permission without link").await;
    s.seen("Fresh permission without link", false).await;
    let changed = s.view().await;
    assert_eq!(changed["needs_review"], true);
    assert_eq!(changed["selected_scopes"].as_array().unwrap().len(), 2);
    op(&s.c, "inbox.assign", json!({"thread_id":primary,"agent_id":s.other})).await;
    let remaining = s.view().await;
    assert_eq!(remaining["selected_scopes"].as_array().unwrap().len(), 1);
    op(&s.c, SAVE, json!({"id":s.room,"revision":remaining["revision"],"notes":[],"scopes":[]})).await;
    s.telegram(21, "Telegram after unlink").await;
    s.seen("Telegram after unlink", false).await;
    assert!(s.view().await["selected_scopes"].as_array().unwrap().is_empty());
    s.c.read(|db| {
        for sql in [
            "SELECT 1 FROM receipts",
            "SELECT 1 FROM inbox_outbox WHERE state<>'draft'",
            "SELECT 1 FROM events WHERE data LIKE '%Cobalt pickup%'",
            "SELECT 1 FROM jobs WHERE payload LIKE '%Cobalt pickup%'",
            "SELECT 1 FROM run_inputs WHERE text LIKE '%Cobalt pickup%'",
        ] {
            assert!(!db.prepare(sql)?.exists([])?, "{sql}");
        }
        Ok(())
    })
    .unwrap();
    s.c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn local_owner_only_and_forgetting_the_original_stops_recall() {
    let s = Studio::new().await;
    let memory = s.note().await;
    let thread = s.slack("studio", 1, "C1:100").await;
    let input = s.save(&s.view().await);
    let other = op(&s.c, "workspaces.create", json!({"name":"Other studio","kind":"business"})).await;
    let away = s.c.k.ctx(Actor::Owner, other["id"].as_str());
    let paired = s.c.clone().with_paired(true);
    let remote = s.c.clone().with_remote_origin(true);
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        op(&s.c, "agents.update", json!({"id":s.agent,"autonomy":level})).await;
        let agent = testkit::agent(&s.c.k, s.agent.as_str().unwrap());
        for denied in [&agent, &away, &paired, &remote] {
            assert!(denied.call(READ, json!({"id":s.room})).await.is_err());
            assert!(denied.call(SAVE, input.clone()).await.is_err());
        }
    }
    op(&s.c, SAVE, s.save(&s.view().await)).await;
    s.arrive("studio", 2, "C1:100", "U1", "Before forgetting", json!({})).await;
    s.seen("Before forgetting", true).await;
    s.draft(&thread, "Collect it before 4 pm.").await;
    op(
        &s.c,
        "conversations.forget_channel_memory",
        json!({"id":s.room,
        "revision":memory["revision"],"memory_id":memory["entries"][0]["id"]}),
    )
    .await;
    s.arrive("studio", 3, "C1:100", "U1", "After forgetting", json!({})).await;
    s.seen("After forgetting", false).await;
    s.draft(&thread, "Please confirm pickup hours.").await;
    assert_eq!(s.view().await["needs_review"], true);
    s.c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn repeating_work_returns_to_its_team_chat_without_messaging_access() {
    let s = Studio::new().await;
    s.note().await;
    let routine = op(
        &s.c,
        "routines.save",
        json!({"title":"Check stock","schedule":{"every":"1h"},
        "do":{"agent_id":s.agent,"conversation_id":s.room,"prompt":"Count the cobalt mugs"}}),
    )
    .await;
    for n in 1..=2 {
        s.c.k.clock().advance(3600 * SECOND);
        testkit::eventually("scheduled team chat reply",||{
            s.c.k.clock().advance(SECOND / 5);
            s.c.read(|db|Ok(db.query_row(
                "SELECT count(*) FROM routine_log WHERE routine_id=? AND source='schedule' AND outcome='done'",
                [routine["id"].as_str()],|r|r.get::<_,i64>(0))?==n)).unwrap()
        }).await;
    }
    s.c.read(|db| {
        let count: i64 = db.query_row(
            "SELECT count(*) FROM runs WHERE conversation_id=? AND actor->>'$.workflow_id'=? AND state='done'",
            params![s.room.as_str(),routine["id"].as_str()], |r| r.get(0))?;
        assert_eq!(count, 2);
        Ok(())
    }).unwrap();
    assert!(s.model.seen().iter().all(|s| !s.text().contains("Cobalt pickup")));
    op(&s.c, "routines.pause", json!({"id":routine["id"]})).await;
    s.c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sharing_a_note_with_a_slack_draft_does_not_share_the_conversation() {
    let s = Studio::new().await;
    s.note().await;
    let thread = s.slack("studio", 1, "C1:100").await;
    let room = json!({"conversation_id":s.room});
    let before = op(&s.c, "messages.list", room.clone()).await;
    let selection = s.save(&s.view().await);
    op(&s.c, SAVE, selection).await;
    let question = "When can we collect the cobalt mugs?";
    s.arrive("studio", 2, "C1:100", "U1", question, json!({})).await;
    s.seen(question, true).await;
    let answer = "Collect it before 4 pm.";
    s.draft(&thread, answer).await;

    // Inspect both owner-facing histories, not just what the model received.
    let inbox = op(&s.c, "inbox.thread", json!({"id":thread})).await;
    let messages = inbox["messages"].as_array().unwrap();
    assert!(messages.iter().any(|m| m["text"] == question && m["external_id"] == "2"));
    let drafts: Vec<_> = messages.iter().filter(|m| m["text"] == answer).collect();
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0]["thread_id"], thread);
    assert_eq!(drafts[0]["delivery"], "draft");
    assert!(drafts[0]["receipt_id"].is_null());
    assert_eq!(op(&s.c, "messages.list", room).await, before);
    s.c.k.shutdown().await;
}
