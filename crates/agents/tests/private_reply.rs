//! Direct chat, the real file store and a scripted provider, all in a disposable home.
mod common;
use chausar_files::{FilesModule, Store};
use chausar_kernel::{Actor, Clock, Code, Home, Role, testkit};
use chausar_providers::testkit::{Scripted, Step, answer, call, fail};
use common::*;
use serde_json::{Value, json};
use std::sync::Arc;

const PATH: &str = "Delivery/कैप्शन.z93q";
const BODY: &str = "OrchidLighthouse नमस्ते।";

async fn open(home: Home, brain: Arc<Scripted>) -> Desk {
    let clock = Clock::manual(testkit::START);
    let world = Arc::new(World::default());
    let mut all = modules(&brain, &world);
    all.push(Box::<FilesModule>::default());
    all.push(Box::<chausar_server::ServerModule>::default());
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.unwrap();
    Desk { k, home, clock, brain, world }
}

fn draft(body: &str) -> Step {
    call("files.write", json!({"path":PATH,"text":body,"attach_to_reply":true}))
}

async fn pending(d: &Desk, n: usize) -> (String, String, Value) {
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Prepare the captions.").await, "run_id");
    testkit::eventually("host finished writing", || d.brain.last().is_some_and(|s| s.results.len() == n))
        .await;
    let calls = d.ok("runs.calls", json!({"id":run})).await;
    assert_eq!(calls[n - 1]["state"], "done", "{calls}");
    (chat, run, calls[n - 1]["output"].clone())
}

async fn finish(d: &Desk, chat: &str, run: &str) {
    let sent = d.ok("messages.send", json!({"conversation_id":chat,"mode":"steer","text":"Finish."})).await;
    assert_eq!(sent["delivery"], "steered");
    d.until(run, "done").await;
}

async fn files(d: &Desk, chat: &str) -> Vec<Value> {
    let messages = d.ok("messages.list", json!({"conversation_id":chat})).await;
    assert!(!messages.to_string().contains(BODY));
    messages
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|m| m["parts"].as_array().unwrap())
        .filter(|p| p["type"] == "file")
        .cloned()
        .collect()
}

