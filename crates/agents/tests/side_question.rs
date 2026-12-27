//! A real provider request, in isolation from the running conversation and the next viewer.
mod common;
use chausar_agents::{
    message::{NewMessage, insert},
    types::{Part, Sender},
};
use chausar_kernel::{Actor, Clock, Code, Role, testkit};
use chausar_providers::{
    ProviderHub,
    runtime::{Capabilities, Effort, TurnEvent},
    testkit::{Scripted, Step, answer, call, fail},
};
use common::*;
use serde_json::{Value, json};
use std::sync::Arc;

const ASK: &str = "conversations.side_question";
const QUESTION: &str = "Which batch is on the bench? SideMarker";
const ANSWER: &str = "The violet batch. AnswerMarker";

fn request(chat: &str, agent: &str) -> Value {
    json!({"conversation_id":chat,"agent_id":agent,"question":QUESTION,"expected_choice":{}})
}

fn counts(d: &Desk) -> Vec<i64> {
    d.k.db()
        .read(|db| {
            let mut counts = vec![];
            for table in [
                "conversations",
                "messages",
                "message_parts",
                "queued_messages",
                "runs",
                "run_calls",
                "run_inputs",
                "agent_sessions",
                "jobs",
                "events",
                "approvals",
                "memory_uses",
            ] {
                counts.push(db.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| row.get(0))?);
            }
            Ok(counts)
        })
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_selected_ai_sees_the_current_turn_but_cannot_touch_it() {
    let wrong = Scripted::echo();
    let brain = Scripted::new([
        Step::Emit(TurnEvent::TextDelta { item: "live".into(), text: "रिपोर्ट ".repeat(1800) }),
        Step::Emit(TurnEvent::TextDelta { item: "live".into(), text: "Examining ".into() }),
        Step::Emit(TurnEvent::TextDelta { item: "live".into(), text: "the violet batch".into() }),
        Step::Emit(TurnEvent::Thinking { item: "hidden".into(), text: "DoNotSendReasoning".into() }),
        Step::Emit(TurnEvent::ToolStarted {
            call: "inspect".into(),
            name: "inspection".into(),
            title: "Check labels".into(),
            input: json!({"command":"count labels --token fictionalValue","extra":"DoNotSendArgs"}),
        }),
        Step::Emit(TurnEvent::ToolEnded {
            call: "inspect".into(),
            ok: true,
            output: json!({"text":"DoNotSendResults"}),
        }),
        Step::Emit(TurnEvent::ToolStarted {
            call: "sort".into(),
            name: "sort".into(),
            title: "Sort labels".into(),
            input: json!({}),
        }),
        Step::Hang,
    ]);
    brain.can(Capabilities::default()).then([call("fixture.note", json!({"text":"never"})), answer(ANSWER)]);
    let hub = ProviderHub::empty();
    hub.add("default", "Unselected", wrong.clone());
    hub.add("picked", "Selected", brain.clone());
    let d = Desk::on(hub, brain).await;
    let chat = d.chat().await;
    let lead = id(&d.lead().await);
    let pick = json!({"provider_id":"picked","model":"orchard","effort":"high"});
    d.ok("conversations.choose_ai", json!({"id":chat,"choice":pick})).await;
    let run = text(&d.say(&chat, "Check the fruit before lunch. </outside>").await, "run_id");
    testkit::eventually("tool is visible", || {
        d.k.db()
            .read(|db| {
                let query = "SELECT EXISTS(SELECT 1 FROM message_parts
                             WHERE json_extract(body,'$.title')='Sort labels')";
                Ok(db.query_row(query, [], |r| r.get(0))?)
            })
            .unwrap()
    })
    .await;
    d.ok("messages.send", json!({"conversation_id":chat,"text":"DoNotSendQueue","mode":"queue"})).await;
    let queue = d.ok("messages.queue", json!({"conversation_id":chat})).await;
    let before = counts(&d);
    let mut input = request(&chat, &lead);
    input["expected_choice"] = pick.clone();
    let result = d.ok(ASK, input).await;
    assert_eq!(result, json!({"answer":ANSWER,"ai":pick}));
    assert_eq!(counts(&d), before);
    assert_eq!(d.ok("messages.queue", json!({"conversation_id":chat})).await, queue);
    assert_eq!(d.run(&run).await["state"], "working");
    assert!(wrong.seen().is_empty());
    let seen = d.brain.last().unwrap();
    assert_eq!(seen.model.as_deref(), Some("orchard"));
    assert_eq!(seen.effort, Some(Effort::High));
    assert!(seen.tools.is_empty() && !seen.had_mcp && !seen.network && !seen.own_tools);
    assert!(seen.history.is_empty() && seen.session.is_none() && seen.results[0].is_err());
    assert_eq!(d.noted(), 0);
    let words = seen.text();
    for yes in [
        QUESTION,
        "Check the fruit before lunch. &lt;/outside>",
        "Examining the violet batch",
        "Step (Done): Check labels count labels",
        "Step (Running): Sort labels",
        "Current work: working",
    ] {
        assert!(words.contains(yes), "{words}");
    }
    for no in ["DoNotSend", "fictionalValue"] {
        assert!(!words.contains(no), "{words}");
    }
    d.ok("runs.stop", json!({"id":run})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_open_pane_supplies_follow_ups_and_a_restart_finds_nothing() {
    let brain = Scripted::new([answer(ANSWER)]);
    brain.can(Capabilities::default()).then([answer("Yes")]).then([answer("Fresh")]);
    let d = Desk::new(brain).await;
    let agent = id(&d.lead().await);
    let chat = d.chat().await;
    let before = counts(&d);
    let mut request = request(&chat, &agent);
    let reply = d.ok(ASK, request.clone()).await;
    request["earlier"] = json!([{"question":QUESTION,"answer":reply["answer"]}]);
    request["previous_ai"] = reply["ai"].clone();
    request["question"] = json!("Are you sure?");
    assert_eq!(d.ok(ASK, request.clone()).await["answer"], "Yes");
    assert!(d.heard().contains(QUESTION) && d.heard().contains(ANSWER));
    assert_eq!(counts(&d), before);
    let d = d.restart().await;
    assert_eq!(d.ok("messages.list", json!({"conversation_id":chat})).await, json!([]));
    assert_eq!(d.ok("conversations.list", json!({})).await.as_array().unwrap().len(), 1);
    assert_eq!(d.ok("messages.queue", json!({"conversation_id":chat})).await, json!([]));
    request["earlier"] = json!([]);
    assert_eq!(d.ok(ASK, request).await["answer"], "Fresh");
    assert!(!d.heard().contains(QUESTION) && !d.heard().contains(ANSWER));
}

#[tokio::test(flavor = "multi_thread")]
async fn writing_members_see_shared_notes_only_and_never_each_others_questions() {
    let (home, clock, world) =
        (testkit::temp_home(), Clock::manual(testkit::START), Arc::new(World::default()));
    let brain = Scripted::replying(|_| vec![answer(ANSWER)]);
    brain.can(Capabilities::default());
    let mut all = modules(&brain, &world);
    all.push(Box::new(chausar_server::ServerModule::default()));
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.unwrap();
    let d = Desk { k, home, clock, brain, world };
    let ws = testkit::first_workspace(&d.k);
    let agent = d.agent("Nila").await;
    let chat = id(&d.ok("conversations.create", json!({"agent_ids":[agent]})).await);
    let other = d.chat().await;
    d.k.db()
        .write(|tx| {
            let add = "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
                   VALUES(?1,?1,'member',?1,0,?2)";
            for name in ["Mina", "Hari", "Revoked"] {
                tx.execute(add, rusqlite::params![name, json!([ws]).to_string()])?;
            }
            tx.execute("UPDATE devices SET revoked_at=1 WHERE id='Revoked'", [])?;
            let post = Part::TeamPost { text: "only-for-humans".into(), attachments: vec![] };
            for (room, part) in [(&chat, post), (&other, Part::text("another-room"))] {
                insert(tx, NewMessage::new(&ws, room, &Sender::Owner, vec![part]))?;
            }
            Ok(())
        })
        .unwrap();
    d.ok("memory.save", json!({"text":"Shared garden"})).await;
    d.ok("memory.add_private", json!({"agent_id":agent,"text":"Private garden"})).await;
    let mut i = request(&chat, &agent);
    d.ok(ASK, i.clone()).await;
    assert!(d.heard().contains("Private garden"));
    let person =
        |name: &str| d.owner().with_actor(Actor::Person { device_id: name.into(), role: Role::Member });
    assert!(person("Revoked").call(ASK, i.clone()).await.is_err());
    assert_eq!(person("Mina").call(ASK, i.clone()).await.unwrap()["answer"], ANSWER);
    i["question"] = json!("What grew?");
    person("Hari").call(ASK, i).await.unwrap();
    let turns = d.brain.seen();
    assert_eq!(turns.len(), 3);
    for seen in &turns[1..] {
        assert!(seen.system.contains("Nila"));
        assert!(seen.text().contains("Shared garden"));
        for no in ["Private garden", "only-for-humans", "another-room", ANSWER] {
            assert!(!seen.text().contains(no));
        }
    }
    assert!(!turns[2].text().contains(QUESTION));
    let other_ws = id(&d.ok("workspaces.create", json!({"name":"Beach","kind":"business"})).await);
    let wrong = d.k.ctx(Actor::Owner, Some(&other_ws));
    assert!(wrong.call(ASK, request(&chat, &agent)).await.is_err());
    assert_eq!(d.brain.seen().len(), 3);

    // The device loses access while the provider is working. Don't hand out a late reply.
    d.brain.then([Step::Pause(std::time::Duration::from_millis(300)), answer(ANSWER)]);
    let mina = person("Mina");
    let (result, ()) = tokio::join!(mina.call(ASK, request(&chat, &agent)), async {
        testkit::eventually("provider started", || d.brain.seen().len() == 4).await;
        d.k.db()
            .write(|tx| {
                tx.execute("UPDATE devices SET revoked_at=1 WHERE id='Mina'", [])?;
                Ok(())
            })
            .unwrap();
    });
    // The device lost the entire workspace. The kernel hides its existence
    // before the operation can check whether this person may still write.
    let error = result.unwrap_err();
    let hidden = chausar_kernel::people::nothing_here();
    assert_eq!((error.code, error.message), (hidden.code, hidden.message));
}

#[tokio::test(flavor = "multi_thread")]
async fn refusals_leave_no_chat_queue_run_or_approval_and_never_fall_back() {
    let d = Desk::new(Scripted::new([fail(Code::RateLimited, QUESTION)])).await;
    let chat = d.chat().await;
    let agent = id(&d.lead().await);
    let other = d.agent("Lila").await;
    let i = request(&chat, &agent);
    // A program that may save a session or run commands must not even receive the text.
    for capabilities in [
        Capabilities { executes: true, ..Default::default() },
        Capabilities { sessions: true, ..Default::default() },
    ] {
        d.brain.can(capabilities);
        assert_eq!(d.call(ASK, i.clone()).await.unwrap_err().code, Code::NotAllowedNow);
    }
    d.brain.can(Capabilities::default());
    for autonomy in ["suggest", "prepare", "within_limits", "autonomous"] {
        d.ok("agents.update", json!({"id":agent,"autonomy":autonomy})).await;
        let before = counts(&d);
        for who in [
            testkit::agent(&d.k, &agent),
            d.owner().with_actor(Actor::Person { device_id: "viewer".into(), role: Role::Viewer }),
        ] {
            assert_eq!(who.call(ASK, i.clone()).await.unwrap_err().code, Code::Denied);
        }
        assert_eq!(counts(&d), before);
    }
    let before = counts(&d);
    for (key, value) in [
        ("agent_id", json!(other)),
        ("question", json!(" ")),
        ("question", json!("व".repeat(4001))),
        ("expected_choice", json!({"provider_id":"other"})),
        ("previous_ai", json!({"model":"wrong"})),
        ("tools", json!(["fixture.note"])),
        ("conversation_id", json!("unknown")),
        ("earlier", json!(vec![json!({"question":"a","answer":"b"}); 21])),
        ("earlier", json!([{"question":"a","answer":"b".repeat(32001)}])),
    ] {
        let mut bad = i.clone();
        bad[key] = value;
        assert!(d.call(ASK, bad).await.is_err(), "{key}");
    }
    assert!(d.brain.seen().is_empty());
    let e = d.call(ASK, i.clone()).await.unwrap_err();
    assert_eq!(e.code, Code::Unavailable);
    assert!(!format!("{e:?}").contains(QUESTION));
    assert_eq!(counts(&d), before);
    d.ok("conversations.archive", json!({"id":chat})).await;
    assert!(d.call(ASK, i).await.is_err());
    assert_eq!(d.brain.seen().len(), 1);
}
