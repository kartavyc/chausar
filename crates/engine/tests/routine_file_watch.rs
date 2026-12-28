//! A real scheduler and managed folder, with a scripted local model.
#![cfg(any(target_os = "macos", target_os = "linux"))]

use chausar_agents::Agents;
use chausar_files::FilesModule;
use chausar_kernel::{Actor, Clock, Code, Ctx, HOUR, Home, testkit};
use chausar_providers::testkit::{Scripted, answer, module};
use chausar_workflows::Workflows;
use serde_json::{Value, json};
use std::{fs, path::PathBuf, sync::Arc};

async fn open(home: Home, clock: Clock, model: &Arc<Scripted>) -> Ctx {
    let k = testkit::open(
        home,
        clock,
        vec![
            Box::new(module(model.clone())),
            Box::new(Agents),
            Box::new(FilesModule::default()),
            Box::new(Workflows),
        ],
    );
    k.start().await.unwrap();
    testkit::owner(&k)
}

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn prepare(c: &Ctx) -> (Value, PathBuf) {
    let agent = call(c, "agents.create", json!({"name":"Garden"})).await;
    let dir =
        c.k.home().dir("files").unwrap().join(c.workspace().unwrap()).join(agent["dir"].as_str().unwrap());
    fs::create_dir_all(dir.join("Orders/Today")).unwrap();
    fs::write(dir.join("notes.txt"), "private body").unwrap();
    let input = json!({"agent_id":agent["id"],"paths":["Orders","notes.txt"]});
    let routine = json!({"title":"Review orders","schedule":{"every":"1h"},"catch_up":"once",
        "check":{"op":"files.watch_paths","input":input,"only_if":"changed"},
        "do":{"agent_id":agent["id"],"prompt":"Report changes."}});
    (routine, dir)
}

async fn tick(c: &Ctx, id: &str, outcome: &str) -> Value {
    c.k.clock().advance(HOUR);
    testkit::eventually("settled file check", || {
        c.read(|db| {
            Ok(db
                .prepare("SELECT 1 FROM routine_log WHERE routine_id=? AND due_at=? AND outcome<>'started'")?
                .exists((id, c.k.now()))?)
        })
        .unwrap()
    })
    .await;
    let row = call(c, "routines.get", json!({"id":id})).await;
    assert_eq!(row["last"]["outcome"], outcome, "{row}");
    row
}

#[tokio::test]
async fn a_restart_preserves_the_baseline_and_one_offline_change_wakes_once() {
    let model = Scripted::replying(|_| vec![answer("Checked.")]);
    let home = testkit::temp_home();
    let clock = Clock::manual(testkit::START);
    let c = open(home.clone(), clock.clone(), &model).await;
    let (body, dir) = prepare(&c).await;
    let saved = call(&c, "routines.save", body.clone()).await;
    let id = saved["id"].as_str().unwrap();
    tick(&c, id, "quiet").await;
    fs::write(dir.join("elsewhere.txt"), "unrelated").unwrap();
    tick(&c, id, "quiet").await;
    assert!(model.seen().is_empty());

    c.k.shutdown().await;
    drop(c);
    fs::write(dir.join("Orders/Today/private-name.txt"), "private body").unwrap();
    let c = open(home, clock, &model).await;
    tick(&c, id, "done").await;
    tick(&c, id, "quiet").await;
    assert_eq!(model.seen().len(), 1);
    let text = model.last().unwrap().text();
    assert!(!text.contains("private-name") && !text.contains("private body"));
    let read = call(&c, "files.watch_paths", body["check"]["input"].clone()).await;
    assert_eq!(read["files"], 2);
    fs::write(dir.join("notes.txt"), "a longer version").unwrap();
    tick(&c, id, "done").await;
    assert_eq!(model.seen().len(), 2);

    fs::remove_file(dir.join("notes.txt")).unwrap();
    let row = tick(&c, id, "failed").await;
    assert_eq!(row["state"], "paused");
    assert!(row["last"]["note"].as_str().unwrap().contains("notes.txt"));
    assert!(row["last"]["recovery"].is_string());
    assert_eq!(model.seen().len(), 2);
    c.k.shutdown().await;
}

#[tokio::test]
async fn a_folder_must_still_belong_to_the_chosen_active_agent() {
    let model = Scripted::replying(|_| vec![answer("Checked.")]);
    let c = open(testkit::temp_home(), Clock::manual(testkit::START), &model).await;
    let (body, dir) = prepare(&c).await;
    let input = &body["check"]["input"];
    let agent = &input["agent_id"];
    let check = |paths: Value| c.call("files.watch_paths", json!({"agent_id":agent,"paths":paths}));
    let absent = check(json!(["Orders", "missing", "lost/now"])).await.unwrap_err();
    assert_eq!(absent.code, Code::NotFound);
    assert_eq!(absent.data.unwrap()["missing"], json!(["missing", "lost/now"]));
    assert_eq!(check(json!(["Orders"])).await.unwrap()["files"], 0);
    for path in
        ["", ".", "..", "../Other", "Orders/../Other", "/etc", "D:/a", "a\\b", "AGENTS.md", "claude.MD"]
    {
        assert!(check(json!([path])).await.is_err(), "{path}");
    }
    for paths in
        [json!([]), json!(["Orders", "orders"]), json!((0..21).map(|i| i.to_string()).collect::<Vec<_>>())]
    {
        assert_eq!(check(paths).await.unwrap_err().code, Code::InvalidInput);
    }
    let other = call(&c, "workspaces.create", json!({"name":"Other","kind":"business"})).await;
    let outside = c.k.ctx(Actor::Owner, other["id"].as_str());
    assert!(outside.call("files.watch_paths", input.clone()).await.is_err());
    let mut wrong = body.clone();
    wrong["do"]["agent_id"] = json!("another");
    assert_eq!(c.call("routines.save", wrong).await.unwrap_err().code, Code::InvalidInput);
    let mut redirected = body.clone();
    redirected["do"]["conversation_id"] = json!("another");
    assert_eq!(c.call("routines.save", redirected).await.unwrap_err().code, Code::InvalidInput);
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        let who = call(&c, "agents.create", json!({"name":level,"autonomy":level})).await;
        let actor = testkit::agent(&c.k, who["id"].as_str().unwrap());
        assert!(actor.call("files.watch_paths", input.clone()).await.is_err());
        assert!(actor.call("routines.save", body.clone()).await.is_err());
    }

    let saved = call(&c, "routines.save", body.clone()).await;
    let id = saved["id"].as_str().unwrap();
    tick(&c, id, "quiet").await;
    call(&c, "agents.pause", json!({"id":agent})).await;
    fs::write(dir.join("notes.txt"), "after revocation").unwrap();
    assert_eq!(c.call("files.watch_paths", input.clone()).await.unwrap_err().code, Code::Denied);
    assert_eq!(tick(&c, id, "failed").await["state"], "paused");
    assert_eq!(c.call("routines.resume", json!({"id":id})).await.unwrap_err().code, Code::Denied);
    assert!(model.seen().is_empty());
    c.k.shutdown().await;
}
