//! A provider signal is global. The account and the waiting run are local.
mod common;
use chausar_kernel::testkit::{self, START, eventually};
use chausar_kernel::{Clock, Code, Ctx, Error, Module, Op, SECOND, Setup};
use chausar_providers::testkit::{Scripted, Step, answer, call};
use common::*;
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;
use tokio::sync::Notify;

const CHECK: &str = "fixture.repair";
const ACCOUNT: &str = "con_work";
const WAKE: &str = "connection:notes";

#[derive(Default)]
struct PendingCheck {
    checked: Notify,
    finish: Notify,
}

#[derive(Clone, Default)]
struct Accounts {
    rows: Arc<Mutex<Vec<Value>>>,
    attempts: Arc<AtomicUsize>,
    pending: Option<Arc<PendingCheck>>,
}

#[async_trait::async_trait]
impl Module for Accounts {
    fn name(&self) -> &'static str {
        "fixture_accounts"
    }
    fn register(&self, s: &mut Setup) {
        let rows = self.rows.clone();
        s.ops.add(Op::read("connections.list", "List accounts"), move |_: Ctx, _: Value| {
            let accounts = rows.lock().unwrap().clone();
            async move { Ok::<_, Error>(accounts) }
        });
        let accounts = self.clone();
        s.ops.add(Op::read(CHECK, "Check one mailbox"), move |c: Ctx, input: Value| {
            let accounts = accounts.clone();
            async move {
                accounts.attempts.fetch_add(1, Ordering::SeqCst);
                let ws = c.workspace()?;
                let requested = &input["connection_id"];
                assert_eq!(requested, ACCOUNT);
                if accounts
                    .rows
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|r| r["workspace_id"] == ws && r["id"] == *requested && r["state"] == "ready")
                {
                    return Ok(json!({"notes":"Sample note","connection_id":requested}));
                }
                if let Some(pending) = &accounts.pending {
                    pending.checked.notify_one();
                    pending.finish.notified().await;
                }
                Err(Error::new(Code::AuthRequired, "Repair this mailbox.")
                    .data(json!({"connector":"notes","connection_id":requested})))
            }
        });
    }
}

fn check_mailbox() -> Step {
    call(CHECK, json!({"connection_id":ACCOUNT}))
}

async fn open(d: Option<Desk>, accounts: &Accounts, brain: Arc<Scripted>) -> Desk {
    let (home, clock, world) = match d {
        Some(Desk { k, home, clock, world, .. }) => {
            k.shutdown().await;
            (home, clock, world)
        }
        None => (testkit::temp_home(), Clock::manual(START), Arc::new(World::default())),
    };
    let mut all = modules(&brain, &world);
    all.push(Box::new(accounts.clone()));
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.unwrap();
    Desk { k, brain, home, clock, world }
}

async fn checked(first: Step) -> (Desk, Accounts) {
    let accounts = Accounts::default();
    let brain = Scripted::new([first, answer("Please sign in.")]);
    brain.then([answer("Ready.")]);
    let d = open(None, &accounts, brain).await;
    (d, accounts)
}

fn row(d: &Desk) -> Value {
    json!({"workspace_id":testkit::first_workspace(&d.k),"id":ACCOUNT,"connector":"notes","state":"ready","account":{"name":"Private name"},"orphaned":false,"last_ok_at":d.clock.now()})
}

fn wake(d: &Desk) -> usize {
    d.k.db().write(|tx| tx.wake_jobs(WAKE)).unwrap()
}

