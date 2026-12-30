//! Two fictional Mac packages, both backed by this test binary. The real
//! verifier, host operation, turn protocol, scheduler and SQLite jobs run.
#![cfg(target_os = "macos")]
use chausar_agents::Agents;
use chausar_kernel::{Clock, Code, Ctx, Home, testkit};
use chausar_providers::{Choice, ProviderHub, manage::Providers};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{BufRead, Write},
    os::unix::fs::PermissionsExt,
    path::PathBuf,
};

const PROGRAM: &str = "providers.codex_program";
const OLD: &str = "0.181.0";
const NEXT: &str = "0.182.0";

#[test]
fn fixture() {
    let Ok(version) = std::env::var("FICTIONAL_COPY") else { return };
    let home = PathBuf::from(std::env::var("CODEX_HOME").unwrap());
    let mut probe = false;
    println!();
    for line in std::io::stdin().lock().lines() {
        let m: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let p = &m["params"];
        let ok = |v: Value| println!("{}", json!({"id":m["id"],"result":v}));
        match m["method"].as_str().unwrap() {
            "initialize" => ok(json!({"userAgent":format!("chausar/{version} (fixture)")})),
            "initialized" => {}
            "config/read" => ok(json!({"config":{"cli_auth_credentials_store":"file"}})),
            "account/read" => {
                assert!(home.ends_with("programs/codex/home"));
                let email = if version == NEXT && home.join("different").exists() {
                    "other@example.test"
                } else {
                    "studio@example.test"
                };
                ok(json!({"account":{"type":"chatgpt","email":email,"planType":"plus"},
                    "requiresOpenaiAuth":true}));
            }
            "account/rateLimits/read" => ok(json!({})),
            "model/list" => ok(json!({"data":[{"id":"model-a","model":"model-a","isDefault":true}]})),
            "thread/start" | "thread/resume" => {
                probe = !p["cwd"].as_str().unwrap().contains("/Agents/");
                ok(json!({"thread":{"id":if probe {"probe"} else {"studio"}},
                    "activePermissionProfile":{"id":p["config"]["default_permissions"]},"model":"model-a"}));
            }
            "turn/start" => {
                let turn = m["id"].to_string();
                ok(json!({"turn":{"id":turn,"status":"inProgress"}}));
                if !probe {
                    let mut log =
                        fs::OpenOptions::new().create(true).append(true).open(home.join("turns")).unwrap();
                    writeln!(log, "{version} {}", p["input"]).unwrap();
                    if version == OLD && home.join("busy").exists() {
                        std::io::stdout().flush().unwrap();
                        for _ in 0..3000 {
                            if !home.join("busy").exists() {
                                break;
                            }
                            std::thread::sleep(std::time::Duration::from_millis(10));
                        }
                    }
                }
                println!(
                    "{}",
                    json!({"method":"turn/completed","params":{"threadId":p["threadId"],"turn":{
                    "id":turn,"status":"completed","items":[{"id":"reply","type":"agentMessage","text":format!("Done by {version}")}]}}})
                );
            }
            "turn/interrupt" | "thread/delete" | "thread/unsubscribe" | "thread/inject_items" => {
                ok(json!({}))
            }
            unexpected => panic!("{unexpected}"),
        }
    }
}

fn hash(version: &str) -> String {
    hex::encode(Sha256::digest(version))
}

fn stage(home: &Home) {
    let library = home.root().join("programs/codex-copies");
    let mut copies = vec![];
    for v in [OLD, NEXT] {
        let root = library.join(hash(v));
        for name in ["bin", "codex-path", "codex-resources"] {
            fs::create_dir_all(root.join(name)).unwrap();
        }
        let mut hashes = json!({});
        let exe = std::env::current_exe().unwrap();
        let exe = exe.to_str().unwrap().replace('\'', "'\\''");
        let script = format!(
            "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'codex-cli {v}'; exit; fi\nexport FICTIONAL_COPY={v}\nexec '{exe}' --exact fixture --nocapture --test-threads=1\n"
        );
        let manifest = json!({"layoutVersion":1,"variant":"codex","version":v,
            "target":if cfg!(target_arch="aarch64") {"aarch64-apple-darwin"} else {"x86_64-apple-darwin"},
            "entrypoint":"bin/codex","pathDir":"codex-path","resourcesDir":"codex-resources"});
        for (file, data) in [
            ("bin/codex", script),
            ("bin/codex-code-mode-host", "helper".into()),
            ("codex-path/rg", "search".into()),
            ("codex-package.json", manifest.to_string()),
        ] {
            fs::write(root.join(file), &data).unwrap();
            fs::set_permissions(root.join(file), fs::Permissions::from_mode(0o700)).unwrap();
            hashes[file] = hash(&data).into();
        }
        copies.push(json!({"release":{"version":v,"sha256":hash(v),"bytes":400},"hashes":hashes}));
    }
    fs::write(
        library.join("library.json"),
        json!({"revision":"first","selected":hash(OLD),"copies":copies}).to_string(),
    )
    .unwrap();
}

