//! What is deleted here is deleted from the runtime's own copy of the conversation as well.
#[path = "sessions/accounts.rs"]
mod accounts;
mod common;
use chausar_kernel::testkit::{self, eventually};
use chausar_kernel::{Code, Error};
use chausar_providers::ProviderHub;
use chausar_providers::runtime::{
    Capabilities, Ended, ModelInfo, Runtime, SessionRemoval, TurnEvent, TurnRequest,
};
use chausar_providers::testkit::{Scripted, answer, data};
use common::*;
use rusqlite::params;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

fn kept(d: &Desk) -> i64 {
    let n = |c: &rusqlite::Connection| {
        Ok(c.query_row("SELECT count(*) FROM agent_sessions WHERE session IS NOT NULL", [], |r| r.get(0))?)
    };
    d.k.db().read(n).expect("counts")
}
async fn forgotten(d: &Desk, want: &[&str]) {
    let (brain, all) = (d.brain.clone(), want.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    // While a conversation is busy its session is left alone, and tried again a little later.
    eventually("the runtime to forget", || {
        d.clock.advance(1000);
        all.iter().all(|s| brain.forgotten().contains(s))
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deleted_conversation_is_deleted_everywhere() {
    let d = Desk::new(Scripted::echo()).await;
    let (conv, other) = (d.chat().await, d.chat().await);
    for c in [&conv, &other] {
        d.until(&text(&d.say(c, "A secret recipe").await, "run_id"), "done").await;
    }
    assert_eq!((kept(&d), d.brain.forgotten()), (2, vec![]));
    d.ok("conversations.remove", json!({ "id": conv })).await;
    forgotten(&d, &["scripted_0"]).await;
    assert_eq!((kept(&d), d.brain.forgotten()), (1, vec!["scripted_0".to_string()]), "and only that one");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_memory_forgotten_during_a_turn_does_not_live_on_in_its_session() {
    let d = Desk::new(Scripted::echo()).await;
    let m = d.ok("memory.save", json!({ "text": "Zubin prefers calls after six" })).await;
    let conv = d.chat().await;
    d.until(&text(&d.say(&conv, "When should I call Zubin?").await, "run_id"), "done").await;
    assert_eq!(kept(&d), 1);
    // The next turn goes on in that session, and is still running when the memory goes.
    d.brain.then([chausar_providers::testkit::Step::AwaitSteer, answer("Done.")]);
    let run = text(&d.say(&conv, "And where?").await, "run_id");
    d.turns(2).await;
    assert_eq!(d.brain.last().and_then(|s| s.session).as_deref(), Some("scripted_0"));
    d.ok("memory.forget", json!({ "id": m["id"] })).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(d.brain.forgotten(), Vec::<String>::new(), "not under a turn that is using it");
    d.ok("messages.send", json!({ "conversation_id": conv, "text": "Hurry", "mode": "steer" })).await;
    d.until(&run, "done").await;
    assert_eq!(kept(&d), 0, "and it is not put back");
    d.clock.advance(60_000);
    forgotten(&d, &["scripted_0"]).await;
    // The conversation itself goes on in a new one.
    d.until(&text(&d.say(&conv, "Still there?").await, "run_id"), "done").await;
    assert_eq!(d.brain.last().and_then(|s| s.session), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_passing_question_leaves_nothing_with_the_runtime() {
    let d = Desk::new(Scripted::replying(|s| {
        if s.system.contains("You check finished work") {
            return vec![data(
                json!({ "findings": [{ "number": 1, "met": true, "evidence": "Here it is." }] }),
            )];
        }
        vec![answer("The letter is written.")]
    }))
    .await;
    let lead = d.lead().await;
    let ask = json!({ "title": "Write the letter", "criteria": ["A letter exists"], "agent_id": lead["id"] });
    d.ok("tasks.create", ask).await;
    forgotten(&d, &["scripted_1"]).await;
    assert!(d.brain.seen()[1].system.contains("You check finished work"));
    assert_eq!(
        (kept(&d), d.brain.forgotten()),
        (1, vec!["scripted_1".to_string()]),
        "the work keeps its own"
    );
}

/// A program that cannot delete a conversation, and says so or fails each time.
struct Keeps(Arc<Scripted>, bool);
#[async_trait::async_trait]
impl Runtime for Keeps {
    fn capabilities(&self) -> Capabilities {
        self.0.capabilities()
    }
    async fn models(&self) -> chausar_kernel::Result<Vec<ModelInfo>> {
        self.0.models().await
    }
    async fn turn(
        &self,
        r: TurnRequest,
        events: tokio::sync::mpsc::Sender<TurnEvent>,
    ) -> chausar_kernel::Result<Ended> {
        self.0.turn(r, events).await
    }
    async fn forget(&self, _: &str) -> chausar_kernel::Result<bool> {
        if self.1 { Ok(false) } else { Err(Error::new(Code::Unavailable, "It cannot delete conversations.")) }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owner_hears_when_a_copy_could_not_be_deleted() {
    let (brain, hub) = (Scripted::echo(), ProviderHub::empty());
    hub.add("keeps", "Keeps", Arc::new(Keeps(brain.clone(), false)));
    let d = Desk::on(hub, brain).await;
    let (conv, cleared) = (d.chat().await, d.chat().await);
    for c in [&conv, &cleared] {
        d.until(&text(&d.say(c, "A secret recipe").await, "run_id"), "done").await;
    }
    d.ok("conversations.remove", json!({ "id": cleared })).await;
    let gave_up = || {
        let sql = "SELECT state='failed' FROM jobs WHERE kind='agents.leave_session'";
        d.k.db().read(|c| Ok(c.query_row(sql, [], |r| r.get::<_, bool>(0))?)).expect("a job")
    };
    for _ in 0..200 {
        if gave_up() {
            break;
        }
        d.clock.advance(60 * 60_000);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(gave_up(), "it is tried for a while and not for ever");
    assert_eq!(cleaning(&d, "scripted_1"), ("failed".into(), 1));
    tokio::time::sleep(Duration::from_millis(200)).await;
    let said = d.said(&conv).await;
    let told: Vec<&String> = said.iter().filter(|m| m.contains("could not delete its own copy")).collect();
    assert_eq!(told.len(), 1, "{said:#?}");
    assert!(told[0].starts_with("chausar: keeps could not"), "{told:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owner_hears_at_once_when_a_provider_has_no_way_to_delete() {
    let (brain, hub) = (Scripted::echo(), ProviderHub::empty());
    hub.add("keeps", "Keeps", Arc::new(Keeps(brain.clone(), true)));
    let d = Desk::on(hub, brain).await;
    let (conv, cleared) = (d.chat().await, d.chat().await);
    for c in [&conv, &cleared] {
        d.until(&text(&d.say(c, "A secret recipe").await, "run_id"), "done").await;
    }
    d.ok("conversations.remove", json!({ "id": cleared })).await;
    let mut said = vec![];
    for _ in 0..100 {
        said = d.said(&conv).await;
        if said.iter().any(|m| m.contains("could not delete its own copy")) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{said:#?}");
}

fn bind(d: &Desk, chat: &str, agent: &str, provider: &str, session: &str) {
    d.k.db().write(|tx| {
        tx.execute(
            "INSERT INTO agent_sessions(conversation_id,agent_id,provider_id,session,seen_upto,usage,updated_at)
             VALUES(?,?,?,?,0,'{}',?) ON CONFLICT DO UPDATE SET session=excluded.session",
            params![chat, agent, provider, session, tx.now],
        )?;
        Ok(())
    }).unwrap();
}

fn cleaning(d: &Desk, session: &str) -> (String, i64) {
    use rusqlite::OptionalExtension;
    d.k.db().read(|c| {
        Ok(c.query_row(
            "SELECT state,attempts FROM jobs WHERE kind='agents.leave_session' AND json_extract(payload,'$.session')=?",
            [session],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ).optional()?.unwrap_or_default())
    }).unwrap()
}

async fn in_chat(d: &Desk, agents: &[&str]) -> String {
    id(&d.ok("conversations.create", json!({"agent_ids":agents})).await)
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_an_agent_cleans_its_old_sessions_and_preserves_shared_and_unrelated_chats() {
    let d = Desk::new(Scripted::echo()).await;
    let doomed = d.agent("Mira").await;
    let other = id(&d.lead().await);
    let first = in_chat(&d, &[&doomed]).await;
    let second = in_chat(&d, &[&doomed]).await;
    let shared = in_chat(&d, &[&doomed, &other]).await;
    let unrelated = in_chat(&d, &[&other]).await;
    bind(&d, &first, &doomed, "scripted", "old");
    bind(&d, &first, &doomed, "scripted", "first");
    bind(&d, &second, &doomed, "scripted", "shared-id#old");
    bind(&d, &second, &doomed, "scripted", "second");
    bind(&d, &shared, &doomed, "scripted", "shared-id#new");
    bind(&d, &shared, &other, "scripted", "shared-id#teammate");
    bind(&d, &shared, &other, "scripted", "teammate");
    bind(&d, &unrelated, &other, "scripted", "unrelated");

    d.ok("agents.remove", json!({"id":doomed})).await;
    forgotten(&d, &["old", "first", "second"]).await;
    eventually("both releases preserve the teammate's reference", || {
        cleaning(&d, "shared-id#old").0 == "done" && cleaning(&d, "shared-id#new").0 == "done"
    })
    .await;
    for chat in [&first, &second] {
        assert_eq!(d.call("conversations.get", json!({"id":chat})).await.unwrap_err().code, Code::NotFound);
    }
    for chat in [&shared, &unrelated] {
        d.ok("conversations.get", json!({"id":chat})).await;
    }
    let mut removed = d.brain.forgotten();
    removed.sort();
    assert_eq!(removed, ["first", "old", "second"]);
    assert_eq!(kept(&d), 2);

    d.ok("conversations.remove", json!({"id":shared})).await;
    forgotten(&d, &["shared-id#teammate", "teammate"]).await;
    assert_eq!(kept(&d), 1);
    assert!(!d.brain.forgotten().iter().any(|s| s == "unrelated"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_provider_session_requires_fresh_review_before_history_is_deleted() {
    let d = Desk::new(Scripted::echo()).await;
    let lead = id(&d.lead().await);
    let chat = d.chat().await;
    bind(&d, &chat, &lead, "scripted", "before-review");
    let agent = chausar_kernel::testkit::agent(&d.k, &lead);
    let ask = agent.call("conversations.remove", json!({"id":chat})).await.unwrap_err();
    assert_eq!(ask.code, Code::ApprovalRequired);
    let approval_id = ask.data.unwrap()["approval_id"].as_str().unwrap().to_owned();
    let approval = d.ok("approvals.get", json!({"id":approval_id})).await;
    bind(&d, &chat, &lead, "scripted", "after-review");
    let answer = d
        .call("approvals.answer", json!({"id":approval_id,"approve":true,"seen":approval["facts"]["bound"]}))
        .await;
    if answer.is_ok() {
        eventually("approval to finish", || {
            d.k.db()
                .read(|c| {
                    Ok(c.query_row(
                        "SELECT state<>'approved' FROM approvals WHERE id=?",
                        [&approval_id],
                        |r| r.get::<_, bool>(0),
                    )?)
                })
                .unwrap()
        })
        .await;
    }
    d.ok("conversations.get", json!({"id":chat})).await;
    assert_eq!(kept(&d), 1);
    assert_eq!(cleaning(&d, "before-review"), (String::new(), 0));
    assert_eq!(cleaning(&d, "after-review"), (String::new(), 0));
}

struct LocalHistory {
    brain: Arc<Scripted>,
    files: PathBuf,
}

#[async_trait::async_trait]
impl Runtime for LocalHistory {
    fn capabilities(&self) -> Capabilities {
        self.brain.capabilities()
    }

    async fn models(&self) -> chausar_kernel::Result<Vec<ModelInfo>> {
        self.brain.models().await
    }

    async fn turn(
        &self,
        r: TurnRequest,
        events: tokio::sync::mpsc::Sender<TurnEvent>,
    ) -> chausar_kernel::Result<Ended> {
        self.brain.turn(r, events).await
    }

    fn removes_session_files(&self, session: &str) -> bool {
        matches!(session, "locked" | "still-locked" | "older")
    }

    async fn remove_session(&self, session: &str) -> chausar_kernel::Result<SessionRemoval> {
        if !self.removes_session_files(session) {
            return Ok(SessionRemoval::Archived);
        }
        match std::fs::remove_file(self.files.join(session)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(SessionRemoval::Deleted),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn clearing_a_chat_reports_archive_and_retries_only_owned_files_across_restart() {
    use std::fs;
    let mut d = Desk::new(Scripted::echo()).await;
    let other = d.chat().await;
    let chat = d.chat().await;
    let lead = id(&d.lead().await);
    let files = d.home.root().join("fixture-history");
    fs::create_dir_all(files.join("locked")).unwrap();
    fs::create_dir_all(files.join("still-locked")).unwrap();
    fs::write(files.join("older"), "older transcript").unwrap();
    fs::write(files.join("unrelated"), "unrelated transcript").unwrap();
    let runtime = Arc::new(LocalHistory { brain: d.brain.clone(), files: files.clone() });
    d.k.ext::<ProviderHub>().unwrap().add("files", "Fixture files", runtime.clone());
    bind(&d, &chat, &lead, "files", "older");
    bind(&d, &chat, &lead, "files", "locked");
    bind(&d, &chat, &lead, "files", "still-locked");
    bind(&d, &chat, &lead, "files", "archive-only");
    bind(&d, &other, &lead, "files", "unrelated");
    d.ok("conversations.remove", json!({"id":chat})).await;
    eventually("both file failures and archive outcome to be recorded", || {
        cleaning(&d, "locked") == ("queued".into(), 1)
            && cleaning(&d, "still-locked") == ("queued".into(), 1)
            && cleaning(&d, "archive-only") == ("done".into(), 1)
            && cleaning(&d, "older") == ("done".into(), 1)
    })
    .await;
    assert!(!files.join("older").exists());
    fs::remove_dir(files.join("locked")).unwrap();
    fs::write(files.join("locked"), "unlocked transcript").unwrap();
    d = d.restart().await;
    d.k.ext::<ProviderHub>().unwrap().add("files", "Fixture files", runtime);
    eventually("retry to finish and give up on the inaccessible file", || {
        d.clock.advance(60 * 60_000);
        cleaning(&d, "locked") == ("done".into(), 2) && cleaning(&d, "still-locked") == ("failed".into(), 5)
    })
    .await;
    assert!(!files.join("locked").exists());
    assert!(files.join("still-locked").is_dir() && files.join("unrelated").is_file());
    assert_eq!(cleaning(&d, "archive-only"), ("done".into(), 1));
    let said = d.said(&other).await;
    assert!(
        said.iter().any(|line| line.contains("archived its own copy") && line.contains("still exists")),
        "{said:?}"
    );
    assert!(said.iter().any(|line| line.contains("A copy may still be available")), "{said:?}");
}

struct Stopping {
    brain: Arc<Scripted>,
    stopped: tokio::sync::Notify,
    finish: tokio::sync::Notify,
}

#[async_trait::async_trait]
impl Runtime for Stopping {
    fn capabilities(&self) -> Capabilities {
        self.brain.capabilities()
    }

    async fn models(&self) -> chausar_kernel::Result<Vec<ModelInfo>> {
        self.brain.models().await
    }

    async fn turn(
        &self,
        r: TurnRequest,
        events: tokio::sync::mpsc::Sender<TurnEvent>,
    ) -> chausar_kernel::Result<Ended> {
        events.send(TurnEvent::Started { session: Some("in-use".into()), model: r.model }).await.unwrap();
        r.cancel.cancelled().await;
        self.stopped.notify_one();
        self.finish.notified().await;
        Ok(Ended { session: Some("arrived-after-delete".into()), ..Ended::default() })
    }

    async fn forget(&self, session: &str) -> chausar_kernel::Result<bool> {
        self.brain.forget(session).await
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_an_agent_releases_a_stopped_read_only_session_in_a_shared_chat() {
    let (brain, hub) = (Scripted::echo(), ProviderHub::empty());
    let runtime = Arc::new(Stopping {
        brain: brain.clone(),
        stopped: tokio::sync::Notify::new(),
        finish: tokio::sync::Notify::new(),
    });
    hub.add("stops", "Stops", runtime.clone());
    let d = Desk::on(hub, brain).await;
    let doomed = d.agent("Mira").await;
    let teammate = id(&d.lead().await);
    let shared = in_chat(&d, &[&doomed, &teammate]).await;
    let run = text(&d.say(&shared, "@Mira Continue the fictional project").await, "run_id");
    eventually("the read-only session to bind", || kept(&d) == 1).await;
    assert_eq!(d.run(&run).await["agent_id"], doomed);
    d.ok("runs.stop", json!({"id":run})).await;
    tokio::time::timeout(Duration::from_secs(10), runtime.stopped.notified()).await.unwrap();
    assert_eq!(d.run(&run).await["state"], "stopped");
    assert_eq!(kept(&d), 1);

    d.ok("agents.remove", json!({"id":doomed})).await;
    d.ok("conversations.get", json!({"id":shared})).await;
    d.k.db()
        .read(|c| {
            let remains: bool = c.query_row(
                "SELECT EXISTS(SELECT 1 FROM agent_sessions WHERE agent_id=?1
                  UNION ALL SELECT 1 FROM agent_session_history WHERE agent_id=?1)",
                [&doomed],
                |r| r.get(0),
            )?;
            assert!(!remains);
            Ok(())
        })
        .unwrap();
    eventually("cleanup for the shared chat waits for the stopped worker", || {
        d.k.db()
            .read(|c| {
                Ok(c.query_row(
                    "SELECT EXISTS(SELECT 1 FROM jobs WHERE kind='agents.leave_session'
                     AND payload->>'$.conversation_id'=? AND payload->>'$.session'='in-use'
                     AND state='queued' AND run_at>created_at)",
                    [&shared],
                    |r| r.get::<_, bool>(0),
                )?)
            })
            .unwrap()
    })
    .await;
    assert!(d.brain.forgotten().is_empty());
    runtime.finish.notify_one();
    forgotten(&d, &["in-use"]).await;
    assert_eq!(kept(&d), 0);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn clearing_history_stops_the_turn_before_touching_its_files_and_catches_a_late_session() {
    let (brain, hub) = (Scripted::echo(), ProviderHub::empty());
    let runtime = Arc::new(Stopping {
        brain: brain.clone(),
        stopped: tokio::sync::Notify::new(),
        finish: tokio::sync::Notify::new(),
    });
    hub.add("stops", "Stops", runtime.clone());
    let d = Desk::on(hub, brain).await;
    let chat = d.chat().await;
    d.say(&chat, "Continue the fictional project").await;
    eventually("runtime session to bind", || kept(&d) == 1).await;
    d.ok("conversations.remove", json!({"id": chat})).await;
    tokio::time::timeout(Duration::from_secs(10), runtime.stopped.notified()).await.unwrap();
    eventually("cleanup to wait for the old turn", || {
        let (state, attempts) = cleaning(&d, "in-use");
        state == "queued"
            && attempts == 0
            && d.k
                .db()
                .read(|c| {
                    Ok(c.query_row(
                        "SELECT run_at>created_at FROM jobs WHERE kind='agents.leave_session'",
                        [],
                        |r| r.get::<_, bool>(0),
                    )?)
                })
                .unwrap()
    })
    .await;
    assert!(d.brain.forgotten().is_empty());
    runtime.finish.notify_one();
    forgotten(&d, &["in-use", "arrived-after-delete"]).await;
    assert_eq!(kept(&d), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn clearing_a_channel_stops_its_turn_and_reports_only_its_provider_cleanup() {
    let (brain, hub) = (Scripted::echo(), ProviderHub::empty());
    let runtime = Arc::new(Stopping {
        brain: brain.clone(),
        stopped: tokio::sync::Notify::new(),
        finish: tokio::sync::Notify::new(),
    });
    hub.add("stops", "Stops", runtime.clone());
    let d = Desk::on(hub, brain).await;
    let hub = d.k.ext::<ProviderHub>().unwrap();
    let lead = id(&d.lead().await);
    let partner = d.agent("Mira").await;
    let channel = in_chat(&d, &[&lead, &partner]).await;
    let child = id(&d.ok("conversations.discuss", json!({"channel_id":channel,"title":"Samples"})).await);
    let other = d.chat().await;
    let run = text(&d.say(&channel, "Channel transcript canary").await, "run_id");
    eventually("the active channel session to bind", || kept(&d) == 1).await;
    let room = json!({"conversation_id":channel});
    d.ok("messages.send", json!({"conversation_id":channel,"text":"Queued canary","mode":"queue"})).await;

    let files = d.home.root().join("fixture-history");
    std::fs::create_dir(&files).unwrap();
    std::fs::write(files.join("older"), "Local transcript").unwrap();
    std::fs::write(files.join("unrelated"), "Keep this transcript").unwrap();
    hub.add(
        "files",
        "Fixture files",
        Arc::new(LocalHistory { brain: d.brain.clone(), files: files.clone() }),
    );
    hub.add("keeps", "Fixture failure", Arc::new(Keeps(d.brain.clone(), false)));
    bind(&d, &channel, &lead, "files", "older");
    bind(&d, &channel, &lead, "files", "archive-only");
    bind(&d, &channel, &partner, "keeps", "fails");
    bind(&d, &channel, &partner, "files", "shared-id#old");
    bind(&d, &child, &partner, "files", "shared-id#new");
    bind(&d, &other, &lead, "files", "unrelated");

    let target = json!({"id":channel});
    let review = d.ok("conversations.clear_preview", target.clone()).await;
    assert_eq!(review["active"], 1);
    assert_eq!(review["queued"], 1);
    assert_eq!(review["provider_copies"], 5);
    assert_eq!(review["cleanup"], json!([]));
    bind(&d, &channel, &lead, "files", "another-archive");
    assert_eq!(
        d.call("conversations.clear", json!({"id":channel,"revision":review["revision"]}))
            .await
            .unwrap_err()
            .code,
        Code::Conflict,
    );
    assert_eq!(cleaning(&d, "another-archive"), (String::new(), 0));
    let review = d.ok("conversations.clear_preview", target.clone()).await;
    d.ok("conversations.clear", json!({"id":channel,"revision":review["revision"]})).await;
    tokio::time::timeout(Duration::from_secs(10), runtime.stopped.notified()).await.unwrap();
    eventually("provider cleanup waits until the old turn settles", || {
        d.k.db().read(|c| {
            Ok(c.query_row(
                "SELECT run_at>created_at FROM jobs WHERE kind='agents.leave_session' AND payload->>'$.session'='in-use'",
                [], |r| r.get::<_, bool>(0),
            )?)
        }).unwrap()
    }).await;
    assert!(d.brain.forgotten().is_empty());
    assert!(files.join("older").exists());
    assert_eq!(d.call("runs.get", json!({"id":run})).await.unwrap_err().code, Code::NotFound);
    assert_eq!(d.ok("messages.queue", room.clone()).await, json!([]));
    assert_eq!(d.ok("messages.list", room.clone()).await, json!([]));
    assert_eq!(d.ok("messages.search", json!({"query":"canary","conversation_id":channel})).await, json!([]));

    runtime.finish.notify_one();
    forgotten(&d, &["in-use", "arrived-after-delete"]).await;
    eventually("all scoped cleanup outcomes settle", || {
        cleaning(&d, "older").0 == "done"
            && cleaning(&d, "shared-id#old").0 == "done"
            && cleaning(&d, "archive-only").0 == "done"
            && cleaning(&d, "fails") == ("failed".into(), 1)
    })
    .await;
    let after = d.ok("conversations.clear_preview", target).await;
    for (provider, outcome) in
        [("files", "deleted"), ("files", "archived"), ("files", "shared"), ("keeps", "failed")]
    {
        assert!(
            after["cleanup"]
                .as_array()
                .unwrap()
                .iter()
                .any(|j| j["provider_id"] == provider && j["outcome"] == outcome),
            "{after}"
        );
    }
    assert!(!after.to_string().contains("shared-id"));
    assert!(!files.join("older").exists());
    assert_eq!(std::fs::read_to_string(files.join("unrelated")).unwrap(), "Keep this transcript");
    assert_eq!(cleaning(&d, "shared-id#new"), (String::new(), 0));
    assert_eq!(cleaning(&d, "unrelated"), (String::new(), 0));
    assert_eq!(kept(&d), 2);
    assert_eq!(d.ok("messages.list", room).await, json!([]));
    assert!(d.said(&other).await.is_empty());
    assert_eq!(d.ok("conversations.get", json!({"id":child})).await["channel_id"], channel);
}

/// A question asked on its own leaves nothing with the program; a chat keeps its session.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_on_its_own_leaves_nothing_with_the_program() {
    let d = Desk::new(Scripted::replying(|s| {
        vec![answer(if s.text().contains("When do we open") { "Seven." } else { "Hello." })]
    }))
    .await;
    let a = d.ok("agents.ask", json!({ "prompt": "When do we open?" })).await;
    assert_eq!(a["text"], "Seven.");
    let asked: Vec<String> = d.brain.seen().iter().filter_map(|s| s.session.clone()).collect();
    let made = format!("scripted_{}", d.brain.seen().len() - 1);
    let brain = d.brain.clone();
    let gone = made.clone();
    eventually("the question's session to go", move || brain.forgotten().contains(&gone)).await;
    let before = d.brain.forgotten();
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Hi").await, "run_id");
    d.until(&run, "done").await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(d.brain.forgotten(), before, "the chat keeps its own ({asked:?})");
}

#[tokio::test(flavor = "multi_thread")]
async fn changing_only_the_retained_chat_session_invalidates_the_review_and_approval() {
    let d = Desk::new(Scripted::echo()).await;
    let lead = id(&d.lead().await);
    let agent = d.agent("Mira").await;
    let shared = in_chat(&d, &[&lead, &agent]).await;
    bind(&d, &shared, &agent, "scripted", "keeper#private");
    let first = d.ok("agents.remove_preview", json!({"id":agent})).await;
    let request = testkit::agent(&d.k, &lead).call("agents.remove", json!({"id":agent})).await.unwrap_err();
    assert_eq!(request.code, Code::ApprovalRequired);
    let approval = text(&request.data.unwrap(), "approval_id");
    let card = d.ok("approvals.get", json!({"id":approval})).await;
    assert!(!card.to_string().contains("keeper#private"));
    // No new messages, no change of title, and the agent still has exactly one session.
    bind(&d, &shared, &lead, "scripted", "keeper#team");
    let old = json!({"id":agent,"reviewed":first["revision"]});
    assert_eq!(d.call("agents.remove", old).await.unwrap_err().code, Code::Conflict);
    if d.call("approvals.answer", json!({"id":approval,"approve":true,"seen":card["facts"]["bound"]}))
        .await
        .is_ok()
    {
        eventually("stale approval to settle", || {
            d.k.db()
                .read(|db| {
                    Ok(db.query_row(
                        "SELECT state<>'approved' FROM approvals WHERE id=?",
                        [&approval],
                        |r| r.get::<_, bool>(0),
                    )?)
                })
                .unwrap()
        })
        .await;
    }
    d.ok("agents.get", json!({"id":agent})).await;
    assert!(d.brain.forgotten().is_empty());
    let next = d.ok("agents.remove_preview", json!({"id":agent})).await;
    assert!(next["shown"].to_string().contains("1 shared"));
    let input = json!({"id":agent,"reviewed":next["revision"]});
    d.ok("agents.remove", input.clone()).await;
    eventually("shared session retained", || cleaning(&d, "keeper#private").0 == "done").await;
    let report = d.ok("agents.removal_status", input).await;
    assert_eq!(report["removed"][0]["history"][0]["outcome"], "shared");
    assert_eq!(report["removed"][0]["kept_chats"], 1);
    assert!(!report.to_string().contains("keeper"));
    assert!(d.brain.forgotten().is_empty());
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crash_after_dispatch_never_repeats_or_claims_deletion_and_a_changed_account_is_left_alone() {
    let d = Desk::new(Scripted::echo()).await;
    let agent = d.agent("Mira").await;
    let chat = in_chat(&d, &[&agent]).await;
    for session in ["unknown", "changed", "normal"] {
        bind(&d, &chat, &agent, "scripted", session);
    }
    // Stop the queue at the exact boundary between dispatch and a recorded reply.
    d.k.db().write(|tx| {
        tx.execute_batch("CREATE TRIGGER simulate_cut AFTER INSERT ON jobs WHEN NEW.kind='agents.leave_session'
            BEGIN
              UPDATE jobs SET run_at=NEW.created_at+60000 WHERE id=NEW.id;
              INSERT INTO job_steps(job_id,name,output,at) SELECT NEW.id,'provider_dispatched','null',NEW.created_at
                WHERE NEW.payload->>'$.session'='unknown';
              UPDATE jobs SET payload=json_set(payload,'$.destination','former-account') WHERE id=NEW.id
                AND NEW.payload->>'$.session'='changed';
            END;")?;
        Ok(())
    }).unwrap();
    let review = d.ok("agents.remove_preview", json!({"id":agent})).await;
    let input = json!({"id":agent,"reviewed":review["revision"]});
    d.ok("agents.remove", input.clone()).await;
    let report = d.ok("agents.removal_status", input.clone()).await;
    let pending = report["removed"][0]["history"].as_array().unwrap();
    assert_eq!(pending.iter().map(|row| row["requests"].as_u64().unwrap()).sum::<u64>(), 3);
    assert!(pending.iter().all(|row| row["outcome"] == "pending"));
    let d = d.restart().await;
    d.clock.advance(61_000);
    eventually("all interrupted removals settle", || {
        cleaning(&d, "unknown").0 == "failed"
            && cleaning(&d, "changed").0 == "done"
            && cleaning(&d, "normal").0 == "done"
    })
    .await;
    assert_eq!(d.brain.forgotten(), ["normal"]);
    let report = d.ok("agents.removal_status", input.clone()).await;
    let rows = report["removed"][0]["history"].as_array().unwrap();
    for expected in ["failed", "retained", "deleted"] {
        assert!(rows.iter().any(|row| row["outcome"] == expected), "{report}");
    }
    for hidden in ["former-account", "unknown", "normal", "provider_dispatched"] {
        assert!(!report.to_string().contains(hidden));
    }
    d.ok("agents.remove", input).await;
    assert_eq!(d.brain.forgotten(), ["normal"]);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_direct_clear_reports_retention_without_reopening_the_empty_transcript() {
    let d = Desk::new(Scripted::echo()).await;
    let lead = id(&d.lead().await);
    let chat = d.chat().await;
    d.k.ext::<ProviderHub>().unwrap().add("keeps", "Sample provider", Arc::new(Keeps(d.brain.clone(), true)));
    // Model a late session whose cleanup was queued after the clear event.
    d.k.db()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER late_release AFTER INSERT ON jobs WHEN NEW.kind='agents.leave_session'
            BEGIN UPDATE jobs SET created_at=NEW.created_at+1 WHERE id=NEW.id; END;",
            )?;
            Ok(())
        })
        .unwrap();
    bind(&d, &chat, &lead, "keeps", "surviving-copy");
    d.ok("conversations.clear", json!({"id":chat})).await;
    eventually("retention reported", || cleaning(&d, "surviving-copy").0 == "done").await;
    assert!(d.said(&chat).await.is_empty());
    let d = d.restart().await;
    let status = d.ok("agents.removal_status", json!({})).await;
    assert_eq!(status["chat_history"][0]["outcome"], "retained");
    assert_eq!(status["chat_history"][0]["provider_id"], "keeps");
    assert!(!status.to_string().contains("surviving-copy"));
    assert!(d.said(&chat).await.is_empty());
    d.k.shutdown().await;
}