async fn sleeping(d: &Desk) {
    eventually("watcher waiting for notes", || {
        d.k.db()
            .read(|c| {
                Ok(c.query_row(
                    "SELECT EXISTS(SELECT 1 FROM jobs WHERE state='waiting' AND wait_for=?)",
                    [WAKE],
                    |r| r.get(0),
                )?)
            })
            .unwrap()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_requested_workspace_and_account_release_the_wait() {
    let (d, accounts) = checked(check_mailbox()).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Check my mailbox").await, "run_id");
    let waiting = d.until(&run, "waiting").await;
    assert_eq!(waiting["waiting"][0]["key"], "connection:notes:con_work");
    sleeping(&d).await;
    let wanted = row(&d);
    for (key, v) in [
        ("workspace_id", json!("ws_other")),
        ("id", json!("con_alternate")),
        ("state", json!("expired")),
        ("state", json!("signing_in")),
        ("last_ok_at", json!(START - 1)),
        ("orphaned", json!(true)),
        ("account", Value::Null),
    ] {
        let mut changed = wanted.clone();
        changed[key] = v;
        *accounts.rows.lock().unwrap() = vec![changed];
        assert_eq!(wake(&d), 1);
        sleeping(&d).await;
        assert_eq!(d.run(&run).await["state"], "waiting");
    }
    *accounts.rows.lock().unwrap() = vec![wanted];
    assert_eq!(wake(&d), 1);
    d.until(&run, "done").await;
    assert_eq!(d.brain.seen().len(), 2);
    assert!(d.heard().contains("con_work"));
    assert!(!d.heard().contains("Private name"));
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sign_in_during_the_failed_call_continues_the_run_once_without_another_signal() {
    let pending = Arc::new(PendingCheck::default());
    let accounts = Accounts { pending: Some(pending.clone()), ..Default::default() };
    let brain = Scripted::new([check_mailbox(), answer("Please sign in.")]);
    brain.then([check_mailbox(), answer("Read the sample note.")]);
    let d = open(None, &accounts, brain).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Check my mailbox").await, "run_id");
    tokio::time::timeout(Duration::from_secs(5), pending.checked.notified()).await.unwrap();
    d.clock.advance(SECOND);
    *accounts.rows.lock().unwrap() = vec![row(&d)];
    assert_eq!(wake(&d), 0, "the failed call has yet to open the wait");
    d.clock.advance(SECOND);
    pending.finish.notify_one();

    assert_eq!(d.until(&run, "done").await["result"], "Read the sample note.");
    assert_eq!(wake(&d), 0, "another readiness signal cannot release the old wait");
    let notices: u32 =
        d.k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT count(*) FROM run_inputs WHERE run_id=? AND kind='status' AND ref=?",
                    [&run, &format!("{WAKE}:{ACCOUNT}")],
                    |row| row.get(0),
                )?)
            })
            .unwrap();
    assert_eq!(notices, 1);
    let seen = d.brain.seen();
    assert_eq!(seen.len(), 2);
    assert!(seen.iter().all(|turn| turn.run_id == run));
    // The model sees a marked external tool response, never trusted raw JSON.
    let response = seen[1].results[0].as_ref().unwrap().as_str().unwrap();
    let body = response
        .strip_prefix("<outside source=\"fixture.repair\">\n")
        .and_then(|text| text.strip_suffix("\n</outside>"))
        .expect("outside account output must stay marked");
    assert_eq!(
        serde_json::from_str::<Value>(body).unwrap(),
        json!({"notes":"Sample note","connection_id":ACCOUNT})
    );
    assert_eq!(accounts.attempts.load(Ordering::SeqCst), 2);
    assert!(d.heard().contains("notes is connected now"));
    assert_eq!(d.ok("runs.list", json!({"conversation_id":conv})).await.as_array().unwrap().len(), 1);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_persisted_wait_finishes_the_original_task_and_attempt_after_restart() {
    let accounts = Accounts::default();
    let brain = Scripted::new([check_mailbox(), answer("Please sign in.")]);
    brain.then([check_mailbox(), answer("Read the sample note.")]);
    let d = open(None, &accounts, brain.clone()).await;
    let lead = d.lead().await;
    let task = d.ok("tasks.create", json!({"title":"Check my mailbox","agent_id":lead["id"]})).await;
    let task_id = id(&task);
    let run = text(&task, "run_id");
    let before = d.until(&run, "waiting").await;
    sleeping(&d).await;

    let d = open(Some(d), &accounts, brain).await;
    assert_eq!(d.run(&run).await["waiting"], before["waiting"]);
    assert_eq!(d.brain.seen().len(), 1);
    let states = || {
        d.k.db()
            .read(|db| {
                let mut q = db.prepare(
                    "SELECT p.body->>'$.state' FROM messages m JOIN message_parts p ON p.message_id=m.id
            WHERE m.run_id=? AND p.body->>'$.type'='tool' AND p.body->>'$.name'=? ORDER BY m.seq,p.idx",
                )?;
                Ok(q.query_map([run.as_str(), CHECK], |r| r.get::<_, String>(0))?
                    .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?)
            })
            .unwrap()
    };
    assert_eq!(states(), ["waiting"]);
    d.clock.advance(SECOND);
    *accounts.rows.lock().unwrap() = vec![row(&d)];
    // The persisted timer must catch up even if the readiness event is never delivered.
    d.clock.advance(SECOND);

    assert_eq!(d.until(&run, "done").await["task_id"], task_id);
    assert_eq!(states(), ["failed", "done"], "only the fresh read succeeded");
    let after = d.ok("tasks.get", json!({"id":task_id})).await;
    assert_eq!(after["state"], "done");
    assert_eq!(after["run_id"], task["run_id"]);
    assert_eq!(after["conversation_id"], task["conversation_id"]);
    assert_eq!(after["attempts"], 1);
    assert_eq!(after["result"], "Read the sample note.");
    assert_eq!(d.ok("tasks.list", json!({"agent_id":lead["id"]})).await.as_array().unwrap().len(), 1);
    assert_eq!(d.ok("runs.list", json!({"task_id":task_id})).await.as_array().unwrap().len(), 1);
    assert_eq!(accounts.attempts.load(Ordering::SeqCst), 2);
    assert_eq!(d.brain.seen().len(), 2);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sign_in_cannot_restore_a_tool_permission_withdrawn_while_waiting() {
    let accounts = Accounts::default();
    let brain = Scripted::new([check_mailbox(), answer("Please sign in.")]);
    brain.then([check_mailbox(), answer("Mailbox access was withdrawn.")]);
    let d = open(None, &accounts, brain).await;
    let mut policy = json!({"title":"Sample mailbox","rule":"allow","scope":{"tools":[CHECK]}});
    let grant = d.ok("permissions.save", json!({"policy":policy})).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Check my mailbox").await, "run_id");
    d.until(&run, "waiting").await;
    sleeping(&d).await;
    policy["rule"] = json!("deny");
    d.ok("permissions.save", json!({"id":id(&grant),"policy":policy})).await;

    *accounts.rows.lock().unwrap() = vec![row(&d)];
    assert_eq!(wake(&d), 1);
    d.until(&run, "done").await;
    assert_eq!(d.brain.last().unwrap().results[0].as_ref().unwrap_err().code, Code::Denied);
    assert_eq!(accounts.attempts.load(Ordering::SeqCst), 1);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_cancels_a_connection_request_even_if_the_owner_finishes_afterward() {
    let (d, accounts) = checked(call("fixture.needs", json!({}))).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Get my notes").await, "run_id");
    d.until(&run, "waiting").await;
    sleeping(&d).await;
    d.ok("runs.stop", json!({"id":run})).await;
    *accounts.rows.lock().unwrap() = vec![row(&d)];
    assert_eq!(wake(&d), 1);
    eventually("the cancelled request's watcher is done", || {
        d.k.db()
            .read(|c| {
                Ok(c.query_row("SELECT state='done' FROM jobs WHERE kind='agents.watch'", [], |r| r.get(0))?)
            })
            .unwrap()
    })
    .await;
    let stopped = d.until(&run, "stopped").await;
    assert_eq!(stopped["waiting"], json!([]));
    assert_eq!(d.brain.seen().len(), 1);
    d.k.shutdown().await;
}
