//! Real routine, workflow, agent and provider jobs. Only a local test binary
//! speaks app-server, and the "send" below only increments a counter.
use chausar_agents::{
    Agents,
    run::{self, Run, RunState},
};
use chausar_kernel::{Clock, Code, Ctx, Dispatch, Effect, HOUR, Home, Module, Op, Setup, testkit};
use chausar_providers::{
    backend::{Found, Health},
    codex::Codex,
    manage::{ProviderKind, Providers},
    process::Launch,
    testkit::{self as scripted, Scripted, answer, fail},
};
use chausar_workflows::Workflows;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, Write},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

#[test]
fn app_server() {
    if std::env::var_os("NURSERY_FIXTURE").is_none() {
        return;
    }
    let folder = PathBuf::from(std::env::var_os("CODEX_HOME").unwrap());
    let mut log = fs::OpenOptions::new().create(true).append(true).open(folder.join("calls")).unwrap();
    println!();
    for line in std::io::stdin().lock().lines() {
        let Ok(m) = serde_json::from_str::<Value>(&line.unwrap()) else { continue };
        let ok = |v: Value| println!("{}", json!({"id":m["id"], "result":v}));
        let mode = fs::read_to_string(folder.join("mode")).unwrap_or_default();
        let method = m["method"].as_str().unwrap();
        let p = &m["params"];
        writeln!(log, "{method}").unwrap();
        match method {
            "initialize" => ok(json!({"userAgent":"chausar/fictional"})),
            "initialized" => {}
            "config/read" => ok(json!({"config":{"cli_auth_credentials_store":"file"}})),
            "account/read" => {
                let email = if mode == "changed" { "other@example.test" } else { "mira@example.test" };
                ok(
                    json!({"requiresOpenaiAuth":true,"account":{"type":"chatgpt","email":email,"planType":"plus"}}),
                );
            }
            "model/list" => ok(json!({"data":[{"id":"cedar","model":"cedar","isDefault":true}]})),
            "thread/unsubscribe" if mode == "unconfirmed" => ok(json!({})),
            "thread/unsubscribe" => ok(json!({"status":"unsubscribed"})),
            "account/rateLimits/read" | "thread/delete" | "thread/inject_items" => ok(json!({})),
            "thread/resume" if matches!(mode.as_str(), "slow" | "unconfirmed") => {
                assert_eq!(p["threadId"], "nursery")
            }
            "thread/resume" | "thread/start" => {
                if method == "thread/resume" {
                    assert_eq!(p["threadId"], "nursery");
                    if mode == "switch" {
                        fs::write(folder.join("mode"), "changed").unwrap();
                    }
                }
                ok(
                    json!({"thread":{"id":"nursery"},"model":"cedar","activePermissionProfile":{"id":p["config"]["default_permissions"]}}),
                );
            }
            "turn/start" => {
                if mode == "ambiguous" {
                    continue;
                }
                ok(json!({"turn":{"id":"count","status":"inProgress"}}));
                if mode == "accepted" {
                    std::io::stdout().flush().unwrap();
                    std::process::exit(0);
                }
                if mode == "reply" {
                    fs::write(folder.join("prompt"), p["input"][0]["text"].as_str().unwrap()).unwrap();
                }
                println!(
                    "{}",
                    json!({"method":"turn/completed","params":{"threadId":"nursery","turn":{
                        "id":"count","status":"completed","items":[{"id":"report","type":"agentMessage","text":"Seven saplings."}]
                    }}})
                );
            }
            _ => panic!("unexpected request {method}"),
        }
    }
    std::process::exit(0);
}

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn routine(c: &Ctx) -> Value {
    let lead = call(c, "agents.lead", json!({})).await;
    call(c, "agents.update", json!({"id":lead["id"],"autonomy":"autonomous"})).await;
    let chat = call(c, "conversations.create", json!({"agent_ids":[lead["id"]]})).await;
    let sent =
        call(c, "messages.send", json!({"conversation_id":chat["id"],"text":"Open the nursery log."})).await;
    testkit::eventually("saved session", || {
        let r = c.read(|db| run::get(db, sent["run_id"].as_str().unwrap())).unwrap();
        assert!(r.error.is_none(), "{r:?}");
        r.state == RunState::Done
    })
    .await;
    call(
        c,
        "routines.save",
        json!({"title":"Check plants","schedule":{"every":"30m"},
        "do":{"conversation_id":chat["id"],"agent_id":lead["id"],"prompt":"Count the saplings."}}),
    )
    .await
}
fn ask(c: &Ctx) -> Option<Run> {
    c.read(|db| {
        let id: Option<String> =
            db.query_row("SELECT max(id) FROM runs WHERE kind='ask'", [], |row| row.get(0))?;
        id.map(|id| run::get(db, &id)).transpose()
    })
    .unwrap()
}
async fn until(c: &Ctx, state: RunState) -> Run {
    testkit::eventually(state.as_str(), || {
        let Some(run) = ask(c) else { return false };
        assert!(run.state.is_open() || run.state == state, "{run:?}");
        run.state == state
    })
    .await;
    ask(c).unwrap()
}

