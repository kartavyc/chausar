//! Temporary workspaces, the real tool host and a scripted model. No browser or native runtime.
use chausar_kernel::{Actor, Autonomy, Clock, Code, Ctx, Home, Kernel, Reach, testkit};
use chausar_providers::testkit::{Scripted, answer, call};
use serde_json::{Value, json};
use std::sync::Arc;

const TEST: &str = "app_studio.test";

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

async fn write(c: &Ctx, file: &str, text: String) -> Value {
    c.call("files.write", json!({"path":format!("App Studio/{file}"),"text":text})).await.unwrap()
}

async fn chat(c: &Ctx, slug: &str) -> Value {
    c.call(
        "conversations.create",
        json!({"kind":"direct","title":"Stock check",
        "about":{"type":"app_studio","id":slug}}),
    )
    .await
    .unwrap()
}

fn meta(chat: &Value) -> Value {
    json!({"schemaVersion":1,"slug":"packing","name":"Packing","runtime":"declarative","conversationId":chat["id"]})
}

fn steps() -> Value {
    json!([
        {"kind":"increment","blockId":"count"},
        {"kind":"press_key","blockId":"count","key":"ArrowUp"},
        {"kind":"type","blockId":"draft","text":"Tea"},
        {"kind":"press_key","blockId":"draft","key":"Enter"},
        {"kind":"choose","blockId":"view","value":"open"},
        {"kind":"toggle_item","blockId":"orders","index":0},
        {"kind":"press_action","blockId":"clear"}
    ])
}

fn blueprint() -> Value {
    json!({
        "schemaVersion":1,"title":"Packing",
        "initialState":{"boxes":1,"draft":"","filter":"all","items":[{"label":"Coffee","done":true}]},
        "blocks":[
            {"id":"count","type":"counter","label":"Boxes","stateKey":"boxes","max":3},
            {"id":"draft","type":"text_input","label":"Add","stateKey":"draft","addToListKey":"items"},
            {"id":"view","type":"choice","label":"View","stateKey":"filter","options":[
                {"value":"all","label":"All"},{"value":"open","label":"Open"}]},
            {"id":"orders","type":"checklist","label":"Orders","stateKey":"items","filterKey":"filter"},
            {"id":"clear","type":"action_button","label":"Clear","action":"clear_done","stateKey":"items"},
            {"id":"total","type":"metric","label":"Remaining","aggregation":"list_open","stateKey":"items"}
        ],
        "checks":[{"id":"pack","name":"Pack","steps":steps(),"assertions":[
            {"kind":"state_equals","stateKey":"boxes","expected":3},
            {"kind":"list_length","stateKey":"items","expected":0},
            {"kind":"metric_equals","blockId":"total","expected":"0"}
        ]}]
    })
}

async fn seed(c: &Ctx) -> Value {
    let chat = chat(c, "packing").await;
    write(c, "packing/project.json", meta(&chat).to_string()).await;
    write(c, "packing/app.json", blueprint().to_string()).await;
    chat
}

