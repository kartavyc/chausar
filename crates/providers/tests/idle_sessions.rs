//! Exercise the production account roster against isolated local app servers.
//! Only the engine's idle clock jumps. The children synchronize over stdio and files.
mod support;

use chausar_kernel::{Clock, Code, Home, Kernel, testkit};
use chausar_providers::backend::{Backend, SignInWay};
use chausar_providers::codex::Codex;
use chausar_providers::manage::Providers;
use chausar_providers::runtime::{Runtime, TurnEvent, TurnRequest};
use chausar_providers::testkit::{Tools, request};
use chausar_providers::{Choice, ProviderHub};
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use support::desk::{one, op, settled};
use support::{collect, play, program, until};

#[test]
fn fixture() {
    play(|role, io| {
        let home = PathBuf::from(std::env::var_os("CODEX_HOME").unwrap());
        let account = home.parent().unwrap().file_name().unwrap().to_str().unwrap();
        let mut log = fs::OpenOptions::new().append(true).create(true).open(home.join("calls")).unwrap();
        let writer = fs::File::create(home.join("writer")).unwrap();
        writer.try_lock().expect("a single writer to this sign-in");
        let has = |name: &str| home.join(name).exists();
        while let Some(frame) = io.hear() {
            let method = frame["method"].as_str().unwrap();
            writeln!(log, "{method}").unwrap();
            let p = &frame["params"];
            let ok =
                |io: &mut support::Line, result: Value| io.say(json!({"id":frame["id"],"result":result}));
            let thread = if has("work") { "shop" } else { "probe" };
            let done = |io: &mut support::Line, turn: &str, status: &str| {
                io.say(json!({"method":"turn/completed","params":{"threadId":thread,
                    "turn":{"id":turn,"status":status,"items":[{"id":"answer","type":"agentMessage","text":"OK"}]}}}));
            };
            match method {
                "initialize"
                | "account/rateLimits/read"
                | "thread/delete"
                | "thread/inject_items"
                | "account/login/cancel" => ok(io, json!({})),
                "initialized" => {}
                "config/read" => ok(io, json!({"config":{"cli_auth_credentials_store":"file"}})),
                "model/list" => ok(io, json!({"data":[{"id":"m","model":"m","isDefault":true}]})),
                "account/read" if role == "login" => {
                    ok(io, json!({"account":null,"requiresOpenaiAuth":true}))
                }
                "account/login/start" if has("early") => {
                    io.say(json!({"method":"account/login/completed",
                        "params":{"loginId":"quick","success":true}}));
                    ok(
                        io,
                        json!({"loginId":"quick","verificationUrl":"https://example.test","userCode":"fictional"}),
                    );
                }
                "account/login/start" => ok(
                    io,
                    json!({"loginId":"pending","verificationUrl":"https://example.test","userCode":"fictional"}),
                ),
                "account/read" => {
                    let owner = if has("changed") { "other" } else { account };
                    ok(
                        io,
                        json!({"account":{"type":"chatgpt","email":format!("{owner}@example.test"),
                        "planType":"plus"},"requiresOpenaiAuth":true}),
                    );
                }
                "thread/start" | "thread/resume" => {
                    if method == "thread/resume" {
                        if p["sandbox"] == "read-only"
                            && let Some(model) = p["model"].as_str()
                        {
                            writeln!(log, "shorten with {model}").unwrap();
                        }
                        assert_eq!(p["threadId"], thread);
                        assert!(has("saved"));
                        if has("denied") {
                            io.say(
                                json!({"id":frame["id"],"error":{"code":-32600,"message":"account denied"}}),
                            );
                            continue;
                        }
                        if has("switch-on-resume") {
                            fs::write(home.join("changed"), "").unwrap();
                        }
                    }
                    ok(
                        io,
                        json!({"thread":{"id":thread},"model":"m",
                        "activePermissionProfile":{"id":p["config"]["default_permissions"]}}),
                    )
                }
                "turn/start" => {
                    assert_eq!(p["threadId"], thread);
                    if thread == "shop" {
                        writeln!(log, "input {}", p["input"][0]["text"].as_str().unwrap()).unwrap();
                    }
                    ok(io, json!({"turn":{"id":"work"}}));
                    if !has("hold") {
                        done(io, "work", "completed");
                    }
                }
                "turn/interrupt" => {
                    ok(io, json!({}));
                    done(io, "work", "interrupted");
                }
                "thread/compact/start" => {
                    ok(io, json!({"turn":{"id":"shorten"}}));
                    done(io, "old", "failed");
                    done(io, "shorten", "completed");
                }
                "thread/unsubscribe" => {
                    while has("save-later") {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    fs::write(home.join("saved"), "").unwrap();
                    ok(io, json!({"status":if has("unclear") {"busy"} else {"unsubscribed"}}));
                }
                _ => panic!("unexpected call {method}"),
            }
        }
        writeln!(log, "eof").unwrap();
        if has("stubborn") {
            std::thread::park();
        }
        writeln!(log, "saved-on-exit").unwrap();
    });
}

fn count(home: &Path, call: &str) -> usize {
    fs::read_to_string(home.join("calls")).unwrap_or_default().lines().filter(|s| *s == call).count()
}

async fn advance(seconds: u64) {
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(seconds)).await;
    tokio::task::yield_now().await;
    tokio::time::resume();
}

