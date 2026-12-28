#[path = "common/acp_permission.rs"]
mod acp_permission;
mod common;

use acp_permission::{COMMAND_MARKER, DECLINED_REPLY, EDIT_MARKER, OBSERVED_TITLE};
use chausar_kernel::testkit;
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
    let chat = d.chat().await;
    let mut live = d.k.signals();
    let run = text(&d.say(&chat, "Review the sample requests.").await, "run_id");

    for marker in [COMMAND_MARKER, EDIT_MARKER] {
        let approval = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let pending = d.ok("approvals.list", json!({"state":"pending"})).await;
                if let Some(card) = pending.as_array().unwrap().iter().find(|a| a["tool"] == "runs.own_tool")
                {
                    break card.clone();
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("missing approval for {marker}"));
        assert!(approval.to_string().contains(marker), "{approval}");
        d.ok(
            "approvals.answer",
            json!({"id":approval["id"],"seen":testkit::seen(&approval["id"]),"approve":false}),
        )
        .await;
    }

    assert_eq!(d.until(&run, "done").await["result"], DECLINED_REPLY);
    let assert_hidden = |surface: &str| {
        for marker in [COMMAND_MARKER, EDIT_MARKER] {
            assert!(!surface.contains(marker), "{surface}");
        }
    };
    let messages = d.ok("messages.list", json!({"conversation_id":chat})).await.to_string();
    assert_hidden(&messages);
    assert!(messages.contains(OBSERVED_TITLE), "{messages}");
    let mut observed = false;
    loop {
        match live.try_recv() {
            Ok(event) if event.channel == chat || event.channel == run => {
                assert_hidden(&event.data.to_string());
                observed |= event.kind == "run" && event.data["step"] == OBSERVED_TITLE;
            }
            Ok(_) => {}
            Err(TryRecvError::Empty) => break,
            Err(err) => panic!("could not check live signals: {err}"),
        }
    }
    assert!(observed, "the unrelated execute observation must reach the live feed");
    d.k.shutdown().await;
}