async fn open(home: Home, clock: Clock) -> Ctx {
    let k = testkit::open(home, clock, vec![Box::new(Providers::known(&["codex"])), Box::new(Agents)]);
    k.start().await.unwrap();
    testkit::owner(&k)
}

async fn start() -> Ctx {
    let home = testkit::temp_home();
    stage(&home);
    let c = open(home, Clock::manual(testkit::START)).await;
    let p = c.call("providers.connect", json!({"id":"codex"})).await.unwrap();
    assert_eq!(p["state"], "ready", "{p}");
    c
}

async fn chat(c: &Ctx) -> Value {
    let lead = c.call("agents.lead", json!({})).await.unwrap();
    let chat = c.call("conversations.create", json!({"agent_ids":[lead["id"]]})).await.unwrap();
    json!({"conversation_id":chat["id"]})
}

fn folder(c: &Ctx) -> PathBuf {
    c.k.home().root().join("programs/codex/home")
}
fn turns(c: &Ctx) -> Vec<String> {
    fs::read_to_string(folder(c).join("turns")).unwrap_or_default().lines().map(str::to_owned).collect()
}
async fn send(c: &Ctx, chat: &Value, text: &str) -> Value {
    c.call("messages.send", json!({"conversation_id":chat["conversation_id"],"text":text,"mode":"queue"}))
        .await
        .unwrap()
}
async fn status(c: &Ctx) -> Value {
    c.call("providers.codex_status", json!({})).await.unwrap()
}
async fn choice(c: &Ctx) -> Value {
    let p = c.call("providers.list", json!({})).await.unwrap();
    let s = status(c).await;
    assert_eq!(s["switch_busy"], true);
    json!({"action":"use","revision":s["revision"],"sha256":hash(NEXT),
        "reviewed_connection":p[0]["continuity"]["revision"],"switch_review":s["switch_review"]})
}

