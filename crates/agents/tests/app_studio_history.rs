use chausar_kernel::{Actor, Clock, Code, Ctx, Home, Kernel, Role, testkit};
use chausar_providers::testkit::{Scripted, Step, answer, call, fail};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

const CHANGE: &str = "app_studio.change";
const APP: &str = "App Studio/field-notes/app.json";
const META: &str = "App Studio/field-notes/project.json";

async fn open(home: Home, brain: Arc<Scripted>) -> Kernel {
    let k = testkit::open(
        home,
        Clock::manual(testkit::START),
        vec![
            Box::new(chausar_providers::testkit::module(brain)),
            Box::new(chausar_files::FilesModule::default()),
            Box::new(chausar_agents::Agents),
        ],
    );
    k.start().await.unwrap();
    k
}

fn blueprint(title: &str) -> String {
    json!({
        "schemaVersion": 1, "title": title, "subtitle": "", "accent": "jade",
        "initialState": {}, "blocks": [], "checks": []
    })
    .to_string()
}

async fn write(c: &Ctx, path: &str, text: String) -> Value {
    c.call("files.write", json!({"path":path,"text":text})).await.unwrap()
}

async fn seed(c: &Ctx) -> (Value, Value, Value) {
    let chat = c
        .call(
            "conversations.create",
            json!({"kind":"direct","title":"Field notes","about":{"type":"app_studio","id":"field-notes"}}),
        )
        .await
        .unwrap();
    let metadata = write(
        c,
        META,
        json!({"schemaVersion":1,"slug":"field-notes","runtime":"declarative","conversationId":chat["id"]})
            .to_string(),
    )
    .await;
    let app = write(c, APP, blueprint("Field notes")).await;
    (chat, app, metadata)
}

fn request(app: &Value, meta: &Value, change: Value) -> Value {
    json!({
        "slug":"field-notes",
        "app":{"id":app["id"],"version":app["version"]},
        "metadata":{"id":meta["id"],"version":meta["version"]},
        "change":change
    })
}

async fn current(c: &Ctx) -> Value {
    c.call("files.read", json!({"path":APP})).await.unwrap()
}

