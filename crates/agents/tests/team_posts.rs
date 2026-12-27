//! A conversation between people must not turn into agent work.
mod common;
use chausar_kernel::{Actor, Clock, Ctx, Role, testkit};
use chausar_providers::testkit::{Scripted, Step, answer};
use common::*;
use serde_json::{Value, json};
use std::sync::Arc;

const POST: &str = "messages.post_to_team";
const SECRET: &str = "@Asha @everyone teamdraft42";

async fn desk(brain: Arc<Scripted>) -> Desk {
    let (home, clock, world) =
        (testkit::temp_home(), Clock::manual(testkit::START), Arc::new(World::default()));
    let mut all = modules(&brain, &world);
    all.push(Box::new(chausar_server::ServerModule::default()));
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.unwrap();
    let ws = testkit::first_workspace(&k);
    k.db()
        .write(|tx| {
            tx.execute("UPDATE workspaces SET kind='business' WHERE id=?", [&ws])?;
            for (name, role) in [("Mina", "member"), ("Hari", "member"), ("View", "viewer")] {
                tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES(?1,?1,?2,?1,0,?3)",
                rusqlite::params![name, role, json!([ws]).to_string()],
            )?;
            }
            Ok(())
        })
        .unwrap();
    Desk { k, home, clock, brain, world }
}

fn person(d: &Desk, name: &str) -> Ctx {
    let role = if name == "View" { Role::Viewer } else { Role::Member };
    d.k.ctx(Actor::Person { device_id: name.into(), role }, Some(&testkit::first_workspace(&d.k)))
}

async fn draft(d: &Desk) -> Value {
    let mut agents = [id(&d.lead().await), d.agent("Asha").await];
    let room = d.ok("conversations.create", json!({"agent_ids":agents})).await;
    agents.sort();
    let grants = d.ok("people.audiences", json!({"for_post":true})).await[0]["review"]["revision"].clone();
    json!({"conversation_id":room["id"],"text":SECRET,"request_id":uuid::Uuid::new_v4().to_string(),
        "expected_access":grants,"expected_agents":agents})
}