async fn open(home: Home) -> Kernel {
    let providers = Providers::codex_with(program("account"));
    let k = testkit::open(home, Clock::manual(testkit::START), vec![Box::new(providers)]);
    k.start().await.unwrap();
    settled(&k).await;
    k
}

fn resolve(k: &Kernel, id: &str) -> Arc<dyn Runtime> {
    let choice = Choice { provider_id: Some(id.into()), ..Default::default() };
    k.ext::<ProviderHub>().unwrap().resolve(k, &testkit::first_workspace(k), &choice).unwrap().runtime
}

async fn named(k: &Kernel, label: &str) -> (String, PathBuf, Arc<dyn Runtime>) {
    let added = op(k, "providers.add", json!({"codex_account":true,"name":label})).await.unwrap();
    let id = added["id"].as_str().unwrap();
    op(k, "providers.sign_in", json!({"id":id,"way":"code"})).await.unwrap();
    let p = one(k, id).await;
    assert_eq!(p["state"], "ready", "{p}");
    assert_eq!(p["works_here"], false);
    op(k, "providers.allow_work", json!({"id":id,"allowed":true,"reviewed":p["work_revision"]}))
        .await
        .unwrap();
    let home = k.home().root().join("programs").join(id).join("home");
    fs::write(home.join("work"), "").unwrap();
    (id.into(), home, resolve(k, id))
}

fn ask(dir: &Path, input: &str, session: Option<&str>) -> TurnRequest {
    let (mut req, _) = request(input, dir, Tools::none());
    req.session = session.map(String::from);
    req
}

#[tokio::test]
async fn named_accounts_sleep_independently_and_recheck_the_login_before_resume_or_compaction() {
    let dir = tempfile::tempdir().unwrap();
    let home = Home::new(dir.path().join("engine"));
    let work = &dir.path().join("work");
    let k = open(home.clone()).await;
    let (_, a, busy) = named(&k, "Studio").await;
    let (id, b, quiet) = named(&k, "Shop").await;
    let first = quiet.turn(ask(work, "order", None), collect().0).await.unwrap().session.unwrap();
    fs::write(a.join("hold"), "").unwrap();
    let req = ask(work, "stock", None);
    let cancel = req.cancel.clone();
    let active = busy.clone();
    let (tx, seen) = collect();
    let task = tokio::spawn(async move { active.turn(req, tx).await });
    until("the busy turn being accepted", 5, || {
        seen.lock().unwrap().iter().any(|event| matches!(event, TurnEvent::CodexAccepted(_)))
    })
    .await;
    advance(610).await;
    until("the other sign-in saving", 5, || count(&b, "saved-on-exit") == 1).await;
    assert_eq!(count(&a, "eof"), 0);
    assert!(!task.is_finished());
    // Both accounts reported exactly the same thread id. Unrelated work can
    // resume while another attempt against the busy one never reaches Codex.
    assert_eq!(busy.compact(&first).await.unwrap_err().code, Code::Conflict);
    assert_eq!(busy.forget(&first).await.unwrap_err().code, Code::Conflict);
    assert_eq!(
        busy.turn(ask(work, "duplicate", Some(&first)), collect().0).await.unwrap_err().code,
        Code::Conflict
    );
    assert_eq!(count(&a, "thread/resume"), 0);
    let next = quiet.turn(ask(work, "receipt", Some(&first)), collect().0).await.unwrap();
    assert_eq!(next.session.as_deref(), Some(first.as_str()));
    assert_eq!(count(&b, "initialize"), 2);
    assert_eq!(count(&b, "thread/resume"), 1);
    assert_eq!(count(&b, "input order"), 1);
    assert_eq!(count(&b, "input receipt"), 1);
    assert_eq!(count(&b, "input stock"), 0);
    cancel.cancel();
    assert_eq!(task.await.unwrap().unwrap_err().code, Code::Cancelled);
    assert_eq!(count(&a, "turn/interrupt"), 1);
    assert_eq!(count(&a, "input stock"), 1);
    assert_eq!(count(&a, "input duplicate"), 0);
    advance(610).await;
    until("both servers saving", 5, || count(&a, "saved-on-exit") == 1 && count(&b, "saved-on-exit") == 2)
        .await;
    fs::write(b.join("changed"), "").unwrap();
    assert_eq!(quiet.compact(&first).await.unwrap_err().code, Code::Conflict);
    assert_eq!(
        quiet.turn(ask(work, "private", Some(&first)), collect().0).await.unwrap_err().code,
        Code::Conflict
    );
    assert_eq!(count(&b, "thread/resume"), 1);
    fs::remove_file(b.join("changed")).unwrap();
    fs::write(b.join("switch-on-resume"), "").unwrap();
    assert_eq!(quiet.compact(&first).await.unwrap_err().code, Code::Conflict);
    assert_eq!(count(&b, "thread/compact/start"), 0);
    fs::remove_file(b.join("switch-on-resume")).unwrap();
    fs::remove_file(b.join("changed")).unwrap();
    k.shutdown().await;
    let k = open(home).await;
    let resumed = resolve(&k, &id);
    let shorter = resumed.compact_on(&first, Some("m")).await.unwrap().unwrap();
    assert_eq!(shorter, "shop@chausar#0");
    assert_eq!(count(&b, "shorten with m"), 1);
    let end = resumed.turn(ask(work, "next", Some(&shorter)), collect().0).await.unwrap();
    assert_eq!(end.session.as_deref(), Some(first.as_str()));
    assert_eq!(count(&b, "input next"), 1);
    assert_eq!(count(&b, "thread/compact/start"), 1);
    assert_eq!(count(&b, "thread/inject_items"), 1);
    assert_eq!(count(&b, "input private"), 0);
    assert_eq!(count(&b, "turn/start"), 4, "one enrollment probe and three requests");
    k.shutdown().await;
}

