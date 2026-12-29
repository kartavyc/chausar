//! File goals see the checked reply's private revision before it becomes a workspace file.
mod common;

use chausar_files::FilesModule;
use chausar_kernel::{Clock, testkit};
use chausar_providers::testkit::{Scripted, Step, answer, call};
use common::{Desk, World, modules, text};
use serde_json::json;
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
    Desk { k, home, clock, brain, world }
}

fn draft(path: &str, body: &str) -> Step {
    call("files.write", json!({"path":path,"text":body,"attach_to_reply":true}))
}

fn goal() -> Step {
    call(
        "runs.goal",
        json!({"outcome":"Prepare a file","criteria":[
            {"text":"Ready to use","check":{"kind":"file","path":"final.q93"}}
        ]}),
    )
}

async fn start(d: &Desk) -> String {
    let chat = d.chat().await;
    text(&d.say(&chat, "Prepare one checked file.").await, "run_id")
}

#[tokio::test(flavor = "multi_thread")]
async fn checking_publishes_only_the_accepted_revision() {
    let d = desk([goal(), draft("draft.q93", "Rejected"), answer("Still working.")]).await;
    d.brain.then([draft("final.q93", "Accepted"), answer("Ready.")]).then([Step::Hang]);
    let run = start(&d).await;
    testkit::eventually("second verdict", || {
        d.owner().read(|db| Ok(chausar_agents::run::get(db, &run)?.checks == 2)).unwrap()
    })
    .await;
    let r = d.run(&run).await;
    assert_eq!(r["state"], "done", "{}", r["report"]);
    assert_eq!(r["report"]["met"], true);
    assert!(d.call("files.get", json!({"path":"draft.q93"})).await.is_err());
    assert_eq!(d.ok("files.read", json!({"path":"final.q93"})).await["text"], "Accepted");
    d.k.shutdown().await;
}

