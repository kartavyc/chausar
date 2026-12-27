//! Did it work (step 5 of docs/design/computer-control.md).

mod fake;
use chausar_kernel::{Autonomy, Code};
use fake::{PID, fresh, mail};
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn the_answer_says_what_was_seen() {
    let app = mail();
    let (k, _owner, agent) = fresh(&app, Autonomy::Autonomous).await;
    // A press that changes nothing the app shows.
    let r = agent.call("computer.press", json!({"pid": PID, "ref": "a.3"})).await.unwrap();
    assert_eq!(r["seen"]["kind"], "nothing_changed", "{r}");
    // Filling a field: the field is read back.
    let r = agent
        .call("computer.set_value", json!({"pid": PID, "ref": "a.0", "text": "asha@example.com"}))
        .await
        .unwrap();
    assert_eq!(r["seen"]["kind"], "done", "{r}");
    assert!(r["seen"]["what"].as_str().unwrap().contains("holds the text"));
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn text_the_field_holds_is_not_typed_twice() {
    let app = mail();
    app.0.lock().unwrap().focus = Some("a.1".into());
    let (k, _owner, agent) = fresh(&app, Autonomy::Autonomous).await;
    let r = agent.call("computer.type", json!({"pid": PID, "text": "Hello Asha"})).await.unwrap();
    assert_eq!(r["seen"]["kind"], "done", "{r}");
    let e = agent.call("computer.type", json!({"pid": PID, "text": "Hello Asha"})).await.unwrap_err();
    assert_eq!(e.code, Code::NotAllowedNow, "{e:?}");
    assert_eq!(app.did().iter().filter(|d| d.starts_with("type")).count(), 1);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_action_a_fourth_time_in_a_row_is_not_done() {
    let app = mail();
    let (k, _owner, agent) = fresh(&app, Autonomy::Autonomous).await;
    for _ in 0..3 {
        agent.call("computer.press", json!({"pid": PID, "ref": "a.3"})).await.unwrap();
    }
    let e = agent.call("computer.press", json!({"pid": PID, "ref": "a.3"})).await.unwrap_err();
    assert_eq!(e.code, Code::NotAllowedNow);
    assert!(e.message.contains("four times"), "{e:?}");
    assert_eq!(app.did().len(), 3);
    k.shutdown().await;
}