fn folder(home: &Home) -> PathBuf {
    home.root().join("programs/codex/home")
}
async fn open(home: Home, clock: Clock) -> Ctx {
    let mut launch = Launch::new(
        std::env::current_exe().unwrap(),
        &["--exact", "app_server", "--nocapture", "--test-threads=1"],
    );
    launch.env.push(("NURSERY_FIXTURE".into(), "yes".into()));
    let backend = Arc::new(Codex::at(Some(launch), folder(&home)));
    let other = scripted::Account::new(
        Scripted::replying(|_| vec![answer("Backup answered.")]),
        Health::new(Found::Proven),
    );
    let providers = Providers::only(vec![
        ("codex", "Codex", ProviderKind::Program, backend),
        ("backup", "Backup", ProviderKind::Program, other),
    ]);
    let k = testkit::open(home, clock, vec![Box::new(providers), Box::new(Agents), Box::new(Workflows)]);
    k.start().await.unwrap();
    testkit::owner(&k)
}
async fn start(mode: &str) -> (Ctx, Value) {
    let c = open(testkit::temp_home(), Clock::manual(testkit::START)).await;
    let connected = call(&c, "providers.connect", json!({"id":"codex","agreed":true})).await;
    assert_eq!(connected["state"], "ready", "{connected}");
    call(&c, "providers.allow_work", json!({"id":"codex","allowed":true})).await;
    call(&c, "providers.connect", json!({"id":"backup"})).await;
    call(&c, "providers.set_default", json!({"id":"codex","model":"cedar"})).await;
    call(&c, "providers.set_fallback", json!({"providers":[{"id":"backup"}]})).await;
    let r = routine(&c).await;
    let dir = folder(c.k.home());
    fs::write(dir.join("calls"), "").unwrap();
    fs::write(dir.join("mode"), mode).unwrap();
    c.k.clock().advance(HOUR / 2);
    (c, r)
}
fn count(c: &Ctx, method: &str) -> usize {
    fs::read_to_string(folder(c.k.home()).join("calls")).unwrap().lines().filter(|s| *s == method).count()
}
async fn timeout(c: &Ctx, method: &str, n: usize) {
    testkit::eventually(method, || count(c, method) == n).await;
    // Let just the RPC deadline pass. The durable job clock is independent.
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(31)).await;
    tokio::time::resume();
}
async fn waiting() -> (Ctx, Value, Run) {
    let (c, r) = start("slow").await;
    timeout(&c, "thread/resume", 1).await;
    let pending = until(&c, RunState::Waiting).await;
    assert_eq!(pending.waiting[0].key, "provider:codex");
    assert_eq!(pending.used.turns, 0);
    assert_eq!(count(&c, "turn/start"), 0);
    (c, r, pending)
}
fn wake(c: &Ctx, pending: &Run) {
    c.k.clock().advance(pending.waiting[0].until.unwrap() - c.k.now() + 1);
}