async fn rejected(d: &Desk, run: &str) {
    d.turns(2).await;
    let r = d.run(run).await;
    assert_eq!(r["state"], "working", "{r}");
    assert_eq!(r["checks"], 1);
    assert_eq!(r["report"]["met"], false);
    assert!(d.call("files.get", json!({"path":"final.q93"})).await.is_err());
    d.ok("runs.stop", json!({"id":run})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn another_run_of_the_same_agent_cannot_use_the_pending_file() {
    let d = desk([draft("final.q93", "Private"), Step::Hang]).await;
    let first = start(&d).await;
    testkit::eventually("private write", || d.brain.last().is_some_and(|s| s.results.len() == 1)).await;
    d.brain.then([goal(), answer("Ready.")]).then([Step::Hang]);
    let second = start(&d).await;
    d.turns(3).await;
    rejected(&d, &second).await;
    assert_eq!(d.run(&first).await["state"], "working");
    d.ok("runs.stop", json!({"id":first})).await;
    d.k.shutdown().await;
}

async fn pending() -> (Desk, String, String) {
    let d = desk([
        goal(),
        draft("final.q93", "First"),
        draft("final.q93", "Second"),
        Step::AwaitSteer,
        answer("Ready."),
    ])
    .await;
    d.brain.then([Step::Hang]);
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Prepare and revise the file.").await, "run_id");
    testkit::eventually("both writes", || d.brain.last().is_some_and(|s| s.results.len() == 3)).await;
    (d, chat, run)
}

async fn finish(d: &Desk, chat: &str) {
    d.ok("messages.send", json!({"conversation_id":chat,"mode":"steer","text":"Finish."})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn damaged_or_mismatched_last_write_never_falls_back_to_the_first() {
    for change in [
        "UPDATE reply_drafts SET bytes=CAST('Broken' AS BLOB)",
        "UPDATE reply_drafts SET agent='other'",
        "UPDATE reply_drafts SET requester='other'",
        "UPDATE reply_drafts SET continuation=continuation+1",
        "UPDATE reply_drafts SET digest='other'",
        "DELETE FROM reply_drafts",
        "UPDATE reply_drafts SET workspace='other'",
        "UPDATE reply_drafts SET chat='other'",
    ] {
        let (d, chat, run) = pending().await;
        d.owner()
            .write(|tx| {
                assert_eq!(tx.execute(&format!("{change} WHERE file->>'$.version'=2"), [])?, 1);
                Ok(())
            })
            .unwrap();
        finish(&d, &chat).await;
        rejected(&d, &run).await;
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn review_cannot_accept_an_older_valid_revision_or_see_private_evidence() {
    use chausar_providers::testkit::data;
    use sha2::{Digest, Sha256};

    let d = desk([
        goal(),
        call("runs.goal", json!({"outcome":"Check style","criteria":["Polite answer"]})),
        draft("final.q93", "Earlier"),
        draft("final.q93", "Unpublished caption"),
        answer("Ready."),
    ])
    .await;
    d.brain
        .then([
            Step::Pause(std::time::Duration::from_millis(750)),
            data(json!({"findings":[{"number":1,"met":true,"evidence":"It is polite."}]})),
        ])
        .then([Step::Hang]);
    let run = start(&d).await;
    d.turns(2).await;
    assert_eq!(d.run(&run).await["state"], "checking");
    assert!(d.call("files.read", json!({"path":"final.q93"})).await.is_err());
    let prompt = d.heard();
    assert!(!prompt.contains("Unpublished caption"));
    assert!(!prompt.contains(&hex::encode(Sha256::digest(b"Unpublished caption"))));
    // The previous receipt and bytes are valid, but not what was pinned.
    d.owner()
        .write(|tx| {
            assert_eq!(
                tx.execute(
                    "DELETE FROM run_calls WHERE run_id=? AND name='files.write' AND output->>'$.version'=2",
                    [&run]
                )?,
                1
            );
            Ok(())
        })
        .unwrap();
    d.turns(3).await;
    let r = d.run(&run).await;
    assert!(r["report"]["reviewer"].is_null());
    assert!(!r["report"].to_string().contains("It is polite."));
    assert!(text(&r["report"]["findings"][0], "evidence").contains("changed"));
    rejected(&d, &run).await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn skipped_publication_rolls_back_the_successful_verdict() {
    let (d, chat, run) = pending().await;
    d.owner()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TEMP TRIGGER lose_draft BEFORE UPDATE OF state ON main.runs
            WHEN NEW.state='done' BEGIN DELETE FROM reply_drafts WHERE run=NEW.id; END;",
            )?;
            Ok(())
        })
        .unwrap();
    finish(&d, &chat).await;
    let r = d.until(&run, "failed").await;
    assert!(r["report"].is_null());
    assert_eq!(r["checks"], 0);
    assert!(d.call("files.get", json!({"path":"final.q93"})).await.is_err());
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn latest_revision_is_published_without_private_metadata_in_the_report() {
    let (d, chat, run) = pending().await;
    finish(&d, &chat).await;
    let r = d.until(&run, "done").await;
    let file = d.ok("files.read", json!({"path":"final.q93"})).await;
    assert_eq!(file["file"]["version"], 2);
    assert_eq!(file["text"], "Second");
    let report = &r["report"];
    assert_eq!(report["met"], true);
    for hidden in ["Second", &text(&file["file"], "id"), &text(&file["file"], "sha256")] {
        assert!(!report.to_string().contains(hidden));
    }
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn file_goal_follows_the_approved_continuation() {
    let d = desk([goal(), draft("final.q93", "Approved"), answer("Waiting.")]).await;
    d.ok(
        "permissions.save",
        json!({"policy":{"title":"Check changes","rule":"ask","scope":{"tools":["files.write"]}}}),
    )
    .await;
    let run = start(&d).await;
    d.until(&run, "waiting").await;
    assert!(d.call("files.get", json!({"path":"final.q93"})).await.is_err());
    let req = d.ok("approvals.list", json!({"state":"pending"})).await[0].clone();
    d.brain.then([answer("Ready.")]).then([Step::Hang]);
    d.ok("approvals.answer", json!({"id":req["id"],"approve":true,"seen":req["facts"]["bound"]})).await;
    let r = d.until(&run, "done").await;
    assert_eq!(r["checks"], 1);
    assert_eq!(d.ok("files.read", json!({"path":"final.q93"})).await["text"], "Approved");
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn losing_the_newest_receipt_does_not_make_the_first_revision_current() {
    let (d, chat, run) = pending().await;
    d.owner()
        .write(|tx| {
            assert_eq!(
                tx.execute(
                    "UPDATE run_calls SET state='lost',output=NULL WHERE run_id=? AND name='files.write'
             AND output->>'$.version'=2",
                    [&run]
                )?,
                1
            );
            Ok(())
        })
        .unwrap();
    finish(&d, &chat).await;
    rejected(&d, &run).await;
    d.k.shutdown().await;
}