async fn parked(c: &Ctx) {
    testkit::eventually("durable wait", || c.read(|db| Ok(db.prepare_cached(
        "SELECT 1 FROM jobs WHERE workspace_id IS NULL AND kind='providers.codex_switch' AND state='waiting'")?.exists([])?)).unwrap()).await;
}
async fn drain(c: &Ctx, n: i64) {
    testkit::eventually("all messages answered", || {
        c.k.clock().advance(1100);
        c.read(|db| {
            Ok(db.query_row("SELECT count(*) FROM runs WHERE kind='chat' AND state='done'", [], |r| {
                r.get::<_, i64>(0)
            })? == n)
        })
        .unwrap()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn active_turn_finishes_before_the_new_copy_takes_the_queue_once() {
    let c = start().await;
    let room = chat(&c).await;
    fs::write(folder(&c).join("busy"), "").unwrap();
    let first = send(&c, &room, "Count bowls").await;
    testkit::eventually("first turn", || turns(&c).len() == 1).await;
    let second = send(&c, &room, "Count cups").await;
    let pick = choice(&c).await;
    let mut stale = pick.clone();
    stale["reviewed_connection"] = "old".into();
    assert_eq!(c.call(PROGRAM, stale).await.unwrap_err().code, Code::Conflict);
    assert!(status(&c).await["pending_switch"].is_null());
    let saved = c.call(PROGRAM, pick.clone()).await.unwrap();
    assert_eq!(saved["selected"], hash(OLD));
    assert_eq!(saved["pending_switch"]["sha256"], hash(NEXT));
    assert_eq!(c.call(PROGRAM, pick).await.unwrap_err().code, Code::Conflict);
    parked(&c).await;
    let queue = c.call("messages.queue", room.clone()).await.unwrap();
    assert_eq!(queue[0]["reason"], "program_restart");
    assert_eq!(queue[0]["id"], second["message_id"]);
    assert!(!queue.to_string().contains("studio@example"));
    let join = json!({"id":second["message_id"],"expected_text":"Count cups","expected_run_id":first["run_id"],"expected_turn":1});
    assert!(c.call("messages.queue_steer", join).await.is_err());
    let other = chat(&c).await;
    let cancelled = send(&c, &other, "Drop me").await;
    assert_eq!(cancelled["delivery"], "queued");
    c.call("messages.queue_cancel", json!({"id":cancelled["message_id"]})).await.unwrap();
    let third = send(&c, &room, "Count plates").await;
    assert_eq!(third["delivery"], "queued");
    assert_eq!(turns(&c).len(), 1);
    fs::remove_file(folder(&c).join("busy")).unwrap();
    drain(&c, 3).await;
    let log = turns(&c);
    assert_eq!(log.len(), 3, "{log:?}");
    for (line, (version, request)) in
        log.iter().zip([(OLD, "Count bowls"), (NEXT, "Count cups"), (NEXT, "Count plates")])
    {
        assert!(line.starts_with(version) && line.contains(request), "{line}");
    }
    assert_eq!(status(&c).await["selected"], hash(NEXT));
    assert!(status(&c).await["pending_switch"].is_null());
    assert_eq!(c.call("messages.queue", room.clone()).await.unwrap(), json!([]));
    let messages = c.call("messages.list", room).await.unwrap();
    for id in [&second["message_id"], &third["message_id"]] {
        assert_eq!(messages.as_array().unwrap().iter().filter(|m| m["id"] == *id).count(), 1);
    }
    c.k.shutdown().await;
}

fn reserve(c: &Ctx) -> chausar_providers::Resolved {
    c.k.ext::<ProviderHub>().unwrap().resolve(&c.k, c.workspace().unwrap(), &Choice::default()).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restart_resumes_the_saved_switch_and_respects_a_held_editor() {
    let c = start().await;
    let room = chat(&c).await;
    let active = reserve(&c);
    let pick = choice(&c).await;
    c.call(PROGRAM, pick).await.unwrap();
    let sent = send(&c, &room, "Check stock").await;
    assert_eq!(sent["delivery"], "queued");
    let again = send(&c, &room, "Check sizes").await;
    c.call("messages.queue_hold", json!({"id":again["message_id"]})).await.unwrap();
    parked(&c).await;
    let (home, clock) = (c.k.home().clone(), c.k.clock().clone());
    c.k.shutdown().await;
    drop(active);
    drop(c);
    let c = open(home, clock).await;
    drain(&c, 1).await;
    assert_eq!(status(&c).await["selected"], hash(NEXT));
    let queue = c.call("messages.queue", room.clone()).await.unwrap();
    assert_eq!(queue[0]["state"], "held");
    assert_eq!(turns(&c).len(), 1);
    assert!(turns(&c)[0].starts_with(NEXT));
    c.call("messages.queue_release", json!({"id":again["message_id"]})).await.unwrap();
    drain(&c, 2).await;
    assert_eq!(turns(&c).len(), 2);
    assert!(turns(&c)[1].starts_with(NEXT));
    c.k.shutdown().await;
}

async fn keep_current(c: &Ctx) -> Value {
    let s = status(c).await;
    let p = c.call("providers.list", json!({})).await.unwrap();
    json!({"action":"cancel_switch","id":s["pending_switch"]["id"],"revision":s["revision"],
        "switch_review":s["switch_review"],"reviewed_connection":p[0]["continuity"]["revision"]})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn changing_access_or_the_package_never_releases_work_to_an_unreviewed_copy() {
    for revoke in [true, false] {
        let c = start().await;
        let room = chat(&c).await;
        let allow = |allowed| c.call("providers.allow_work", json!({"id":"codex","allowed":allowed}));
        allow(true).await.unwrap();
        let active = reserve(&c);
        let request = choice(&c).await;
        c.call(PROGRAM, request.clone()).await.unwrap();
        parked(&c).await;
        let sent = send(&c, &room, "Review sizes").await;
        let cancel = keep_current(&c).await;
        assert_eq!(
            c.clone().with_paired(true).call(PROGRAM, cancel.clone()).await.unwrap_err().code,
            Code::Denied
        );
        if revoke {
            allow(false).await.unwrap();
            allow(true).await.unwrap();
            assert_eq!(c.call(PROGRAM, cancel).await.unwrap_err().code, Code::Conflict);
        } else {
            let copy = c.k.home().root().join("programs/codex-copies").join(hash(NEXT));
            fs::write(copy.join("codex-path/rg"), "changed").unwrap();
        }
        drop(active);
        testkit::eventually("closed for review", || {
            c.k.clock().advance(1100);
            c.read(|db| Ok(chausar_providers::manage::ProgramHold::read(db)?.is_some_and(|h| h.needs_review)))
                .unwrap()
        })
        .await;
        let queue = c.call("messages.queue", room.clone()).await.unwrap();
        assert_eq!(queue[0]["reason"], "program_review");
        assert_eq!(queue[0]["id"], sent["message_id"]);
        assert!(turns(&c).is_empty());
        assert_eq!(status(&c).await["selected"], hash(OLD));
        c.call("messages.queue_cancel", json!({"id":sent["message_id"]})).await.unwrap();
        c.call(PROGRAM, keep_current(&c).await).await.unwrap();
        assert!(status(&c).await["pending_switch"].is_null());
        assert_eq!(c.call(PROGRAM, request).await.unwrap_err().code, Code::Conflict);
        assert!(turns(&c).is_empty());
        c.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn withdrawing_a_switch_resumes_the_original_copy_and_cannot_cancel_a_later_choice() {
    let c = start().await;
    let room = chat(&c).await;
    let active = reserve(&c);
    let original = choice(&c).await;
    c.call(PROGRAM, original.clone()).await.unwrap();
    parked(&c).await;
    send(&c, &room, "Check samples").await;
    let cancel = keep_current(&c).await;
    c.call(PROGRAM, cancel.clone()).await.unwrap();
    drain(&c, 1).await;
    assert_eq!(turns(&c).len(), 1);
    assert!(turns(&c)[0].starts_with(OLD));
    assert_eq!(c.call(PROGRAM, original).await.unwrap_err().code, Code::Conflict);
    c.call(PROGRAM, choice(&c).await).await.unwrap();
    parked(&c).await;
    assert_eq!(c.call(PROGRAM, cancel).await.unwrap_err().code, Code::Conflict);
    drop(active);
    testkit::eventually("new switch still applies", || {
        c.k.clock().advance(1100);
        c.read(|db| Ok(chausar_providers::manage::ProgramHold::read(db)?.is_none())).unwrap()
    })
    .await;
    assert_eq!(status(&c).await["selected"], hash(NEXT));
    assert_eq!(turns(&c).len(), 1);
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_different_login_in_the_new_process_gets_no_queued_words() {
    let c = start().await;
    let room = chat(&c).await;
    let active = reserve(&c);
    c.call(PROGRAM, choice(&c).await).await.unwrap();
    parked(&c).await;
    send(&c, &room, "Check sizes").await;
    fs::write(folder(&c).join("different"), "").unwrap();
    drop(active);
    testkit::eventually("stopped before dispatch", || {
        c.k.clock().advance(1100);
        c.read(|db| {
            Ok(db
                .prepare_cached("SELECT 1 FROM runs WHERE kind='chat' AND state IN ('stopped','failed')")?
                .exists([])?)
        })
        .unwrap()
    })
    .await;
    assert_eq!(status(&c).await["selected"], hash(NEXT));
    assert!(turns(&c).is_empty());
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_keeps_the_waiting_message_for_a_deliberate_send_after_switch() {
    let c = start().await;
    let room = chat(&c).await;
    fs::write(folder(&c).join("busy"), "").unwrap();
    send(&c, &room, "Count bowls").await;
    testkit::eventually("first turn", || turns(&c).len() == 1).await;
    c.call(PROGRAM, choice(&c).await).await.unwrap();
    parked(&c).await;
    let held = send(&c, &room, "Check sizes").await;
    c.call("runs.stop", room.clone()).await.unwrap();
    fs::remove_file(folder(&c).join("busy")).unwrap();
    testkit::eventually("switch after stop", || {
        c.k.clock().advance(1100);
        c.read(|db| Ok(chausar_providers::manage::ProgramHold::read(db)?.is_none())).unwrap()
    })
    .await;
    assert_eq!(status(&c).await["selected"], hash(NEXT));
    let queue = c.call("messages.queue", room).await.unwrap();
    assert_eq!(queue[0]["id"], held["message_id"]);
    assert_eq!(queue[0]["state"], "after_stop");
    assert_eq!(turns(&c).len(), 1);
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restart_after_the_atomic_rename_recognizes_only_its_own_switch() {
    let c = start().await;
    let room = chat(&c).await;
    let active = reserve(&c);
    let saved = c.call(PROGRAM, choice(&c).await).await.unwrap();
    parked(&c).await;
    let hold = c.read(chausar_providers::manage::ProgramHold::read).unwrap().unwrap();
    assert!(hold.affects(&Choice::default()));
    assert!(!hold.affects(&Choice { provider_id: Some("cedar".into()), ..Choice::default() }));
    send(&c, &room, "Count cups").await;
    let (home, clock) = (c.k.home().clone(), c.k.clock().clone());
    c.k.shutdown().await;
    drop(active);
    drop(c);

    // Reproduce power loss between library replacement and the queue wake.
    let path = home.root().join("programs/codex-copies/library.json");
    let mut library: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    library["revision"] = saved["pending_switch"]["id"].clone();
    library["selected"] = hash(NEXT).into();
    fs::write(path, library.to_string()).unwrap();
    let c = open(home, clock).await;
    drain(&c, 1).await;
    assert!(status(&c).await["pending_switch"].is_null());
    assert_eq!(turns(&c).len(), 1);
    assert!(turns(&c)[0].starts_with(NEXT));
    c.k.shutdown().await;
}
