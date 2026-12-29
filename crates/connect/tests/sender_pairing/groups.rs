//! Use the direct pairing fixture and real poll cursor. No Telegram sends or model calls.
use super::*;
use chausar_kernel::kernel::{OwnerDevice, OwnerDevices};
use chausar_kernel::{Autonomy, Reach};

#[path = "history.rs"]
mod history;

const GROUPS: &str = "inbox.telegram_groups";
const DECIDE: &str = "inbox.telegram_group_decide";

/// Stop at the engine's model boundary and record exactly what would be shown to each agent.
pub(super) fn register_fixture(s: &mut Setup) {
    s.provide(Arc::new(OwnerDevices(|db, id| {
        if id != "screen" {
            return Ok(None);
        }
        let grant: Option<String> =
            db.query_row("SELECT max(grant_id) FROM fixture_device", [], |r| r.get(0))?;
        Ok(grant.map(|grant| OwnerDevice { name: "Review screen".into(), grant }))
    })));
    s.ops.add(Op::write("agents.ask", "Review a synthetic message"), |c: Ctx, i: Value| async move {
        assert!(matches!(c.actor, Actor::Workflow { .. }));
        assert_eq!(i["tools"], json!([]));
        assert_eq!(i["background"], true);
        assert_eq!(i["about"]["type"], "inbox_person");
        assert!(!i["prompt"].as_str().unwrap().contains("@shop_bot"));
        let ws = c.workspace()?;
        c.write(|tx| {
            tx.emit(chausar_kernel::NewEvent::new(
                ws,
                "fixture",
                "telegram_reviewed",
                i["agent_id"].as_str().unwrap(),
                i["context"].clone(),
            ))?;
            Ok::<_, Error>(json!({"run_id":i["key"]}))
        })
    });
}

impl Shop {
    async fn pair(&self, who: i64, agent: &str) {
        self.arrives(who, who, "Direct").await;
        let code = self.code(who, agent).await;
        let parent = self.arrives(who, who, &code).await;
        self.reply(who, parent, "Confirm pairing").await;
        self.nowhere(&code);
        assert_eq!(self.agent(who).await, agent);
    }

    async fn groups(&self) -> Vec<Value> {
        self.owner().call(GROUPS, json!({})).await.unwrap().as_array().unwrap().clone()
    }

    async fn invitation(&self, group: &str, member: &str) -> Value {
        self.groups().await.into_iter().find(|g| g["group_id"] == group && g["member_id"] == member).unwrap()
    }

    async fn decide(&self, g: &Value, action: &str) -> Value {
        self.owner().call(DECIDE, choice(g, action)).await.unwrap()
    }

    async fn routed(&self, agent: &str) -> Vec<Value> {
        eventually("Telegram review jobs", || {
            self.count(
                "SELECT count(*) FROM jobs WHERE kind='inbox.telegram_review'
                 AND state IN ('queued','running','waiting')",
            ) == 0
        })
        .await;
        assert_eq!(
            self.count("SELECT count(*) FROM jobs WHERE kind='inbox.telegram_review' AND state='failed'"),
            0
        );
        self.k
            .db()
            .read(|db| {
                let mut q = db.prepare(
                    "SELECT data FROM events WHERE topic='fixture' AND kind='telegram_reviewed'
                 AND entity_id=? ORDER BY seq DESC",
                )?;
                Ok(q.query_map([agent], |r| r.get::<_, Value>(0))?
                    .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?)
            })
            .unwrap()
    }

    // Follow a batch with a normal message so even a deliberately ignored update has
    // passed the poll cursor when we start looking for its effects.
    async fn updates(&self, messages: Vec<Value>) {
        {
            let mut u = self.updates.lock().unwrap();
            for mut m in messages {
                let n = u.len() as i64 + 1;
                m["update_id"] = json!(n);
                u.push(m);
            }
        }
        self.arrives(555, 555, "after batch").await;
    }
}

fn choice(g: &Value, action: &str) -> Value {
    json!({"id":g["id"],"revision":g["revision"],"action":action})
}

fn post(n: i64, who: i64) -> Value {
    json!({"message":{"message_id":n,"date":1767587000,"text":"@shop_bot group post",
        "chat":{"id":-50,"type":"supergroup","title":"Neighbours"},"from":{"id":who,"first_name":"Asha"}}})
}

