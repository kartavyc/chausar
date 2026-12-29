//! Each fixture logs the PID and target of every history RPC in its own home.
use super::*;
use std::collections::HashSet;

fn reads(home: &Home, account: &str) -> Vec<(u32, String, String)> {
    fs::read_to_string(folder(home, account).join("reads"))
        .unwrap()
        .lines()
        .map(|line| {
            let fields = line.split_whitespace().collect::<Vec<_>>();
            assert_eq!(fields.len(), 3);
            (fields[0].parse().unwrap(), fields[1].into(), fields[2].into())
        })
        .collect()
}

// Process exit releases this lock even when the engine has to terminate a hung reader.
fn exited(home: &Home, account: &str, pid: u32) -> bool {
    let lock =
        fs::OpenOptions::new().write(true).open(folder(home, account).join(format!("reader-{pid}"))).unwrap();
    lock.try_lock().is_ok()
}

fn one_reader(home: &Home, account: &str, slots: &[&str]) -> u32 {
    let calls = fs::read_to_string(folder(home, account).join("calls")).unwrap();
    assert_eq!(calls.lines().filter(|m| *m == "initialize").count(), 1, "{calls}");
    assert!(!calls.contains("thread/delete") && !calls.contains("thread/unsubscribe"), "{calls}");
    let rows = reads(home, account);
    let mut threads = HashSet::new();
    let mut current = "";
    for (pid, method, thread) in &rows {
        assert_eq!(*pid, rows[0].0);
        if method == "thread/read" {
            assert!(threads.insert(thread.clone()), "{rows:?}");
            current = thread;
        }
        assert_eq!(thread, current, "interleaved reads {rows:?}");
    }
    assert_eq!(threads, slots.iter().map(|slot| format!("thread-{account}{slot}")).collect());
    rows[0].0
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn interleaved_chats_share_only_their_own_reader_even_when_unloaded() {
    let (c, id) = start().await;
    let cases = [
        (MAIN, "-a", "pause"),
        (id.as_str(), "-b", "paged"),
        (MAIN, "-c", "partial"),
        (&id, "-d", "inactive"),
        (MAIN, "-e", "inactive"),
        (&id, "-f", "duplicate"),
    ];
    let mut runs = vec![];
    for (account, slot, mode) in cases {
        runs.push(ask_slot(&c, account, slot, mode, slot == "-d").await);
    }
    let c = open(cut(c, &id).await).await;
    let main = folder(c.k.home(), MAIN);
    testkit::eventually("first account waiting for history", || main.join("reading").exists()).await;
    // A slow account cannot hold up a completely different sign-in.
    for (run, (account, slot, _)) in runs.iter().zip(cases).filter(|(_, case)| case.0 == id) {
        check_slot(&c, run, account, slot, true).await;
    }
    fs::write(main.join("release"), "").unwrap();
    for (run, (account, slot, _)) in runs.iter().zip(cases) {
        check_slot(&c, run, account, slot, true).await;
    }
    let home = c.k.home().clone();
    let primary = one_reader(&home, MAIN, &["-a", "-c", "-e"]);
    let named = one_reader(&home, &id, &["-b", "-d", "-f"]);
    assert_ne!(primary, named);
    assert!(!exited(&home, MAIN, primary));
    assert!(!exited(&home, &id, named));
    let before = [reads(&home, MAIN), reads(&home, &id)];
    assert_eq!(before[0].len(), 12);
    assert_eq!(before[1].len(), 13);
    c.k.shutdown().await;
    drop(c);
    testkit::eventually("both readers released", || {
        exited(&home, MAIN, primary) && exited(&home, &id, named)
    })
    .await;
    let c = open(home.clone()).await;
    for (run, (account, slot, _)) in runs.iter().zip(cases) {
        check_slot(&c, run, account, slot, true).await;
    }
    assert_eq!(before, [reads(&home, MAIN), reads(&home, &id)]);
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stale_or_failed_first_read_does_not_lose_the_next_chat() {
    for mode in ["advanced", "refused", "exit", "hung"] {
        let (c, id) = start().await;
        let a = ask_slot(&c, &id, "-a", "inactive", false).await;
        let b = ask_slot(&c, &id, "-b", "inactive", false).await;
        let home = cut(c, &id).await;
        let dir = folder(&home, &id);
        fs::write(dir.join("fail-first"), mode).unwrap();
        let c = open(home.clone()).await;
        testkit::eventually("failed target", || {
            fs::read_to_string(dir.join("failed")).is_ok_and(|name| !name.is_empty())
        })
        .await;
        let first = fs::read_to_string(dir.join("failed")).unwrap();
        for (run, slot) in [(&a, "-a"), (&b, "-b")] {
            check_slot(&c, run, &id, slot, first != format!("thread-{id}{slot}")).await;
        }
        let rows = reads(&home, &id);
        assert_eq!(rows[0].2, first);
        assert_ne!(rows.last().unwrap().2, first);
        if matches!(mode, "exit" | "hung") {
            assert_ne!(rows[0].0, rows.last().unwrap().0);
            testkit::eventually("failed reader released", || exited(&home, &id, rows[0].0)).await;
        } else {
            one_reader(&home, &id, &["-a", "-b"]);
        }
        assert!(reads(&home, MAIN).is_empty());
        assert!(!fs::read_to_string(dir.join("calls")).unwrap().contains("thread/delete"));
        c.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn revocation_while_queued_blocks_the_next_thread_and_the_inflight_answer() {
    let (c, id) = start().await;
    let a = ask_slot(&c, &id, "-a", "pause", false).await;
    let b = ask_slot(&c, &id, "-b", "pause", false).await;
    let home = cut(c, &id).await;
    let dir = folder(&home, &id);
    let c = open(home.clone()).await;
    testkit::eventually("reading one chat", || dir.join("reading").exists()).await;
    c.call("providers.allow_work", json!({"id":id,"allowed":false})).await.unwrap();
    fs::write(dir.join("release"), "").unwrap();
    check_slot(&c, &a, &id, "-a", false).await;
    check_slot(&c, &b, &id, "-b", false).await;
    let rows = reads(&home, &id);
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert!(rows.iter().all(|row| row.2 == rows[0].2));
    assert!(!fs::read_to_string(dir.join("calls")).unwrap().contains("thread/delete"));
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn detached_conflicting_owner_cannot_authorize_a_read_or_block_an_unrelated_chat() {
    let (c, id) = start().await;
    let a = ask_slot(&c, &id, "-a", "inactive", false).await;
    let b = ask_slot(&c, &id, "-b", "inactive", false).await;
    let good = ask_slot(&c, &id, "-c", "inactive", false).await;
    // A second conversation once claimed A's thread, then moved on to B.
    // There is no active duplicate left to find in agent_sessions.
    c.write(|tx| {
        tx.execute(
            "INSERT INTO agent_session_history(conversation_id,agent_id,provider_id,session)
             SELECT conversation_id,agent_id,?1,?2 FROM runs WHERE id=?3",
            rusqlite::params![id, format!("thread-{id}-a@chausar#previous"), b],
        )?;
        tx.execute(
            "UPDATE agent_sessions SET codex_turn=NULL WHERE conversation_id=(
                SELECT conversation_id FROM runs WHERE id=?)",
            [&b],
        )?;
        Ok(())
    })
    .unwrap();
    let home = cut(c, &id).await;
    let c = open(home.clone()).await;
    check_slot(&c, &a, &id, "-a", false).await;
    check_slot(&c, &b, &id, "-b", false).await;
    check_slot(&c, &good, &id, "-c", true).await;
    one_reader(&home, &id, &["-c"]);
    let retained: i64 = c
        .read(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM agent_session_history WHERE provider_id=?",
                [&id],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(retained, 4);
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_newer_local_answer_survives_a_late_read() {
    let (c, id) = start().await;
    let a = ask_slot(&c, &id, "-a", "partial", false).await;
    let b = ask_slot(&c, &id, "-b", "inactive", false).await;
    let home = cut(c, &id).await;
    let dir = folder(&home, &id);
    fs::write(dir.join(format!("thread-{id}-a-mode")), "pause").unwrap();
    let c = open(home.clone()).await;
    testkit::eventually("late history", || dir.join("reading").exists()).await;
    c.write(|tx| {
        let n = tx.execute(
            "UPDATE message_parts SET body=json_set(body,'$.text','Newer answer')
             WHERE item='final' AND message_id IN (SELECT id FROM messages WHERE run_id=?)",
            [&a],
        )?;
        assert_eq!(n, 1);
        Ok(())
    })
    .unwrap();
    fs::write(dir.join("release"), "").unwrap();
    check_slot(&c, &a, &id, "-a", false).await;
    check_slot(&c, &b, &id, "-b", true).await;
    let chat = c.read(|db| run::get(db, &a)).unwrap().conversation_id;
    let messages = c.call("messages.list", json!({"conversation_id":chat})).await.unwrap();
    assert!(messages.to_string().contains("Newer answer"), "{messages}");
    one_reader(&home, &id, &["-a", "-b"]);
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_login_switch_between_pages_blocks_the_rest_of_that_account() {
    let (c, id) = start().await;
    let a = ask_slot(&c, &id, "-a", "inactive", false).await;
    let b = ask_slot(&c, &id, "-b", "inactive", false).await;
    let good = ask_slot(&c, MAIN, "-c", "inactive", false).await;
    let home = cut(c, &id).await;
    fs::write(folder(&home, &id).join("fail-first"), "switch-page").unwrap();
    let c = open(home.clone()).await;
    check_slot(&c, &a, &id, "-a", false).await;
    check_slot(&c, &b, &id, "-b", false).await;
    check_slot(&c, &good, MAIN, "-c", true).await;
    let rows = reads(&home, &id);
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert!(rows.iter().all(|row| row.2 == rows[0].2));
    one_reader(&home, MAIN, &["-c"]);
    c.k.shutdown().await;
}
