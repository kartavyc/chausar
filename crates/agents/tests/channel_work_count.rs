mod common;

use chausar_kernel::{Actor, Clock, Ctx, Role, new_id, testkit};
use chausar_providers::testkit::{Scripted, Step};
use common::{Desk, World, id, modules, text};
use rusqlite::params;
use serde_json::{Value, json};
use std::sync::Arc;

const COUNT: &str = "queued_channel_work";

async fn channel(d: &Desk, team: &[&str]) -> String {
    id(&d.ok("conversations.create", json!({"kind":"group","title":"Fixture team","agent_ids":team})).await)
}

async fn ask(c: &Ctx, chat: &str, agent: &str, words: &str) -> Value {
    c.call("messages.send", json!({"conversation_id":chat,"to":[agent],"text":words,"mode":"queue"}))
        .await
        .unwrap()
}

async fn count(c: &Ctx, agent: &str) -> Option<u64> {
    let rows = c.call("agents.list", json!({"include_archived":true})).await.unwrap();
    rows.as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == agent)
        .and_then(|row| row.get(COUNT))
        .map(|count| count.as_u64().unwrap())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn channel_capacity_counts_messages_and_assignments_as_the_queue_changes() {
    let d = Desk::new(Scripted::replying(|_| vec![Step::Hang])).await;
    let c = d.owner();
    let (lead, helper) = (d.agent("Fixture lead").await, d.agent("Fixture helper").await);
    let chat = channel(&d, &[&lead, &helper]).await;
    let discussion =
        id(&d.ok("conversations.discuss", json!({"channel_id":chat,"title":"Paper samples"})).await);
    let active = text(&ask(&c, &chat, &lead, "Review the first sample").await, "run_id");
    d.until(&active, "working").await;

    let pending = ask(&c, &chat, &helper, "Check the paper weight").await;
    let pending_id = text(&pending, "message_id");
    assert_eq!(pending["delivery"], "queued");
    let direct = id(&d.ok("conversations.create", json!({"kind":"direct","agent_ids":[helper]})).await);
    let one_to_one = text(&ask(&c, &direct, &helper, "Compare two samples").await, "run_id");
    d.until(&one_to_one, "working").await;
    assert_eq!(ask(&c, &direct, &helper, "Find the spare sample").await["delivery"], "queued");
    assert_eq!(count(&c, &helper).await, Some(1));
    assert_eq!(count(&c, &lead).await, None);

    let before = id(&d.ok("tasks.create", json!({"title":"Find the sample sheet"})).await);
    let task = d
        .ok(
            "tasks.create",
            json!({"title":"Compare colours","agent_id":helper,
        "depends_on":[before],"about":{"type":"conversation","id":discussion}}),
        )
        .await;
    assert_eq!(task["state"], "waiting");
    assert_eq!(count(&c, &helper).await, Some(1));
    let task_id = id(&task);
    d.ok("tasks.update", json!({"id":before,"event":"finish"})).await;
    let started = d.ok("tasks.get", json!({"id":task_id})).await;
    let queued_run = text(&started, "run_id");
    assert_eq!(d.run(&queued_run).await["state"], "queued");
    assert_eq!(count(&c, &helper).await, Some(2));
    let extra_need = id(&d.ok("tasks.create", json!({"title":"Check the ink supply"})).await);
    d.ok("tasks.update", json!({"id":task_id,"depends_on":[extra_need]})).await;
    assert_eq!(count(&c, &helper).await, Some(1));
    d.ok("tasks.update", json!({"id":task_id,"depends_on":[]})).await;
    assert_eq!(count(&c, &helper).await, Some(2));
    d.ok("tasks.update", json!({"id":task_id,"event":"cancel"})).await;
    assert_eq!(d.run(&queued_run).await["state"], "stopped");
    assert_eq!(count(&c, &helper).await, Some(1));

    let discussion_item = ask(&c, &discussion, &helper, "Count the sheets").await;
    assert_eq!(discussion_item["delivery"], "queued");
    assert_eq!(count(&c, &helper).await, Some(2));
    d.ok("conversations.archive", json!({"id":discussion})).await;
    assert_eq!(count(&c, &helper).await, Some(1));
    d.ok("messages.queue_hold", json!({"id":pending_id})).await;
    assert_eq!(count(&c, &helper).await, None);
    d.ok("messages.queue_release", json!({"id":pending_id})).await;
    assert_eq!(count(&c, &helper).await, Some(1));
    d.ok("runs.stop", json!({"id":active})).await;
    assert_eq!(d.ok("messages.queue", json!({"conversation_id":chat})).await[0]["state"], "after_stop");
    assert_eq!(count(&c, &helper).await, None);
    d.ok("messages.queue_continue", json!({"id":pending_id})).await;
    assert_eq!(d.ok("messages.queue", json!({"conversation_id":chat})).await, json!([]));
    let resumed = d.ok("runs.list", json!({"conversation_id":chat,"agent_id":helper})).await;
    d.until(&id(&resumed[0]), "working").await;
    assert_eq!(count(&c, &helper).await, None);
}