#[tokio::test(flavor = "multi_thread")]
async fn posts_have_the_real_author_and_unread_position_without_asking_anyone() {
    let d = desk(Scripted::echo()).await;
    let mut i = draft(&d).await;
    let mina = person(&d, "Mina");
    let hari = person(&d, "Hari");
    let chat = json!({"id":i["conversation_id"]});
    let (a, b) = tokio::join!(mina.call(POST, i.clone()), mina.call(POST, i.clone()));
    let m = a.unwrap();
    assert_eq!(m, b.unwrap());
    assert_eq!(m["sender"], json!({"kind":"person","device_id":"Mina"}));
    assert_eq!(m["parts"], json!([{"type":"team_post","text":SECRET}]));
    assert!(m["run_id"].is_null());
    assert_eq!(
        hari.call("messages.search", json!({"query":"teamdraft42"})).await.unwrap()[0]["message_id"],
        m["id"]
    );
    let here = hari.call("conversations.get", chat.clone()).await.unwrap();
    assert_eq!(here["unread"], 1);
    assert_eq!(here["queued"], 0);
    assert_eq!(here["active"], json!([]));
    assert_eq!(mina.call("conversations.get", chat.clone()).await.unwrap()["unread"], 0);
    assert_eq!(hari.call("conversations.read", chat.clone()).await.unwrap()["unread"], 0);
    assert_eq!(d.ok("conversations.get", chat).await["unread"], 1);
    i["text"] = json!("Different");
    assert!(mina.call(POST, i.clone()).await.is_err());
    assert!(mina.call("messages.edit", json!({"id":m["id"],"text":"Changed","rerun":true})).await.is_err());
    assert_eq!(d.ok(POST, i).await["sender"]["kind"], "owner");
    assert_eq!(d.ok("runs.list", json!({})).await, json!([]));
    assert!(d.brain.seen().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn post_during_work_does_not_steer_and_stays_out_of_future_history() {
    let brain = Scripted::new([Step::Hang]);
    brain.then([answer("OK")]);
    let d = desk(brain).await;
    let i = draft(&d).await;
    let chat = text(&i, "conversation_id");
    let run = text(&d.say(&chat, "Hold").await, "run_id");
    d.turns(1).await;
    d.ok(POST, i.clone()).await;
    let c = d.ok("conversations.get", json!({"id":chat})).await;
    assert_eq!(c["queued"], 0);
    assert_eq!(c["active"].as_array().unwrap().len(), 1);
    assert_eq!(c["active"][0]["id"], run);
    d.ok("runs.stop", json!({"id":run})).await;
    let next = text(&d.say(&chat, "Please answer").await, "run_id");
    let reply = d.until(&next, "done").await;
    assert_eq!(reply["agent_id"], d.lead().await["id"]);
    assert_eq!(d.brain.seen().len(), 2);
    for turn in d.brain.seen() {
        assert!(!format!("{turn:?}").contains("teamdraft42"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn direct_personal_archived_and_stale_audiences_cannot_post() {
    let d = desk(Scripted::echo()).await;
    let i = draft(&d).await;
    let mina = person(&d, "Mina");
    for who in [person(&d, "View"), testkit::agent(&d.k, "Asha")] {
        assert!(who.call(POST, i.clone()).await.is_err());
    }
    for (key, value) in [
        ("expected_access", json!("stale")),
        ("expected_agents", json!([])),
        ("files", json!(["file_x"])),
        ("text", json!("  ")),
        ("text", json!("💬".repeat(2001))),
    ] {
        let mut bad = i.clone();
        bad[key] = value;
        assert!(d.call(POST, bad).await.is_err(), "{key}");
    }
    let mut direct = i.clone();
    direct["conversation_id"] = json!(d.chat().await);
    direct["expected_agents"] = json!([i["expected_agents"][0]]);
    assert!(d.call(POST, direct).await.is_err());
    let sql = |stmt: &str| {
        d.k.db()
            .write(|tx| {
                tx.execute(stmt, [])?;
                Ok(())
            })
            .unwrap()
    };
    sql("UPDATE workspaces SET kind='personal'");
    assert!(d.call(POST, i.clone()).await.is_err());
    sql("UPDATE workspaces SET kind='business'");
    let chat = json!({"id":i["conversation_id"]});
    d.ok("conversations.archive", chat.clone()).await;
    assert!(mina.call(POST, i.clone()).await.is_err());
    d.ok("conversations.restore", chat).await;
    sql("UPDATE devices SET role='viewer' WHERE id='Mina'");
    assert!(mina.call(POST, i.clone()).await.is_err());
    assert!(d.call(POST, i.clone()).await.is_err());
    sql("UPDATE devices SET revoked_at=1 WHERE id='Hari'");
    let mut alone = i.clone();
    alone["expected_access"] =
        d.ok("people.audiences", json!({"for_post":true})).await[0]["review"]["revision"].clone();
    assert!(d.call(POST, alone).await.is_err());
    assert_eq!(d.ok("messages.list", json!({"conversation_id":i["conversation_id"]})).await, json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_viewer_or_invite_requires_review_but_other_rooms_and_agent_order_do_not() {
    let d = desk(Scripted::echo()).await;
    let ws = testkit::first_workspace(&d.k);
    let i = draft(&d).await;
    let mina = person(&d, "Mina");
    let review = || mina.call("people.audiences", json!({"for_post":true}));
    let before = review().await.unwrap();
    assert_eq!(before.as_array().unwrap().len(), 1);
    assert_eq!(before[0]["review"]["readers"].as_array().unwrap().len(), 3);
    let other = d.ok("workspaces.create", json!({"name":"Private notebook","kind":"personal"})).await;
    d.ok("devices.pair_start", json!({"name":"Private person","role":"viewer","workspaces":[other["id"]]}))
        .await;
    let after = review().await.unwrap();
    assert_eq!(before, after);
    assert!(!after.to_string().contains("Private"));
    let mut agents = i["expected_agents"].as_array().unwrap().clone();
    agents.reverse();
    d.ok("conversations.update", json!({"id":i["conversation_id"],"agent_ids":agents})).await;
    mina.call(POST, i.clone()).await.unwrap();
    let mut waiting = i.clone();
    waiting["request_id"] = json!(uuid::Uuid::new_v4().to_string());
    d.ok("devices.pair_start", json!({"name":"Unredeemed","role":"viewer","workspaces":[ws]})).await;
    let current = review().await.unwrap();
    assert_eq!(current[0]["pending_invite"], true);
    assert!(!current.to_string().contains("Unredeemed"));
    assert!(mina.call(POST, waiting.clone()).await.is_err());
    waiting["expected_access"] = current[0]["review"]["revision"].clone();
    d.k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
            VALUES('new','New view','viewer','new',0,?)",
                [json!([ws]).to_string()],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(mina.call(POST, waiting.clone()).await.is_err());
    let now = review().await.unwrap();
    assert_eq!(now[0]["review"]["readers"].as_array().unwrap().len(), 4);
    waiting["expected_access"] = now[0]["review"]["revision"].clone();
    mina.call(POST, waiting).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn posting_does_not_refresh_the_cap_on_agents_answering_each_other() {
    let brain = Scripted::new([answer("@Asha")]);
    for turn in 2..=8 {
        let reply = if turn % 2 == 0 { answer("@Chausar") } else { answer("@Asha") };
        if turn == 8 {
            brain.then([Step::Pause(std::time::Duration::from_millis(600)), reply]);
        } else {
            brain.then([reply]);
        }
    }
    let d = desk(brain).await;
    let i = draft(&d).await;
    let chat = text(&i, "conversation_id");
    d.say(&chat, "Discuss this together").await;
    d.turns(8).await;
    d.ok(POST, i).await;
    testkit::eventually("agents stop after eight", || {
        d.k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT count(*) FROM runs WHERE conversation_id=? AND state='done'",
                    [&chat],
                    |r| r.get::<_, i32>(0),
                )?)
            })
            .unwrap()
            == 8
    })
    .await;
    assert_eq!(d.ok("runs.list", json!({})).await.as_array().unwrap().len(), 8);
    assert_eq!(d.brain.seen().len(), 8);
}