#[tokio::test]
async fn a_short_call_resets_the_full_idle_period_and_queued_work_waits_for_a_stubborn_writer() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    fs::write(home.join("work"), "").unwrap();
    let c = Arc::new(Codex::at(Some(program("account")), home.into()));
    let first = c.turn(ask(home, "one", None), collect().0).await.unwrap().session.unwrap();
    advance(590).await;
    c.models().await.unwrap();
    advance(20).await;
    c.models().await.unwrap();
    assert_eq!(count(home, "initialize"), 1);
    fs::write(home.join("stubborn"), "").unwrap();
    advance(610).await;
    until("the old writer receiving EOF", 5, || count(home, "eof") == 1).await;
    let cancelled = ask(home, "cancelled", Some(&first));
    let stop = cancelled.cancel.clone();
    let pending = c.clone();
    let cancelled = tokio::spawn(async move { pending.turn(cancelled, collect().0).await });
    let next = ask(home, "two", Some(&first));
    let pending = c.clone();
    let queued = tokio::spawn(async move { pending.turn(next, collect().0).await });
    tokio::task::yield_now().await;
    stop.cancel();
    assert_eq!(cancelled.await.unwrap().unwrap_err().code, Code::Cancelled);
    assert!(!queued.is_finished());
    assert_eq!(count(home, "initialize"), 1);
    advance(6).await;
    queued.await.unwrap().unwrap();
    assert_eq!(count(home, "saved-on-exit"), 0);
    assert_eq!(count(home, "initialize"), 2);
    assert_eq!(count(home, "thread/resume"), 1);
    assert_eq!(count(home, "input one"), 1);
    assert_eq!(count(home, "input two"), 1);
    assert_eq!(count(home, "input cancelled"), 0);
    c.stop().await;
}

#[tokio::test]
async fn pending_sign_in_survives_until_cancel_then_sleeps_without_starting_a_turn() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let c = Codex::at(Some(program("login")), home.into());
    c.sign_in(SignInWay::Code).await.unwrap();
    advance(1200).await;
    c.cancel_sign_in().await;
    assert_eq!(count(home, "account/login/cancel"), 1);
    advance(610).await;
    until("the idle process saving", 5, || count(home, "saved-on-exit") == 1).await;
    assert_eq!(count(home, "initialize"), 1);
    assert_eq!(count(home, "turn/start"), 0);
}

