#[path = "common/acp_permission.rs"]
mod acp_permission;
mod common;

use acp_permission::{COMMAND_MARKER, DECLINED_REPLY, EDIT_MARKER, HELPER_MARKER, OBSERVED_COMMAND};
use chausar_providers::testkit::{PROVIDER, Scripted};
use chausar_providers::{PrivateDir, ProviderHub};
use common::{Desk, text};
use serde_json::json;
use std::time::Duration;
use tokio::sync::broadcast::error::TryRecvError;

#[tokio::test(flavor = "multi_thread")]
async fn declined_native_announcements_stay_out_of_chat_and_live_signals() {
    let place = PrivateDir::new().unwrap();
    let hub = ProviderHub::empty();
    hub.add(PROVIDER, "Fixture ACP", acp_permission::runtime("declined-tools", &place));
    let d = Desk::on(hub, Scripted::new([])).await;
    let lead = d.lead().await;
    d.ok("agents.update", json!({"id":lead["id"],"autonomy":"suggest"})).await;
    let chat = d.chat().await;
    let mut committed = d.k.db().watch();
    let mut live = d.k.signals();
    let run = text(&d.say(&chat, "Review the sample requests.").await, "run_id");

    let requests = [
        (COMMAND_MARKER, "command", false),
        (EDIT_MARKER, "change", false),
        (HELPER_MARKER, "unknown", false),
        (OBSERVED_COMMAND, "command", true),
    ];
    let mut answered = 0;
    let mut dispatched = 0;
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let event = committed.recv().await.expect("committed events stayed available");
            if event.topic == "approvals" && event.kind == "created" && event.data["tool"] == "runs.own_tool"
            {
                let &(marker, kind, approve) = requests.get(answered).expect("unexpected tool approval");
                let approval = d.ok("approvals.get", json!({"id":event.entity_id})).await;
                assert_eq!(approval["state"], "pending");
                assert_eq!(approval["input"]["run_id"], run);
                assert_eq!(approval["input"]["act"]["kind"], kind);
                assert!(text(&approval, "summary").contains(marker), "{approval}");
                let result = d
                    .ok(
                        "approvals.answer",
                        json!({"id":approval["id"],"seen":approval["facts"]["bound"],"approve":approve}),
                    )
                    .await;
                assert_eq!(result["state"], if approve { "approved" } else { "declined" });
                answered += 1;
            } else if event.topic == "runs" && event.entity_id == run {
                if event.kind == "native_action_dispatching" {
                    assert_eq!(answered, requests.len(), "a declined tool must never be dispatched");
                    dispatched += 1;
                }
                if event.kind == "state"
                    && matches!(
                        event.data["to"].as_str(),
                        Some("done" | "failed" | "stopped" | "over_budget")
                    )
                {
                    break;
                }
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("run did not finish after {answered} of {} tool decisions", requests.len()));

    let completed = d.run(&run).await;
    assert_eq!(completed["state"], "done", "{completed}");
    assert_eq!(completed["result"], DECLINED_REPLY);
    assert_eq!(answered, requests.len());
    assert_eq!(dispatched, 1, "only the approved tool can be dispatched");
    let assert_hidden = |surface: &str| {
        for marker in [COMMAND_MARKER, EDIT_MARKER, HELPER_MARKER, "provider_helper"] {
            assert!(!surface.contains(marker), "{surface}");
        }
    };
    let messages = d.ok("messages.list", json!({"conversation_id":chat})).await;
    assert_hidden(&messages.to_string());
    let tools: Vec<_> = messages
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|message| message["parts"].as_array().unwrap())
        .filter(|part| part["type"] == "tool")
        .collect();
    let [tool] = tools.as_slice() else { panic!("expected only the approved tool: {messages}") };
    assert_eq!(tool["title"], OBSERVED_COMMAND);
    assert_eq!(tool["state"], "done");
    let mut observed = false;
    loop {
        match live.try_recv() {
            Ok(event) if event.channel == chat || event.channel == run => {
                assert_hidden(&event.data.to_string());
                observed |= event.kind == "run" && event.data["step"] == OBSERVED_COMMAND;
            }
            Ok(_) => {}
            Err(TryRecvError::Empty) => break,
            Err(err) => panic!("could not check live signals: {err}"),
        }
    }
    assert!(observed, "the approved execute observation must reach the live feed");
    d.k.shutdown().await;
}
