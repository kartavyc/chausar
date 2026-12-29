//! A checked write may target an unpublished reply or a live workspace file.
mod common;

use chausar_agents::{
    agent,
    run::{self, live::Live, write::Writer},
    toolbox::Toolbox,
};
use chausar_files::FilesModule;
use chausar_kernel::{Actor, Clock, Code, testkit};
use chausar_providers::{
    runtime::ToolHost,
    testkit::{Scripted, Step, answer, call},
};
use common::{Desk, World, inside, modules, text};
use serde_json::{Value, json};
use std::sync::Arc;

const PATH: &str = "Delivery/शीर्षक.q91";
const FIRST: &str = "PetalDraft one";
const SECOND: &str = "PetalDraft two";
const FINAL: &str = "PetalDraft तीन";
const REJECTED: &str = "RefusedRevision";
const BINARY: &str = "AAH/AAg=";

async fn open(steps: impl IntoIterator<Item = Step>) -> Desk {
    let brain = Scripted::new(steps);
    let home = testkit::temp_home();
    let clock = Clock::manual(testkit::START);
    let world = Arc::new(World::default());
    let mut all = modules(&brain, &world);
    all.push(Box::<FilesModule>::default());
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.unwrap();
    Desk { k, home, clock, brain, world }
}

fn first() -> Step {
    call("files.write", json!({"path":PATH,"attach_to_reply":true,"text":FIRST}))
}

fn host(d: &Desk, run: &str) -> Toolbox {
    let (run, profile) = d
        .owner()
        .read(|db| {
            let r = run::get(db, run)?;
            let profile = agent::get(db, &r.agent_id)?;
            Ok((r, profile))
        })
        .unwrap();
    let ctx = d.owner().with_actor(Actor::Agent { agent_id: run.agent_id.clone(), run_id: run.id.clone() });
    let writer = Arc::new(Writer::new(&d.k, Arc::new(Live::default()), &run, Default::default()));
    Toolbox::new(ctx, profile, &run, Some(writer)).unwrap()
}

fn hidden(d: &Desk) {
    d.owner()
        .read(|db| {
            for table in [
                "run_calls",
                "message_parts",
                "messages",
                "approvals",
                "events",
                "run_inputs",
                "jobs",
                "decisions",
            ] {
                let mut q = db.prepare(&format!("SELECT * FROM {table}"))?;
                let mut rows = q.query([])?;
                while let Some(row) = rows.next()? {
                    for i in 0..row.as_ref().column_count() {
                        if let Ok(v) = row.get::<_, String>(i) {
                            for needle in ["PetalDraft", REJECTED, BINARY, "PrivateNote"] {
                                assert!(!v.contains(needle), "unpublished data in {table}");
                            }
                        }
                    }
                }
            }
            Ok(())
        })
        .unwrap();
}

async fn delivered(d: &Desk, chat: &str, file: &Value, version: u32, body: &str) {
    let messages = d.ok("messages.list", json!({"conversation_id":chat})).await;
    assert!(!messages.to_string().contains("PetalDraft"));
    let parts: Vec<_> = messages
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|m| m["parts"].as_array().unwrap())
        .filter(|p| p["type"] == "file")
        .collect();
    assert_eq!(parts.len(), 1, "{messages}");
    assert_eq!(parts[0]["file_id"], file["id"]);
    assert_eq!(parts[0]["version"], version);
    assert_eq!(d.ok("files.read", json!({"id":file["id"]})).await["text"], body);
    assert_eq!(d.ok("files.read", json!({"id":file["id"],"version":1})).await["text"], FIRST);
}