fn checkpoints(c: &Ctx) -> Vec<(String, String, Value)> {
    let ws = c.workspace().unwrap();
    c.read(|db| {
        let mut q = db.prepare(
            "SELECT id,label,entries FROM file_snapshots
             WHERE workspace_id=? AND path='App Studio/field-notes' AND id GLOB 'studio_snap_*' ORDER BY rowid",
        )?;
        let found = q
            .query_map([ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(found.into_iter().map(|(id, label, entries)| (id, label, serde_json::from_str(&entries).unwrap())).collect())
    })
    .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn actual_app_requests_checkpoint_before_and_after_and_restore_survives_restart() {
    let generated = blueprint("Generated field notes");
    let brain = Scripted::new([answer(&generated)]);
    let home = testkit::temp_home();
    let k = open(home.clone(), brain.clone()).await;
    let c = testkit::owner(&k);
    let (_, first, meta) = seed(&c).await;

    let next = c
        .call(CHANGE, request(&first, &meta, json!({"kind":"generate","request":"Rename the app"})))
        .await
        .unwrap();
    assert_eq!(next["version"], 2);
    let seen = brain.last().unwrap();
    assert!(seen.text().contains("Rename the app"));
    assert!(seen.text().contains("<outside"));
    assert!(seen.tools.is_empty() && !seen.own_tools);

    let history = checkpoints(&c);
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].1, "Before AI app change");
    assert_eq!(history[1].1, "After app change");
    for item in &history {
        assert_eq!(item.2[0]["sha256"], meta["sha256"]);
        assert_eq!(item.2[0]["path"], META);
        assert_eq!(item.2[1]["path"], APP);
    }
    assert_eq!(history[0].2[1]["sha256"], first["sha256"]);
    assert_eq!(history[1].2[1]["sha256"], next["sha256"]);
    let generic_restore = c.call("files.snapshot_restore", json!({"id":history[0].0})).await.unwrap_err();
    assert_eq!(generic_restore.code, Code::NotFound);
    assert_eq!(current(&c).await["file"]["version"], 2);
    k.shutdown().await;
    drop(c);
    drop(k);

    let k = open(home, brain).await;
    let c = testkit::owner(&k);
    assert_eq!(checkpoints(&c), history);
    let restored =
        c.call(CHANGE, request(&next, &meta, json!({"kind":"restore","version":1}))).await.unwrap();
    assert_eq!(restored["version"], 3);
    assert_eq!(restored["sha256"], first["sha256"]);
    let undone = c
        .call(CHANGE, request(&restored, &meta, json!({"kind":"restore","version":2,"undo":true})))
        .await
        .unwrap();
    assert_eq!(undone["version"], 4);
    assert_eq!(undone["sha256"], next["sha256"]);
    assert_eq!(checkpoints(&c).len(), 6);
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_and_refused_requests_keep_only_the_before_checkpoint() {
    let brain = Scripted::new([answer(r#"{"refused":true}"#)]);
    brain.then([answer("Here is an invalid blueprint.")]);
    brain.then([fail(Code::InvalidInput, "Synthetic model failure")]);
    let k = open(testkit::temp_home(), brain.clone()).await;
    let c = testkit::owner(&k);
    let (_, app, meta) = seed(&c).await;

    for attempt in 1..=3 {
        let generated = c
            .call(CHANGE, request(&app, &meta, json!({"kind":"generate","request":"Make the app blue"})))
            .await;
        assert!(generated.is_err(), "attempt {attempt}");
        let saved = checkpoints(&c);
        assert_eq!(saved.len(), attempt);
        assert_eq!(saved.last().unwrap().1, "Before AI app change");
        assert_eq!(saved.last().unwrap().2[1]["sha256"], app["sha256"]);
        assert_eq!(current(&c).await["file"]["version"], 1);
    }
    assert_eq!(brain.seen().len(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn rejects_busy_stale_cross_project_and_read_only_requests() {
    let generated = blueprint("Stale model output");
    let brain = Scripted::new([Step::AwaitSteer, answer(&generated)]);
    let k = open(testkit::temp_home(), brain.clone()).await;
    let c = testkit::owner(&k);
    let (chat, first, mut meta) = seed(&c).await;

    let save = request(&first, &meta, json!({"kind":"save","text":blueprint("Revised")}));
    let viewer = c.clone().with_actor(Actor::Person { device_id: "fictional".into(), role: Role::Viewer });
    assert_eq!(viewer.call(CHANGE, save.clone()).await.unwrap_err().code, Code::Denied);
    let agent = testkit::agent(&k, chat["agent_ids"][0].as_str().unwrap());
    assert_eq!(agent.call(CHANGE, save.clone()).await.unwrap_err().code, Code::Denied);
    let second = c.call(CHANGE, save.clone()).await.unwrap();
    assert_eq!(second["version"], 2);
    assert_eq!(c.call(CHANGE, save).await.unwrap_err().code, Code::Conflict);

    let ai = request(&second, &meta, json!({"kind":"generate","request":"Give it a subtitle"}));
    let restore = request(&second, &meta, json!({"kind":"restore","version":1}));
    let caller = c.clone();
    let pending = tokio::spawn(async move { caller.call(CHANGE, ai).await });
    tokio::time::timeout(
        Duration::from_secs(10),
        testkit::eventually("scripted generation", || !brain.seen().is_empty()),
    )
    .await
    .unwrap();
    let err = c.call(CHANGE, restore.clone()).await.unwrap_err();
    assert_eq!(err.data.unwrap()["reason"], "busy");
    assert_eq!(checkpoints(&c).len(), 3);
    let third = write(&c, APP, blueprint("Independent edit")).await;
    let run_id = brain.last().unwrap().run_id;
    c.call("runs.steer", json!({"id":run_id,"text":"Finish preparing the app"})).await.unwrap();
    let stale = tokio::time::timeout(Duration::from_secs(10), pending).await.unwrap().unwrap().unwrap_err();
    assert_eq!(stale.code, Code::Conflict);
    assert_eq!(checkpoints(&c).len(), 3);
    assert_eq!(current(&c).await["file"]["sha256"], third["sha256"]);

    let other = c
        .call(
            "conversations.create",
            json!({"kind":"direct","about":{"type":"app_studio","id":"different-app"}}),
        )
        .await
        .unwrap();
    meta = write(
        &c,
        META,
        json!({"schemaVersion":1,"slug":"field-notes","runtime":"declarative","conversationId":other["id"]})
            .to_string(),
    )
    .await;
    assert_eq!(c.call(CHANGE, restore).await.unwrap_err().code, Code::Conflict);
    let mistied = request(&third, &meta, json!({"kind":"restore","version":1}));
    assert_eq!(c.call(CHANGE, mistied).await.unwrap_err().code, Code::NotFound);
    assert_eq!(checkpoints(&c).len(), 3);
}

const DIR: &str = "App Studio/field-notes";

async fn versions(c: &Ctx) -> Value {
    c.call("app_studio.versions", json!({"slug":"field-notes"})).await.unwrap()
}

/// Save the project as it is and give back the version's id.
async fn capture(c: &Ctx) -> String {
    c.call("app_studio.capture", json!({"slug":"field-notes"})).await.unwrap();
    let list = versions(c).await;
    assert_eq!(list["saved"], true);
    list["items"][0]["id"].as_str().unwrap().into()
}

async fn restore(c: &Ctx, version: &str, current: &Value, undo: bool) -> chausar_kernel::Result<Value> {
    c.call(
        "app_studio.restore",
        json!({"slug":"field-notes","version":version,"current":current,"undo":undo}),
    )
    .await
}

/// Every project file and its text, as the file store has it now.
async fn project(c: &Ctx) -> Vec<(String, String)> {
    let mut out = vec![];
    let mut folders = vec![DIR.to_string()];
    while let Some(folder) = folders.pop() {
        for e in c.call("files.list", json!({"path":folder})).await.unwrap().as_array().unwrap() {
            let path = e["path"].as_str().unwrap().to_string();
            if e["kind"] == "folder" {
                folders.push(path);
            } else {
                let read = c.call("files.read", json!({"path":path})).await.unwrap();
                out.push((path[DIR.len() + 1..].into(), read["text"].as_str().unwrap().into()));
            }
        }
    }
    out.sort();
    out
}

fn disk(c: &Ctx, path: &str) -> std::path::PathBuf {
    c.k.home().root().join("files").join(c.workspace().unwrap()).join(DIR).join(path)
}

fn labels(c: &Ctx) -> Vec<String> {
    checkpoints(c).into_iter().map(|(_, label, _)| label).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_whole_project_goes_back_as_a_new_version_and_the_restore_can_be_undone() {
    let home = testkit::temp_home();
    let k = open(home.clone(), Scripted::new([])).await;
    let c = testkit::owner(&k);
    let (_, app, meta) = seed(&c).await;
    write(&c, &format!("{DIR}/notes.md"), "Teak, 40 planks".into()).await;
    write(&c, &format!("{DIR}/data/prices.csv"), "item,price\nteak,900".into()).await;
    let first = capture(&c).await;
    let was = project(&c).await;
    let again = c.call("app_studio.capture", json!({"slug":"field-notes"})).await.unwrap();
    assert_eq!(again["saved"], false, "the same files are one version");

    c.call(CHANGE, request(&app, &meta, json!({"kind":"save","text":blueprint("Revised")}))).await.unwrap();
    let notes = write(&c, &format!("{DIR}/notes.md"), "Overwritten".into()).await;
    c.call("files.remove", json!({"path":format!("{DIR}/data/prices.csv")})).await.unwrap();
    write(&c, &format!("{DIR}/drafts/new/idea.md"), "Added later".into()).await;
    write(&c, "App Studio/field-notes-2/notes.md", "Another project".into()).await;
    let changed = project(&c).await;
    assert_eq!(versions(&c).await["saved"], false);

    let seen = c.call("app_studio.compare", json!({"slug":"field-notes","version":first})).await.unwrap();
    let kinds: Vec<_> = seen["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| (&x["path"].as_str().unwrap()[DIR.len() + 1..], x["change"].as_str().unwrap()))
        .collect();
    assert_eq!(
        kinds,
        [
            ("app.json", "changed"),
            ("data/prices.csv", "removed"),
            ("drafts/new/idea.md", "added"),
            ("notes.md", "changed")
        ]
    );
    assert_eq!(seen["unchanged"], 1);
    assert_eq!(seen["app"]["sha256"], app["sha256"]);
    // What the review shows can be opened at that exact revision, a removed file included.
    let old = &seen["changes"][1]["then"];
    let text = c.call("files.read", json!({"id":old["id"],"version":old["version"]})).await.unwrap();
    assert_eq!(text["text"], "item,price\nteak,900");
    assert_eq!(project(&c).await, changed, "looking changes nothing");

    let back = restore(&c, &first, &seen["current"], false).await.unwrap();
    assert_eq!(project(&c).await, was);
    assert!(!disk(&c, "drafts").exists());
    let now = c.call("files.read", json!({"path":format!("{DIR}/notes.md")})).await.unwrap();
    assert_eq!(now["file"]["id"], notes["id"]);
    assert_eq!(now["file"]["version"], 3, "the old text is a new version");
    let other = c.call("files.read", json!({"path":"App Studio/field-notes-2/notes.md"})).await.unwrap();
    assert_eq!(other["text"], "Another project");

    k.shutdown().await;
    drop(c);
    drop(k);
    let k = open(home, Scripted::new([])).await;
    let c = testkit::owner(&k);
    let list = versions(&c).await;
    assert_eq!(list["saved"], true);
    assert_eq!(list["items"][0]["id"], back["version"]);
    assert_eq!(list["items"][0]["label"], "Restored project version");
    restore(&c, back["previous"].as_str().unwrap(), &list["current"], true).await.unwrap();
    assert_eq!(project(&c).await, changed);
    assert_eq!(labels(&c).last().unwrap(), "Undid project restore");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_restore_needs_the_reviewed_state_its_own_version_and_a_person() {
    let k = open(testkit::temp_home(), Scripted::new([])).await;
    let c = testkit::owner(&k);
    let (chat, _, _) = seed(&c).await;
    write(&c, &format!("{DIR}/notes.md"), "One".into()).await;
    let first = capture(&c).await;
    write(&c, &format!("{DIR}/notes.md"), "Two".into()).await;
    let reviewed = versions(&c).await["current"].clone();

    // An editor outside Chausar saves a file nobody has looked at yet.
    std::fs::write(disk(&c, "todo.md"), "Call the mill").unwrap();
    assert_eq!(restore(&c, &first, &reviewed, false).await.unwrap_err().code, Code::Conflict);
    let kept = project(&c).await;
    assert!(kept.contains(&("notes.md".into(), "Two".into())));
    assert!(kept.contains(&("todo.md".into(), "Call the mill".into())));
    let current = versions(&c).await["current"].clone();

    let viewer = c.clone().with_actor(Actor::Person { device_id: "fictional".into(), role: Role::Viewer });
    assert_eq!(restore(&viewer, &first, &current, false).await.unwrap_err().code, Code::Denied);
    let agent = testkit::agent(&k, chat["agent_ids"][0].as_str().unwrap());
    assert_eq!(restore(&agent, &first, &current, false).await.unwrap_err().code, Code::Denied);

    // Neither a folder snapshot nor another project's version is one of this project's.
    let general = c.call("files.snapshot", json!({"path":DIR})).await.unwrap();
    let general = general["id"].as_str().unwrap();
    assert_eq!(restore(&c, general, &current, false).await.unwrap_err().code, Code::NotFound);
    c.write(|tx| {
        tx.execute(
            "INSERT INTO file_snapshots SELECT 'studio_snap_tree-other',workspace_id,label,'App Studio/other',entries,files,bytes,by,created_at
             FROM file_snapshots WHERE id=?",
            [&first],
        )?;
        Ok(())
    })
    .unwrap();
    let other = restore(&c, "studio_snap_tree-other", &current, false).await.unwrap_err();
    assert_eq!(other.code, Code::NotFound);
    for slug in ["../field-notes", "other"] {
        assert!(c.call("app_studio.versions", json!({"slug":slug})).await.is_err(), "{slug}");
    }
    assert_eq!(project(&c).await, kept);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_request_is_saved_around_and_a_restore_waits_for_it() {
    let brain = Scripted::new([
        Step::AwaitSteer,
        call("files.write", json!({"path":format!("{DIR}/notes.md"),"text":"Rewritten by the agent"})),
        answer("Done."),
    ]);
    let k = open(testkit::temp_home(), brain.clone()).await;
    let c = testkit::owner(&k);
    let (chat, _, _) = seed(&c).await;
    write(&c, &format!("{DIR}/notes.md"), "Mine".into()).await;
    let mine = project(&c).await;

    c.call("messages.send", json!({"conversation_id":chat["id"],"text":"Tidy my notes"})).await.unwrap();
    testkit::eventually("the version before", || labels(&c) == ["Before project request"]).await;
    testkit::eventually("the turn", || !brain.seen().is_empty()).await;
    let before = checkpoints(&c)[0].0.clone();
    let list = versions(&c).await;
    assert_eq!(list["busy"], true);
    let err = restore(&c, &before, &list["current"], false).await.unwrap_err();
    assert_eq!(err.data.unwrap()["reason"], "busy");

    let run_id = brain.last().unwrap().run_id;
    c.call("runs.steer", json!({"id":run_id,"text":"Go on"})).await.unwrap();
    testkit::eventually("the version after", || {
        labels(&c) == ["Before project request", "After project request"]
    })
    .await;
    assert_ne!(project(&c).await, mine, "{:?}", brain.last().unwrap().results);

    let start = std::time::Instant::now();
    let list = loop {
        let list = versions(&c).await;
        if list["busy"] == false {
            break list;
        }
        assert!(start.elapsed() < Duration::from_secs(30), "the reply never ended");
        tokio::time::sleep(Duration::from_millis(15)).await;
    };
    restore(&c, &before, &list["current"], false).await.unwrap();
    assert_eq!(project(&c).await, mine);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restore_cut_short_goes_back_when_chausar_opens_again() {
    let home = testkit::temp_home();
    let k = open(home.clone(), Scripted::new([])).await;
    let c = testkit::owner(&k);
    seed(&c).await;
    write(&c, &format!("{DIR}/a.md"), "First a".into()).await;
    write(&c, &format!("{DIR}/b.md"), "First b".into()).await;
    write(&c, &format!("{DIR}/c.md"), "First c".into()).await;
    let first = capture(&c).await;
    write(&c, &format!("{DIR}/a.md"), "Second a".into()).await;
    write(&c, &format!("{DIR}/b.md"), "Second b".into()).await;
    write(&c, &format!("{DIR}/c.md"), "Second c".into()).await;
    capture(&c).await;

    // As if the power went after the first file: the restore is on record, a.md is back, b.md is not,
    // and someone has since saved c.md again.
    c.write(|tx| {
        tx.execute(
            "INSERT INTO file_snapshots SELECT 'studio_snap_pending-cut',workspace_id,label,path,entries,files,bytes,by,?2
             FROM file_snapshots WHERE id=?1",
            (&first, tx.now),
        )?;
        Ok(())
    })
    .unwrap();
    write(&c, &format!("{DIR}/a.md"), "First a".into()).await;
    write(&c, &format!("{DIR}/c.md"), "Newer c".into()).await;
    k.shutdown().await;
    drop(c);
    drop(k);

    let k = open(home, Scripted::new([])).await;
    let c = testkit::owner(&k);
    let now = project(&c).await;
    for (path, text) in [("a.md", "Second a"), ("b.md", "Second b"), ("c.md", "Newer c")] {
        assert!(now.contains(&(path.into(), text.into())), "{path}: {now:?}");
    }
    let list = versions(&c).await;
    assert_eq!(list["busy"], false);
    restore(&c, &first, &list["current"], false).await.unwrap();
    assert!(project(&c).await.contains(&("c.md".into(), "First c".into())));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restore_that_cannot_finish_puts_every_file_back() {
    let k = open(testkit::temp_home(), Scripted::new([])).await;
    let c = testkit::owner(&k);
    seed(&c).await;
    write(&c, &format!("{DIR}/a.md"), "First a".into()).await;
    write(&c, &format!("{DIR}/notes"), "A file called notes".into()).await;
    let first = capture(&c).await;
    write(&c, &format!("{DIR}/a.md"), "Second a".into()).await;
    c.call("files.remove", json!({"path":format!("{DIR}/notes")})).await.unwrap();
    write(&c, &format!("{DIR}/notes/today.md"), "Now a folder".into()).await;
    // Chausar does not version this one, so it must not delete the folder that holds it.
    std::fs::write(disk(&c, "notes/.DS_Store"), "view settings").unwrap();
    let was = project(&c).await;

    let current = versions(&c).await["current"].clone();
    assert!(restore(&c, &first, &current, false).await.is_err());
    assert_eq!(project(&c).await, was);
    assert!(disk(&c, "notes/.DS_Store").exists());
    assert_eq!(labels(&c).last().unwrap(), "Before project restore");
    let list = versions(&c).await;
    assert_eq!((&list["busy"], &list["saved"]), (&json!(false), &json!(false)));
}
