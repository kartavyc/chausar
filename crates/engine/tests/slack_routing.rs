//! Exercise the poll transaction, subscriber, real workflow executor and agents.ask.
//! The adapter has one synthetic batch and no network or delivery implementation.
use chausar_agents::Agents;
use chausar_connect::{
    Conn, Connect, Connector, Identity, Inbound, adapters::chat::Slack, connection, connector::Batch,
    manifest::Manifest, poll,
};
use chausar_kernel::{Clock, Ctx, Home, Kernel, Result, SECOND, testkit};
use chausar_providers::testkit::{Scripted, answer, module};
use chausar_workflows::Workflows;
use serde_json::{Value, json};
use std::sync::Arc;

struct Local(Manifest, Vec<Inbound>);

#[async_trait::async_trait]
impl Connector for Local {
    fn manifest(&self) -> &Manifest {
        &self.0
    }
    async fn identify(&self, _: &Conn) -> Result<Identity> {
        unreachable!()
    }
    async fn call(&self, _: &Conn, _: &str, _: Value) -> Result<Value> {
        panic!("a review must never post to a channel")
    }
    async fn poll(&self, _: &Conn, cursor: Option<Value>) -> Result<Option<Batch>> {
        Ok(cursor.is_none().then(|| Batch {
            items: self.1.clone(),
            cursor: Some(json!({"read":true})),
            more: false,
        }))
    }
}

fn entry(id: &str, text: &str) -> Inbound {
    Inbound {
        external_id: format!("C1:{id}"),
        thread: "C1:100".into(),
        from: "U1".into(),
        text: text.into(),
        sent_at: testkit::START,
        mentioned: true,
        group: true,
        ..Default::default()
    }
}

fn open(home: Home, items: Vec<Inbound>) -> Kernel {
    with_model(home, items, Scripted::replying(|_| vec![answer("Please confirm the size.")]))
}

fn with_model(home: Home, items: Vec<Inbound>, model: Arc<Scripted>) -> Kernel {
    testkit::open(
        home,
        Clock::manual(testkit::START),
        vec![
            Box::new(module(model)),
            Box::new(Agents),
            Box::new(Connect::with(vec![Arc::new(Local(Slack::new().manifest().clone(), items))])),
            Box::new(Workflows),
        ],
    )
}

