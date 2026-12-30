//! Two separate fictional app servers. Only the test binary is executable,
//! including for connection checks. The second boot must do no model work.
use chausar_agents::{
    Agents,
    run::{self, RunState},
};
use chausar_kernel::{Clock, Ctx, Home, Module, Setup, testkit};
use chausar_providers::{manage::Providers, process::Launch};
use serde_json::{Value, json};
use std::{fs, path::PathBuf, sync::Arc};

#[path = "codex_recovery/accounts.rs"]
mod accounts;
#[path = "codex_recovery/grouped.rs"]
mod grouped;
#[path = "codex_recovery/limits.rs"]
mod limits;
#[path = "codex_recovery/pool.rs"]
mod pool;
#[path = "codex_recovery/program.rs"]
mod program;

#[test]
fn fixture() {
    program::run()
}

struct Pairing;
impl Module for Pairing {
    fn name(&self) -> &'static str {
        "pairing_fixture"
    }
    fn register(&self, s: &mut Setup) {
        s.member_write(|db, device, ws| {
            Ok(device == "member-a"
                && db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM workspaces WHERE id=? AND name<>'revoked')",
                    [ws],
                    |r| r.get::<_, bool>(0),
                )?)
        });
    }
}

const MAIN: &str = "codex";

fn folder(home: &Home, id: &str) -> PathBuf {
    home.root().join("programs").join(id).join("home")
}
async fn open(home: Home) -> Ctx {
    let mut launch = Launch::new(
        std::env::current_exe().unwrap(),
        &["--exact", "fixture", "--nocapture", "--test-threads=1"],
    );
    launch.env.push(("FICTIONAL_LOGIN".into(), "yes".into()));
    let providers = Providers::codex_with(launch);
    let k = testkit::open(
        home,
        Clock::manual(testkit::START),
        vec![Box::new(providers), Box::new(Pairing), Box::new(Agents)],
    );
    k.start().await.unwrap();
    testkit::owner(&k)
}

async fn account(c: &Ctx, id: &str) -> Value {
    let list = c.call("providers.list", json!({})).await.unwrap();
    list.as_array().unwrap().iter().find(|p| p["id"] == id).unwrap().clone()
}

async fn start() -> (Ctx, String) {
    let c = open(testkit::temp_home()).await;
    let first = c.call("providers.connect", json!({"id":MAIN})).await.unwrap();
    assert_eq!(first["state"], "ready", "{first}");
    c.call("providers.allow_work", json!({"id":MAIN,"allowed":true})).await.unwrap();
    let p = c.call("providers.add", json!({"codex_account":true,"name":"Second"})).await.unwrap();
    assert_eq!(p["state"], "needs_sign_in");
    assert_eq!(p["codex_account"], true);
    assert_eq!(p["works_here"], false);
    let id = p["id"].as_str().unwrap();
    let next = c.call("providers.sign_in", json!({"id":id,"way":"code"})).await.unwrap();
    assert_eq!(next["step"], "code");
    fs::write(folder(c.k.home(), id).join("finish-login"), "").unwrap();
    testkit::eventually("test on login completion", || {
        c.read(|db| Ok(db.query_row("SELECT state='ready' FROM providers WHERE id=?", [id], |r| r.get(0))?))
            .unwrap()
    })
    .await;
    let p = account(&c, id).await;
    assert_eq!(p["account"], format!("{id}@example.test, ChatGPT Plus"));
    assert_eq!(p["works_here"], false);
    assert_eq!(p["default"], false);
    assert!(p["work_revision"].is_string());
    c.call("providers.allow_work", json!({"id":id,"allowed":true,"reviewed":p["work_revision"]}))
        .await
        .unwrap();
    assert_eq!(account(&c, MAIN).await["default"], true);
    (c, id.into())
}

async fn ask(c: &Ctx, id: &str, mode: &str, member: bool) -> String {
    ask_slot(c, id, "", mode, member).await
}

async fn ask_slot(c: &Ctx, id: &str, slot: &str, mode: &str, member: bool) -> String {
    let dir = folder(c.k.home(), id);
    fs::write(dir.join("slot"), slot).unwrap();
    fs::write(dir.join("mode"), mode).unwrap();
    let lead = c.call("agents.lead", json!({})).await.unwrap();
    let chat = c.call("conversations.create", json!({"agent_ids":[lead["id"]]})).await.unwrap();
    c.call("conversations.choose_ai", json!({"id":chat["id"],"choice":{"provider_id":id}})).await.unwrap();
    let from = if member {
        c.k.ctx(
            chausar_kernel::Actor::Person {
                device_id: "member-a".into(),
                role: chausar_kernel::Role::Member,
            },
            Some(c.workspace().unwrap()),
        )
    } else {
        c.clone()
    };
    let sent = from
        .call("messages.send", json!({"conversation_id":chat["id"],"text":format!("Which venue?{slot}")}))
        .await
        .unwrap();
    let run = sent["run_id"].as_str().unwrap();
    testkit::eventually("durable Codex turn", || {
        let r = c.read(|db| run::get(db, run)).unwrap();
        assert!(r.error.is_none(), "{r:?}");
        c.read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM agent_sessions WHERE provider_id=?1 AND codex_turn IS NOT NULL
                 AND conversation_id=(SELECT conversation_id FROM runs WHERE id=?3))
             AND (?2 OR EXISTS(SELECT 1 FROM message_parts p JOIN messages m ON m.id=p.message_id
                WHERE m.run_id=?3 AND p.item='final'))",
                rusqlite::params![id, !matches!(mode, "partial" | "duplicate"), run],
                |r| r.get(0),
            )?)
        })
        .unwrap()
    })
    .await;
    run.into()
}

