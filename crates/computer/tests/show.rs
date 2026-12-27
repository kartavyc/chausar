//! Show me (step 9 of docs/design/computer-control.md): point at a control without pressing it.

mod fake;
use chausar_kernel::Autonomy;
use fake::{PID, fresh, mail};
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn pointing_presses_nothing_and_tells_the_screen() {
    let app = mail();
    let (k, _owner, agent) = fresh(&app, Autonomy::Prepare).await;
    let mut rx = k.signals();
    let r = agent
        .call("computer.show", json!({"pid": PID, "ref": "a.2", "note": "This sends the message."}))
        .await
        .unwrap();
    assert_eq!(r["name"], "Send");
    assert_eq!(r["role"], "Button");
    assert!(app.did().is_empty(), "{:?}", app.did());
    let mut seen = false;
    while let Ok(s) = rx.try_recv() {
        if s.kind == "show" {
            seen = true;
        }
    }
    assert!(seen, "the Computer screen is told");
    // A control that is not what was listed is not pointed at.
    app.0.lock().unwrap().nodes[3].frame = Some([300.0, 300.0, 60.0, 30.0]);
    assert!(agent.call("computer.show", json!({"pid": PID, "ref": "a.2"})).await.is_err());
    k.shutdown().await;
}
