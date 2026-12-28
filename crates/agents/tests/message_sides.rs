//! Saved message side chats use the real kernel and synthetic conversations.
mod common;

use chausar_agents::message::{self, NewMessage};
use chausar_agents::run::{self, waits};
use chausar_agents::types::{Part, Sender};
use chausar_kernel::{Actor, Clock, Code, Ctx, Forget, Role, testkit};
use chausar_providers::testkit::{Scripted, Step, answer};
use common::{Desk, World, id, modules, text};
use rusqlite::params;
use serde_json::{Value, json};
use std::sync::Arc;

const OPEN: &str = "conversations.open_message_side";
const SIDES: &str = "conversations.message_sides";

async fn source(d: &Desk, chat: &str, words: &str) -> Value {
    let c = d.owner();
    let id = c
        .write(|tx| {
            message::insert(
                tx,
                NewMessage::new(c.workspace()?, chat, &Sender::Owner, vec![Part::text(words)]),
            )
        })
        .unwrap();
    d.ok("messages.get", json!({"id":id})).await
}

fn request(chat: &Value, message: &Value, title: &str) -> Value {
    json!({
        "id": chat["id"], "message_id": message["id"], "expected_updated_at": message["updated_at"],
        "agent_id": chat["agent_ids"][0], "title": title,
    })
}

