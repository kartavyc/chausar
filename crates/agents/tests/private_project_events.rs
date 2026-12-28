//! A runtime can see private call arguments even when nothing reaches the tool host.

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
