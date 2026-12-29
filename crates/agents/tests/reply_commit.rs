//! Observe the first durable completion, including the snapshot at which it was emitted.
mod common;

use chausar_files::FilesModule;
use chausar_kernel::{Clock, MINUTE, testkit};
use chausar_providers::testkit::{Scripted, Step, answer, call, say};
use common::*;
use serde_json::{Value, json};
use std::sync::Arc;

async fn desk(steps: impl IntoIterator<Item = Step>) -> Desk {
    let brain = Scripted::new(steps);
    let home = testkit::temp_home();
    let clock = Clock::manual(testkit::START);
    let world = Arc::new(World::default());
    let mut all = modules(&brain, &world);
    all.push(Box::<FilesModule>::default());
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.unwrap();
    let d = Desk { k, home, clock, brain, world };
    d.ok("agents.update", json!({"id":id(&d.lead().await),"notify":"everything"})).await;
    // A subscriber can be scheduled after another commit. Capture exactly what the
    // completion event identified, in a table that rolls back with the event.
    d.owner()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TEMP TABLE completions(message TEXT, run TEXT, state TEXT, files INTEGER);
             CREATE TEMP TRIGGER observe_finish AFTER INSERT ON main.events
             WHEN NEW.topic='messages' AND NEW.kind='state' AND NEW.data->>'$.to'='complete'
             BEGIN
                INSERT INTO completions
                SELECT m.id,r.id,r.state,(
                    SELECT count(*) FROM message_parts p
                    JOIN file_versions v ON v.file_id=p.body->>'$.file_id'
                        AND v.version=p.body->>'$.version' AND v.sha256=p.body->>'$.sha256'
                    WHERE p.message_id=m.id AND p.body->>'$.type'='file')
                FROM messages m JOIN runs r ON r.id=m.run_id WHERE m.id=NEW.entity_id;
             END;",
            )?;
            Ok(())
        })
        .unwrap();
    d
}

fn draft(path: &str, text: &str) -> Step {
    call("files.write", json!({"path":path,"text":text,"attach_to_reply":true}))
}

fn completions(d: &Desk, run: &str) -> Vec<(String, i64)> {
    d.owner()
        .write(|tx| {
            let mut q = tx.prepare("SELECT state,files FROM completions WHERE run=? ORDER BY rowid")?;
            Ok(q.query_map([run], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
        })
        .unwrap()
}

async fn replies(d: &Desk, chat: &str, run: &str) -> Vec<Value> {
    d.ok("messages.list", json!({"conversation_id":chat}))
        .await
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["run_id"] == run && m["sender"]["kind"] == "agent")
        .cloned()
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_first_complete_event_already_has_the_exact_files_and_one_result_per_call() {
    for multiple in [false, true] {
        let mut steps = vec![draft("one.q93", "First")];
        if multiple {
            steps.extend([
                say("Also preparing a note."),
                draft("two.q93", "Second"),
                draft("one.q93", "Revised"),
            ]);
        }
        steps.push(answer("The files are ready."));
        let d = desk(steps).await;
        let chat = d.chat().await;
        let mut events = d.k.db().watch();
        let run = text(&d.say(&chat, "Prepare the files.").await, "run_id");
        let event = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                let event = events.recv().await.unwrap();
                if event.topic == "messages" && event.kind == "state" && event.data["to"] == "complete" {
                    break event;
                }
            }
        })
        .await
        .unwrap();
        let m = d.ok("messages.get", json!({"id":event.entity_id})).await;
        let expected = if multiple { 2 } else { 1 };
        assert_eq!(completions(&d, &run), [("done".into(), expected)]);
        assert_eq!(m["run_id"], run);
        assert_eq!(m["state"], "complete");
        let parts = m["parts"].as_array().unwrap();
        let tools: Vec<_> = parts.iter().filter(|p| p["type"] == "tool").collect();
        assert_eq!(tools.len(), if multiple { 3 } else { 1 });
        assert!(tools.iter().all(|t| t["state"] == "done"), "{tools:?}");
        let files: Vec<_> = parts.iter().filter(|p| p["type"] == "file").collect();
        assert_eq!(files.len(), expected as usize);
        for f in files {
            let v = d.ok("files.read", json!({"id":f["file_id"],"version":f["version"]})).await;
            let body = match f["name"].as_str().unwrap() {
                "one.q93" if multiple => "Revised",
                "one.q93" => "First",
                "two.q93" => "Second",
                other => panic!("unexpected file {other}"),
            };
            assert_eq!(v["text"], body);
        }
        let notices = d.ok("runs.notices", json!({})).await;
        assert_eq!(notices.as_array().unwrap().len(), 1);
        assert_eq!(notices[0]["kind"], "finished");
        assert_eq!(replies(&d, &chat, &run).await.len(), 1);
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn attachment_rollback_never_commits_a_finished_message_or_notice() {
    let d = desk([draft("one.q93", "First"), draft("two.q93", "Second"), answer("Both ready.")]).await;
    d.owner()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TEMP TRIGGER fail_second BEFORE INSERT ON main.message_parts
            WHEN NEW.body->>'$.type'='file' AND EXISTS(
                SELECT 1 FROM message_parts WHERE message_id=NEW.message_id AND body->>'$.type'='file')
            BEGIN SELECT RAISE(ABORT,'forced attachment failure'); END;",
            )?;
            Ok(())
        })
        .unwrap();
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Prepare both files.").await, "run_id");
    let failed = d.until(&run, "failed").await;
    assert!(failed["result"].is_null());
    assert!(completions(&d, &run).is_empty());
    let messages = replies(&d, &chat, &run).await;
    assert_eq!(messages.len(), 1);
    assert!(matches!(messages[0]["state"].as_str(), Some("stopped" | "failed")));
    assert!(messages[0]["parts"].as_array().unwrap().iter().all(|p| p["type"] != "file"));
    for path in ["one.q93", "two.q93"] {
        assert!(d.call("files.get", json!({"path":path})).await.is_err());
    }
    assert_eq!(d.ok("runs.notices", json!({})).await[0]["kind"], "stopped");
    d.k.shutdown().await;
}