async fn send(c: &Ctx, chat: &Value, brain: &Scripted, calls: usize) {
    let previous = brain.seen().len();
    c.call("messages.send", json!({"conversation_id":chat["id"],"text":"Check packing"})).await.unwrap();
    testkit::eventually("project test results", || {
        brain.seen().get(previous).is_some_and(|seen| seen.results.len() == calls)
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn project_chat_can_inspect_and_test_only_its_own_saved_controls() {
    let brain = Scripted::new([
        call(TEST, json!({})),
        call(TEST, json!({"check_id":"pack"})),
        call(TEST, json!({"steps":steps()})),
        call(TEST, json!({"slug":"other","check_id":"pack"})),
        answer("Checked."),
    ]);
    let k = open(testkit::temp_home(), brain.clone()).await;
    let c = testkit::owner(&k);
    let own = seed(&c).await;
    let other = chat(&c, "other").await;
    let mut other_meta = meta(&other);
    other_meta["slug"] = json!("other");
    write(&c, "other/project.json", other_meta.to_string()).await;
    write(&c, "other/app.json", blueprint().to_string()).await;
    send(&c, &own, &brain, 4).await;
    let seen = brain.last().unwrap();
    assert!(seen.tools.iter().any(|name| name == TEST), "{:?}", seen.tools);
    let report = |index: usize| -> Value {
        let text = seen.results[index].as_ref().unwrap().as_str().unwrap();
        let json = text
            .strip_prefix("<outside source=\"app_studio.test\">\n")
            .unwrap()
            .strip_suffix("\n</outside>")
            .unwrap();
        serde_json::from_str(json).unwrap()
    };
    assert_eq!(report(0)["checks"][0]["id"], "pack");
    assert_eq!(report(0)["controls"][0]["id"], "count");
    assert_eq!(report(1)["source"], report(0)["source"]);
    assert_eq!(report(1)["status"], "passed");
    assert_eq!(report(1)["result"]["assertions"][0]["actual"], 3);
    assert_eq!(report(2)["status"], "steps_completed");
    assert_eq!(report(2)["result"]["final_state"]["items"], json!([]));
    assert!(seen.results[3].is_err());
    // A second direct chat with the same label and same agent is not the linked chat.
    let copy = chat(&c, "packing").await;
    assert_ne!(copy["id"], own["id"]);
    brain.then([call(TEST, json!({"check_id":"pack"})), answer("Unavailable.")]);
    send(&c, &copy, &brain, 1).await;
    assert!(brain.last().unwrap().results[0].is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn unlinked_agents_and_workflows_cannot_borrow_a_project_or_supply_a_blueprint() {
    let k = open(testkit::temp_home(), Scripted::new([])).await;
    let c = testkit::owner(&k);
    let own = seed(&c).await;
    let agent = own["agent_ids"][0].as_str().unwrap();
    let request = json!({"slug":"packing","check_id":"pack"});
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        c.call("agents.update", json!({"id":agent,"autonomy":level})).await.unwrap();
        let workflow = c.clone().with_actor(Actor::Workflow {
            workflow_id: "w".into(),
            run_id: "r".into(),
            step: None,
            reach: Some(Reach { autonomy: level, agents: vec![agent.into()], tools: None, author: None }),
        });
        for caller in [testkit::agent(&k, agent), workflow] {
            assert!(caller.call(TEST, request.clone()).await.is_err());
        }
    }
    let ws = c.call("workspaces.create", json!({"kind":"business","name":"Other shop"})).await.unwrap();
    let other = k.ctx(Actor::Owner, ws["id"].as_str());
    assert!(other.call(TEST, request.clone()).await.is_err());
    assert!(c.clone().with_local_script().call(TEST, request).await.is_err());
    for bad in [
        json!({"slug":"../packing"}),
        json!({"slug":"packing","blueprint":blueprint()}),
        json!({"slug":"packing","steps":[{"kind":"run","blockId":"count"}]}),
        json!({"slug":"packing","steps":[{"kind":"press_key","blockId":"count","key":"Escape"}]}),
        json!({"slug":"packing","steps":[{"kind":"increment","blockId":"count","times":21}]}),
        json!({"slug":"packing","steps":vec![json!({"kind":"increment","blockId":"count"});51]}),
        json!({"slug":"packing","check_id":"pack","steps":[]}),
    ] {
        assert!(c.call(TEST, bad.clone()).await.is_err(), "{bad}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn snapshots_survive_restart_but_neither_file_can_silently_change_the_test() {
    let home = testkit::temp_home();
    let k = open(home.clone(), Scripted::new([])).await;
    let c = testkit::owner(&k);
    let own = seed(&c).await;
    let inspect = json!({"slug":"packing"});
    let ready = c.call(TEST, inspect.clone()).await.unwrap();
    assert_eq!(ready["status"], "ready");
    assert!(ready["result"].is_null());
    let source = &ready["source"];
    let pinned = json!({"slug":"packing","source":source,"check_id":"pack"});
    let passed = c.call(TEST, pinned.clone()).await.unwrap();
    assert_eq!(passed["status"], "passed");
    assert_eq!(passed["result"]["metrics"]["total"], "0");
    assert_eq!(passed["source"]["app"]["version"], 1);
    assert_eq!(passed["source"]["metadata"]["version"], 1);
    let timed = c.call(TEST, json!({"slug":"packing","steps":steps(),"max_duration_ms":0})).await.unwrap();
    assert_eq!(timed["status"], "time_limit");
    assert_eq!(timed["result"]["steps"], json!([]));
    let wrong = c
        .call(
            TEST,
            json!({"slug":"packing","steps":steps(),"assertions":[
                {"kind":"state_equals","stateKey":"boxes","expected":2}
            ]}),
        )
        .await
        .unwrap();
    assert_eq!(wrong["status"], "failed");
    assert_eq!(wrong["result"]["assertions"][0]["actual"], 3);
    let saved = c.call("files.read", json!({"path":"App Studio/packing/app.json"})).await.unwrap();
    assert_eq!(saved["text"], blueprint().to_string());
    k.shutdown().await;
    drop(c);
    drop(k);

    let k = open(home, Scripted::new([])).await;
    let c = testkit::owner(&k);
    assert_eq!(c.call(TEST, pinned.clone()).await.unwrap()["status"], "passed");
    let mut changed = meta(&own);
    changed["name"] = json!("New name");
    write(&c, "packing/project.json", changed.to_string()).await;
    assert_eq!(c.call(TEST, pinned).await.unwrap_err().code, Code::Conflict);
    let refreshed = c.call(TEST, inspect.clone()).await.unwrap();
    let mut app = blueprint();
    app["initialState"]["boxes"] = json!(3);
    write(&c, "packing/app.json", app.to_string()).await;
    assert_eq!(
        c.call(TEST, json!({"slug":"packing","source":refreshed["source"],"check_id":"pack"}))
            .await
            .unwrap_err()
            .code,
        Code::Conflict
    );
    let failed = c.call(TEST, json!({"slug":"packing","check_id":"pack"})).await.unwrap();
    assert_eq!(failed["status"], "failed");
    assert_eq!(failed["result"]["steps"][0]["error"], "limit");
    assert_eq!(failed["result"]["steps"].as_array().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn imports_never_use_fallback_app_data_or_claim_that_a_native_test_ran() {
    let brain = Scripted::new([call(TEST, json!({"steps":steps()})), answer("Unavailable.")]);
    let k = open(testkit::temp_home(), brain.clone()).await;
    let c = testkit::owner(&k);
    let own = chat(&c, "packing").await;
    let request = json!({"slug":"packing","steps":steps()});
    let mut project = meta(&own);
    for runtime in ["external", "godot"] {
        project["runtime"] = json!(runtime);
        write(&c, "packing/project.json", project.to_string()).await;
        let report = c.call(TEST, request.clone()).await.unwrap();
        assert_eq!(report["status"], "unavailable");
        assert_eq!(report["runtime"], runtime);
        assert!(report["result"].is_null());
        assert!(report["recovery"].as_str().unwrap().contains("Open this project"));
    }
    send(&c, &own, &brain, 1).await;
    let response = brain.last().unwrap().results[0].clone().unwrap();
    assert!(response.as_str().unwrap().contains("Godot is unavailable in App Studio. No test ran."));
    for bad in [
        json!({"schemaVersion":1,"slug":"other","runtime":"declarative"}),
        json!({"schemaVersion":1,"slug":"packing","runtime":"unknown"}),
        json!({"schemaVersion":2,"slug":"packing","runtime":"godot"}),
    ] {
        write(&c, "packing/project.json", bad.to_string()).await;
        assert!(c.call(TEST, request.clone()).await.unwrap_err().recovery.is_some());
    }
    write(&c, "packing/project.json", meta(&own).to_string()).await;
    write(&c, "packing/app.json", "<html></html>".into()).await;
    assert!(c.call(TEST, request.clone()).await.is_err());
    write(&c, "packing/app.json", blueprint().to_string()).await;
    for slug in ["packing", "plain-import"] {
        write(&c, &format!("{slug}/project.godot"), "config_version=5\n".into()).await;
        let report = c.call(TEST, json!({"slug":slug,"check_id":"pack"})).await.unwrap();
        assert_eq!(report["runtime"], "godot");
        assert_eq!(report["status"], "unavailable");
        assert!(report["result"].is_null());
    }
}