fn paired(d: &Desk, ws: &str, role: Role) -> (String, Ctx) {
    let device = new_id("dev");
    d.k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
             VALUES (?1,'Fixture device',?2,?1,0,?3)",
                params![device, chausar_kernel::enum_str(&role)?, json!([ws]).to_string()],
            )?;
            Ok(())
        })
        .unwrap();
    let ctx =
        d.k.ctx(Actor::Person { device_id: device.clone(), role }, Some(ws)).with_device(Some(&device), true);
    (device, ctx)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn only_current_writers_count_work_in_channels_they_can_use() {
    let (home, clock, world) =
        (testkit::temp_home(), Clock::manual(testkit::START), Arc::new(World::default()));
    let brain = Scripted::replying(|_| vec![Step::Hang]);
    let mut all = modules(&brain, &world);
    all.push(Box::<chausar_server::ServerModule>::default());
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.unwrap();
    let d = Desk { k, home, clock, brain, world };
    let c = d.owner();
    let ws = c.workspace().unwrap();
    let (lead, helper, other) =
        (d.agent("Fixture lead").await, d.agent("Fixture helper").await, d.agent("Fixture guest").await);
    let visible = channel(&d, &[&lead, &helper]).await;
    let hidden = channel(&d, &[&other, &helper]).await;
    for (chat, who) in [(&visible, &lead), (&hidden, &other)] {
        let active = text(&ask(&c, chat, who, "Check a sample").await, "run_id");
        d.until(&active, "working").await;
        assert_eq!(ask(&c, chat, &helper, "Review the next sample").await["delivery"], "queued");
    }
    let (device, member) = paired(&d, ws, Role::Member);
    let (_, viewer) = paired(&d, ws, Role::Viewer);
    assert_eq!(count(&c, &helper).await, Some(2));
    assert_eq!(count(&member, &helper).await, Some(2));
    assert_eq!(count(&viewer, &helper).await, None);
    let active = d.ok("runs.list", json!({"conversation_id":visible,"agent_id":lead,"open":true})).await;
    let agent = d.k.ctx(Actor::Agent { agent_id: lead.clone(), run_id: id(&active[0]) }, Some(ws));
    assert_eq!(count(&agent, &helper).await, None);

    d.ok(
        "devices.set_agents",
        json!({"id":device,"workspace_id":ws,"agents":{(&lead):"chat",(&helper):"chat"}}),
    )
    .await;
    assert_eq!(count(&member, &helper).await, Some(1));
    let stale = ask(&member, &visible, &helper, "Queue the paired request").await;
    assert_eq!(stale["delivery"], "queued");
    assert_eq!(count(&c, &helper).await, Some(3));
    d.ok(
        "devices.set_agents",
        json!({"id":device,"workspace_id":ws,"agents":{(&lead):"chat",(&helper):"view"}}),
    )
    .await;
    assert_eq!(count(&c, &helper).await, Some(2));
    assert_eq!(count(&member, &helper).await, None);

    let elsewhere =
        id(&d.ok("workspaces.create", json!({"name":"Separate fixture workspace","kind":"business"})).await);
    d.ok("devices.set_workspaces", json!({"id":device,"workspaces":[elsewhere]})).await;
    assert!(member.call("agents.list", json!({})).await.is_err());
    assert_eq!(count(&c, &helper).await, Some(2));
}
