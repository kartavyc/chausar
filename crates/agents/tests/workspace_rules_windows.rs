#![cfg(windows)]

mod common;

use chausar_kernel::{Actor, Code};
use chausar_providers::testkit::{Scripted, answer};
use common::Desk;
use serde_json::json;

#[tokio::test]
async fn windows_drafts_need_the_owner_and_both_reviewed_revisions_after_restart() {
    let desk = Desk::new(Scripted::replying(|_| vec![answer("Okay")])).await;
    let id = desk.agent("Print room").await;
    let ws = desk.owner().workspace().unwrap().to_owned();
    let read = "agents.workspace_rules";
    let save = "agents.save_workspace_rules";
    let apply = "agents.apply_workspace_rules";
    let initial = desk.ok(read, json!({"id":id})).await;
    assert_eq!(initial["exists"], false);
    let draft = json!({"id":id, "expected":initial["revision"], "text":"Check paper.\r\nCheck ink."});
    let saved = desk.ok(save, draft.clone()).await;
    let reviewed = json!({"id":id,"expected":saved["revision"],"expected_instructions":""});
    let edit = json!({"id":id,"expected":saved["revision"],"text":"Agent edit."});
    for (op, input) in [(read, json!({"id":id})), (save, edit), (apply, reviewed.clone())] {
        assert!(desk.k.ctx(Actor::system("scheduler"), Some(&ws)).call(op, input.clone()).await.is_err());
        for level in ["suggest", "prepare", "within_limits", "autonomous"] {
            desk.ok("agents.update", json!({"id":id,"autonomy":level})).await;
            let agent = Actor::Agent { agent_id: id.clone(), run_id: "run_fixture".into() };
            assert!(desk.k.ctx(agent, Some(&ws)).call(op, input.clone()).await.is_err());
        }
    }
    let desk = desk.restart().await;
    assert_eq!(desk.ok(read, json!({"id":id})).await, saved);
    assert_eq!(desk.ok("agents.get", json!({"id":id})).await["instructions"], "");
    assert_eq!(desk.call(save, draft).await.unwrap_err().code, Code::Conflict);
    desk.ok("agents.update", json!({"id":id, "instructions":"Newer profile."})).await;
    assert_eq!(desk.call(apply, reviewed.clone()).await.unwrap_err().code, Code::Conflict);
    let mut current = reviewed;
    current["expected_instructions"] = json!("Newer profile.");
    assert_eq!(desk.ok(apply, current.clone()).await["instructions"], saved["text"]);
    desk.ok(save, json!({"id":id,"expected":saved["revision"],"text":"Later."})).await;
    current["expected_instructions"] = saved["text"].clone();
    assert_eq!(desk.call(apply, current).await.unwrap_err().code, Code::Conflict);
    assert_eq!(desk.ok("agents.get", json!({"id":id})).await["instructions"], saved["text"]);
}
