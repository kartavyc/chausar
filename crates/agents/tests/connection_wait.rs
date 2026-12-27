//! A provider signal is global. The account and the waiting run are local.
mod common;
use chausar_kernel::testkit::{self, START, eventually};
use chausar_kernel::{Clock, Code, Ctx, Error, Module, Op, Setup};
use chausar_providers::testkit::{Scripted, answer, call};
use common::*;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
struct Accounts(Arc<Mutex<Vec<Value>>>);
#[async_trait::async_trait]
impl Module for Accounts {
    fn name(&self) -> &'static str {
        "fixture_accounts"
    }
    fn register(&self, s: &mut Setup) {
        let rows = self.0.clone();
        s.ops.add(Op::read("connections.list", "List accounts"), move |_: Ctx, _: Value| {
            let accounts = rows.lock().unwrap().clone();
            async move { Ok::<_, Error>(accounts) }
        });
        s.ops.add(Op::read("fixture.repair", "Check one mailbox"), |_: Ctx, _: Value| async move {
            Err::<Value, _>(
                Error::new(Code::AuthRequired, "Repair this mailbox.")
                    .data(json!({"connector":"notes","connection_id":"con_work"})),
            )
        });
    }
}
async fn checked(op: &str) -> (Desk, Accounts) {
    let accounts = Accounts::default();
    let brain = Scripted::new([call(op, json!({})), answer("Please sign in.")]);
    brain.then([answer("Ready.")]);
    let (home, clock, world) = (testkit::temp_home(), Clock::manual(START), Arc::new(World::default()));
    let mut all = modules(&brain, &world);
    all.push(Box::new(accounts.clone()));
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.unwrap();
    (Desk { k, brain, home, clock, world }, accounts)
}
fn row(d: &Desk) -> Value {
    json!({"workspace_id":testkit::first_workspace(&d.k),"id":"con_work","connector":"notes","state":"ready","account":{"name":"Private name"},"orphaned":false,"last_ok_at":START})
}

async fn sleeping(d: &Desk) {
    eventually("watcher waiting for notes", || {
        d.k.db()
            .read(|c| {
                Ok(c.query_row(
                    "SELECT EXISTS(SELECT 1 FROM jobs WHERE state='waiting' AND wait_for='connection:notes')",
                    [],
                    |r| r.get(0),
                )?)
            })
            .unwrap()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_requested_workspace_and_account_release_the_wait() {
    let (d, accounts) = checked("fixture.repair").await;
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
        *accounts.0.lock().unwrap() = vec![changed];
        assert_eq!(d.k.db().write(|tx| tx.wake_jobs("connection:notes")).unwrap(), 1);
        sleeping(&d).await;
        assert_eq!(d.run(&run).await["state"], "waiting");
    }
    *accounts.0.lock().unwrap() = vec![wanted];
    d.k.db().write(|tx| tx.wake_jobs("connection:notes")).unwrap();
    d.until(&run, "done").await;
    assert_eq!(d.brain.seen().len(), 2);
    assert!(d.heard().contains("con_work"));
    assert!(!d.heard().contains("Private name"));
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_early_sign_in_is_seen_even_without_another_signal() {
    let (d, accounts) = checked("fixture.needs").await;
    *accounts.0.lock().unwrap() = vec![row(&d)];
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Get my notes").await, "run_id");
    d.until(&run, "done").await;
    assert_eq!(d.brain.seen().len(), 2);
    assert!(d.heard().contains("notes is connected now"));
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_cancels_a_connection_request_even_if_the_owner_finishes_afterward() {
    let (d, accounts) = checked("fixture.needs").await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Get my notes").await, "run_id");
    d.until(&run, "waiting").await;
    sleeping(&d).await;
    d.ok("runs.stop", json!({"id":run})).await;
    *accounts.0.lock().unwrap() = vec![row(&d)];
    d.k.db().write(|tx| tx.wake_jobs("connection:notes")).unwrap();
    let stopped = d.until(&run, "stopped").await;
    assert_eq!(stopped["waiting"], json!([]));
    assert_eq!(d.brain.seen().len(), 1);
    d.k.shutdown().await;
}