#[tokio::test(flavor = "multi_thread")]
async fn personal_approval_fans_out_once_without_handing_over_the_shared_thread() {
    let s = shop().await;
    s.pair(777, "old").await;
    s.pair(888, "new").await;
    s.arrives(-50, 777, "hello").await;
    s.arrives(-50, 888, "@shop_bot joining").await;
    s.arrives(-50, 777, "@shop_bot still waiting").await;
    assert_eq!(s.groups().await.len(), 2);
    let a = s.invitation("-50", "777").await;
    let b = s.invitation("-50", "888").await;
    assert_eq!(a["thread_id"], b["thread_id"]);
    assert_eq!(a["agent_id"], "old");
    assert_eq!(b["agent_id"], "new");
    assert_eq!(a["state"], "pending");
    assert!(s.owner().call(DECIDE, choice(&a, "leave")).await.is_err());
    let mut swapped = choice(&b, "approve");
    swapped["revision"] = a["revision"].clone();
    assert!(s.owner().call(DECIDE, swapped).await.is_err());
    let approved = s.decide(&a, "approve").await;
    assert_eq!(approved["state"], "approved");
    assert!(s.owner().call(DECIDE, choice(&a, "decline")).await.is_err());
    s.arrives(-50, 888, "@shop_bot not approved").await;
    s.arrives(-50, 777, "@shop_bot_extra false mention").await;
    assert!(s.routed("old").await.is_empty());
    s.arrives(-50, 777, "@shop_bot only one").await;
    assert_eq!(s.routed("old").await.len(), 1);
    assert!(s.routed("new").await.is_empty());
    let peer = s.decide(&b, "approve").await;
    s.updates(vec![post(801, 777), post(801, 777)]).await;
    let old = s.routed("old").await;
    let new = s.routed("new").await;
    assert_eq!((old.len(), new.len()), (2, 1));
    assert_eq!(old[0]["message_id"], new[0]["message_id"]);
    assert_eq!(new[0]["member_id"], "888");
    assert_eq!(new[0]["from"], "777");
    assert_eq!(new[0]["untrusted"], true);
    assert_eq!(new[0]["text"], "@shop_bot group post");
    assert_eq!(s.count("SELECT count(*) FROM events WHERE kind='telegram_routed'"), 3);
    assert!(s.agent(-50).await.is_null());
    let agent = testkit::agent(&s.k, "new");
    assert!(agent.call("inbox.thread", json!({"id":a["thread_id"]})).await.is_err());
    assert_eq!(agent.call("inbox.threads", json!({"search":"group post"})).await.unwrap(), json!([]));
    assert_eq!(s.decide(&peer, "leave").await["state"], "left");
    s.arrives(-50, 888, "@shop_bot after leaving").await;
    s.arrives(-50, 777, "@shop_bot same audience").await;
    assert_eq!(s.routed("new").await.len(), 1);
    assert_eq!(s.routed("old").await.len(), 3);
    assert_eq!(s.invitation("-50", "888").await["state"], "left");
    assert_eq!(
        s.count("SELECT count(*) FROM events WHERE kind='received' AND json_extract(data,'$.group')=1"),
        0
    );
    assert_eq!(s.count("SELECT count(*) FROM inbox_outbox"), 0);
    for m in s.k.machines() {
        assert!(m.audit().is_empty(), "{}", m.name);
    }
    s.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pair_is_not_an_assignment_or_an_import_and_consent_is_per_chat_and_topic() {
    let s = shop().await;
    s.arrives(777, 777, "Hello").await;
    s.give(777, "new").await;
    s.arrives(-50, 777, "@shop_bot no proof").await;
    s.give(-50, "new").await;
    assert!(s.groups().await.is_empty());
    s.pair(777, "old").await;
    let account = s.k.db().read(|db| connection::get(db, &s.ws, &s.connection)).unwrap();
    let copy = Inbound {
        external_id: "copy".into(),
        thread: "-50".into(),
        from: "777".into(),
        group: true,
        mentioned: true,
        text: "not verified".into(),
        ..Default::default()
    };
    chausar_connect::poll::receive(&s.owner(), &account, &[copy], None).unwrap();
    assert!(s.groups().await.is_empty());
    let mut topic = post(802, 777);
    topic["message"]["is_topic_message"] = json!(true);
    topic["message"]["message_thread_id"] = json!(3);
    s.updates(vec![topic, post(803, 777)]).await;
    s.arrives(-60, 777, "@shop_bot other").await;
    assert_eq!(s.groups().await.len(), 3);
    let g = s.invitation("-50", "777").await;
    assert_eq!(s.decide(&g, "decline").await["state"], "declined");
    s.decide(&s.invitation("-60", "777").await, "approve").await;
    s.arrives(-50, 777, "@shop_bot declined").await;
    s.arrives(-60, 777, "@shop_bot allowed").await;
    assert_eq!(s.invitation("-50:3", "777").await["state"], "pending");
    assert_eq!(s.invitation("-50", "777").await["state"], "declined");
    assert_eq!(s.routed("old").await.len(), 1);
    assert!(s.routed("new").await.is_empty(), "no group assignee fallback");
    s.give(777, "new").await;
    s.give(777, "old").await;
    assert!(s.groups().await.is_empty());
    assert_eq!(s.count("SELECT count(*) FROM inbox_telegram_routes"), 0);
    s.arrives(-60, 777, "@shop_bot old approval").await;
    assert_eq!(s.routed("old").await.len(), 1);
    assert!(s.groups().await.is_empty());
    s.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn provider_departure_and_temporary_revocation_end_access() {
    let s = shop().await;
    s.pair(777, "old").await;
    s.pair(888, "new").await;
    s.updates(vec![post(701, 777), post(702, 888)]).await;
    for g in s.groups().await {
        s.decide(&g, "approve").await;
    }
    let mut bot = post(703, 777);
    bot["message"]["from"]["is_bot"] = json!(true);
    let mut anonymous = post(704, 777);
    anonymous["message"]["sender_chat"] = json!({"id":-50});
    let mut channel = post(705, 777);
    channel["message"]["chat"]["type"] = json!("channel");
    s.updates(vec![bot, anonymous, channel, json!({"channel_post":post(706,777)["message"]})]).await;
    assert!(s.routed("old").await.is_empty());
    let left = |n, member| {
        let mut event = post(n, 777);
        event["message"]["left_chat_member"] = json!({"id":member});
        event
    };
    s.updates(vec![post(707, 777), left(708, 888)]).await;
    assert!(s.routed("new").await.is_empty());
    assert_eq!(s.groups().await.len(), 1);
    assert_eq!(s.routed("old").await.len(), 1);
    s.updates(vec![left(709, 42), post(710, 777)]).await;
    let g = s.invitation("-50", "777").await;
    assert_eq!(g["state"], "pending");
    assert_eq!(s.count("SELECT count(*) FROM inbox_telegram_routes"), 0);
    s.decide(&g, "approve").await;
    s.k.db()
        .write(|tx| {
            tx.execute_batch(
                "UPDATE agents SET hidden=1 WHERE id='old'; UPDATE agents SET hidden=0 WHERE id='old';",
            )?;
            Ok(())
        })
        .unwrap();
    s.arrives(-50, 777, "@shop_bot hidden then restored").await;
    assert!(s.groups().await.is_empty());
    assert_eq!(s.routed("old").await.len(), 1);
    s.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_current_owner_in_this_workspace_can_accept() {
    let s = shop().await;
    s.pair(777, "old").await;
    s.arrives(-50, 777, "@shop_bot hello").await;
    let g = s.invitation("-50", "777").await;
    let input = choice(&g, "approve");
    for ctx in [
        s.owner().with_device(Some("gone"), true),
        s.k.ctx(Actor::Owner, Some("elsewhere")),
        s.k.ctx(Actor::Person { device_id: "visitor".into(), role: Role::Member }, Some(&s.ws)),
        testkit::agent(&s.k, "old"),
    ] {
        assert!(ctx.call(DECIDE, input.clone()).await.is_err());
    }
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let actor = Actor::Workflow {
            workflow_id: "flow".into(),
            run_id: "run".into(),
            step: None,
            reach: Some(Reach { autonomy, agents: vec!["old".into()], tools: None, author: None }),
        };
        let ctx = s.k.ctx(actor, Some(&s.ws));
        assert!(ctx.call(GROUPS, json!({})).await.is_err());
        assert!(ctx.call(DECIDE, input.clone()).await.is_err());
    }
    s.arrives(777, 777, "STOP").await;
    assert!(s.owner().call(DECIDE, input).await.is_err());
    assert!(s.groups().await.is_empty());
    s.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_queued_review_does_not_outlive_the_approving_devices_grant() {
    let s = shop().await;
    s.pair(777, "old").await;
    s.arrives(-50, 777, "Hello").await;
    s.k.db()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TABLE fixture_device(grant_id TEXT);
             INSERT INTO fixture_device VALUES('first');
             CREATE TEMP TRIGGER pause_review AFTER INSERT ON main.jobs
             WHEN NEW.kind='inbox.telegram_review'
             BEGIN UPDATE jobs SET run_at=NEW.run_at+60000 WHERE id=NEW.id; END;",
            )?;
            Ok(())
        })
        .unwrap();
    let pending = s.invitation("-50", "777").await;
    let screen = s.owner().with_device(Some("screen"), true);
    screen.call(DECIDE, choice(&pending, "approve")).await.unwrap();
    s.arrives(-50, 777, "@shop_bot queued").await;
    assert_eq!(s.count("SELECT count(*) FROM jobs WHERE kind='inbox.telegram_review' AND state='queued'"), 1);
    s.k.db()
        .write(|tx| {
            tx.execute_batch("UPDATE fixture_device SET grant_id='new grant';")?;
            Ok(())
        })
        .unwrap();
    s.k.clock().advance(61_000);
    assert!(s.routed("old").await.is_empty());
    assert!(s.groups().await.is_empty());
    s.k.shutdown().await;
}
