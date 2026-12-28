//! A runtime can see private call arguments even when nothing reaches the tool host.

#[path = "common/acp_permission.rs"]
mod acp_permission;
mod common;

use chausar_kernel::testkit::eventually;
use chausar_kernel::{Code, Error};
use chausar_providers::runtime::TurnEvent;
use chausar_providers::testkit::{Scripted, Step, answer};
use common::{Desk, text};
use serde_json::json;

const ARGUMENT: &str = "sample-private-argument.txt";
const RESULT: &str = "sample-private-result";
const READ: &str = "conversations.read_project_file";

fn private_start() -> Step {
    Step::Emit(TurnEvent::ToolStarted {
        call: "observed".into(),
        name: "mcp__chausar__tools_call".into(),
        title: ARGUMENT.into(),
        input: json!(json!({"name":READ,"input":{"path":ARGUMENT}}).to_string()),
    })
}

async fn ask(d: &Desk) -> (String, String) {
    let ask = d.ok("agents.ask", json!({"prompt":"Check the sample.","tools":[],"background":true})).await;
    let run = text(&ask, "run_id");
    let chat = text(&d.run(&run).await, "conversation_id");
    (run, chat)
}

fn bound(d: &Desk, chat: &str) -> bool {
    d.k.db()
        .read(|db| {
            Ok(db
                .prepare_cached(
                    "SELECT 1 FROM agent_sessions WHERE conversation_id=? AND session IS NOT NULL",
                )?
                .exists([chat])?)
        })
        .unwrap()
}