async fn hidden(d: &Desk, chat: &str, run: &str, file: &Value) {
    let ws = testkit::first_workspace(&d.k);
    let store = Store::new(d.k.clone());
    assert!(!store.ws_dir(&ws).unwrap().join("Delivery").exists());
    assert!(files(d, chat).await.is_empty());
    assert!(!d.ok("runs.calls", json!({"id":run})).await.to_string().contains(BODY));
    assert!(d.ok("files.list", json!({})).await.as_array().unwrap().iter().all(|e| e["name"] != "Delivery"));
    for query in ["OrchidLighthouse", "z93q"] {
        assert_eq!(d.ok("files.search", json!({"query":query})).await, json!([]));
    }
    assert_eq!(d.ok("files.agent_results", json!({})).await["items"], json!([]));
    for op in ["files.get", "files.read", "files.link", "files.versions", "files.preview"] {
        assert!(d.call(op, json!({"id":file["id"]})).await.is_err(), "{op}");
    }
    assert!(d.call("files.read", json!({"path":PATH})).await.is_err());
    assert!(
        !d.k.db()
            .read(|db| Ok(db
                .prepare("SELECT 1 FROM events WHERE topic='files' AND entity_id=?")?
                .exists([id(file)])?))
            .unwrap()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn odd_extension_and_exact_history_are_private_until_the_reply_commits() {
    let d = open(
        testkit::temp_home(),
        Scripted::new([
            draft("First version"),
            call("files.write", json!({"path":"scratch.txt","text":"Working"})),
            draft(BODY),
            Step::AwaitSteer,
            answer("Ready."),
        ]),
    )
    .await;
    let (chat, run, f) = pending(&d, 3).await;
    assert_eq!(f["version"], 2);
    hidden(&d, &chat, &run, &f).await;
    assert_eq!(d.ok("files.read", json!({"path":"scratch.txt"})).await["text"], "Working");
    let other = d.chat().await;
    d.brain.then([
        call("files.read", json!({"id":f["id"]})),
        call("files.read", json!({"path":PATH})),
        answer("No file."),
    ]);
    let other_run = text(&d.say(&other, "Check files.").await, "run_id");
    d.until(&other_run, "done").await;
    assert!(d.brain.last().unwrap().results.iter().all(|v| v.is_err()));
    finish(&d, &chat, &run).await;
    assert_eq!(files(&d, &other).await.len(), 0);
    let parts = files(&d, &chat).await;
    assert_eq!(parts.len(), 1, "{:?}", d.said(&chat).await);
    assert_eq!(parts[0]["file_id"], f["id"]);
    assert_eq!(parts[0]["sha256"], f["sha256"]);
    assert_eq!(d.ok("files.read", json!({"path":PATH})).await["text"], BODY);
    assert_eq!(d.ok("files.read", json!({"id":f["id"],"version":1})).await["text"], "First version");
    assert_eq!(d.ok("files.search", json!({"query":"OrchidLighthouse"})).await[0]["file"]["id"], f["id"]);
    assert_eq!(d.ok("runs.calls", json!({"id":run})).await[2]["input"]["text"], BODY);
    d.ok("files.link", json!({"id":f["id"],"version":2})).await;
    let outside = id(&d.ok("workspaces.create", json!({"name":"Elsewhere","kind":"business"})).await);
    assert!(d.k.ctx(Actor::Owner, Some(&outside)).call("files.read", json!({"id":f["id"]})).await.is_err());
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_and_failure_discard_drafts_but_preserve_workspace_edits() {
    for stop in [true, false] {
        let d = open(
            testkit::temp_home(),
            Scripted::new([
                call(
                    "files.write",
                    json!({"path":"edit.srt","text":"Revised","expect_version":1,"attach_to_reply":true}),
                ),
                draft(BODY),
                Step::AwaitSteer,
                fail(Code::Internal, "Interrupted."),
            ]),
        )
        .await;
        let original = d.ok("files.write", json!({"path":"edit.srt","text":"Original"})).await;
        let (chat, run, f) = pending(&d, 2).await;
        let v = d.ok("files.get", json!({"path":"edit.srt"})).await;
        assert_eq!(v["id"], original["id"]);
        assert_eq!(v["version"], 2);
        if stop {
            d.ok("runs.stop", json!({"id":run})).await;
            d.until(&run, "stopped").await;
        } else {
            d.ok("messages.send", json!({"conversation_id":chat,"mode":"steer","text":"Finish."})).await;
            d.until(&run, "failed").await;
        }
        hidden(&d, &chat, &run, &f).await;
        assert_eq!(d.ok("files.read", json!({"id":v["id"],"version":1})).await["text"], "Original");
        assert_eq!(d.ok("files.read", json!({"id":v["id"]})).await["text"], "Revised");
        assert!(!d.owner().write(|tx| Ok(tx.prepare("SELECT 1 FROM reply_drafts")?.exists([])?)).unwrap());
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_competing_workspace_file_wins_even_when_it_has_the_same_bytes() {
    let d =
        open(testkit::temp_home(), Scripted::new([draft(BODY), Step::AwaitSteer, answer("Finished.")])).await;
    let (chat, run, f) = pending(&d, 1).await;
    let mine = d.ok("files.write", json!({"path":PATH,"text":BODY})).await;
    finish(&d, &chat, &run).await;
    assert!(files(&d, &chat).await.is_empty());
    assert_ne!(mine["id"], f["id"]);
    assert_eq!(d.ok("files.get", json!({"path":PATH})).await, mine);
    assert_eq!(d.ok("files.read", json!({"id":mine["id"],"version":1})).await["text"], BODY);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_requires_a_fresh_write_and_never_reuses_the_old_attachment() {
    for again in [true, false] {
        let d = open(testkit::temp_home(), Scripted::new([draft(BODY), Step::Hang])).await;
        let (chat, run, f) = pending(&d, 1).await;
        if again {
            d.brain.then([draft(BODY), answer("New result.")]);
        } else {
            d.brain.then([answer("No result.")]);
        }
        let home = testkit::power_cut(&d.k).home(&d.k).await;
        let d = open(home, d.brain).await;
        d.until(&run, "done").await;
        assert!(d.call("files.read", json!({"id":f["id"]})).await.is_err());
        let parts = files(&d, &chat).await;
        assert_eq!(parts.len(), usize::from(again));
        if again {
            assert_ne!(parts[0]["file_id"], f["id"]);
            assert_eq!(d.ok("files.read", json!({"path":PATH})).await["text"], BODY);
        } else {
            hidden(&d, &chat, &run, &f).await;
        }
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn narrowing_a_requesters_membership_cannot_release_their_file() {
    let d = open(testkit::temp_home(), Scripted::new([draft(BODY), Step::AwaitSteer, answer("Done.")])).await;
    let ws = testkit::first_workspace(&d.k);
    d.owner().write(|tx|{
        tx.execute("INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES('test','Fictional','member','synthetic',0,?)",[json!([ws]).to_string()])?;
        Ok(())
    }).unwrap();
    let member = d.k.ctx(Actor::Person { device_id: "test".into(), role: Role::Member }, Some(&ws));
    let chat = d.chat().await;
    let sent =
        member.call("messages.send", json!({"conversation_id":chat,"text":"Write captions."})).await.unwrap();
    let run = text(&sent, "run_id");
    testkit::eventually("member write", || d.brain.last().is_some_and(|s| !s.results.is_empty())).await;
    let f = d.ok("runs.calls", json!({"id":run})).await[0]["output"].clone();
    assert_eq!(f["version"], 1, "{f}");
    // Revoke the saved grant without its normal stop event to exercise release itself.
    d.owner()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TEMP TRIGGER revoke_after_turn AFTER UPDATE OF state ON main.runs
                WHEN NEW.state='done' BEGIN UPDATE devices SET workspaces='[]' WHERE id='test'; END;",
            )?;
            Ok(())
        })
        .unwrap();
    let sent = member
        .call("messages.send", json!({"conversation_id":chat,"mode":"steer","text":"Finish."}))
        .await
        .unwrap();
    assert_eq!(sent["delivery"], "steered");
    d.until(&run, "done").await;
    hidden(&d, &chat, &run, &f).await;
    assert!(member.call("files.read", json!({"id":f["id"]})).await.is_err());
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn failure_after_preparing_copies_rolls_back_every_file_and_keeps_an_owned_blob() {
    let d = open(
        testkit::temp_home(),
        Scripted::new([
            draft(BODY),
            call("files.write", json!({"path":"other.qx","text":"Shared bytes","attach_to_reply":true})),
            Step::AwaitSteer,
            answer("Ready."),
        ]),
    )
    .await;
    let owned = d.ok("files.write", json!({"path":"owned.qx","text":"Shared bytes"})).await;
    let (chat, run, _) = pending(&d, 2).await;
    let f = d.ok("runs.calls", json!({"id":run})).await[0]["output"].clone();
    d.owner()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TEMP TRIGGER stop_delivery BEFORE INSERT ON main.message_parts
          WHEN NEW.body->>'$.type'='file' BEGIN SELECT RAISE(ABORT,'test rollback'); END;",
            )?;
            Ok(())
        })
        .unwrap();
    d.ok("messages.send", json!({"conversation_id":chat,"mode":"steer","text":"Finish."})).await;
    d.until(&run, "failed").await;
    hidden(&d, &chat, &run, &f).await;
    assert!(d.call("files.get", json!({"path":"other.qx"})).await.is_err());
    assert!(!Store::new(d.k.clone()).blob_path(&text(&f, "sha256")).unwrap().exists());
    assert_eq!(d.ok("files.read", json!({"id":owned["id"],"version":1})).await["text"], "Shared bytes");
    assert_eq!(std::fs::read_dir(d.home.root().join("reply-copies")).unwrap().count(), 0);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_final_message_cannot_fall_back_to_an_earlier_bubble() {
    let d =
        open(testkit::temp_home(), Scripted::new([draft(BODY), Step::AwaitSteer, answer("Ready.")])).await;
    let (chat, run, f) = pending(&d, 1).await;
    d.owner()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TEMP TRIGGER remove_final AFTER UPDATE OF state ON main.runs
          WHEN NEW.state='done' BEGIN DELETE FROM messages WHERE run_id=NEW.id AND text='Ready.'; END;",
            )?;
            Ok(())
        })
        .unwrap();
    finish(&d, &chat, &run).await;
    hidden(&d, &chat, &run, &f).await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_later_deletion_or_lost_receipt_never_resurrects_a_draft() {
    for lost in [false, true] {
        let d =
            open(testkit::temp_home(), Scripted::new([draft(BODY), Step::AwaitSteer, answer("Done.")])).await;
        let (chat, run, f) = pending(&d, 1).await;
        if lost {
            d.owner()
                .write(|tx| {
                    tx.execute("UPDATE run_calls SET state='lost',output=NULL WHERE run_id=?", [&run])?;
                    Ok(())
                })
                .unwrap();
        } else {
            d.ok("files.write", json!({"path":PATH,"text":"Different edit"})).await;
            d.ok("files.remove", json!({"path":PATH})).await;
        }
        finish(&d, &chat, &run).await;
        assert!(files(&d, &chat).await.is_empty());
        assert!(d.call("files.read", json!({"id":f["id"]})).await.is_err());
        assert!(d.call("files.read", json!({"path":PATH})).await.is_err());
        assert_eq!(d.ok("files.search", json!({"query":"OrchidLighthouse"})).await, json!([]));
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn restart_installs_only_a_committed_copy_and_cleans_unreferenced_new_bytes() {
    use sha2::{Digest, Sha256};
    let binary = "AAH/AAg=";
    let d = open(
        testkit::temp_home(),
        Scripted::new([
            call("files.write", json!({"path":PATH,"base64":binary,"attach_to_reply":true})),
            answer("Done."),
        ]),
    )
    .await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Prepare a file.").await, "run_id");
    d.until(&run, "done").await;
    let part = files(&d, &chat).await.remove(0);
    assert_eq!(part["mime"], "application/octet-stream");
    let ws = testkit::first_workspace(&d.k);
    let store = Store::new(d.k.clone());
    let live = store.ws_dir(&ws).unwrap().join(PATH);
    let held = d.home.root().join("reply-copies");
    let owned = store.blob_path(&text(&part, "sha256")).unwrap();
    let discarded = hex::encode(Sha256::digest(b"undelivered"));
    let orphan = store.blob_path(&discarded).unwrap();
    d.k.shutdown().await;
    // The commit is durable but its post-commit link and cleanup have not run.
    std::fs::rename(live, held.join(text(&part, "file_id"))).unwrap();
    std::fs::hard_link(&owned, held.join(format!("blob-{}", text(&part, "sha256")))).unwrap();
    // A crash before commit left no rows for a different private copy.
    std::fs::create_dir_all(orphan.parent().unwrap()).unwrap();
    std::fs::write(&orphan, b"undelivered").unwrap();
    std::fs::hard_link(&orphan, held.join(format!("blob-{discarded}"))).unwrap();
    std::fs::write(held.join(chausar_kernel::new_id("file")), b"undelivered").unwrap();
    let d = open(d.home, d.brain).await;
    assert!(!orphan.exists());
    assert!(owned.exists());
    assert_eq!(std::fs::read_dir(held).unwrap().count(), 0);
    assert_eq!(d.ok("files.read", json!({"path":PATH})).await["base64"], binary);
    assert_eq!(d.ok("files.read", json!({"id":part["file_id"],"version":1})).await["base64"], binary);
    assert_eq!(files(&d, &chat).await, [part]);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_automatic_write_must_still_be_allowed_when_the_answer_commits() {
    for rule in ["deny", "ask"] {
        let d = open(
            testkit::temp_home(),
            Scripted::new([draft("first"), draft(BODY), Step::AwaitSteer, answer("Ready.")]),
        )
        .await;
        let (chat, run, f) = pending(&d, 2).await;
        d.ok(
            "permissions.save",
            json!({"policy":{"title":"New restriction","rule":rule,"scope":{"tools":["files.write"]}}}),
        )
        .await;
        finish(&d, &chat, &run).await;
        hidden(&d, &chat, &run, &f).await;
        let messages = d.ok("messages.list", json!({"conversation_id":chat})).await;
        assert!(messages.to_string().contains("Some files could not be attached"), "{messages}");
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_last_revision_cannot_publish_the_first_without_a_goal() {
    for path in [PATH, "Delivery/sketches_for_client.z93q"] {
        for change in [
            "UPDATE run_calls SET state='lost',output=NULL WHERE run_id=? AND output->>'$.version'=2",
            "DELETE FROM run_calls WHERE run_id=? AND output->>'$.version'=2",
            "DELETE FROM reply_drafts WHERE run=? AND file->>'$.version'=2",
        ] {
            let write =
                |text: &str| call("files.write", json!({"path":path,"text":text,"attach_to_reply":true}));
            let d = open(
                testkit::temp_home(),
                Scripted::new([write(BODY), write("New version"), Step::AwaitSteer, answer("Ready.")]),
            )
            .await;
            let (chat, run, f) = pending(&d, 2).await;
            d.owner()
                .write(|tx| {
                    assert_eq!(tx.execute(change, [&run])?, 1);
                    Ok(())
                })
                .unwrap();
            finish(&d, &chat, &run).await;
            hidden(&d, &chat, &run, &f).await;
            assert!(d.call("files.read", json!({"path":path})).await.is_err());
            d.k.shutdown().await;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn publication_respects_the_current_workspace_clock() {
    // START is 04:30 in UTC and 10:00 in Kolkata. Switch the workspace
    // after admission, before the agent can release the private file.
    for (zone, allowed) in [("Asia/Kolkata", false), ("UTC", true)] {
        let d = open(testkit::temp_home(), Scripted::new([draft(BODY), Step::AwaitSteer, answer("Ready.")]))
            .await;
        let workspace = testkit::first_workspace(&d.k);
        let set_zone = |zone: &str| {
            d.owner()
                .write(|tx| {
                    assert_eq!(
                        tx.execute("UPDATE workspaces SET timezone=? WHERE id=?", [zone, &workspace])?,
                        1
                    );
                    Ok(())
                })
                .unwrap()
        };
        set_zone("UTC");
        d.ok(
            "permissions.save",
            json!({"policy":{"title":"Morning files","rule":"allow",
           "scope":{"tools":["files.write"]},"limits":{"hours":[4,7]}}}),
        )
        .await;
        let (chat, run, f) = pending(&d, 1).await;
        set_zone(zone);
        finish(&d, &chat, &run).await;
        if allowed {
            assert_eq!(files(&d, &chat).await.len(), 1);
        } else {
            hidden(&d, &chat, &run, &f).await;
        }
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn chat_write_history_rechecks_the_readers_file_access() {
    let d = open(
        testkit::temp_home(),
        Scripted::new([
            call("files.write", json!({"path":PATH,"text":BODY,"expect_version":1,"attach_to_reply":true})),
            call("files.write", json!({"path":"working.txt","text":"Working note"})),
            answer("Ready."),
        ]),
    )
    .await;
    let ws = testkit::first_workspace(&d.k);
    let first = d.ok("files.write", json!({"path":PATH,"text":"Rough cut"})).await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Prepare captions.").await, "run_id");
    let agent = text(&d.until(&run, "done").await, "agent_id");
    d.owner()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
             VALUES('reader','Fictional','member','synthetic',0,?)",
                [json!([ws]).to_string()],
            )?;
            Ok(())
        })
        .unwrap();
    let member = d.k.ctx(Actor::Person { device_id: "reader".into(), role: Role::Member }, Some(&ws));
    let messages = || member.call("messages.list", json!({"conversation_id":chat}));
    let full = messages().await.unwrap();
    let revision = d.ok("files.get", json!({"path":PATH})).await;
    assert_eq!(revision["id"], first["id"]);
    assert_eq!(revision["version"], 2);
    let tools =
        full[0]["parts"].as_array().unwrap().iter().filter(|p| p["type"] == "tool").collect::<Vec<_>>();
    assert_eq!(tools.len(), 2);
    assert_eq!(tools[0]["output"]["id"], revision["id"]);
    assert_eq!(tools[0]["output"]["sha256"], revision["sha256"]);
    assert!(full.to_string().contains("working.txt"));
    assert!(!full.to_string().contains("Working note"));
    d.ok("devices.set_agents", json!({"id":"reader","workspace_id":ws,"agents":{(agent):"view"}})).await;
    let limited = messages().await.unwrap();
    assert!(limited.to_string().contains("Ready."));
    assert!(!limited.to_string().contains("working.txt"));
    assert!(member.call("files.agent_results", json!({})).await.is_err());
    d.ok("devices.set_agents", json!({"id":"reader","workspace_id":ws,"agents":null})).await;
    assert_eq!(messages().await.unwrap(), full);
    d.k.shutdown().await;
}
