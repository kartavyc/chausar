//! A missing receipt cannot turn a private revision into an ordinary edit or
//! make an earlier version current. Exercise admission through the real host.
mod common;

use chausar_agents::{
    agent,
    run::{self, live::Live, write::Writer},
    toolbox::Toolbox,
};
use chausar_files::FilesModule;
use chausar_kernel::{Actor, Clock, Code, Home, testkit};
use chausar_providers::{
    runtime::ToolHost,
    testkit::{Scripted, Step, answer, call},
};
use common::{Desk, World, inside, modules, text};
use serde_json::{Value, json};
use std::sync::Arc;

// The host redacts the stem of this fictional name before admission.
const PATH: &str = "Delivery/sketches_for_client.z93q";
const ALIAS: &str = "delivery/./SKETCHES_FOR_CLIENT.Z93Q";
const CHANGE: &str = "Unpublished lilac captions";

fn draft(body: &str) -> Step {
    call("files.write", json!({"path":PATH, "text":body, "attach_to_reply":true}))
}

fn edit(path: &str, body: &str) -> Value {
    json!({"path":path, "text":body, "attach_to_reply":true, "expect_version":1})
}

async fn open(home: Home, brain: Arc<Scripted>) -> Desk {
    let clock = Clock::manual(testkit::START);
    let world = Arc::new(World::default());
    let mut all = modules(&brain, &world);
    all.push(Box::<FilesModule>::default());
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.unwrap();
    Desk { k, home, clock, brain, world }
}

