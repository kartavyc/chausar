//! A conversation between people must not turn into agent work.
mod common;
use chausar_kernel::{Actor, Clock, Code, Ctx, Role, testkit};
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
async fn granting_a_workspace_viewer_chat_access_requires_a_new_review() {
    let d = desk(Scripted::echo()).await;
    let ws = testkit::first_workspace(&d.k);
    let other = d.ok("workspaces.create", json!({"name":"Private notebook","kind":"personal"})).await;
    d.ok("devices.set_workspaces", json!({"id":"View","workspaces":[ws,other["id"]]})).await;
    let mut i = draft(&d).await;
    let chat = json!({"id":i["conversation_id"]});
    let agents = i["expected_agents"].as_array().unwrap().clone();
    let first = agents[0].as_str().unwrap();
    let second = agents[1].as_str().unwrap();
    d.ok("devices.set_agents", json!({"id":"View","workspace_id":ws,"agents":{(first):"view"}})).await;
    let viewer = person(&d, "View");
    assert_eq!(viewer.call("conversations.get", chat.clone()).await.unwrap_err().code, Code::NotFound);

    let mina = person(&d, "Mina");
    let review = || mina.call("people.audiences", json!({"for_post":true}));
    let before = review().await.unwrap();
    i["expected_access"] = before[0]["review"]["revision"].clone();
    d.ok("devices.set_agents", json!({"id":"View","workspace_id":other["id"],"agents":{}})).await;
    assert_eq!(review().await.unwrap(), before);

    d.ok(
        "devices.set_agents",
        json!({"id":"View","workspace_id":ws,"agents":{(first):"view",(second):"view"}}),
    )
    .await;
    assert_eq!(viewer.call("conversations.get", chat).await.unwrap()["id"], i["conversation_id"]);
    assert_eq!(mina.call(POST, i.clone()).await.unwrap_err().code, Code::Conflict);
    let messages = json!({"conversation_id":i["conversation_id"]});
    assert_eq!(viewer.call("messages.list", messages.clone()).await.unwrap(), json!([]));
    let after = review().await.unwrap();
    assert_eq!(before[0]["review"]["readers"], after[0]["review"]["readers"]);
    assert!(!after.to_string().contains(first) && !after.to_string().contains(second));
    i["expected_access"] = after[0]["review"]["revision"].clone();
    let posted = mina.call(POST, i).await.unwrap();
    assert_eq!(viewer.call("messages.list", messages).await.unwrap()[0]["id"], posted["id"]);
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
    // The first reply and seven handoffs use up the channel budget.
    let mut settings = d.ok("conversations.channel", json!({"id":chat})).await;
    settings["handoff_limit"] = json!(7);
    d.ok("conversations.set_channel", settings).await;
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
    let held = d.ok("messages.queue", json!({"conversation_id":chat})).await;
    assert_eq!(held.as_array().unwrap().len(), 1);
    assert_eq!(held[0]["reason"], "handoff_limit");
}

const CATCH: &str = "conversations.catch_up";

#[tokio::test(flavor = "multi_thread")]
async fn catch_up_is_a_private_snapshot_scoped_to_the_reader_and_linked_screens() {
    let d = desk(Scripted::new([answer("The timetable is ready.")])).await;
    let ws = testkit::first_workspace(&d.k);
    d.k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces,task_keys)
            VALUES('Tablet','Tablet','member','tablet',0,?,?)",
                params_for_tablet(&ws),
            )?;
            Ok(())
        })
        .unwrap();
    let i = draft(&d).await;
    let id = text(&i, "conversation_id");
    let chat = json!({"id":id});
    let mina = person(&d, "Mina");
    let hari = person(&d, "Hari");
    let tablet = person(&d, "Tablet");
    let sent = mina.call(POST, i.clone()).await.unwrap();
    assert_eq!(tablet.call(CATCH, chat.clone()).await.unwrap()["total"], 0);
    let reply = hari.call(POST, i.clone()).await.unwrap();
    let original = mina.call(CATCH, chat.clone()).await.unwrap();
    assert_eq!(original["points"][0]["id"], reply["id"]);
    assert_eq!(original["points"][0]["team_post"], true);
    assert_eq!(original["points"][0]["sender"], reply["sender"]);
    assert_eq!(original["total"], 1);
    assert_eq!(original, tablet.call(CATCH, chat.clone()).await.unwrap());
    assert!(!original.to_string().contains("teamdraft42"));
    assert_eq!(hari.call(CATCH, chat.clone()).await.unwrap()["points"][0]["id"], sent["id"]);
    assert_eq!(d.ok(CATCH, chat.clone()).await["total"], 2);
    assert_eq!(person(&d, "View").call(CATCH, chat.clone()).await.unwrap()["total"], 2);
    assert!(d.brain.seen().is_empty());
    let run = text(&d.say(&id, "Prepare the timetable").await, "run_id");
    d.until(&run, "done").await;
    tablet
        .call("conversations.read", json!({"id":id,"message_id":reply["id"],"advance_only":true}))
        .await
        .unwrap();
    let updated = mina.call(CATCH, chat.clone()).await.unwrap();
    assert_eq!(updated["total"], 2);
    assert_eq!(updated["points"][0]["sender"]["kind"], "owner");
    assert_eq!(updated["points"][1]["sender"]["kind"], "agent");
    assert!(!updated.to_string().contains("timetable"));
    assert_eq!(hari.call(CATCH, chat.clone()).await.unwrap()["total"], 3);
    assert_eq!(d.ok(CATCH, chat.clone()).await["total"], 3);
    assert!(testkit::agent(&d.k, "Asha").call(CATCH, chat.clone()).await.is_err());
    let other = d.ok("workspaces.create", json!({"kind":"personal","name":"Other"})).await;
    assert!(d.k.ctx(Actor::Owner, other["id"].as_str()).call(CATCH, chat.clone()).await.is_err());
    assert!(d.call(CATCH, json!({"id":d.chat().await})).await.is_err());
    d.k.db()
        .write(|tx| {
            tx.execute("UPDATE devices SET revoked_at=1 WHERE id='Mina'", [])?;
            Ok(())
        })
        .unwrap();
    assert!(mina.call(CATCH, chat.clone()).await.is_err());
    d.ok("conversations.archive", chat.clone()).await;
    assert!(d.call(CATCH, chat).await.is_err());
}

