//! A workspace script decides whether a routine has work. It runs only as the owner approved it, and
//! nothing that goes wrong with it starts the work. Real files, a manual clock and no network.
use chausar_files::FilesModule;
use chausar_kernel::kernel::Reach;
use chausar_kernel::{
    Actor, Autonomy, Clock, Code, Ctx, Effect, Empty, Error, Kernel, MINUTE, Module, Op, Role, Setup, testkit,
};
use chausar_workflows::Workflows;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use tokio::sync::Semaphore;

const FILE: &str = "Scripts/check.js";
const READY: &str = "return { wake: input.found.text.includes('ready'), result: { changed: input.changed } }";

#[derive(Clone)]
struct Fixture {
    /// How many times `fixture.hold` may answer.
    gate: Arc<Semaphore>,
    entered: Arc<AtomicUsize>,
}
#[async_trait::async_trait]
impl Module for Fixture {
    fn name(&self) -> &'static str {
        "fixture"
    }
    fn register(&self, s: &mut Setup) {
        s.ops.add(Op::read("fixture.work", "Do the work"), |_: Ctx, _: Empty| async { Ok(true) });
        s.ops.add(Op::write("fixture.change", "Change something"), |_: Ctx, _: Empty| async { Ok(true) });
        s.ops.add(Op::new(Effect::Fetch, "fixture.fetch", "Ask another service"), |_: Ctx, _: Empty| async {
            Err::<bool, _>(Error::internal("a check must never get here"))
        });
        let me = self.clone();
        s.ops.add(Op::read("fixture.hold", "Read slowly"), move |_: Ctx, _: Empty| {
            let me = me.clone();
            async move {
                me.entered.fetch_add(1, SeqCst);
                me.gate.acquire().await.map_err(Error::internal)?.forget();
                Ok(true)
            }
        });
    }
}