async fn gone(d: &Desk, side: &str, message: &str, query: &str) {
    assert_eq!(d.call("conversations.get", json!({"id":side})).await.unwrap_err().code, Code::NotFound);
    assert_eq!(d.call("messages.get", json!({"id":message})).await.unwrap_err().code, Code::NotFound);
    assert_eq!(d.ok("messages.search", json!({"query":query})).await, json!([]));
    d.owner()
        .read(|db| {
            for table in ["messages", "runs", "queued_messages", "conversation_reads"] {
                assert!(
                    !db.prepare(&format!("SELECT 1 FROM {table} WHERE conversation_id=?"))?.exists([side])?
                );
            }
            assert!(!db.prepare("SELECT 1 FROM messages_fts WHERE messages_fts MATCH ?")?.exists([query])?);
            Ok(())
        })
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn two_message_links_survive_restart_and_parent_clear_removes_both_histories() {
    let brain = Scripted::new([answer("Private spool direction.")]);
    brain.then([Step::Hang]);
    let d = Desk::new(brain).await;
    let parent = d.ok("conversations.create", json!({"title":"Printing"})).await;
    let cid = id(&parent);
    let first = source(&d, &cid, "Check the first spool.").await;
    let second = source(&d, &cid, "Check the second ledger.").await;
    let before = d.ok("messages.list", json!({"conversation_id":cid})).await;
    let a = d.ok(OPEN, request(&parent, &first, "Spool")).await;
    let b = d.ok(OPEN, request(&parent, &second, "Ledger")).await;
    let (aid, bid) = (id(&a), id(&b));
    let legacy = id(&d.ok("conversations.create", json!({"kind":"side","parent_id":cid})).await);
    assert_eq!(d.ok("messages.list", json!({"conversation_id":aid})).await, json!([]));

    let sent = d.say(&aid, "spoolprivatefixture").await;
    d.until(&text(&sent, "run_id"), "done").await;
    assert!(d.heard().contains("Check the first spool."));
    assert!(!d.heard().contains("Check the second ledger."));
    assert!(d.brain.last().unwrap().tools.is_empty());
    assert_eq!(d.ok("messages.list", json!({"conversation_id":cid})).await, before);
    assert!(d.call(
        "messages.start_side_work",
        json!({"conversation_id":aid,"parent_id":cid,"agent_id":parent["agent_ids"][0],"text":"Publish this"}),
    ).await.is_err());
    let d = d.restart().await;
    let links = d.ok(SIDES, json!({"id":cid})).await;
    assert_eq!(links.as_array().unwrap().len(), 2);
    assert!(links.as_array().unwrap().contains(&a));
    assert!(links.as_array().unwrap().contains(&b));
    assert_eq!(a["message_id"], first["id"]);
    assert_eq!(b["message_id"], second["id"]);
    assert!(
        d.ok("messages.list", json!({"conversation_id":aid}))
            .await
            .to_string()
            .contains("Private spool direction")
    );

    let running = d.say(&bid, "ledgerprivatefixture").await;
    d.until(&text(&running, "run_id"), "working").await;
    d.ok("conversations.clear", json!({"id":cid})).await;
    assert_eq!(d.ok(SIDES, json!({"id":cid})).await, json!([]));
    assert_eq!(d.ok("messages.list", json!({"conversation_id":cid})).await, json!([]));
    gone(&d, &aid, &text(&sent, "message_id"), "spoolprivatefixture").await;
    gone(&d, &bid, &text(&running, "message_id"), "ledgerprivatefixture").await;
    d.ok("conversations.get", json!({"id":legacy})).await;
    assert_eq!(d.call(OPEN, request(&parent, &first, "Too late")).await.unwrap_err().code, Code::NotFound);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_creator_can_discover_read_or_send_in_a_private_side_chat() {
    let (home, clock, brain, world) = (
        testkit::temp_home(),
        Clock::manual(testkit::START),
        Scripted::new([Step::Hang]),
        Arc::new(World::default()),
    );
    let mut all = modules(&brain, &world);
    all.push(Box::new(chausar_server::ServerModule::default()));
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.unwrap();
    let ws = testkit::first_workspace(&k);
    k.db().write(|tx| {
        tx.execute("UPDATE workspaces SET kind='business' WHERE id=?", [&ws])?;
        for (device, role) in [("Mina", "member"), ("Ravi", "member"), ("Devi", "viewer")] {
            tx.execute("INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES(?1,?1,?2,?1,0,?3)",
                params![device, role, json!([ws]).to_string()])?;
        }
        Ok(())
    }).unwrap();
    let d = Desk { k, home, clock, brain, world };
    let person = |device: &str, role: Role| -> Ctx {
        d.k.ctx(Actor::Person { device_id: device.into(), role }, Some(&ws))
    };
    let (mina, ravi, devi) =
        (person("Mina", Role::Member), person("Ravi", Role::Member), person("Devi", Role::Viewer));
    let agent = d.agent("Archivist").await;
    let parent = d.ok("conversations.create", json!({"agent_ids": [agent]})).await;
    let cid = id(&parent);
    let anchor = source(&d, &cid, "The shared opening message.").await;
    let input = request(&parent, &anchor, "Private Mina branch");
    assert!(devi.call(OPEN, input.clone()).await.is_err());
    let side = id(&mina.call(OPEN, input.clone()).await.unwrap());
    let sent = mina
        .call("messages.send", json!({"conversation_id":side,"text":"minaprivatefixture"}))
        .await
        .unwrap();
    let msg = text(&sent, "message_id");
    d.turns(1).await;
    // Private side runs are tool-free. Seed the persisted card and wait to exercise reader scope.
    let question = chausar_kernel::new_id("qst");
    let card =
        d.k.db()
            .write(|tx| {
                let run_id = text(&sent, "run_id");
                let run = run::get(tx, &run_id)?;
                let sender = Sender::Agent { agent_id: run.agent_id.clone() };
                let mut message = NewMessage::new(&ws, &side, &sender, vec![]);
                message.run = Some((&run_id, run.turn));
                let card = message::insert(tx, message)?;
                message::append(
                    tx,
                    &card,
                    Some(&question),
                    &Part::Question {
                        id: question.clone(),
                        text: "Is the sample complete?".into(),
                        options: vec![],
                        multiple: false,
                        answer: None,
                        answered_by: None,
                        gone: None,
                    },
                )?;
                waits::on(tx, &run, waits::WaitKind::Owner, &format!("question:{question}"), "Sample", None)?;
                Ok(card)
            })
            .unwrap();
    let reply = json!({"id":question,"answer":"Yes"});
    for other in [&d.owner(), &ravi] {
        assert_eq!(other.call("messages.answer", reply.clone()).await.unwrap_err().code, Code::NotFound);
    }
    assert_eq!(
        mina.call("messages.get", json!({"id":card})).await.unwrap()["parts"][0]["answer"],
        Value::Null
    );
    mina.call("messages.answer", reply).await.unwrap();
    assert_eq!(mina.call("messages.get", json!({"id":card})).await.unwrap()["parts"][0]["answer"], "Yes");

    let preview = d.ok("agents.remove_preview", json!({"id":agent})).await;
    let shown = preview["shown"].as_array().unwrap();
    for label in ["Private chats kept", "Private replies stopped"] {
        assert!(shown.iter().any(|line| line["label"] == label && line["text"] == "1"), "{preview}");
    }
    for hidden in [&side[..], "Private Mina branch", "minaprivatefixture"] {
        assert!(!preview.to_string().contains(hidden), "{preview}");
    }
    for other in [d.owner(), ravi, devi] {
        assert_eq!(other.call(SIDES, json!({"id":cid})).await.unwrap(), json!([]));
        assert!(!other.call("conversations.list", json!({})).await.unwrap().to_string().contains(&side));
        assert_eq!(other.call("messages.get", json!({"id":msg})).await.unwrap_err().code, Code::NotFound);
        assert!(
            other.call("messages.send", json!({"conversation_id":side,"text":"Wrong reader"})).await.is_err()
        );
        assert_eq!(
            other.call("messages.search", json!({"query":"minaprivatefixture"})).await.unwrap(),
            json!([])
        );
        let activity = other.call("activity.list", json!({"limit":100})).await.unwrap().to_string();
        assert!(!activity.contains(&side));
        assert!(!activity.contains(&msg));
    }
    assert_eq!(id(&mina.call(SIDES, json!({"id":cid})).await.unwrap()[0]), side);
    d.k.db()
        .write(|tx| {
            tx.execute("UPDATE devices SET workspaces='[]' WHERE id='Mina'", [])?;
            Ok(())
        })
        .unwrap();
    assert!(mina.call(OPEN, input).await.is_err());
    assert!(mina.call("messages.list", json!({"conversation_id":side})).await.is_err());
    d.ok("conversations.clear", json!({"id":cid})).await;
    gone(&d, &side, &msg, "minaprivatefixture").await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn rejects_a_stale_or_foreign_anchor_and_erases_only_the_linked_side_chats() {
    let d = Desk::new(Scripted::echo()).await;
    let parent = d.ok("conversations.create", json!({})).await;
    let cid = id(&parent);
    let other = d.chat().await;
    let foreign = source(&d, &other, "Unrelated parent.").await;
    assert_eq!(
        d.call(OPEN, request(&parent, &foreign, "Wrong chat")).await.unwrap_err().code,
        Code::NotFound
    );
    let about = source(&d, &cid, "Write to Tara Example at tara@example.test.").await;
    let edit = source(&d, &cid, "An old draft.").await;
    let survivor = source(&d, &cid, "Unrelated content stays.").await;
    d.ok("messages.edit", json!({"id":edit["id"],"text":"The edited draft."})).await;
    assert_eq!(d.call(OPEN, request(&parent, &edit, "Stale")).await.unwrap_err().code, Code::Conflict);
    let edit = d.ok("messages.get", json!({"id":edit["id"]})).await;
    let a = id(&d.ok(OPEN, request(&parent, &about, "About the inquiry")).await);
    let b = id(&d.ok(OPEN, request(&parent, &edit, "An exact edit")).await);
    let c = id(&d.ok(OPEN, request(&parent, &survivor, "Keep this")).await);
    let a_sent = d.say(&a, "erasedsidefixture").await;
    d.until(&text(&a_sent, "run_id"), "done").await;
    d.ok("messages.edit", json!({"id":about["id"],"text":"The latest draft is ready."})).await;
    let b_sent = d.say(&b, "deletedsidefixture").await;
    d.until(&text(&b_sent, "run_id"), "done").await;
    d.ok("messages.remove", json!({"id":edit["id"]})).await;
    gone(&d, &b, &text(&b_sent, "message_id"), "deletedsidefixture").await;
    d.k.forget(
        "owner",
        &Forget {
            workspace_id: d.owner().workspace().unwrap().into(),
            names: vec!["Tara Example".into()],
            addresses: vec!["tara@example.test".into()],
            ..Default::default()
        },
    )
    .unwrap();
    gone(&d, &a, &text(&a_sent, "message_id"), "erasedsidefixture").await;
    assert_eq!(id(&d.ok(SIDES, json!({"id":cid})).await[0]), c);
    d.ok("conversations.remove", json!({"id":cid})).await;
    assert_eq!(d.call("conversations.get", json!({"id":c})).await.unwrap_err().code, Code::NotFound);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn private_usage_stays_local_after_removing_the_source_message() {
    use chausar_server::transfer::pack;
    let d = common::metered_desk(None).await;
    let ws = testkit::first_workspace(&d.k);
    let parent = d.ok("conversations.create", json!({"title": "Portable discussion"})).await;
    let cid = id(&parent);
    let anchor = source(&d, &cid, "Original for a private question").await;
    let side = id(&d.ok(OPEN, request(&parent, &anchor, "Private billing question")).await);
    let shared_run = text(&d.say(&cid, "Visible follow-up").await, "run_id");
    d.until(&shared_run, "done").await;
    let private_run = text(&d.say(&side, "Only in the private transcript").await, "run_id");
    d.until(&private_run, "done").await;
    let count = || {
        d.k.db()
            .read(|db| {
                Ok(db.query_row("SELECT count(*) FROM usage_records WHERE workspace_id=?1", [&ws], |r| {
                    r.get::<_, i64>(0)
                })?)
            })
            .unwrap()
    };
    let local = count();
    assert!(local >= 2);
    for state in ["before", "after"] {
        if state == "after" {
            d.ok("messages.remove", json!({"id":anchor["id"]})).await;
            assert!(d.call("conversations.get", json!({"id":side})).await.is_err());
        }
        for (kind, ticket) in [("export", None), ("move", Some("synthetic-ticket"))] {
            let file = d.home.root().join(format!("{state}-{kind}.chausar"));
            let packed = pack::export(&d.k, &ws, ticket, &file).unwrap();
            assert_eq!(packed.rows["usage_records"], u64::try_from(local - 1).unwrap(), "{state} {kind}");
            let bytes = std::fs::read(file).unwrap();
            let text = String::from_utf8_lossy(&bytes);
            assert!(text.contains(&shared_run));
            assert!(!text.contains(&private_run), "{state} {kind}");
            assert!(!text.contains("Private billing question"));
        }
        assert_eq!(count(), local);
    }
    d.k.shutdown().await;
}