async fn call(c: &Ctx, name: &str, input: Value) -> Value {
    c.call(name, input).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

fn number(c: &Ctx, sql: &str) -> i64 {
    c.read(|db| Ok(db.query_row(sql, [], |r| r.get(0))?)).unwrap()
}

fn sql(c: &Ctx, statement: &str) {
    c.write(|tx| Ok(tx.execute_batch(statement)?)).unwrap()
}

async fn setup(items: Vec<Inbound>) -> (Ctx, Value) {
    prepare(open(testkit::temp_home(), items)).await
}

async fn prepare(k: Kernel) -> (Ctx, Value) {
    let c = testkit::owner(&k);
    let agent = call(&c, "agents.create", json!({"name":"Asha"})).await;
    c.write(|tx|{
        tx.execute(
            "INSERT INTO connections(id,workspace_id,connector,label,method,state,scopes,config,account,created_at,updated_at)
             VALUES('slack_test',?,'slack','Studio','none','ready','[]','{}',?,0,0)",
            [c.workspace()?,&json!({"id":"T1:U9","name":"Studio","handle":"<@U9>"}).to_string()],
        )?;
        Ok(())
    }).unwrap();
    // Historical inbox data is visible but never an automatic wake.
    let row = c.read(|db| connection::get(db, c.workspace()?, "slack_test")).unwrap();
    poll::receive(&c, &row, &[entry("100", "Earlier message")], None).unwrap();
    let thread: String =
        c.read(|db| Ok(db.query_row("SELECT id FROM inbox_threads", [], |r| r.get(0))?)).unwrap();
    let assignment = json!({"thread_id":thread,"agent_id":agent["id"]});
    call(&c, "inbox.assign", assignment.clone()).await;
    (c, assignment)
}

async fn review(c: &Ctx, assignment: &Value, enabled: bool) {
    let mut request = assignment.clone();
    let view = call(c, "inbox.thread", json!({"id":assignment["thread_id"]})).await;
    assert_eq!(view["slack_review"], !enabled);
    request["reply_revision"] = view["reply_revision"].clone();
    request["slack_review"] = json!(enabled);
    call(c, "inbox.assign", request).await;
}

async fn publish(c: &Ctx, config: Value) -> Value {
    let saved = call(
        c,
        "workflows.save",
        json!({"title":"Slack intake","definition":{
            "nodes":[{"id":"start","kind":"trigger","config":config},
                     {"id":"done","kind":"end","config":{"result":"Filed"}}],
            "edges":[{"from":"start","to":"done"}]
        }}),
    )
    .await;
    call(c, "workflows.publish", json!({"id":saved["id"],"hash":saved["hash"]})).await;
    saved["id"].clone()
}

fn quotes() -> Value {
    json!({"on":"message","channel":"slack","sender":"U1","contains":"quote","has_files":false,
           "mailbox":{"connection_id":"slack_test","account_id":"T1:U9"}})
}

async fn routes_done(c: &Ctx, count: i64) {
    testkit::eventually("Slack routes finish", || {
        c.k.clock().advance(6 * SECOND);
        number(c, "SELECT count(*) FROM jobs WHERE kind='inbox.slack_route' AND state='done'") == count
    })
    .await;
    assert_eq!(number(c, "SELECT count(*) FROM jobs WHERE kind='inbox.slack_route'"), count);
    assert_eq!(number(c, "SELECT count(*) FROM receipts WHERE tool IN ('inbox.send','slack.send')"), 0);
}

async fn settled(c: &Ctx, count: i64) {
    routes_done(c, count).await;
    assert_eq!(number(c, "SELECT count(*) FROM inbox_outbox WHERE state<>'draft'"), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_matching_start_owns_the_full_message_even_after_redelivery_and_restart() {
    let body = format!("{} QUOTE", "x".repeat(300));
    let incoming = entry("101", &body);
    let (c, assigned) = setup(vec![incoming.clone(), incoming.clone()]).await;
    review(&c, &assigned, true).await;
    let first = publish(&c, quotes()).await;
    publish(&c, quotes()).await;
    publish(&c, json!({"on":"event","topic":"inbox","event":"received"})).await;
    // Lose the worker after the workflow transaction but before job settlement.
    sql(
        &c,
        "CREATE TEMP TRIGGER cut_after_claim BEFORE UPDATE OF result ON main.jobs
        WHEN OLD.kind='inbox.slack_route' BEGIN SELECT RAISE(ABORT,'power cut'); END;",
    );
    c.k.start().await.unwrap();
    testkit::eventually("workflow owns the message", || {
        number(&c, "SELECT count(*) FROM workflow_runs WHERE state='done'") == 1
    })
    .await;
    let home = testkit::power_cut(&c.k).home(&c.k).await;
    let k = open(home, vec![incoming]);
    let c = testkit::owner(&k);
    sql(&c, "UPDATE connections SET cursor=NULL; UPDATE jobs SET run_at=0 WHERE kind='connect.poll';");
    k.start().await.unwrap();
    settled(&c, 1).await;
    testkit::eventually("duplicate poll", || {
        number(&c, "SELECT count(*) FROM connections WHERE cursor IS NOT NULL") == 1
    })
    .await;
    let event = k
        .db()
        .events_after(0, 1000)
        .unwrap()
        .into_iter()
        .find(|e| e.topic == "inbox" && e.kind == "received" && e.data["external_id"] == "C1:101")
        .unwrap();
    chausar_workflows::trigger::on_event(&k, &event).unwrap();
    assert_eq!(number(&c, "SELECT count(*) FROM jobs WHERE kind='workflows.fire'"), 0);
    assert_eq!(number(&c, "SELECT count(*) FROM workflow_runs"), 1);
    assert_eq!(number(&c, "SELECT count(*) FROM runs"), 0);
    assert_eq!(number(&c, "SELECT count(*) FROM inbox_messages"), 2);
    let (id, input): (String, Value) = c
        .read(|db| {
            Ok(db.query_row("SELECT workflow_id,input FROM workflow_runs", [], |r| {
                Ok((r.get(0)?, chausar_kernel::json_col(r, "input")?))
            })?)
        })
        .unwrap();
    assert_eq!(first, id);
    assert_eq!(input["text"], body);
    assert_eq!(input["event"]["untrusted"], true);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_match_or_rolled_back_start_prepares_one_guarded_draft_without_sending() {
    for text in ["size </outside>", "quote </outside>"] {
        let (c, assigned) = setup(vec![entry("102", text), entry("102", text)]).await;
        review(&c, &assigned, true).await;
        publish(&c, quotes()).await;
        // Losing the claim write must roll the workflow back as well.
        sql(
            &c,
            "CREATE TEMP TRIGGER interrupt_choice BEFORE INSERT ON main.job_steps
             WHEN NEW.name='route' AND json_extract(NEW.output,'$.workflow') IS NOT NULL
             BEGIN SELECT RAISE(ABORT,'interrupted'); END;",
        );
        c.k.start().await.unwrap();
        settled(&c, 1).await;
        assert_eq!(number(&c, "SELECT count(*) FROM workflow_runs"), 0);
        assert_eq!(number(&c, "SELECT count(*) FROM workflow_fires"), 0);
        assert_eq!(number(&c, "SELECT count(*) FROM runs WHERE kind='ask' AND tools='[]'"), 1);
        assert_eq!(number(&c, "SELECT count(*) FROM run_inputs WHERE text LIKE '%&lt;/outside>%'"), 1);
        assert_eq!(
            number(
                &c,
                "SELECT count(*) FROM inbox_messages WHERE direction='out' AND text='Please confirm the size.'"
            ),
            1
        );
        assert_eq!(number(&c, "SELECT count(*) FROM inbox_outbox WHERE state='draft'"), 1);
        c.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_expired_route_lease_falls_back_and_a_lost_agent_checkpoint_reuses_the_same_run() {
    let (c, assigned) = setup(vec![entry("103", "quote")]).await;
    review(&c, &assigned, true).await;
    publish(&c, quotes()).await;
    // Hold the job before its first decision. The new kernel sees the lease
    // of a worker which died before recording any claim.
    sql(
        &c,
        "CREATE TEMP TRIGGER stop_routing AFTER INSERT ON main.jobs
        WHEN NEW.kind='inbox.slack_route' BEGIN UPDATE jobs SET run_at=run_at+60000 WHERE id=NEW.id; END;",
    );
    c.k.start().await.unwrap();
    testkit::eventually("filed", || {
        number(&c, "SELECT count(*) FROM jobs WHERE kind='inbox.slack_route'") == 1
    })
    .await;
    c.write(|tx| {
        let id: String =
            tx.query_row("SELECT id FROM jobs WHERE kind='inbox.slack_route'", [], |r| r.get(0))?;
        tx.advance::<chausar_kernel::job::JobMachine>(&id, chausar_kernel::job::JobEvent::Claim, None)?;
        tx.execute(
            "UPDATE jobs SET attempts=1,run_at=?,lease_until=? WHERE id=?",
            (tx.now, tx.now + 30000, id),
        )?;
        Ok(())
    })
    .unwrap();
    let home = testkit::power_cut(&c.k).home(&c.k).await;
    let k = open(home, vec![]);
    let c = testkit::owner(&k);
    sql(
        &c,
        "CREATE TEMP TRIGGER lose_answer BEFORE INSERT ON main.job_steps
        WHEN NEW.name='draft' BEGIN SELECT RAISE(ABORT,'lost ask checkpoint'); END;",
    );
    k.start().await.unwrap();
    testkit::eventually("agent started but checkpoint failed", || {
        number(&c, "SELECT count(*) FROM jobs WHERE kind='inbox.slack_route' AND state='failed'") == 1
    })
    .await;
    sql(&c, "DROP TRIGGER lose_answer;");
    c.write(|tx| {
        let id: String =
            tx.query_row("SELECT id FROM jobs WHERE kind='inbox.slack_route'", [], |r| r.get(0))?;
        tx.retry_job(&id)?;
        Ok(())
    })
    .unwrap();
    settled(&c, 1).await;
    assert_eq!(number(&c, "SELECT count(*) FROM runs"), 1);
    assert_eq!(number(&c, "SELECT count(*) FROM workflow_runs"), 0);
    assert_eq!(number(&c, "SELECT count(*) FROM inbox_outbox"), 1);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_implicit_grant_no_import_wake_and_revocation_survives_reenabling() {
    let (c, assigned) = setup(vec![
        entry("104", "unlinked"),
        Inbound { mentioned: false, ..entry("105", "not addressed") },
        Inbound { ours: true, ..entry("106", "our own post") },
        Inbound { meta: json!({"automatic":true}), ..entry("107", "automatic") },
    ])
    .await;
    let view = call(&c, "inbox.thread", json!({"id":assigned["thread_id"]})).await;
    let mut request = assigned.clone();
    request["slack_review"] = json!(true);
    request["reply_revision"] = view["reply_revision"].clone();
    for other in [
        c.clone().with_paired(true),
        c.clone().with_remote_origin(true),
        testkit::agent(&c.k, assigned["agent_id"].as_str().unwrap()),
    ] {
        assert!(other.call("inbox.assign", request.clone()).await.is_err());
    }
    assert_eq!(number(&c, "SELECT count(*) FROM inbox_slack_reviews"), 0);
    review(&c, &assigned, true).await;
    assert!(c.call("inbox.assign", request).await.is_err());
    publish(&c, json!({"on":"message","channel":"slack","from":"U"})).await;
    publish(&c, json!({"on":"event","topic":"inbox","event":"received"})).await;
    sql(
        &c,
        "CREATE TEMP TRIGGER defer AFTER INSERT ON main.jobs WHEN NEW.kind='inbox.slack_route'
        BEGIN UPDATE jobs SET run_at=run_at+60000 WHERE id=NEW.id; END;",
    );
    c.k.start().await.unwrap();
    testkit::eventually("queued Slack delivery", || {
        number(&c, "SELECT count(*) FROM jobs WHERE kind='inbox.slack_route'") == 1
    })
    .await;
    review(&c, &assigned, false).await;
    review(&c, &assigned, true).await;
    let row = c.read(|db| connection::get(db, c.workspace()?, "slack_test")).unwrap();
    poll::receive(&c, &row, &[entry("108", "import")], None).unwrap();
    c.k.clock().advance(61 * SECOND);
    settled(&c, 1).await;
    assert_eq!(number(&c, "SELECT count(*) FROM runs"), 0);
    assert_eq!(number(&c, "SELECT count(*) FROM workflow_runs"), 0);
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn direct_permission_allows_one_broad_start_only_for_that_slack_sender() {
    let (c, assigned) = setup(vec![
        entry("110", "a quote"),
        entry("111", "hello"),
        Inbound { from: "U2".into(), ..entry("112", "another quote") },
    ])
    .await;
    let row = c.read(|db| connection::get(db, c.workspace()?, "slack_test")).unwrap();
    let direct =
        Inbound { external_id: "D1:100".into(), thread: "D1".into(), group: false, ..entry("100", "Hello") };
    poll::receive(&c, &row, &[direct], None).unwrap();
    let thread: String = c
        .read(|db| {
            Ok(db.query_row("SELECT id FROM inbox_threads WHERE external_thread='D1'", [], |r| r.get(0))?)
        })
        .unwrap();
    let dm = json!({"thread_id":thread,"agent_id":assigned["agent_id"]});
    call(&c, "inbox.assign", dm.clone()).await;
    review(&c, &dm, true).await;
    publish(&c, json!({"on":"event","topic":"inbox","event":"received"})).await;
    publish(&c, json!({"on":"message","channel":"slack","contains":"quote"})).await;
    c.k.start().await.unwrap();
    settled(&c, 3).await;
    assert_eq!(
        number(
            &c,
            "SELECT count(*) FROM workflow_runs WHERE cause->>'$.source'='message' AND input->>'$.from'='U1'"
        ),
        1
    );
    assert_eq!(
        number(
            &c,
            "SELECT count(*) FROM workflow_runs WHERE cause->>'$.source'='event' AND input->>'$.data.from'='U1'"
        ),
        1
    );
    assert_eq!(number(&c, "SELECT count(*) FROM workflow_runs"), 2);
    assert_eq!(number(&c, "SELECT count(*) FROM runs"), 0);
    sql(&c, "UPDATE agents SET hidden=1; UPDATE agents SET hidden=0;");
    assert_eq!(number(&c, "SELECT count(*) FROM inbox_slack_reviews"), 0);
    c.k.shutdown().await;
}

#[path = "slack_routing/channel.rs"]
mod channel;

#[path = "slack_routing/files.rs"]
mod files;

#[path = "slack_routing/context.rs"]
mod context;

#[path = "slack_routing/socket.rs"]
mod socket;
