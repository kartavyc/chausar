//! Lists an agent can use, and menus as commands (step 3 of docs/design/computer-control.md).

mod fake;
use chausar_kernel::{Autonomy, Code};
use fake::{PID, fresh, mail};
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn the_list_is_short_ordered_and_can_be_narrowed() {
    let app = mail();
    let (k, _owner, agent) = fresh(&app, Autonomy::Autonomous).await;
    let r = agent.call("computer.tree", json!({"pid": PID})).await.unwrap();
    let controls = r["controls"].as_array().unwrap();
    assert!(controls.iter().all(|c| c["role"] != "Window"), "{r}");
    assert!(!r.to_string().contains("hunter2"));
    assert_eq!(r["left_out"], 0);
    let r = agent.call("computer.tree", json!({"pid": PID, "find": "send"})).await.unwrap();
    let names: Vec<&str> =
        r["controls"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Send"], "{r}");
    let r = agent.call("computer.tree", json!({"pid": PID, "max": 2})).await.unwrap();
    assert_eq!(r["controls"].as_array().unwrap().len(), 2);
    assert!(r["left_out"].as_u64().unwrap() > 0);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn menus_are_read_as_commands_and_chosen_by_name() {
    let app = mail();
    let (k, _owner, agent) = fresh(&app, Autonomy::Prepare).await;
    let r = agent.call("computer.menus", json!({"pid": PID})).await.unwrap();
    let paths: Vec<&str> =
        r["commands"].as_array().unwrap().iter().map(|c| c["path"].as_str().unwrap()).collect();
    assert!(paths.contains(&"File > Export as PDF…"), "{r}");
    assert!(!paths.iter().any(|p| p.starts_with("Apple")), "the Apple menu is not offered");
    // A harmless one is chosen; one that sends is asked.
    agent.call("computer.press", json!({"pid": PID, "path": "View > Show Sidebar"})).await.unwrap();
    assert_eq!(app.did(), ["menu View > Show Sidebar"]);
    let e = agent.call("computer.press", json!({"pid": PID, "path": "Message > Send"})).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    assert_eq!(app.did().len(), 1);
    k.shutdown().await;
}