fn params_for_tablet(ws: &str) -> [String; 2] {
    [json!([ws]).to_string(), json!({"rooms":{(ws):"Mina"}}).to_string()]
}

#[tokio::test(flavor = "multi_thread")]
async fn catch_up_uses_message_order_and_bounds_a_long_backlog() {
    let d = desk(Scripted::echo()).await;
    let i = draft(&d).await;
    let chat = json!({"id":i["conversation_id"]});
    let ws = testkit::first_workspace(&d.k);
    let id = text(&i, "conversation_id");
    d.k.db()
        .write(|tx| {
            for n in 0..208 {
                tx.execute(
                "INSERT INTO messages(id,workspace_id,conversation_id,sender,state,text,created_at,updated_at)
                    VALUES(?,?,?,'person','complete','Details',1,1)",[&format!("msg_{n}"),&ws,&id])?;
            }
            Ok(())
        })
        .unwrap();
    d.ok("conversations.read", json!({"id":id,"message_id":"msg_4"})).await;
    let before = d.ok(CATCH, chat.clone()).await;
    assert_eq!(before["total"], 203);
    assert_eq!(before["points"].as_array().unwrap().len(), 200);
    assert_eq!(before["points"][0]["id"], "msg_5");
    assert_eq!(before["points"][199]["id"], "msg_204");
    assert_eq!(d.ok("conversations.get", chat.clone()).await["unread"], 203);
    d.ok("messages.remove", json!({"id":"msg_5"})).await;
    assert_eq!(d.ok(CATCH, chat).await["points"][0]["id"], "msg_6");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_losing_access_cannot_read_post_or_reply_from_an_open_discussion() {
    let d = desk(Scripted::echo()).await;
    let mut post = draft(&d).await;
    let parent = post["conversation_id"].clone();
    let member = person(&d, "Mina");
    let create = json!({"channel_id":parent,"title":"Supplies"});
    assert!(person(&d, "View").call("conversations.discuss", create.clone()).await.is_err());
    let child = member.call("conversations.discuss", create.clone()).await.unwrap();
    post["conversation_id"] = child["id"].clone();
    member.call(POST, post.clone()).await.unwrap();
    assert_eq!(d.ok("conversations.get", json!({"id":parent})).await["unread"], 0);
    assert_eq!(d.ok("conversations.get", json!({"id":child["id"]})).await["unread"], 1);
    d.k.db()
        .write(|tx| {
            tx.execute("UPDATE devices SET workspaces='[]' WHERE id='Mina'", [])?;
            Ok(())
        })
        .unwrap();
    assert!(d.call(POST, post.clone()).await.is_err());
    for (op, input) in [
        ("conversations.get", json!({"id":child["id"]})),
        ("conversations.discuss", create),
        ("messages.list", json!({"conversation_id":child["id"]})),
        (POST, post),
        ("messages.send", json!({"conversation_id":child["id"],"text":"Gone"})),
    ] {
        assert!(member.call(op, input).await.is_err(), "{op}");
    }
    assert!(d.brain.seen().is_empty());
}