struct Bench {
    k: Kernel,
    c: Ctx,
    clock: Clock,
    fixture: Fixture,
}
impl Bench {
    async fn new() -> Bench {
        let clock = Clock::manual(testkit::START);
        let fixture = Fixture { gate: Arc::new(Semaphore::new(0)), entered: Arc::default() };
        let modules: Vec<Box<dyn Module>> =
            vec![Box::new(FilesModule::default()), Box::new(Workflows), Box::new(fixture.clone())];
        let k = testkit::open(testkit::temp_home(), clock.clone(), modules);
        k.start().await.unwrap();
        Bench { c: testkit::owner(&k), k, clock, fixture }
    }
    async fn ok(&self, op: &str, input: Value) -> Value {
        self.c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
    }
    async fn no(&self, op: &str, input: Value) -> Error {
        match self.c.call(op, input).await {
            Ok(v) => panic!("{op} was allowed: {v}"),
            Err(e) => e,
        }
    }
    async fn write(&self, path: &str, text: &str) {
        self.ok("files.write", json!({"path": path, "text": text})).await;
    }
    async fn draft(&self, check: Value) -> Value {
        self.ok("routines.save", routine(check, true)).await
    }
    async fn approve(&self, id: &Value) {
        let seen = self.ok("routines.script_review", json!({"id": id})).await;
        self.ok("routines.script_approve", yes(id, &seen)).await;
    }
    async fn switch_on(&self, id: &Value) {
        let r = self.ok("routines.get", json!({"id": id})).await;
        self.ok("routines.resume", json!({"id": id, "hash": r["hash"], "read": true})).await;
    }
    fn runs(&self, id: &Value) -> i64 {
        self.count("SELECT count(*) FROM workflow_runs WHERE routine_id=?", id)
    }
    fn logs(&self, id: &Value) -> i64 {
        self.count("SELECT count(*) FROM routine_log WHERE routine_id=?", id)
    }
    fn count(&self, sql: &str, id: &Value) -> i64 {
        self.k.db().read(|db| Ok(db.query_row(sql, [id.as_str().unwrap()], |r| r.get(0))?)).unwrap()
    }
    /// One more minute, and what became of it.
    async fn minute(&self, id: &Value) -> Value {
        let before = self.logs(id);
        self.clock.advance(MINUTE + 1);
        // A started entry can still change the routine revision on recovery.
        testkit::eventually("the routine finished its turn", || {
            self.logs(id) > before
                && self.count(
                    "SELECT count(*) FROM (SELECT outcome FROM routine_log WHERE routine_id=?
                     ORDER BY id DESC LIMIT 1) WHERE outcome <> 'started'",
                    id,
                ) == 1
        })
        .await;
        self.ok("routines.history", json!({"id": id})).await[0].clone()
    }
}
fn routine(check: Value, paused: bool) -> Value {
    json!({"title": "Watch orders", "schedule": {"every": "1m"}, "do": {"op": "fixture.work"}, "check": check, "paused": paused})
}
fn reading() -> Value {
    json!({"script": {"path": FILE}, "op": "files.read", "input": {"path": "orders.txt"}})
}
fn alone() -> Value {
    json!({"script": {"path": FILE}})
}
fn yes(id: &Value, seen: &Value) -> Value {
    json!({"id": id, "expected": seen["revision"], "sha256": seen["sha256"]})
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paused_check_cannot_be_approved_again_from_an_old_review() {
    let b = Bench::new().await;
    b.write(FILE, READY).await;
    b.write("orders.txt", "waiting").await;
    let draft = b.draft(reading()).await;
    let id = &draft["id"];
    let before = b.ok("routines.script_review", json!({"id": id})).await;
    b.ok("routines.script_approve", yes(id, &before)).await;
    let seen = b.ok("routines.script_review", json!({"id": id})).await;
    assert_ne!(seen["revision"], before["revision"]);
    b.ok("routines.script_withdraw", json!({"id": id, "expected": seen["revision"]})).await;
    for old in [&before, &seen] {
        assert_eq!(b.no("routines.script_approve", yes(id, old)).await.code, Code::Conflict);
    }
    assert_eq!(b.ok("routines.script_review", json!({"id": id})).await["state"], "unreviewed");
    b.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_approved_script_decides_and_a_change_stops_it() {
    let b = Bench::new().await;
    b.write(FILE, READY).await;
    b.write("orders.txt", "waiting").await;
    // Never on before it was read.
    assert_eq!(b.no("routines.save", routine(reading(), false)).await.code, Code::InvalidInput);
    let r = b.draft(reading()).await;
    let id = &r["id"];
    let on = json!({"id": id, "hash": r["hash"], "read": true});
    assert_eq!(b.no("routines.resume", on.clone()).await.code, Code::Conflict);
    assert_eq!(b.no("routines.run_now", json!({"id": id})).await.code, Code::Conflict);
    assert_eq!((b.runs(id), b.logs(id)), (0, 1), "the refusal is in the history and nothing ran");

    let seen = b.ok("routines.script_review", json!({"id": id})).await;
    assert_eq!((seen["text"].as_str(), seen["state"].as_str()), (Some(READY), Some("unreviewed")));
    // The file changes between reading and the yes.
    b.write(FILE, "return { wake: true }").await;
    assert_eq!(b.no("routines.script_approve", yes(id, &seen)).await.code, Code::Conflict);
    b.write(FILE, READY).await;
    b.ok("routines.script_approve", yes(id, &seen)).await;
    assert_eq!(b.ok("routines.script_review", json!({"id": id})).await["state"], "approved");
    assert_eq!(b.no("routines.resume", json!({"id": id})).await.code, Code::Denied);
    b.ok("routines.resume", on).await;

    assert_eq!(b.minute(id).await["outcome"], "quiet");
    assert_eq!(b.runs(id), 0, "no turn for nothing");
    b.write("orders.txt", "ready").await;
    b.minute(id).await;
    assert_eq!(b.runs(id), 1);
    let input: String =
        b.k.db().read(|db| Ok(db.query_row("SELECT input FROM workflow_runs", [], |r| r.get(0))?)).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&input).unwrap()["check"], json!({"changed": true}));

    // Edited in another program, as an agent's command would.
    let disk = b.k.home().root().join("files").join(b.c.workspace().unwrap()).join(FILE);
    std::fs::write(disk, "return { wake: true }").unwrap();
    let failed = b.minute(id).await;
    assert_eq!(failed["outcome"], "failed");
    assert_eq!(failed["note"], "The check script changed since it was approved.");
    assert!(failed["recovery"].as_str().unwrap().contains("approve"));
    assert_eq!(b.runs(id), 1);
    assert_eq!(b.ok("routines.script_review", json!({"id": id})).await["state"], "changed");

    b.approve(id).await;
    b.minute(id).await;
    assert_eq!(b.runs(id), 2, "the new text runs once it is approved");

    let now = b.ok("routines.get", json!({"id": id})).await;
    let off = b.ok("routines.script_withdraw", json!({"id": id, "expected": now["revision"]})).await;
    assert_eq!(off["state"], "paused");
    let on = json!({"id": id, "hash": off["hash"], "read": true});
    assert_eq!(b.no("routines.resume", on).await.code, Code::Conflict);
    b.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_script_that_goes_wrong_starts_nothing_and_says_what_to_do() {
    let b = Bench::new().await;
    b.write(FILE, "return { wake: true }").await;
    let id = &b.draft(alone()).await["id"];
    for (text, code) in [
        ("while (true) {}", Code::Timeout),
        ("throw new Error('no orders list')", Code::InvalidInput),
        ("return (", Code::InvalidInput),
        ("return true", Code::InvalidInput),
        ("return { wake: 'yes' }", Code::InvalidInput),
        ("return { wakeAgent: false }", Code::InvalidInput),
        ("return { wake: true, result: 'x'.repeat(70000) }", Code::InvalidInput),
        ("const fs = require('fs'); return { wake: true }", Code::InvalidInput),
        ("import fs from 'fs'; return { wake: true }", Code::InvalidInput),
        ("fetch('http://127.0.0.1'); return { wake: true }", Code::InvalidInput),
        ("process.env; return { wake: true }", Code::InvalidInput),
        ("return eval('({ wake: true })')", Code::InvalidInput),
        ("return (() => 1).constructor('return { wake: true }')()", Code::InvalidInput),
    ] {
        b.write(FILE, text).await;
        b.approve(id).await;
        let e = b.no("routines.run_now", json!({"id": id})).await;
        assert_eq!(e.code, code, "{text}: {e:?}");
        assert!(e.recovery.is_some(), "{text}");
        let last = b.ok("routines.history", json!({"id": id, "limit": 1})).await[0].clone();
        assert_eq!(last["outcome"], "failed", "{text}");
        assert!(last["recovery"].is_string(), "{text}");
    }
    assert_eq!(b.runs(id), 0);
    // It knows the time and nothing about where it runs.
    b.write(
        FILE,
        "return { wake: Object.keys(input).sort().join() === 'changed,found,scheduled_for,timezone' }",
    )
    .await;
    b.approve(id).await;
    b.ok("routines.run_now", json!({"id": id})).await;
    assert_eq!(b.runs(id), 1);
    b.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_check_reads_only_this_workspace_and_only_what_was_approved() {
    let b = Bench::new().await;
    b.write(FILE, "return { wake: true }").await;
    b.write("orders.txt", "ready").await;
    b.write("Private/notes.txt", "mine").await;
    let with = |op: &str| json!({"script": {"path": FILE}, "op": op});
    for check in [
        with("fixture.change"),
        with("fixture.fetch"),
        with("tools.call"),
        json!({"script": {"path": "../check.js"}}),
        json!({"script": {"path": "/etc/check.js"}}),
        json!({"script": {"path": "orders.txt"}}),
        json!({"script": {"path": "Scripts/missing.js"}}),
        json!({"script": {"path": FILE}, "only_if": "not_empty"}),
        json!({"script": {"path": FILE, "args": ["x"]}}),
    ] {
        b.no("routines.save", routine(check, true)).await;
    }
    #[cfg(unix)]
    {
        let outside = b.k.home().root().join("outside-script");
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("check.js"), "return { wake: true }").unwrap();
        let ws = b.k.home().root().join("files").join(b.c.workspace().unwrap());
        std::os::unix::fs::symlink(&outside, ws.join("Outside")).unwrap();
        let check = json!({"script": {"path": "Outside/check.js"}});
        assert_eq!(b.no("routines.save", routine(check, true)).await.code, Code::Denied);
    }
    let r = b.draft(reading()).await;
    let id = &r["id"];
    b.approve(id).await;
    // The same script, given something else, is another check.
    let mut wider = routine(reading(), true);
    wider["id"] = id.clone();
    wider["check"]["input"]["path"] = json!("Private/notes.txt");
    b.ok("routines.save", wider).await;
    assert_eq!(b.ok("routines.script_review", json!({"id": id})).await["state"], "unreviewed");
    assert_eq!(b.no("routines.run_now", json!({"id": id})).await.code, Code::Conflict);
    assert_eq!(b.runs(id), 0);
    b.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_but_the_owner_can_approve_a_script() {
    let b = Bench::new().await;
    b.write(FILE, "return { wake: true }").await;
    let r = b.draft(alone()).await;
    let id = &r["id"];
    let seen = b.ok("routines.script_review", json!({"id": id})).await;
    let mut others = vec![Actor::Agent { agent_id: "a".into(), run_id: "run_test".into() }];
    others.extend([Role::Viewer, Role::Member].map(|role| Actor::Person { device_id: "dev".into(), role }));
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let reach = Some(Reach { autonomy, agents: vec!["a".into()], tools: None, author: None });
        others.push(Actor::Workflow {
            workflow_id: id.as_str().unwrap().into(),
            run_id: "run".into(),
            step: Some("check".into()),
            reach,
        });
    }
    for actor in others {
        let other = b.k.ctx(actor.clone(), Some(b.c.workspace().unwrap()));
        assert!(other.call("routines.script_approve", yes(id, &seen)).await.is_err(), "{actor:?}");
        assert!(other.call("routines.script_review", json!({"id": id})).await.is_err(), "{actor:?}");
        let on = json!({"id": id, "hash": r["hash"], "read": true});
        assert!(other.call("routines.resume", on).await.is_err(), "{actor:?}");
    }
    assert_eq!(b.ok("routines.script_review", json!({"id": id})).await["state"], "unreviewed");
    b.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approval_withdrawn_while_the_check_reads_starts_nothing() {
    let b = Bench::new().await;
    b.write(FILE, "return { wake: true }").await;
    // Saving reads once, to find a check that cannot work.
    b.fixture.gate.add_permits(1);
    let r = b.draft(json!({"script": {"path": FILE}, "op": "fixture.hold"})).await;
    let id = &r["id"];
    b.approve(id).await;
    b.switch_on(id).await;

    let c = b.c.clone();
    let ask = json!({"id": id});
    let now = tokio::spawn(async move { c.call("routines.run_now", ask).await });
    testkit::eventually("the check is reading", || b.fixture.entered.load(SeqCst) == 2).await;
    let live = b.ok("routines.get", json!({"id": id})).await;
    b.ok("routines.script_withdraw", json!({"id": id, "expected": live["revision"]})).await;
    b.fixture.gate.add_permits(1);
    assert_eq!(now.await.unwrap().unwrap_err().code, Code::Conflict);

    b.approve(id).await;
    b.switch_on(id).await;
    b.clock.advance(MINUTE + 1);
    testkit::eventually("the timed check is reading", || b.fixture.entered.load(SeqCst) == 3).await;
    let live = b.ok("routines.get", json!({"id": id})).await;
    b.ok("routines.script_withdraw", json!({"id": id, "expected": live["revision"]})).await;
    b.fixture.gate.add_permits(10);
    testkit::eventually("the timed check settled", || {
        b.count("SELECT count(*) FROM jobs WHERE state='running' AND payload->>'$.id'=?", id) == 0
    })
    .await;
    assert_eq!(b.runs(id), 0);
    b.k.shutdown().await;
}