fn goal() -> Step {
    call(
        "runs.goal",
        json!({"outcome":"Prepare a file","criteria":[
            {"text":"Ready to use","check":{"kind":"says","text":"ready"}}
        ]}),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn checking_publishes_only_the_accepted_turn() {
    let d = desk([goal(), draft("draft.q93", "Rejected"), answer("Still working.")]).await;
    d.brain.then([draft("final.q93", "Accepted"), answer("Ready.")]);
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Prepare one checked file.").await, "run_id");
    assert_eq!(d.until(&run, "done").await["checks"], 2);
    assert_eq!(completions(&d, &run), [("done".into(), 1)]);
    assert!(d.call("files.get", json!({"path":"draft.q93"})).await.is_err());
    assert_eq!(d.ok("files.read", json!({"path":"final.q93"})).await["text"], "Accepted");
    assert!(replies(&d, &chat, &run).await.iter().all(|m| m["state"] != "writing"));
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wait_releases_no_files_and_the_wakeup_uses_its_own_writes() {
    let d = desk([
        draft("early.q93", "Before"),
        call("runs.wait", json!({"minutes":1,"what":"sample update"})),
        answer("Waiting for updates."),
    ])
    .await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Prepare a later update.").await, "run_id");
    d.until(&run, "waiting").await;
    assert!(d.call("files.get", json!({"path":"early.q93"})).await.is_err());
    assert_eq!(d.ok("runs.notices", json!({})).await, json!([]));
    assert!(replies(&d, &chat, &run).await.iter().all(|m| m["state"] != "writing"));
    d.brain.then([draft("late.q93", "After"), answer("Ready.")]);
    d.clock.advance(2 * MINUTE);
    d.until(&run, "done").await;
    assert_eq!(completions(&d, &run).last(), Some(&("done".into(), 1)));
    assert!(d.call("files.get", json!({"path":"early.q93"})).await.is_err());
    assert_eq!(d.ok("files.read", json!({"path":"late.q93"})).await["text"], "After");
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_keeps_streamed_words_and_the_real_step_without_a_completion() {
    let d = desk([draft("draft.q93", "Private"), say("Still working."), Step::Hang]).await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Prepare a file.").await, "run_id");
    testkit::eventually("streamed words", || {
        d.k.db()
            .read(|db| {
                Ok(db
                    .prepare(
                        "SELECT 1 FROM message_parts p JOIN messages m ON m.id=p.message_id
                     WHERE m.run_id=? AND m.state='writing' AND p.body->>'$.text'='Still working.'",
                    )?
                    .exists([&run])?)
            })
            .unwrap()
    })
    .await;
    let before = replies(&d, &chat, &run).await;
    assert_eq!(before[0]["state"], "writing");
    assert!(d.call("files.get", json!({"path":"draft.q93"})).await.is_err());
    d.ok("runs.stop", json!({"id":run})).await;
    d.until(&run, "stopped").await;
    let after = replies(&d, &chat, &run).await;
    assert_eq!(after[0]["state"], "stopped");
    assert_eq!(after[0]["parts"], before[0]["parts"]);
    assert_eq!(after[0]["parts"][0]["state"], "done");
    assert!(completions(&d, &run).is_empty());
    assert!(d.call("files.get", json!({"path":"draft.q93"})).await.is_err());
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_while_a_goal_is_being_checked_closes_the_pending_reply() {
    let d = desk([
        call("runs.goal", json!({"outcome":"Check the style","criteria":["The note is polite"]})),
        draft("note.q93", "Private"),
        answer("Ready."),
    ])
    .await;
    d.brain.then([Step::Hang]);
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Check the note.").await, "run_id");
    d.turns(2).await;
    assert_eq!(d.run(&run).await["state"], "checking");
    assert_eq!(replies(&d, &chat, &run).await[0]["state"], "writing");
    assert_eq!(d.ok("runs.notices", json!({})).await, json!([]));
    d.ok("runs.stop", json!({"id":run})).await;
    d.until(&run, "stopped").await;
    assert!(completions(&d, &run).is_empty());
    assert_eq!(replies(&d, &chat, &run).await[0]["state"], "stopped");
    assert!(d.call("files.get", json!({"path":"note.q93"})).await.is_err());
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_write_receipt_warns_without_repeating_or_hiding_a_good_write() {
    let d = desk([draft("lost.q93", "Unconfirmed"), draft("kept.q93", "Confirmed"), answer("Ready.")]).await;
    d.owner()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TEMP TRIGGER lose_receipt AFTER UPDATE OF state ON main.run_calls
             WHEN NEW.name='files.write' AND NEW.state='done' AND NEW.input->>'$.path'='lost.q93'
             BEGIN UPDATE run_calls SET state='lost',output=NULL WHERE id=NEW.id; END;",
            )?;
            Ok(())
        })
        .unwrap();
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Prepare two files.").await, "run_id");
    d.until(&run, "done").await;
    assert_eq!(completions(&d, &run), [("done".into(), 1)]);
    let messages = replies(&d, &chat, &run).await;
    let parts = messages[0]["parts"].as_array().unwrap();
    assert!(parts.iter().any(|p| p["type"] == "note" && text(p, "text").contains("could not be attached")));
    assert_eq!(parts.iter().filter(|p| p["type"] == "tool").count(), 2);
    assert_eq!(d.brain.seen().len(), 1);
    assert!(d.call("files.get", json!({"path":"lost.q93"})).await.is_err());
    assert_eq!(d.ok("files.read", json!({"path":"kept.q93"})).await["text"], "Confirmed");
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn chat_history_uses_committed_host_versions_without_posting_working_files() {
    for host_only in [false, true] {
        let d = desk([
            draft("Delivery/final.txt", "First version"),
            call("files.write", json!({"path":"scratch.txt","text":"Working note"})),
            draft("Delivery/final.txt", "Final version"),
            answer("Ready."),
        ])
        .await;
        if host_only {
            d.brain.with_unattributed_tool_steps();
        }
        let chat = d.chat().await;
        let run = text(&d.say(&chat, "Write the checklist.").await, "run_id");
        d.until(&run, "done").await;
        let reply = replies(&d, &chat, &run).await.remove(0);
        let parts = reply["parts"].as_array().unwrap();
        let tools: Vec<_> = parts.iter().filter(|p| p["type"] == "tool").collect();
        assert_eq!(tools.len(), 3, "{reply}");
        assert!(!reply.to_string().contains("Working note"));
        assert!(!reply.to_string().contains("Final version"));
        let file = parts.iter().find(|p| p["type"] == "file").unwrap();
        let saved = tools.iter().map(|p| &p["output"]).collect::<Vec<_>>();
        assert_eq!(saved.iter().filter(|f| f["name"] == "scratch.txt").count(), 1);
        for version in [1, 2] {
            let f = saved.iter().find(|f| f["id"] == file["file_id"] && f["version"] == version).unwrap();
            let read = d.ok("files.read", json!({"id":file["file_id"],"version":version})).await;
            assert_eq!(f["sha256"], read["file"]["sha256"]);
            assert_eq!(f["path"], "Delivery/final.txt");
        }
        let posted = d.ok("files.agent_results", json!({})).await;
        assert_eq!(posted["items"].as_array().unwrap().len(), 1);
        assert_eq!(posted["items"][0]["target"]["sha256"], file["sha256"]);
        d.ok("files.write", json!({"path":"Delivery/final.txt","text":"Owner change","expect_version":2}))
            .await;
        let again = d.ok("messages.get", json!({"id":reply["id"]})).await;
        assert_eq!(again["parts"], reply["parts"]);
        d.owner()
            .write(|tx| {
                tx.execute(
                    "UPDATE run_calls SET output=json_set(output,'$.sha256',?2)
                WHERE run_id=?1 AND output->>'$.version'=2",
                    rusqlite::params![run, "0".repeat(64)],
                )?;
                Ok(())
            })
            .unwrap();
        let damaged = d.ok("messages.get", json!({"id":reply["id"]})).await;
        assert!(damaged["parts"].as_array().unwrap().iter().all(|p| p["output"].is_null()));
        assert_eq!(d.ok("files.agent_results", json!({})).await, posted);
        d.k.shutdown().await;
    }
}
