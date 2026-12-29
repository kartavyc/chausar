//! A compacted chat uses an isolated model directory. Exercise the actual lease, deletion
//! review and durable cleanup with a scripted model in a fresh throwaway home.
#![cfg(unix)]
mod common;

use chausar_kernel::{Clock, Code, MINUTE, testkit};
use chausar_providers::testkit::{Scripted, answer};
use common::{Desk, World, id, modules, text};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::Arc;

async fn desk() -> Desk {
    let home = testkit::temp_home();
    let scratch = home.root().join("agent-scratch");
    let brain = Scripted::replying(move |request| {
        if request.system.contains("You keep the memory") {
            assert_eq!(request.cwd.parent(), Some(scratch.as_path()));
            fs::write(request.cwd.join("draft.txt"), "local copy").unwrap();
        }
        vec![answer("Sample notes recorded.")]
    });
    let world = Arc::new(World::default());
    let clock = Clock::manual(testkit::START);
    let k = testkit::open(home.clone(), clock.clone(), modules(&brain, &world));
    k.start().await.unwrap();
    Desk { k, home, clock, brain, world }
}

fn jobs(d: &Desk, dir: &Path, state: &str) -> i64 {
    let name = dir.file_name().unwrap().to_str().unwrap();
    d.k.db()
        .read(|db| {
            Ok(db.query_row(
                "SELECT COUNT(*) FROM jobs WHERE kind='kernel.agent_scratch_cleanup'
                 AND payload->>'$.id'=?1 AND (?2='' OR state=?2)",
                [name, state],
                |row| row.get(0),
            )?)
        })
        .unwrap()
}

async fn retained(d: &Desk, agent: &str) -> PathBuf {
    let chat = id(&d.ok("conversations.create", json!({"agent_ids":[agent]})).await);
    for prompt in ["First sample", "Second sample"] {
        let run = text(&d.say(&chat, prompt).await, "run_id");
        d.until(&run, "done").await;
    }
    d.ok("conversations.compact_now", json!({"id":chat})).await;
    let path = d.brain.last().unwrap().cwd;
    assert_eq!(path.parent(), Some(d.home.root().join("agent-scratch").as_path()));
    testkit::eventually("initial cleanup settled", || jobs(d, &path, "done") == 1).await;
    assert_eq!(fs::read_to_string(path.join("draft.txt")).unwrap(), "local copy");
    path
}

async fn preview(d: &Desk, agent: &str, count: &str) -> Value {
    let review = d.ok("agents.remove_preview", json!({"id":agent})).await;
    let line = review["shown"]
        .as_array()
        .unwrap()
        .iter()
        .find(|line| line["label"] == "Temporary AI folders")
        .unwrap();
    assert!(line["text"].as_str().unwrap().contains(count), "{review}");
    assert!(line["digest"].is_string());
    assert!(!review.to_string().contains("think_"));
    assert!(!review.to_string().contains("draft.txt"));
    json!({"id":agent, "reviewed":review["revision"]})
}