#[tokio::test]
async fn refusal_and_uncertain_unload_do_not_replay_or_use_old_settings() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    fs::write(home.join("work"), "").unwrap();
    fs::write(home.join("unclear"), "").unwrap();
    let c = Codex::at(Some(program("account")), home.into());
    let first = c.turn(ask(home, "once", None), collect().0).await.unwrap().session.unwrap();
    assert_eq!(count(home, "thread/resume"), 0);
    fs::write(home.join("denied"), "").unwrap();
    assert!(c.turn(ask(home, "private", Some(&first)), collect().0).await.is_err());
    assert!(c.compact(&first).await.is_err());
    assert_eq!(count(home, "thread/resume"), 2);
    assert_eq!(count(home, "thread/compact/start"), 0);
    // The refused resume did not open a thread. An immediate retry should reach the same
    // server and receive its decision, without retiring it over an unnecessary unsubscribe.
    assert!(c.compact(&first).await.is_err());
    assert_eq!(count(home, "thread/resume"), 3);
    assert_eq!(count(home, "thread/unsubscribe"), 1);
    assert_eq!(count(home, "saved-on-exit"), 1);
    assert_eq!(count(home, "initialize"), 2);
    assert_eq!(count(home, "thread/start"), 1);
    assert_eq!(count(home, "turn/start"), 1);
    c.stop().await;
}

#[tokio::test]
async fn a_completion_arriving_before_the_sign_in_reply_cannot_hold_an_idle_server_open() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    fs::write(home.join("early"), "").unwrap();
    let c = Codex::at(Some(program("login")), home.into());
    let mut changed = c.changed().unwrap();
    c.sign_in(SignInWay::Code).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), changed.changed()).await.unwrap().unwrap();
    advance(610).await;
    until("the completed login saving", 5, || count(home, "saved-on-exit") == 1).await;
    assert_eq!(count(home, "account/login/cancel"), 0);
    assert_eq!(count(home, "turn/start"), 0);
}

#[tokio::test]
async fn the_primary_sign_in_also_checks_ownership_after_sleep_with_a_fixed_program() {
    let dir = tempfile::tempdir().unwrap();
    let k = open(Home::new(dir.path().join("engine"))).await;
    op(&k, "providers.connect", json!({"id":"codex"})).await.unwrap();
    op(&k, "providers.allow_work", json!({"id":"codex","allowed":true})).await.unwrap();
    let home = k.home().root().join("programs/codex/home");
    fs::write(home.join("work"), "").unwrap();
    let runtime = resolve(&k, "codex");
    let first = runtime.turn(ask(dir.path(), "first", None), collect().0).await.unwrap().session.unwrap();
    advance(610).await;
    until("the primary saving", 5, || count(&home, "saved-on-exit") == 1).await;
    fs::write(home.join("changed"), "").unwrap();
    assert_eq!(runtime.compact(&first).await.unwrap_err().code, Code::Conflict);
    assert_eq!(
        runtime.turn(ask(dir.path(), "private", Some(&first)), collect().0).await.unwrap_err().code,
        Code::Conflict
    );
    assert_eq!(count(&home, "thread/resume"), 0);
    assert_eq!(count(&home, "turn/start"), 2);
    k.shutdown().await;
}

#[tokio::test]
async fn dropping_a_waiter_during_unsubscribe_does_not_strand_the_session() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    fs::write(home.join("work"), "").unwrap();
    fs::write(home.join("save-later"), "").unwrap();
    let c = Arc::new(Codex::at(Some(program("account")), home.into()));
    let active = c.clone();
    let req = ask(home, "paid", None);
    let task = tokio::spawn(async move { active.turn(req, collect().0).await });
    until("unsubscribe after completion", 5, || count(home, "thread/unsubscribe") == 1).await;
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    fs::remove_file(home.join("save-later")).unwrap();
    // A round trip on the same pipe ensures the server has acknowledged the unload.
    c.models().await.unwrap();
    let next = ask(home, "next", Some("shop@chausar#0"));
    c.turn(next, collect().0).await.unwrap();
    assert_eq!(count(home, "input paid"), 1);
    assert_eq!(count(home, "input next"), 1);
    assert_eq!(count(home, "turn/interrupt"), 0);
    assert_eq!(count(home, "thread/unsubscribe"), 2);
    assert_eq!(count(home, "thread/resume"), 1);
    assert_eq!(count(home, "initialize"), 1);
    c.stop().await;
}

#[tokio::test]
async fn a_different_model_on_resume_stops_before_the_compaction_request() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    fs::write(home.join("work"), "").unwrap();
    let c = Codex::at(Some(program("account")), home.into());
    let first = c.turn(ask(home, "one", None), collect().0).await.unwrap().session.unwrap();
    assert!(c.compact_on(&first, Some("another")).await.is_err());
    assert_eq!(count(home, "shorten with another"), 1);
    assert_eq!(count(home, "thread/compact/start"), 0);
    c.stop().await;
}