#[tokio::test(flavor = "multi_thread")]
async fn checked_revisions_use_the_latest_private_history_and_keep_rejections_hidden() {
    let d = open([
        first(),
        call(
            "tools.call",
            json!({"name":"files.write","input":{
                "path":PATH,"text":SECOND,"note":"PrivateNote","expect_version":1,"attach_to_reply":true
            }}),
        ),
        call("files.write", json!({"path":PATH,"base64":BINARY,"expect_version":1,"attach_to_reply":true})),
        call("files.write", json!({"path":PATH,"text":REJECTED,"expect_id":"wrong","attach_to_reply":true})),
        Step::AwaitSteer,
        answer("Ready."),
    ])
    .await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Prepare captions.").await, "run_id");
    testkit::eventually("checked writes", || d.brain.last().is_some_and(|s| s.results.len() == 4)).await;
    let seen = d.brain.last().unwrap();
    let first = inside(seen.results[0].as_ref().unwrap());
    let second = inside(seen.results[1].as_ref().unwrap());
    assert_eq!(second["id"], first["id"]);
    assert_eq!(second["version"], 2);
    assert!(seen.results[2..].iter().all(Result::is_err));
    let tools = host(&d, &run);
    let revise = |version: u32, body: &str| {
        json!({
            "path":"delivery/./शीर्षक.q91","expect_id":second["id"],"expect_version":version,
            "text":body,"attach_to_reply":true
        })
    };
    for version in [0, 1, 3] {
        let err = tools.call("files.write", revise(version, REJECTED)).await.unwrap_err();
        assert_eq!(err.code, Code::Conflict);
    }
    let same = inside(&tools.call("files.write", revise(2, SECOND)).await.unwrap());
    assert_eq!(same["version"], 2);
    let changed = inside(&tools.call("files.write", revise(2, FINAL)).await.unwrap());
    assert_eq!(changed["id"], second["id"]);
    assert_eq!(changed["version"], 3);
    assert!(d.call("files.read", json!({"id":first["id"]})).await.is_err());
    hidden(&d);
    d.ok("messages.send", json!({"conversation_id":chat,"mode":"steer","text":"Finish."})).await;
    d.until(&run, "done").await;
    delivered(&d, &chat, &first, 3, FINAL).await;
    assert_eq!(d.ok("files.read", json!({"id":first["id"],"version":2})).await["text"], SECOND);
    let calls = d.ok("runs.calls", json!({"id":run})).await.to_string();
    assert!(!calls.contains(REJECTED) && !calls.contains(BINARY));
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_matching_workspace_edit_can_bypass_staging() {
    let d = open([first(), Step::Hang]).await;
    let live = d.ok("files.write", json!({"path":"other.txt","text":"Owner"})).await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Prepare a file.").await, "run_id");
    testkit::eventually("draft", || d.brain.last().is_some_and(|s| s.results.len() == 1)).await;
    let draft = inside(d.brain.last().unwrap().results[0].as_ref().unwrap());
    let tools = host(&d, &run);
    let edit = |path: &str, id: &Value, version: u32| {
        json!({
            "path":path,"expect_id":id,"expect_version":version,"attach_to_reply":true,"text":REJECTED
        })
    };
    for input in [
        edit("other.txt", &draft["id"], 1),
        edit("other.txt", &live["id"], 2),
        edit("other.txt", &json!(123), 1),
        json!({"path":"other.txt","expect_id":live["id"],"expect_version":"1","attach_to_reply":true,"text":REJECTED}),
        edit("absent.txt", &Value::Null, 1),
        edit(PATH, &live["id"], 1),
    ] {
        assert!(tools.call("files.write", input).await.is_err());
    }
    let revised = tools
        .call(
            "files.write",
            json!({
                "path":PATH,"expect_id":draft["id"],"attach_to_reply":true,"text":SECOND
            }),
        )
        .await
        .unwrap();
    assert_eq!(inside(&revised)["version"], 2);
    let competing = d.ok("files.write", json!({"path":PATH,"text":"Independent"})).await;
    for id in [&draft["id"], &Value::Null] {
        assert!(tools.call("files.write", edit(PATH, id, 1)).await.is_err());
    }
    assert_eq!(d.ok("files.read", json!({"id":competing["id"]})).await["text"], "Independent");
    tools.call("files.write", json!({
        "path":"other.txt","expect_id":live["id"],"expect_version":1,"attach_to_reply":true,"text":"Edited"
    })).await.unwrap();
    assert_eq!(d.ok("files.read", json!({"id":live["id"]})).await["text"], "Edited");
    d.ok("runs.stop", json!({"id":run})).await;
    d.until(&run, "stopped").await;
    hidden(&d);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn checked_revision_can_wait_for_its_own_private_approval() {
    let d = open([first(), answer("Waiting.")]).await;
    d.ok(
        "permissions.save",
        json!({"policy":{"title":"Review files","rule":"ask","scope":{"tools":["files.write"]}}}),
    )
    .await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Prepare a file.").await, "run_id");
    d.until(&run, "waiting").await;
    let first = d.ok("approvals.list", json!({"state":"pending"})).await[0].clone();
    d.brain.then([
        call(
            "files.write",
            json!({"path":PATH,"expect_version":1,"attach_to_reply":true,"text":SECOND,"note":"PrivateNote"}),
        ),
        answer("Waiting again."),
    ]);
    let yes = |a: &Value| json!({"id":a["id"],"approve":true,"seen":a["facts"]["bound"]});
    d.ok("approvals.answer", yes(&first)).await;
    testkit::eventually("revision requested", || d.brain.seen().len() == 2).await;
    d.until(&run, "waiting").await;
    let req = d.ok("approvals.list", json!({"state":"pending"})).await[0].clone();
    assert_eq!(req["input"]["text"], SECOND);
    assert_eq!(req["input"]["expect_version"], 1);
    assert_eq!(req["private_reply"], true);
    assert!(req["facts"]["shown"].to_string().contains(SECOND));
    let masked = testkit::agent(&d.k, "other").call("approvals.get", json!({"id":req["id"]})).await.unwrap();
    assert!(!masked.to_string().contains(SECOND));
    assert!(masked.get("private_reply").is_none());
    let mut edited = yes(&req);
    edited["input"] = json!({"path":"elsewhere.txt","text":SECOND,"expect_version":1});
    assert!(d.call("approvals.answer", edited).await.is_err());
    hidden(&d);
    assert!(d.call("files.read", json!({"path":PATH})).await.is_err());
    d.brain.then([answer("Ready.")]);
    d.ok("approvals.answer", yes(&req)).await;
    d.until(&run, "done").await;
    let file = d.ok("files.get", json!({"path":PATH})).await;
    delivered(&d, &chat, &file, 2, SECOND).await;
    d.k.shutdown().await;
}