#[tokio::test(flavor = "multi_thread")]
async fn reviewed_recheck_is_atomic_waits_for_the_lease_and_survives_restart() {
    let d = desk().await;
    let agent = d.agent("Mira").await;
    let other = d.agent("Ishan").await;
    let empty = retained(&d, &agent).await;
    let unrelated = retained(&d, &other).await;
    fs::remove_file(empty.join("draft.txt")).unwrap();
    fs::remove_file(unrelated.join("draft.txt")).unwrap();
    let old = preview(&d, &agent, "one folder").await;
    assert!(empty.is_dir());
    let kept = retained(&d, &agent).await;
    let outside = d.home.dir("linked").unwrap();
    fs::write(outside.join("report.txt"), "saved output").unwrap();
    symlink(&outside, kept.join("linked")).unwrap();
    assert_eq!(d.call("agents.remove", old).await.unwrap_err().code, Code::Conflict);
    assert_eq!(jobs(&d, &empty, ""), 1);

    let input = preview(&d, &agent, "2 folders").await;
    d.k.db()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER interrupt_delete AFTER INSERT ON jobs
                 WHEN NEW.kind='kernel.agent_scratch_cleanup' AND NEW.payload->>'$.deletion' IS NOT NULL
                 BEGIN SELECT RAISE(ABORT, 'test interruption'); END;",
            )?;
            Ok(())
        })
        .unwrap();
    assert!(d.call("agents.remove", input.clone()).await.is_err());
    assert_eq!(jobs(&d, &empty, ""), 1);
    assert_eq!(jobs(&d, &kept, ""), 1);
    d.k.db()
        .write(|tx| {
            tx.execute_batch("DROP TRIGGER interrupt_delete;")?;
            Ok(())
        })
        .unwrap();

    let lock = fs::File::open(&empty).unwrap();
    lock.try_lock().unwrap();
    d.ok("agents.remove", input.clone()).await;
    testkit::eventually("cleanup waits for the folder", || jobs(&d, &empty, "waiting") == 1).await;
    assert!(empty.is_dir());
    let status = d.ok("agents.removal_status", input.clone()).await;
    assert!(status["removed"][0]["folders"]["pending"].as_u64().unwrap() >= 1);
    assert!(!status.to_string().contains("think_"));
    let d = d.restart().await;
    drop(lock);
    d.clock.advance(MINUTE + 1);
    testkit::eventually("both rechecks finished", || {
        jobs(&d, &empty, "done") == 2 && jobs(&d, &kept, "done") == 2
    })
    .await;
    let result = d.ok("agents.removal_status", input.clone()).await;
    let folders = &result["removed"][0]["folders"];
    assert_eq!(folders["pending"], 0);
    assert_eq!(folders["retained"], 1);
    assert_eq!(folders["removed_or_absent"], 1);
    assert!(!result.to_string().contains("draft.txt"));
    d.ok("agents.remove", input).await;
    assert_eq!(jobs(&d, &empty, ""), 2);
    assert!(!empty.exists());
    assert_eq!(jobs(&d, &unrelated, ""), 1);
    assert!(unrelated.is_dir());
    assert_eq!(fs::read_to_string(kept.join("draft.txt")).unwrap(), "local copy");
    assert_eq!(fs::read_link(kept.join("linked")).unwrap(), outside);
    assert_eq!(fs::read_to_string(outside.join("report.txt")).unwrap(), "saved output");
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recheck_never_follows_a_link_or_removes_a_replacement_or_an_unreviewed_folder() {
    let d = desk().await;
    let agent = d.agent("Mira").await;
    let legacy = d.agent("Ishan").await;
    let unreviewed = retained(&d, &legacy).await;
    fs::remove_file(unreviewed.join("draft.txt")).unwrap();
    d.ok("agents.remove", json!({"id":legacy})).await;
    assert_eq!(jobs(&d, &unreviewed, ""), 1);

    let linked = retained(&d, &agent).await;
    let replaced = retained(&d, &agent).await;
    let input = preview(&d, &agent, "2 folders").await;
    for path in [&linked, &replaced] {
        fs::rename(path, path.with_extension("original")).unwrap();
    }
    symlink(&unreviewed, &linked).unwrap();
    fs::create_dir(&replaced).unwrap();
    d.ok("agents.remove", input).await;
    testkit::eventually("redirects were settled", || {
        jobs(&d, &linked, "done") == 2 && jobs(&d, &replaced, "done") == 2
    })
    .await;
    assert_eq!(fs::read_link(&linked).unwrap(), unreviewed);
    assert!(unreviewed.is_dir());
    assert!(replaced.is_dir());
    for path in [&linked, &replaced] {
        assert_eq!(
            fs::read_to_string(path.with_extension("original").join("draft.txt")).unwrap(),
            "local copy"
        );
    }
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_bound_cleanup_is_included_in_an_approved_delete() {
    let d = desk().await;
    let agent = d.agent("Mira").await;
    let before = retained(&d, &agent).await;
    let after = retained(&d, &agent).await;
    let stale = preview(&d, &agent, "2 folders").await;
    // An older job has no agent binding. Losing it must invalidate an otherwise identical review.
    let name = before.file_name().unwrap().to_str().unwrap();
    d.k.db()
        .write(|tx| {
            assert_eq!(
                tx.execute(
                    "UPDATE jobs SET payload=json_remove(payload,'$.binding')
             WHERE kind='kernel.agent_scratch_cleanup' AND payload->>'$.id'=?",
                    [name],
                )?,
                1
            );
            Ok(())
        })
        .unwrap();
    assert_eq!(d.call("agents.remove", stale).await.unwrap_err().code, Code::Conflict);
    fs::remove_file(before.join("draft.txt")).unwrap();
    fs::remove_file(after.join("draft.txt")).unwrap();

    let lead = id(&d.lead().await);
    let requester = testkit::agent(&d.k, &lead);
    let ask = requester.call("agents.remove", json!({"id":agent})).await.unwrap_err();
    assert_eq!(ask.code, Code::ApprovalRequired);
    let approval = text(&ask.data.unwrap(), "approval_id");
    let card = d.ok("approvals.get", json!({"id":approval})).await;
    assert!(
        card["facts"]["shown"].as_array().unwrap().iter().any(|line| line["label"] == "Temporary AI folders"
            && line["text"].as_str().unwrap().contains("one folder"))
    );
    assert_eq!(jobs(&d, &after, ""), 1);
    assert!(after.is_dir());
    d.ok("approvals.answer", json!({"id":approval, "approve":true, "seen":card["facts"]["bound"]})).await;
    testkit::eventually("approved cleanup finished", || jobs(&d, &after, "done") == 2).await;
    assert!(!after.exists());
    assert_eq!(jobs(&d, &before, ""), 1);
    assert!(before.is_dir());
    d.k.shutdown().await;
}