async fn cut(c: Ctx, other: &str) -> Home {
    let original = c.k.home().clone();
    let old = Arc::downgrade(&c.k.ext::<chausar_providers::ProviderHub>().unwrap());
    let copy = testkit::power_cut(&c.k).home(&c.k).await;
    drop(c);
    // The saved login belongs to this engine at this location. Let the
    // previous kernel finish writing its marks before reusing that path.
    testkit::eventually("old engine to exit", || old.upgrade().is_none()).await;
    if original.root().exists() {
        // Late marks from the discarded process are outside the snapshot.
        fs::rename(original.root(), testkit::temp_home().root()).unwrap();
    }
    fs::rename(copy.root(), original.root()).unwrap();
    for id in [MAIN, other] {
        for log in ["calls", "reads"] {
            fs::write(folder(&original, id).join(log), "").unwrap();
        }
    }
    original
}

async fn check(c: &Ctx, id: &str, provider: &str, success: bool) {
    check_slot(c, id, provider, "", success).await
}

async fn check_slot(c: &Ctx, id: &str, provider: &str, slot: &str, success: bool) {
    let read = || c.read(|db| run::get(db, id)).unwrap();
    testkit::eventually("terminal run", || !read().state.is_open()).await;
    let r = read();
    assert_eq!(r.state, if success { RunState::Done } else { RunState::Failed }, "{r:?}");
    assert_eq!(r.turn, 1);
    assert_eq!(r.error.is_none(), success, "{r:?}");
    let answer = format!("Reply for {provider}{slot}");
    assert_eq!(r.result, success.then_some(answer.clone()));
    let chat = c.call("messages.list", json!({"conversation_id":r.conversation_id})).await.unwrap();
    let raw = chat.to_string();
    assert_eq!(raw.matches(&answer).count(), usize::from(success), "{raw}");
    assert_eq!(raw.matches("Reply for ").count(), usize::from(success), "{raw}");
    assert!(!raw.contains("private"), "{raw}");
    for account in [MAIN, provider] {
        let log = fs::read_to_string(folder(c.k.home(), account).join("calls")).unwrap();
        assert!(
            !log.contains("turn/start") && !log.contains("thread/start") && !log.contains("thread/resume"),
            "{log}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_logins_and_a_second_restart_repair_each_answer_once() {
    let (c, id) = start().await;
    let other = id.as_str();
    let a = ask(&c, MAIN, "partial", false).await;
    let b = ask(&c, other, "", true).await;
    let c = open(cut(c, other).await).await;
    for (run, provider) in [(&a, MAIN), (&b, other)] {
        check(&c, run, provider, true).await;
    }
    let home = c.k.home().clone();
    c.k.shutdown().await;
    let c = open(home).await;
    for (run, provider) in [(&a, MAIN), (&b, other)] {
        check(&c, run, provider, true).await;
        let log = fs::read_to_string(folder(c.k.home(), provider).join("calls")).unwrap();
        assert_eq!(log.matches("thread/items/list").count(), 1);
    }
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_saved_reply_is_not_duplicated() {
    let (c, id) = start().await;
    let other = id.as_str();
    let run = ask(&c, other, "duplicate", false).await;
    let c = open(cut(c, other).await).await;
    check(&c, &run, other, true).await;
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_history_read_or_fallback_without_unambiguous_current_ownership() {
    for mode in [
        "ambiguous",
        "expired",
        "revoked",
        "disconnected",
        "missing",
        "changed",
        "signed-out",
        "seat",
        "member",
        "author",
        "workspace",
        "session",
        "receipt",
        "generation",
        "turn",
        "malformed",
    ] {
        let (c, id) = start().await;
        let other = id.as_str();
        let run = ask(&c, other, "", mode == "member").await;
        let sql = match mode {
            "ambiguous" => {
                "INSERT INTO agent_sessions(
                conversation_id,agent_id,provider_id,session,seen_upto,usage,updated_at)
                SELECT conversation_id,agent_id,'codex','thread-$other@chausar#other',0,'{}',0
                FROM agent_sessions"
            }
            "revoked" => "DELETE FROM provider_allowed",
            "expired" => "UPDATE providers SET checked_at=checked_at-3600001 WHERE id='$other'",
            "disconnected" => "UPDATE providers SET connected_at=NULL,disabled=1 WHERE id='$other'",
            "member" => "UPDATE workspaces SET name='revoked'",
            "author" => "UPDATE messages SET sender='person',device_id='member-b' WHERE sender='owner'",
            "workspace" => "UPDATE messages SET workspace_id='elsewhere' WHERE sender='owner'",
            "session" => "UPDATE agent_sessions SET session='other@chausar#changed'",
            "receipt" => "UPDATE agent_sessions SET codex_turn=NULL",
            "malformed" => "UPDATE agent_sessions SET codex_turn='{}'",
            "turn" => "UPDATE run_inputs SET turn=2 WHERE kind='message'",
            "generation" => "UPDATE providers SET connected_at=connected_at+1 WHERE id='$other'",
            _ => "SELECT 1",
        };
        c.write(|tx| Ok(tx.execute_batch(&sql.replace("$other", other))?)).unwrap();
        let home = cut(c, other).await;
        fs::write(folder(&home, other).join("mode"), mode).unwrap();
        let c = open(home).await;
        check(&c, &run, other, false).await;
        // A later cleanup job must not make this pass by running after the log check.
        let bindings: (i64, i64, i64) = c
            .read(|db| {
                Ok(db.query_row(
                    "SELECT (SELECT count(*) FROM agent_sessions WHERE provider_id=?),
                        (SELECT count(*) FROM agent_session_history WHERE provider_id=?),
                        (SELECT count(*) FROM agent_sessions WHERE provider_id=?)",
                    [other, other, MAIN],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )?)
            })
            .unwrap();
        assert_eq!(bindings.0, 0, "{mode}: an unverified thread could resume");
        assert!(bindings.1 > 0, "{mode}: lost the index for explicit erasure");
        assert_eq!(bindings.2, i64::from(mode == "ambiguous"), "{mode}: unrelated account changed");
        for id in [MAIN, other] {
            let log = fs::read_to_string(folder(c.k.home(), id).join("calls")).unwrap();
            assert!(!log.contains("thread/"), "{mode}: {log}");
        }
        c.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn incomplete_or_mismatched_history_never_becomes_a_reply() {
    for mode in [
        "wrong-thread",
        "active",
        "stale",
        "unfinished",
        "foreign",
        "prompt",
        "two",
        "commentary",
        "switch",
        "truncated",
        "advanced",
        "cycle",
        "foreign-page",
        "switch-page",
        "ambiguous-phase",
        "overlap",
    ] {
        let (c, id) = start().await;
        let other = id.as_str();
        let run = ask(&c, other, mode, false).await;
        let c = open(cut(c, other).await).await;
        check(&c, &run, other, false).await;
        let log = fs::read_to_string(folder(c.k.home(), MAIN).join("calls")).unwrap();
        assert!(!log.contains("thread/"), "{mode}: {log}");
        c.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn losing_access_during_the_read_prevents_publication() {
    let (c, id) = start().await;
    let other = id.as_str();
    let run = ask(&c, other, "pause", false).await;
    let c = open(cut(c, other).await).await;
    let dir = folder(c.k.home(), other);
    testkit::eventually("history read", || dir.join("reading").exists()).await;
    c.call("providers.allow_work", json!({"id":other,"allowed":false})).await.unwrap();
    // A grant in the same millisecond cannot bring back the original permission.
    let now = account(&c, other).await;
    c.call("providers.allow_work", json!({"id":other,"allowed":true,"reviewed":now["work_revision"]}))
        .await
        .unwrap();
    fs::write(dir.join("release"), "").unwrap();
    check(&c, &run, other, false).await;
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lost_stream_reads_the_original_turn_without_resubmitting() {
    let (c, id) = start().await;
    let other = id.as_str();
    let id = ask(&c, other, "lost", false).await;
    let read = || c.read(|db| run::get(db, &id)).unwrap();
    testkit::eventually("settled without retry", || !read().state.is_open()).await;
    assert_eq!(read().result.as_deref(), Some(format!("Reply for {other}").as_str()));
    let calls = fs::read_to_string(folder(c.k.home(), other).join("calls")).unwrap();
    assert_eq!(calls.matches("turn/start").count(), 2, "one connection check and one chat");
    assert_eq!(calls.matches("thread/items/list").count(), 1);
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn recovery_follows_only_the_owning_turn_across_pages() {
    let (c, id) = start().await;
    let other = id.as_str();
    let run = ask(&c, other, "paged", false).await;
    let lost = chausar_kernel::Error::new(chausar_kernel::Code::Unavailable, "Connection lost.");
    c.write(|tx| {
        tx.execute("UPDATE runs SET error=? WHERE id=?", [serde_json::to_string(&lost)?, run.clone()])?;
        Ok(())
    })
    .unwrap();
    let c = open(cut(c, other).await).await;
    check(&c, &run, other, true).await;
    let calls = fs::read_to_string(folder(c.k.home(), other).join("calls")).unwrap();
    assert_eq!(calls.matches("thread/items/list").count(), 2);
    assert_eq!(calls.matches("thread/turns/list").count(), 2);
    c.k.shutdown().await;
}