#[tokio::test]
async fn saved_thread_reopens_once_after_restart_for_the_same_scheduled_report() {
    let (c, r, pending) = waiting().await;
    let id = pending.actor.run_id().unwrap();
    let (home, clock) = (c.k.home().clone(), c.k.clock().clone());
    c.k.shutdown().await;
    drop(c);
    let c = open(home, clock).await;
    call(&c, "providers.set_default", json!({"id":"backup"})).await;
    fs::write(folder(c.k.home()).join("mode"), "reply").unwrap();
    wake(&c, &pending);
    let done = until(&c, RunState::Done).await;
    assert_eq!(done.id, pending.id);
    assert_eq!(done.actor, pending.actor);
    assert_eq!(done.agent_id, pending.agent_id);
    assert_eq!(done.choice, pending.choice);
    assert_eq!(done.choice.provider_id.as_deref(), Some("codex"));
    assert_eq!(done.choice.model.as_deref(), Some("cedar"));
    assert_eq!(done.used.turns, 1);
    assert_eq!(count(&c, "thread/resume"), 2);
    assert_eq!(count(&c, "thread/start"), 0);
    assert_eq!(count(&c, "turn/start"), 1);
    let prompt = fs::read_to_string(folder(c.k.home()).join("prompt")).unwrap();
    for part in [id, "Count the saplings."] {
        assert_eq!(prompt.matches(part).count(), 1, "{prompt}");
    }
    testkit::eventually("report", || {
        c.read(|db| {
            Ok(db.query_row(
                "SELECT count(*)=1 FROM routine_log WHERE run_id=? AND source='schedule' AND outcome='done'",
                [id],
                |r| r.get(0),
            )?)
        })
        .unwrap()
    })
    .await;
    let view = call(&c, "workflows.run_get", json!({"id":id})).await;
    assert_eq!(view["routine_id"], r["id"]);
    assert_eq!(view["output"]["run_id"], pending.id);
    assert_eq!(view["output"]["text"], "Seven saplings.");
    for private in ["nursery@chausar", "mira@example.test"] {
        assert!(!view.to_string().contains(private));
    }
    c.k.shutdown().await;
}

#[tokio::test]
async fn second_timeout_stops_and_account_change_or_cancellation_prevents_reopen() {
    for mode in ["slow", "changed", "cancel", "revoked", "switch"] {
        let (c, _, pending) = waiting().await;
        fs::write(folder(c.k.home()).join("mode"), mode).unwrap();
        if mode == "revoked" {
            call(&c, "providers.allow_work", json!({"id":"codex","allowed":false})).await;
        }
        if mode == "cancel" {
            call(&c, "workflows.run_cancel", json!({"id":pending.actor.run_id()})).await;
            until(&c, RunState::Stopped).await;
        }
        wake(&c, &pending);
        if mode == "slow" {
            timeout(&c, "thread/resume", 2).await;
        }
        if mode != "cancel" {
            until(&c, RunState::Failed).await;
        }
        c.k.clock().advance(600_000);
        assert_eq!(count(&c, "thread/resume"), if matches!(mode, "slow" | "switch") { 2 } else { 1 });
        assert_eq!(count(&c, "turn/start"), 0);
        c.k.shutdown().await;
    }
}

#[tokio::test]
async fn unconfirmed_unload_never_authorizes_retry() {
    let (c, _) = start("unconfirmed").await;
    timeout(&c, "thread/resume", 1).await;
    let failed = until(&c, RunState::Failed).await;
    assert_eq!(failed.error.unwrap().code, Code::Uncertain);
    assert_eq!(count(&c, "thread/resume"), 1);
    assert_eq!(count(&c, "turn/start"), 0);
    c.k.shutdown().await;
}

