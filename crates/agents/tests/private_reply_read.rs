//! Exercise the real direct-chat tool host and the runtime's separate tool echo.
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
    testkit::{Scripted, Step, answer, call, fail},
};
use common::{Desk, World, id, inside, modules, text};
use serde_json::{Value, json};
use std::sync::Arc;

const PATH: &str = "Delivery/शीर्षक.qw91";
const FIRST: &str = "LimeHarbour first";
const FINAL: &str = "LimeHarbour नमस्ते";
const BINARY: &str = "AAH/AAg=";

fn draft(text: &str) -> Step {
    call("files.write", json!({"path":PATH,"text":text,"attach_to_reply":true}))
}

async fn open(brain: Arc<Scripted>) -> Desk {
    let (home, clock, world) =
        (testkit::temp_home(), Clock::manual(testkit::START), Arc::new(World::default()));
    let mut all = modules(&brain, &world);
    all.push(Box::<FilesModule>::default());
    all.push(Box::<chausar_server::ServerModule>::default());
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.unwrap();
    Desk { k, home, clock, brain, world }
}

async fn start(d: &Desk, n: usize) -> (String, String) {
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Prepare and check the captions.").await, "run_id");
    testkit::eventually("the checks finished", || d.brain.last().is_some_and(|s| s.results.len() == n)).await;
    (chat, run)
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

async fn private(d: &Desk, chat: &str, run: &str) -> Value {
    let calls = d.ok("runs.calls", json!({"id":run})).await;
    let messages = d.ok("messages.list", json!({"conversation_id":chat})).await;
    for surface in [&calls, &messages, &d.run(run).await] {
        let s = surface.to_string();
        assert!(!s.contains("LimeHarbour") && !s.contains(BINARY), "{s}");
    }
    d.owner().read(|db| {
        assert!(!db.prepare("SELECT 1 FROM run_calls WHERE run_id=? AND name='files.read' AND state='done' AND digest='' AND (output IS NOT NULL OR input<>'{}')")?.exists([run])?);
        assert!(!db.prepare("SELECT 1 FROM agent_sessions WHERE conversation_id=? AND session IS NOT NULL")?.exists([chat])?);
        assert!(!db.prepare("SELECT 1 FROM receipts WHERE tool='files.read'")?.exists([])?);
        assert!(!db.prepare("SELECT 1 FROM events WHERE data LIKE '%LimeHarbour%' OR data LIKE '%AAH/AAg=%'")?.exists([])?);
        Ok(())
    }).unwrap();
    assert!(!d.ok("runs.sources", json!({"id":run})).await.to_string().contains("qw91"));
    assert!(!d.ok("files.agent_results", json!({})).await.to_string().contains("qw91"));
    assert!(d.call("files.read", json!({"path":PATH})).await.is_err());
    assert!(d.call("files.preview", json!({"path":PATH})).await.is_err());
    assert_eq!(d.ok("files.search", json!({"query":"LimeHarbour"})).await, json!([]));
    calls
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_writing_turn_can_check_and_revise_the_unpublished_file() {
    let d = open(Scripted::new([
        call(
            "files.write",
            json!({"path":"owned.txt","expect_version":1,"attach_to_reply":true,"text":"Edited"}),
        ),
        draft(FIRST),
        call("files.read", json!({"path":PATH})),
        draft(FINAL),
        call("tools.call", json!({"name":"files.read","input":{"path":PATH}})),
        call("files.read", json!({"path":PATH,"version":1})),
        call("files.read", json!({"path":PATH,"version":3})),
        call("files.read", json!({"path":"owned.txt"})),
        Step::AwaitSteer,
        answer("Ready."),
    ]))
    .await;
    let owned = d.ok("files.write", json!({"path":"owned.txt","text":"Original"})).await;
    let (chat, run) = start(&d, 8).await;
    let seen = d.brain.last().unwrap();
    let result = |i: usize| inside(seen.results[i].as_ref().unwrap());
    assert_eq!(result(2)["text"], FIRST);
    assert_eq!(result(4)["text"], FINAL);
    assert_eq!(result(4)["file"]["version"], 2);
    assert_eq!(result(5)["text"], FIRST);
    assert_eq!(seen.results[6].as_ref().unwrap_err().code, Code::NotFound);
    assert_eq!(result(7)["text"], "Edited");
    assert_eq!(d.ok("files.read", json!({"id":owned["id"]})).await["text"], "Edited");

    let file = result(4)["file"].clone();
    let tools = host(&d, &run);
    for (version, body) in [(1, FIRST), (2, FINAL)] {
        let v = tools.call("files.read", json!({"id":file["id"],"version":version})).await.unwrap();
        assert_eq!(inside(&v)["text"], body);
    }
    let calls = private(&d, &chat, &run).await;
    let reads: Vec<_> = calls
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["name"] == "files.read" && c["state"] == "done")
        .collect();
    assert_eq!(reads.iter().filter(|c| c["output"].is_null()).count(), 5);
    assert!(reads.iter().any(|c| c["output"]["text"] == "Edited"));
    let read = reads.iter().find(|c| c["output"].is_null()).unwrap();
    assert!(tools.call("runs.output", json!({"call_id":read["id"]})).await.is_err());
    let agent = id(&d.lead().await);
    let bare = d
        .owner()
        .with_actor(Actor::Agent { agent_id: agent.clone(), run_id: run.clone() })
        .with_tool_call(&id(read));
    assert!(bare.call("files.read", json!({"id":file["id"]})).await.is_err());
    assert!(d.call("files.preview", json!({"id":file["id"]})).await.is_err());

    let other = d.chat().await;
    d.brain.then([
        call("files.read", json!({"id":file["id"],"version":1})),
        call("files.read", json!({"path":PATH})),
        call("files.read", json!({"path":PATH,"run_id":run,"conversation_id":chat,"tool_call":read["id"]})),
        answer("Unavailable."),
    ]);
    let other_run = text(&d.say(&other, "Check these files.").await, "run_id");
    assert_eq!(d.until(&other_run, "done").await["agent_id"], agent);
    let other_seen = d.brain.last().unwrap();
    assert_eq!(other_seen.results.len(), 3);
    assert!(other_seen.results.iter().all(Result::is_err));
    private(&d, &chat, &run).await;

    d.ok("messages.send", json!({"conversation_id":chat,"mode":"steer","text":"Finish."})).await;
    d.until(&run, "done").await;
    assert_eq!(d.ok("files.read", json!({"id":file["id"]})).await["text"], FINAL);
    assert_eq!(d.ok("files.read", json!({"id":file["id"],"version":1})).await["text"], FIRST);
    let messages = d.ok("messages.list", json!({"conversation_id":chat})).await;
    assert!(!messages.to_string().contains("LimeHarbour"));
    assert!(messages.as_array().unwrap().iter().any(|m| {
        m["parts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["type"] == "file" && p["file_id"] == file["id"] && p["version"] == 2)
    }));
    assert!(tools.call("files.read", json!({"id":file["id"]})).await.is_err());
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_turn_keeps_neither_the_binary_read_nor_a_provider_error_echo() {
    let d = open(Scripted::new([
        call("files.write", json!({"path":PATH,"base64":BINARY,"attach_to_reply":true})),
        call("files.read", json!({"path":PATH,"encoding":"base64"})),
        Step::AwaitSteer,
        fail(Code::Internal, BINARY),
    ]))
    .await;
    let (chat, run) = start(&d, 2).await;
    assert_eq!(inside(d.brain.last().unwrap().results[1].as_ref().unwrap())["base64"], BINARY);
    private(&d, &chat, &run).await;
    d.ok("messages.send", json!({"conversation_id":chat,"mode":"steer","text":"Finish."})).await;
    d.until(&run, "failed").await;
    private(&d, &chat, &run).await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_live_read_still_requires_policy_and_an_intact_write_receipt() {
    let d = open(Scripted::new([draft(FIRST), Step::Hang])).await;
    let (chat, run) = start(&d, 1).await;
    let tools = host(&d, &run);
    let input = json!({"path":PATH});
    let rule = d
        .ok(
            "permissions.save",
            json!({"policy":{
                "title":"Block file reads","rule":"deny","scope":{"tools":["files.read"]}
            }}),
        )
        .await;
    let denial = tools.call("files.read", input.clone()).await.unwrap_err();
    assert_eq!(denial.code, Code::Denied);
    d.ok("permissions.remove", json!({"id":rule["id"]})).await;
    assert_eq!(inside(&tools.call("files.read", input.clone()).await.unwrap())["text"], FIRST);
    d.owner()
        .write(|tx| {
            tx.execute("UPDATE run_calls SET output=NULL WHERE run_id=? AND name='files.write'", [&run])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(tools.call("files.read", input).await.unwrap_err().code, Code::NotFound);
    d.ok("runs.stop", json!({"id":run})).await;
    d.until(&run, "stopped").await;
    private(&d, &chat, &run).await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_follow_up_suggestion_gets_only_the_question_and_finished_answer() {
    let brain = Scripted::new([
        draft(FIRST),
        call("files.read", json!({"path":PATH})),
        draft(FINAL),
        answer("The captions are ready."),
    ]);
    brain.then([answer("Which language is next?")]);
    let d = open(brain).await;
    let agent = d.review_agent().await;
    d.allow_reviews(&agent, 10, false).await;
    let chat = d.chat().await;
    d.ok("conversations.set_suggestions", json!({"conversation_id":chat,"enabled":true})).await;
    let run = text(&d.say(&chat, "Prepare the captions.").await, "run_id");
    d.until(&run, "done").await;
    testkit::eventually("a suggestion", || d.brain.seen().len() == 2).await;
    let seen = d.brain.seen();
    assert_eq!(inside(seen[0].results[1].as_ref().unwrap())["text"], FIRST);
    let sample = &seen[1];
    assert!(sample.text().contains("The captions are ready."));
    assert!(sample.history.is_empty() && sample.session.is_none());
    assert!(!sample.text().contains("LimeHarbour") && !sample.system.contains("LimeHarbour"));
    d.k.shutdown().await;
}