fn disposal_queued(d: &Desk, chat: &str, session: &str) -> bool {
    d.k.db()
        .read(|db| {
            Ok(db.prepare_cached(
                "SELECT 1 FROM jobs WHERE kind='agents.leave_session' AND json_extract(payload,'$.conversation_id')=?
                 AND json_extract(payload,'$.session')=?",
            )?.exists([chat, session])?)
        })
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn private_observation_releases_the_binding_before_any_dispatch_or_turn_completion() {
    let brain = Scripted::new([
        private_start(),
        Step::Emit(TurnEvent::Started { session: Some("sample-late-session".into()), model: None }),
        // A second report with the same id and a generic name must not make the call visible.
        Step::Emit(TurnEvent::ToolStarted {
            call: "observed".into(),
            name: "read_file".into(),
            title: ARGUMENT.into(),
            input: json!(ARGUMENT),
        }),
        Step::Emit(TurnEvent::ToolEnded { call: "observed".into(), ok: false, output: json!(RESULT) }),
        Step::Hang,
    ]);
    let d = Desk::new(brain.clone()).await;
    let (run, chat) = ask(&d).await;
    eventually("both session bindings to be given up", || {
        disposal_queued(&d, &chat, "scripted_0") && disposal_queued(&d, &chat, "sample-late-session")
    })
    .await;
    assert!(!bound(&d, &chat));
    assert_eq!(d.run(&run).await["state"], "working");
    d.ok("runs.stop", json!({"id":run})).await;
    d.until(&run, "stopped").await;
    assert!(!bound(&d, &chat));
    assert_eq!(d.ok("runs.calls", json!({"id":run})).await, json!([]));
    assert!(!brain.last().unwrap().had_mcp);
    let messages = d.ok("messages.list", json!({"conversation_id":chat})).await.to_string();
    assert!(!messages.contains(ARGUMENT) && !messages.contains(RESULT) && !messages.contains(READ));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_successful_private_turn_cannot_save_its_final_session() {
    let brain = Scripted::new([private_start(), answer("The sample check is done.")]);
    let d = Desk::new(brain).await;
    let (run, chat) = ask(&d).await;
    d.until(&run, "done").await;
    assert!(!bound(&d, &chat));
    assert!(disposal_queued(&d, &chat, "scripted_0"));
}

#[tokio::test(flavor = "multi_thread")]
async fn provider_failure_after_private_observation_omits_tool_payloads() {
    let brain = Scripted::new([
        private_start(),
        Step::Fail(Error::new(Code::Internal, ARGUMENT).detail(RESULT).data(json!({"value":RESULT}))),
    ]);
    let d = Desk::new(brain).await;
    let (run, chat) = ask(&d).await;
    let saved = d.until(&run, "failed").await.to_string();
    let messages = d.ok("messages.list", json!({"conversation_id":chat})).await.to_string();
    for surface in [saved, messages] {
        assert!(!surface.contains(ARGUMENT) && !surface.contains(RESULT));
    }
    assert!(!bound(&d, &chat));
    assert!(disposal_queued(&d, &chat, "scripted_0"));
}

#[tokio::test(flavor = "multi_thread")]
async fn unidentified_wrapper_failure_discards_the_session_and_error_payload() {
    let brain = Scripted::new([
        Step::Emit(TurnEvent::UnidentifiedTool { call: "wrapped".into(), acted: true }),
        Step::Fail(Error::new(Code::Unavailable, ARGUMENT).detail(RESULT)),
    ]);
    let d = Desk::new(brain).await;
    let (run, chat) = ask(&d).await;
    let saved = d.until(&run, "failed").await;
    assert_eq!(saved["error"]["code"], "uncertain");
    let messages = d.ok("messages.list", json!({"conversation_id":chat})).await.to_string();
    for surface in [saved.to_string(), messages] {
        assert!(!surface.contains(ARGUMENT) && !surface.contains(RESULT));
    }
    assert!(!bound(&d, &chat));
    assert!(disposal_queued(&d, &chat, "scripted_0"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_successful_turn_cannot_bind_a_session_with_an_unidentified_wrapper() {
    let brain = Scripted::new([
        Step::Emit(TurnEvent::UnidentifiedTool { call: "wrapped".into(), acted: false }),
        answer("I could not identify that request."),
    ]);
    let d = Desk::new(brain).await;
    let (run, chat) = ask(&d).await;
    d.until(&run, "done").await;
    assert!(!bound(&d, &chat));
    assert!(disposal_queued(&d, &chat, "scripted_0"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_standalone_wrapper_permission_releases_the_session_before_a_crash() {
    use chausar_providers::{PrivateDir, ProviderHub, testkit::PROVIDER};

    let place = PrivateDir::new().unwrap();
    let brain = Scripted::replying(|_| vec![answer("Checked after restart.")]);
    let hub = ProviderHub::empty();
    hub.add(PROVIDER, "Fixture ACP", acp_permission::runtime("wrapper", &place));
    let d = Desk::on(hub, brain.clone()).await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Check the sample.").await, "run_id");
    let disposed = |d: &Desk| {
        d.k.db()
            .read(|db| {
                Ok(db.prepare_cached(
                    "SELECT 1 FROM jobs WHERE kind='agents.leave_session' AND json_extract(payload,'$.conversation_id')=?
                     AND json_extract(payload,'$.session') LIKE ?",
                )?.exists([chat.as_str(), &format!("{}#%", acp_permission::SESSION)])?)
            })
            .unwrap()
    };
    eventually("the denied permission reply", || {
        std::fs::read_to_string(place.path().join("outcome")).is_ok_and(|outcome| outcome == "no")
    })
    .await;
    eventually("the pending session disposal", || disposed(&d)).await;
    assert_eq!(d.run(&run).await["state"], "working");
    assert!(!bound(&d, &chat));
    assert_eq!(d.ok("runs.calls", json!({"id":run})).await, json!([]));
    let messages = d.ok("messages.list", json!({"conversation_id":chat})).await.to_string();
    assert!(!messages.contains(acp_permission::LOCATION));

    let d = d.crash().await;
    assert!(disposed(&d));
    assert_eq!(d.until(&run, "failed").await["error"]["code"], "uncertain");
    assert!(brain.seen().is_empty());
    d.ok("runs.resume", json!({"id":run,"note":"I checked the sample. Explain the outcome."})).await;
    assert_eq!(d.until(&run, "done").await["result"], "Checked after restart.");
    let resumed = brain.last().expect("the reviewed continuation ran");
    assert_eq!(resumed.session, None);
    d.k.shutdown().await;
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_host_project_receipt_hides_generic_provider_observations() {
    use chausar_kernel::{Clock, testkit};
    use chausar_providers::PrivateDir;
    use chausar_providers::testkit::{call, say};
    use common::{id, inside};
    use std::{fs, sync::Arc, time::Duration};
    use tokio::sync::broadcast::error::TryRecvError;

    let brain = Scripted::replying(|_| vec![answer("Acknowledged.")]);
    brain.with_unattributed_tool_steps();
    let (home, clock, world) = (testkit::temp_home(), Clock::manual(testkit::START), Arc::default());
    let mut modules = common::modules(&brain, &world);
    modules.push(Box::new(chausar_files::FilesModule::default()));
    let k = testkit::open(home.clone(), clock.clone(), modules);
    k.start().await.unwrap();
    let d = Desk { k, home, clock, world, brain: brain.clone() };
    let chat = id(&d
        .ok(
            "conversations.create",
            json!({"kind":"group","title":"Sample project",
        "agent_ids":[id(&d.lead().await)]}),
        )
        .await);
    let disk = PrivateDir::new().unwrap();
    let folder = disk.path().join("sample-project");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join(ARGUMENT), RESULT).unwrap();
    let before = d.ok("conversations.channel_folders", json!({"id":chat})).await;
    let mut review = json!({"id":chat,"revision":before["revision"],"paths":[folder]});
    review["review"] = d.ok("conversations.review_channel_folders", review.clone()).await["review"].clone();
    let saved = d.ok("conversations.set_channel_folders", review).await;
    let input = json!({"folder_id":saved["folders"][0]["id"],"path":ARGUMENT});

    let read = |input| {
        Step::Emit(TurnEvent::ToolStarted {
            call: "provider-read".into(),
            name: "read_file".into(),
            title: "Read file".into(),
            input,
        })
    };
    let result = |output| Step::Emit(TurnEvent::ToolEnded { call: "provider-read".into(), ok: true, output });
    let assert_hidden = |surface: &str| {
        for canary in [ARGUMENT, RESULT, "Read file", "provider-read", input["folder_id"].as_str().unwrap()] {
            assert!(!surface.contains(canary), "{surface}");
        }
    };
    for (state, end) in [
        ("done", answer("The project check is done.")),
        ("failed", Step::Fail(Error::new(Code::Unavailable, ARGUMENT).detail(RESULT))),
    ] {
        let mut live = d.k.signals();
        brain.then([
            read(input.clone()),
            say("Checking the sample."),
            Step::AwaitSteer,
            call(READ, input.clone()),
            result(json!(RESULT)),
            Step::Emit(TurnEvent::Changed { paths: vec![folder.join(ARGUMENT)] }),
            end,
        ]);
        let run = text(&d.say(&chat, "Check the project.").await, "run_id");
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let event = live.recv().await.unwrap();
                if event.channel != chat {
                    continue;
                }
                assert_hidden(&event.data.to_string());
                if event.kind == "part" && event.data["part"]["text"] == "Checking the sample." {
                    break;
                }
            }
        })
        .await
        .expect("the runtime paused before dispatch");
        assert_eq!(d.ok("runs.calls", json!({"id":run})).await, json!([]));
        let guide = d.ok("runs.steer", json!({"id":run,"text":"Continue checking."})).await;
        assert_eq!(guide["delivery"], "steered");
        let finished = d.until(&run, state).await;
        let seen = brain.last().unwrap();
        assert!(seen.had_mcp);
        assert_eq!(inside(seen.results[0].as_ref().unwrap())["text"], RESULT);

        let calls = d.ok("runs.calls", json!({"id":run})).await;
        assert_eq!(calls.as_array().unwrap().len(), 1);
        assert_eq!(calls[0]["name"], READ);
        assert_eq!(calls[0]["input"], json!({}));
        assert!(calls[0]["output"].is_null());
        assert!(!bound(&d, &chat));

        let messages = d.ok("messages.list", json!({"conversation_id":chat})).await;
        assert_hidden(&messages.to_string());
        assert_hidden(&finished.to_string());
        loop {
            match live.try_recv() {
                Ok(event) if event.channel == chat || event.channel == run => {
                    assert_hidden(&event.data.to_string())
                }
                Ok(_) => {}
                Err(TryRecvError::Empty) => break,
                Err(err) => panic!("could not check live events: {err}"),
            }
        }
    }

    brain.then([read(json!({"path":"example.txt"})), result(json!("Public sample")), answer("Checked.")]);
    let run = text(&d.say(&chat, "Check the public sample.").await, "run_id");
    d.until(&run, "done").await;
    let messages = d.ok("messages.list", json!({"conversation_id":chat})).await.to_string();
    assert!(messages.contains("Read file") && messages.contains("Public sample"));
    assert!(bound(&d, &chat));
    d.k.shutdown().await;
}