#[tokio::test]
async fn no_retry_when_start_went_unanswered_or_the_accepted_turn_lost_its_stream() {
    for mode in ["ambiguous", "accepted"] {
        let (c, _) = start(mode).await;
        if mode == "ambiguous" {
            timeout(&c, "turn/start", 1).await;
        }
        let failed = until(&c, RunState::Failed).await;
        assert_eq!(failed.error.unwrap().code, Code::Uncertain);
        assert_eq!(count(&c, "thread/resume"), 1);
        assert_eq!(count(&c, "turn/start"), 1);
        c.k.shutdown().await;
    }
}

#[tokio::test]
async fn a_restart_during_the_second_start_cannot_submit_a_third_time() {
    let (c, _, pending) = waiting().await;
    fs::write(folder(c.k.home()).join("mode"), "ambiguous").unwrap();
    wake(&c, &pending);
    testkit::eventually("dispatched", || count(&c, "turn/start") == 1).await;
    let clock = c.k.clock().clone();
    let home = testkit::power_cut(&c.k).home(&c.k).await;
    let c = open(home, clock).await;
    let failed = until(&c, RunState::Failed).await;
    assert_eq!(failed.error.unwrap().code, Code::Uncertain);
    assert_eq!(count(&c, "turn/start"), 1);
    assert_eq!(count(&c, "thread/resume"), 2);
    c.k.shutdown().await;
}

struct Nursery(Arc<AtomicUsize>);
impl Module for Nursery {
    fn name(&self) -> &'static str {
        "nursery"
    }
    fn register(&self, s: &mut Setup) {
        let actions = self.0.clone();
        s.ops.add(Op::new(Effect::Send, "nursery.send", "Send a count"), move |ctx: Ctx, input: Value| {
            let actions = actions.clone();
            async move {
                ctx.external("nursery.send", "count", "Send a count", input, || async move {
                    actions.fetch_add(1, Ordering::SeqCst);
                    Dispatch::Confirmed(json!({"sent":true}))
                })
                .await
            }
        });
    }
}

#[tokio::test]
async fn timeout_after_an_external_action_is_terminal_even_after_restart() {
    let model = Scripted::new([answer("Ready.")]);
    let actions = Arc::new(AtomicUsize::new(0));
    let modules = || -> Vec<Box<dyn Module>> {
        vec![
            Box::new(scripted::module(model.clone())),
            Box::new(Agents),
            Box::new(Workflows),
            Box::new(Nursery(actions.clone())),
        ]
    };
    let clock = Clock::manual(testkit::START);
    let k = testkit::open(testkit::temp_home(), clock.clone(), modules());
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    let r = routine(&c).await;
    model
        .then([scripted::call("nursery.send", json!({})), fail(Code::Timeout, "Session reopen timed out.")])
        .then([answer("Unexpected retry.")]);
    let request = json!({"id":r["id"],"key":"count-once"});
    let occurrence = call(&c, "routines.run_now", request.clone()).await;
    let failed = until(&c, RunState::Failed).await;
    assert_eq!(failed.error.unwrap().code, Code::Uncertain);
    let attempt = model.last().unwrap();
    assert!(attempt.session.is_some());
    assert!(attempt.results[0].is_ok(), "{:?}", attempt.results);
    assert_eq!(actions.load(Ordering::SeqCst), 1);
    let home = testkit::power_cut(&k).home(&k).await;
    let k = testkit::open(home, clock.clone(), modules());
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    clock.advance(600_000);
    assert_eq!(call(&c, "routines.run_now", request).await["id"], occurrence["id"]);
    testkit::eventually("one failed report", || {
        c.read(|db| {
            Ok(db.query_row(
                "SELECT count(*)=1 FROM routine_log WHERE outcome='failed' AND run_id=?",
                [occurrence["id"].as_str().unwrap()],
                |r| r.get(0),
            )?)
        })
        .unwrap()
    })
    .await;
    assert_eq!(model.seen().len(), 2);
    assert_eq!(actions.load(Ordering::SeqCst), 1);
    k.shutdown().await;
}
