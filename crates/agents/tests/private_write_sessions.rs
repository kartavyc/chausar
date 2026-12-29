//! A provider knows the draft from its arguments, even without a files.read.
mod common;

use chausar_files::FilesModule;
use chausar_kernel::{Clock, Code, Error, testkit};
use chausar_providers::{
    runtime::TurnEvent,
    testkit::{Scripted, Step, answer, call, fail, say},
};
use common::{Desk, World, modules, text};
use serde_json::json;
use std::sync::Arc;

const PATH: &str = "Captions/answer.q17x";
const BODY: &str = "AmberCompass छिपा हुआ";

async fn open(brain: Arc<Scripted>) -> Desk {
    let clock = Clock::manual(testkit::START);
    let home = testkit::temp_home();
    let world = Arc::new(World::default());
    let mut all = modules(&brain, &world);
    all.push(Box::<FilesModule>::default());
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.unwrap();
    Desk { k, home, clock, brain, world }
}

fn draft() -> Step {
    call("files.write", json!({"path":PATH,"text":BODY,"attach_to_reply":true}))
}

async fn check(d: &Desk, chat: &str, run: &str) {
    for data in [d.run(run).await, d.ok("messages.list", json!({"conversation_id":chat})).await] {
        assert!(!data.to_string().contains("AmberCompass"), "{data}");
    }
    d.owner()
        .read(|db| {
            assert!(
                !db.prepare("SELECT 1 FROM agent_sessions WHERE conversation_id=? AND session IS NOT NULL")?
                    .exists([chat])?
            );
            assert!(
                !db.prepare("SELECT 1 FROM agent_session_history WHERE conversation_id=?")?.exists([chat])?
            );
            assert!(!db.prepare("SELECT 1 FROM events WHERE data LIKE '%AmberCompass%'")?.exists([])?);
            Ok(())
        })
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn write_alone_protects_provider_errors() {
    let d = open(Scripted::new([draft(), fail(Code::Internal, BODY)])).await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Prepare captions.").await, "run_id");
    assert_eq!(d.until(&run, "failed").await["error"]["code"], "uncertain");
    assert!(d.brain.last().unwrap().results[0].is_ok());
    check(&d, &chat, &run).await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn host_only_write_retires_the_previous_session_before_stop() {
    let brain = Scripted::new([answer("Ready to start.")]);
    brain.with_unattributed_tool_steps().then([
        call(
            "tools.call",
            json!({"name":"files.write","input":{"path":PATH,"text":BODY,"attach_to_reply":true}}),
        ),
        Step::Hang,
    ]);
    let d = open(brain).await;
    let chat = d.chat().await;
    let first = text(&d.say(&chat, "Hello.").await, "run_id");
    d.until(&first, "done").await;
    let run = text(&d.say(&chat, "Prepare captions.").await, "run_id");
    testkit::eventually("host write", || d.brain.last().is_some_and(|s| s.results.len() == 1)).await;
    let seen = d.brain.last().unwrap();
    assert_eq!(seen.session.as_deref(), Some("scripted_0"));
    assert!(seen.results[0].is_ok(), "{seen:?}");
    check(&d, &chat, &run).await;
    d.owner()
        .read(|db| {
            assert!(
                db.prepare(
                    "SELECT 1 FROM jobs WHERE kind='agents.leave_session'
             AND payload->>'$.conversation_id'=? AND payload->>'$.session'='scripted_0'",
                )?
                .exists([&chat])?
            );
            Ok(())
        })
        .unwrap();
    d.ok("runs.stop", json!({"id":run})).await;
    d.until(&run, "stopped").await;
    check(&d, &chat, &run).await;
    assert!(d.call("files.read", json!({"path":PATH})).await.is_err());
    testkit::eventually("provider session disposal", || {
        d.clock.advance(1_000);
        d.brain.forgotten().iter().any(|id| id == "scripted_0")
    })
    .await;
    d.brain.then([answer("Starting fresh.")]);
    let later = text(&d.say(&chat, "Start over.").await, "run_id");
    d.until(&later, "done").await;
    let next = d.brain.last().unwrap();
    assert!(next.session.is_none() && !format!("{next:?}").contains("AmberCompass"));
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn provider_only_wrapped_write_rejects_echoes_and_late_sessions_but_keeps_the_answer() {
    let input = json!({"path":PATH,"text":BODY,"attach_to_reply":true});
    let brain = Scripted::new([
        Step::Emit(TurnEvent::ToolStarted {
            name: "mcp__chausar__tools_call".into(),
            title: BODY.into(),
            call: "step".into(),
            input: json!(json!({"name":"files_write","input":input.to_string()}).to_string()),
        }),
        Step::Emit(TurnEvent::ToolEnded { call: "step".into(), ok: false, output: json!({"error":BODY}) }),
        Step::Emit(TurnEvent::Started { session: Some("late".into()), model: Some(BODY.into()) }),
        Step::Emit(TurnEvent::ToolStarted {
            name: "other_tool".into(),
            title: BODY.into(),
            call: "other".into(),
            input: json!(BODY),
        }),
        Step::Emit(TurnEvent::ToolEnded { call: "other".into(), ok: true, output: json!(BODY) }),
        Step::Emit(TurnEvent::Thinking { item: "thought".into(), text: BODY.into() }),
        Step::Emit(TurnEvent::Notice { text: BODY.into() }),
        Step::Emit(TurnEvent::TextDelta { item: "interrupted".into(), text: BODY.into() }),
        say("I checked the request."),
        answer("No file was saved."),
    ]);
    let d = open(brain).await;
    let chat = d.chat().await;
    let mut signals = d.k.signals();
    let run = text(&d.say(&chat, "Check the captions.").await, "run_id");
    assert_eq!(d.until(&run, "done").await["result"], "No file was saved.");
    assert_eq!(d.ok("runs.calls", json!({"id":run})).await, json!([]));
    check(&d, &chat, &run).await;
    let mut progress = false;
    while let Ok(event) = signals.try_recv() {
        let data = event.data.to_string();
        assert!(!data.contains("AmberCompass"), "{data}");
        progress |= data.contains("I checked the request.");
    }
    assert!(progress);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approved_continuation_cannot_leak_the_draft_through_a_new_error() {
    let d = open(Scripted::new([draft(), answer("Waiting for review.")])).await;
    d.ok(
        "permissions.save",
        json!({"policy":{"title":"Check changes","rule":"ask","scope":{"tools":["files.write"]}}}),
    )
    .await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Prepare captions.").await, "run_id");
    d.until(&run, "waiting").await;
    check(&d, &chat, &run).await;
    let pending = d.ok("approvals.list", json!({"state":"pending"})).await;
    let req = &pending[0];
    d.brain.then([
        Step::Emit(TurnEvent::Notice { text: BODY.into() }),
        Step::Fail(Error::new(Code::Internal, BODY).recovery(BODY).detail(BODY).data(json!({"echo":BODY}))),
    ]);
    d.ok("approvals.answer", json!({"id":req["id"],"approve":true,"seen":req["facts"]["bound"]})).await;
    let failed = d.until(&run, "failed").await;
    assert_eq!(failed["turn"], 2);
    assert_eq!(failed["error"]["code"], "uncertain");
    let next = d.brain.last().unwrap();
    assert!(next.session.is_none() && !format!("{next:?}").contains("AmberCompass"));
    check(&d, &chat, &run).await;
    assert!(d.call("files.read", json!({"path":PATH})).await.is_err());
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ordinary_workspace_writes_keep_their_steps_and_reusable_session() {
    let d = open(Scripted::new([
        call("files.write", json!({"path":PATH,"text":"Workspace notes"})),
        answer("The notes are saved."),
    ]))
    .await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Save notes.").await, "run_id");
    d.until(&run, "done").await;
    let messages = d.ok("messages.list", json!({"conversation_id":chat})).await;
    assert!(messages.to_string().contains("Workspace notes"));
    d.brain.then([answer("Yes.")]);
    let later = text(&d.say(&chat, "Ready?").await, "run_id");
    d.until(&later, "done").await;
    assert_eq!(d.brain.last().unwrap().session.as_deref(), Some("scripted_0"));
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn truncated_tool_input_and_interrupted_text_are_never_checkpointed() {
    let d = open(Scripted::new([
        Step::Emit(TurnEvent::ToolStarted {
            name: "files.write".into(),
            title: BODY.into(),
            call: "partial".into(),
            input: json!(format!(r#"{{"path":"{PATH}","text":"{BODY}"#)),
        }),
        Step::Emit(TurnEvent::TextDelta { item: "unfinished".into(), text: BODY.into() }),
        fail(Code::Internal, BODY),
    ]))
    .await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Prepare captions.").await, "run_id");
    assert_eq!(d.until(&run, "failed").await["error"]["code"], "uncertain");
    check(&d, &chat, &run).await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_denied_host_call_without_a_receipt_or_step_still_protects_the_session() {
    let brain = Scripted::new([draft(), fail(Code::InvalidInput, BODY)]);
    brain.with_unattributed_tool_steps();
    let d = open(brain).await;
    d.ok("agents.update", json!({"id":d.lead().await["id"],"tools":["files.read"]})).await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Check available files.").await, "run_id");
    d.until(&run, "failed").await;
    assert_eq!(d.brain.last().unwrap().results[0].as_ref().unwrap_err().code, Code::Denied);
    assert_eq!(d.ok("runs.calls", json!({"id":run})).await, json!([]));
    check(&d, &chat, &run).await;
    d.k.shutdown().await;
}