async fn start(d: &Desk, count: usize) -> String {
    let run = text(&d.say(&d.chat().await, "Prepare captions.").await, "run_id");
    testkit::eventually("draft staged", || d.brain.last().is_some_and(|s| s.results.len() == count)).await;
    assert!(d.brain.last().unwrap().results.iter().all(Result::is_ok));
    run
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

fn damage(d: &Desk, run: &str, sql: &str) {
    d.owner()
        .write(|tx| {
            assert_eq!(tx.execute(sql, [run])?, 1);
            Ok(())
        })
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn losing_a_private_write_does_not_authorize_overwriting_a_competing_save() {
    for change in [
        "UPDATE run_calls SET state='lost',output=NULL WHERE run_id=?",
        "DELETE FROM run_calls WHERE run_id=?",
        "UPDATE run_calls SET output=NULL WHERE run_id=?",
    ] {
        let d = open(testkit::temp_home(), Scripted::new([draft("First"), Step::Hang])).await;
        let run = start(&d, 1).await;
        let calls = d.ok("runs.calls", json!({"id":run})).await;
        assert!(calls[0]["input"]["path"].as_str().unwrap().contains("[redacted]"));
        damage(&d, &run, change);
        d.owner()
            .read(|db| {
                let marker: Value = db.query_row(
                    "SELECT data FROM events WHERE topic='runs' AND kind='reply_staged' AND entity_id=?",
                    [&run],
                    |r| chausar_kernel::json_col(r, "data"),
                )?;
                assert_eq!(marker.as_object().unwrap().len(), 1);
                let digest = marker["path_digest"].as_str().unwrap();
                assert_eq!(hex::decode(digest).unwrap().len(), 32);
                Ok(())
            })
            .unwrap();
        let live = d.ok("files.write", json!({"path":PATH,"text":"Independent"})).await;
        let tools = host(&d, &run);
        for path in [PATH, ALIAS] {
            let result = tools.call("files.write", edit(path, CHANGE)).await;
            assert_eq!(d.ok("files.read", json!({"id":live["id"]})).await["text"], "Independent", "{change}");
            assert_eq!(result.unwrap_err().code, Code::Conflict);
        }
        assert!(!d.ok("runs.calls", json!({"id":run})).await.to_string().contains(CHANGE));

        // Other paths, another run and the explicit live identity remain unambiguous.
        d.ok("files.write", json!({"path":"other.txt","text":"Other"})).await;
        tools.call("files.write", edit("other.txt", "Edited")).await.unwrap();
        d.brain.then([call("files.write", edit(PATH, "Second run")), answer("Ready.")]);
        let other = text(&d.say(&d.chat().await, "Edit the saved file.").await, "run_id");
        d.until(&other, "done").await;
        assert_eq!(d.ok("files.read", json!({"id":live["id"]})).await["text"], "Second run");
        let mut explicit = edit(PATH, "By ID");
        explicit["expect_id"] = live["id"].clone();
        explicit["expect_version"] = json!(2);
        tools.call("files.write", explicit).await.unwrap();
        assert_eq!(d.ok("files.read", json!({"id":live["id"]})).await["text"], "By ID");
        d.ok("runs.stop", json!({"id":run})).await;
        d.until(&run, "stopped").await;
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_success_cannot_make_an_older_private_version_readable() {
    for change in [
        "UPDATE run_calls SET output=NULL WHERE run_id=? AND output->>'$.version'=2",
        "UPDATE run_calls SET output='{}' WHERE run_id=? AND output->>'$.version'=2",
    ] {
        let d = open(testkit::temp_home(), Scripted::new([draft("First"), draft(CHANGE), Step::Hang])).await;
        let run = start(&d, 2).await;
        let tools = host(&d, &run);
        let file = inside(d.brain.last().unwrap().results[1].as_ref().unwrap());
        let read = |input| tools.call("files.read", input);
        assert_eq!(inside(&read(json!({"path":ALIAS})).await.unwrap())["text"], CHANGE);
        tools
            .call("files.write", json!({"path":"other.txt","text":"Other","attach_to_reply":true}))
            .await
            .unwrap();
        damage(&d, &run, change);
        for input in [json!({"path":PATH}), json!({"id":file["id"]}), json!({"path":ALIAS,"version":1})] {
            assert_eq!(read(input).await.unwrap_err().code, Code::NotFound);
        }
        assert_eq!(inside(&read(json!({"path":"other.txt"})).await.unwrap())["text"], "Other");
        d.ok("runs.stop", json!({"id":run})).await;
        d.until(&run, "stopped").await;
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn restart_drops_the_draft_but_does_not_turn_a_retry_into_a_live_edit() {
    let d = open(testkit::temp_home(), Scripted::new([draft("First"), Step::Hang])).await;
    let run = start(&d, 1).await;
    let draft = inside(d.brain.last().unwrap().results[0].as_ref().unwrap());
    damage(&d, &run, "DELETE FROM run_calls WHERE run_id=?");
    let live = d.ok("files.write", json!({"path":PATH,"text":"Independent"})).await;
    d.brain.then([call("files.write", edit(PATH, CHANGE)), answer("Could not revise.")]);
    let home = testkit::power_cut(&d.k).home(&d.k).await;
    let d = open(home, d.brain).await;
    d.until(&run, "done").await;
    assert_eq!(d.brain.last().unwrap().results[0].as_ref().unwrap_err().code, Code::Conflict);
    assert_eq!(d.ok("files.read", json!({"id":live["id"]})).await["text"], "Independent");
    assert!(d.call("files.read", json!({"id":draft["id"]})).await.is_err());
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ineligible_latest_receipt_cannot_be_skipped_during_lookup() {
    let d = open(testkit::temp_home(), Scripted::new([draft("First"), draft(CHANGE), Step::Hang])).await;
    let run = start(&d, 2).await;
    let tools = host(&d, &run);
    // Leave both rows in place. Checking the receipt before selecting the
    // latest write would make the first row appear to be current.
    damage(&d, &run, "UPDATE run_calls SET effect='read' WHERE run_id=? AND output->>'$.version'=2");
    assert_eq!(tools.call("files.read", json!({"path":PATH})).await.unwrap_err().code, Code::NotFound);
    d.ok("runs.stop", json!({"id":run})).await;
    d.until(&run, "stopped").await;
    d.k.shutdown().await;
}
