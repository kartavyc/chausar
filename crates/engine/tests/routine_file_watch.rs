//! A real scheduler and managed folder, with a scripted local model.
#![cfg(any(target_os = "macos", target_os = "linux"))]

use chausar_agents::{Agents, run::live::Live};
use chausar_files::FilesModule;
use chausar_kernel::{Actor, Clock, Code, Ctx, HOUR, Home, Role, testkit};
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
    settled_tick(c, id, outcome).await
}

async fn settled_tick(c: &Ctx, id: &str, outcome: &str) -> Value {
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
    for role in [Role::Viewer, Role::Member] {
        let person = c.clone().with_actor(Actor::Person { device_id: "dev_stock".into(), role });
        assert!(person.call("files.watch_paths", input.clone()).await.is_err());
        assert!(person.call("routines.save", body.clone()).await.is_err());
    }
    // A general workflow does not become a routine checker by naming a step "check".
    let workflow = c.clone().with_actor(Actor::Workflow {
        workflow_id: "wfl_other".into(),
        run_id: "check:wfl_other".into(),
        step: Some("check".into()),
        reach: None,
    });
    assert!(workflow.call("files.watch_paths", input.clone()).await.is_err());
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

#[tokio::test]
async fn renamed_folders_and_replacements_wake_once_even_after_missed_checks() {
    let model = Scripted::replying(|_| vec![answer("Checked.")]);
    let home = testkit::temp_home();
    let clock = Clock::manual(testkit::START);
    let c = open(home.clone(), clock.clone(), &model).await;
    let (mut body, dir) = prepare(&c).await;
    let legacy = body["check"]["input"].clone();
    let before = call(&c, "files.watch_paths", legacy.clone()).await;
    body["check"]["input"]["include_replacements"] = json!(true);
    let saved = call(&c, "routines.save", body.clone()).await;
    let id = saved["id"].as_str().unwrap();
    tick(&c, id, "quiet").await;
    fs::write(dir.join("Orders/.DS_Store"), "ignored").unwrap();
    tick(&c, id, "quiet").await;
    fs::rename(dir.join("Orders/Today"), dir.join("Orders/Tomorrow")).unwrap();
    let row = tick(&c, id, "done").await;
    let run = call(&c, "workflows.run_get", json!({"id":row["last"]["run_id"]})).await;
    assert_eq!(run["routine_log"]["provenance"]["by"], "system:routines");
    assert_eq!(run["routine_log"]["run_id"], run["id"]);
    assert_eq!(run["cause"]["source"], "schedule");
    assert_eq!(run["input"]["check"]["paths"], legacy["paths"]);
    assert_eq!(run["input"]["check"]["files"], 1);
    assert!(run["input"]["file_mark"].is_string());
    assert!(!run["input"].to_string().contains("Tomorrow"));
    assert_eq!(run["receipts"], json!([]));
    tick(&c, id, "quiet").await;
    assert_eq!(model.seen().len(), 1);

    // A second delivery has no scheduler claim. It must not run this change again.
    let due = c.k.now() + HOUR;
    c.write(|tx| {
        tx.enqueue(
            chausar_kernel::NewJob::new(c.workspace()?, "routines.tick", json!({"id":id,"at":due})).at(due),
        )?;
        Ok(())
    })
    .unwrap();
    c.k.shutdown().await;
    drop(c);
    let notes = dir.join("notes.txt");
    let replacement = dir.join("new.txt");
    let modified = fs::metadata(&notes).unwrap().modified().unwrap();
    fs::write(&replacement, "updated body").unwrap();
    fs::File::open(&replacement).unwrap().set_modified(modified).unwrap();
    fs::rename(replacement, notes).unwrap();
    clock.advance(5 * HOUR);
    let c = open(home.clone(), clock.clone(), &model).await;
    let row = settled_tick(&c, id, "done").await;
    assert_eq!(row["last"]["provenance"]["missed"], 4);
    assert_eq!(call(&c, "files.watch_paths", legacy).await, before);
    tick(&c, id, "quiet").await;
    c.k.shutdown().await;
    drop(c);
    let c = open(home, clock, &model).await;
    tick(&c, id, "quiet").await;
    assert_eq!(model.seen().len(), 2);
    c.k.shutdown().await;
}

// Keep the real occurrence open after the scan but before its first model turn.
async fn hold_turn(c: &Ctx) -> tokio::sync::OwnedSemaphorePermit {
    let live = c.k.ext::<Live>().unwrap();
    let permits = live.permits.available_permits();
    let held = live.permits.clone().acquire_many_owned(permits as u32).await.unwrap();
    c.k.clock().advance(HOUR);
    testkit::eventually("first batch waiting for a model", || {
        c.read(|db| {
            Ok(db.prepare("SELECT 1 FROM runs WHERE kind='ask' AND state='working' AND turn=0")?.exists([])?)
        })
        .unwrap()
    })
    .await;
    held
}

#[tokio::test]
async fn a_change_during_a_run_survives_the_skipped_slot_and_is_handled_once() {
    let model = Scripted::replying(|_| vec![answer("Checked.")]);
    let c = open(testkit::temp_home(), Clock::manual(testkit::START), &model).await;
    let (mut body, dir) = prepare(&c).await;
    body["check"]["input"]["include_replacements"] = json!(true);
    let saved = call(&c, "routines.save", body.clone()).await;
    let id = saved["id"].as_str().unwrap();
    tick(&c, id, "quiet").await;
    fs::write(dir.join("Orders/Today/one.txt"), "one").unwrap();
    let held = hold_turn(&c).await;
    let first = call(&c, "routines.get", json!({"id":id})).await;
    let run = first["run_id"].as_str().unwrap();
    fs::rename(dir.join("Orders/Today/one.txt"), dir.join("Orders/Today/two.txt")).unwrap();
    let skipped = tick(&c, id, "skipped").await;
    assert_eq!(skipped["last"]["provenance"]["overlap_run_id"], run);
    assert!(skipped["last"]["run_id"].is_null());
    assert!(model.seen().is_empty());
    drop(held);
    testkit::eventually("first batch recorded", || {
        c.read(|db| {
            Ok(db.prepare("SELECT 1 FROM routine_log WHERE run_id=? AND outcome='done'")?.exists([run])?)
        })
        .unwrap()
    })
    .await;
    let second = tick(&c, id, "done").await;
    assert_ne!(second["last"]["run_id"], run);
    tick(&c, id, "quiet").await;
    assert_eq!(model.seen().len(), 2);

    // Historical evidence must survive an edit to the watch.
    body["id"] = json!(id);
    body["check"]["input"]["paths"] = json!(["notes.txt"]);
    call(&c, "routines.save", body).await;
    tick(&c, id, "quiet").await;
    let original = call(&c, "workflows.run_get", json!({"id":run})).await;
    assert_eq!(original["input"]["check"]["paths"], json!(["Orders", "notes.txt"]));
    assert_eq!(original["routine_log"]["source"], "schedule");
    assert_ne!(
        original["routine_log"]["provenance"]["revision"],
        call(&c, "routines.get", json!({"id":id})).await["revision"]
    );
    assert_eq!(model.seen().len(), 2);
    c.k.shutdown().await;
}

#[tokio::test]
async fn a_link_swapped_in_after_saving_cannot_follow_a_rename_outside_the_agent_folder() {
    use std::os::unix::fs::symlink;

    let model = Scripted::replying(|_| vec![answer("Checked.")]);
    let c = open(testkit::temp_home(), Clock::manual(testkit::START), &model).await;
    let (mut body, dir) = prepare(&c).await;
    body["check"]["input"]["include_replacements"] = json!(true);
    let saved = call(&c, "routines.save", body.clone()).await;
    let id = saved["id"].as_str().unwrap();
    tick(&c, id, "quiet").await;
    let moved = c.k.home().dir("private-fixture").unwrap().join("outside");
    fs::rename(dir.join("Orders"), &moved).unwrap();
    fs::write(moved.join("hidden-name.txt"), "outside body").unwrap();
    symlink(&moved, dir.join("Orders")).unwrap();
    let row = tick(&c, id, "failed").await;
    assert_eq!(row["state"], "paused");
    assert!(!row.to_string().contains("hidden-name"));
    assert!(!row.to_string().contains("outside"));
    fs::remove_file(dir.join("Orders")).unwrap();
    fs::create_dir(dir.join("Orders")).unwrap();
    fs::hard_link(moved.join("hidden-name.txt"), dir.join("Orders/linked")).unwrap();
    assert_eq!(
        c.call("files.watch_paths", body["check"]["input"].clone()).await.unwrap_err().code,
        Code::Denied
    );
    assert!(model.seen().is_empty());
    c.k.shutdown().await;
}

#[tokio::test]
async fn an_edit_cannot_redirect_a_queued_file_check_to_another_agent() {
    let model = Scripted::replying(|_| vec![answer("Checked.")]);
    let c = open(testkit::temp_home(), Clock::manual(testkit::START), &model).await;
    let (mut body, dir) = prepare(&c).await;
    body["check"]["input"]["include_replacements"] = json!(true);
    let saved = call(&c, "routines.save", body.clone()).await;
    let id = saved["id"].as_str().unwrap();
    let baseline = tick(&c, id, "quiet").await;
    fs::write(dir.join("notes.txt"), "new batch").unwrap();
    let held = hold_turn(&c).await;
    let other = call(&c, "agents.create", json!({"name":"Other desk"})).await;
    let other_dir =
        c.k.home().dir("files").unwrap().join(c.workspace().unwrap()).join(other["dir"].as_str().unwrap());
    fs::create_dir_all(other_dir.join("Orders")).unwrap();
    fs::write(other_dir.join("notes.txt"), "separate").unwrap();
    body["id"] = json!(id);
    body["expected"] = baseline["revision"].clone();
    body["check"]["input"]["agent_id"] = other["id"].clone();
    body["do"]["agent_id"] = other["id"].clone();
    call(&c, "routines.save", body.clone()).await;
    assert_eq!(c.call("routines.save", body).await.unwrap_err().code, Code::Conflict);
    drop(held);
    let failed = settled_tick(&c, id, "failed").await;
    assert!(failed["last"]["run_id"].is_string());
    tick(&c, id, "quiet").await;
    assert!(model.seen().is_empty());
    fs::write(other_dir.join("notes.txt"), "another batch").unwrap();
    tick(&c, id, "done").await;
    assert_eq!(model.seen().len(), 1);
    c.k.shutdown().await;
}

#[tokio::test]
async fn a_trial_and_a_repeated_manual_request_keep_their_own_cause_and_leave_the_watch_pending() {
    let model = Scripted::replying(|_| vec![answer("Checked.")]);
    let c = open(testkit::temp_home(), Clock::manual(testkit::START), &model).await;
    let (mut body, dir) = prepare(&c).await;
    body["check"]["input"]["include_replacements"] = json!(true);
    let saved = call(&c, "routines.save", body).await;
    let id = saved["id"].as_str().unwrap();
    tick(&c, id, "quiet").await;
    fs::write(dir.join("Orders/Today/new.txt"), "order").unwrap();
    let other = call(&c, "workspaces.create", json!({"name":"Other","kind":"business"})).await;
    let elsewhere = c.k.ctx(Actor::Owner, other["id"].as_str());
    for (op, source) in [("routines.test", "test"), ("routines.run_now", "manual")] {
        let request = json!({"id":id,"key":"one press"});
        let run = call(&c, op, request.clone()).await;
        let run_id = run["id"].as_str().unwrap();
        testkit::eventually("explicit request completed", || {
            c.read(|db| {
                Ok(db
                    .prepare("SELECT 1 FROM routine_log WHERE run_id=? AND outcome='done'")?
                    .exists([run_id])?)
            })
            .unwrap()
        })
        .await;
        let view = call(&c, "workflows.run_get", json!({"id":run_id})).await;
        assert_eq!(view["routine_log"]["source"], source);
        assert_eq!(view["routine_log"]["provenance"]["by"], "owner");
        assert!(view["input"]["file_mark"].is_string());
        assert_eq!(view["receipts"], json!([]));
        assert!(elsewhere.call("workflows.run_get", json!({"id":run_id})).await.is_err());
        assert_eq!(call(&c, op, request).await["id"], run_id);
    }
    assert_eq!(model.seen().len(), 2);
    assert_eq!(tick(&c, id, "done").await["last"]["source"], "schedule");
    tick(&c, id, "quiet").await;
    assert_eq!(model.seen().len(), 3);
    c.k.shutdown().await;
}
