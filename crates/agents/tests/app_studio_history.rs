use chausar_kernel::{Actor, Clock, Code, Ctx, Home, Kernel, Role, testkit};
use chausar_providers::testkit::{Scripted, Step, answer, fail};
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
