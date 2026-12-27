//! Keys that do things (step 1 of docs/design/computer-control.md): every key is judged by what it
//! would do in the app, and what does something is asked or refused before anything is pressed.

mod fake;
use chausar_kernel::{Autonomy, Code, testkit};
use fake::{PID, fresh, mail};
use serde_json::{Value, json};

fn approval(e: &chausar_kernel::Error) -> String {
    e.data.as_ref().and_then(|d| d["approval_id"].as_str()).unwrap_or_default().to_string()
}
fn said(q: &Value) -> String {
    q["facts"]["shown"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| format!("{}: {}\n", s["label"], s["text"]))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn chords_that_reach_the_system_are_never_pressed_by_anybody() {
    let app = mail();
    app.focus("a.1");
    let (k, owner, agent) = fresh(&app, Autonomy::Autonomous).await;
    for key in
        ["ctrl+cmd+q", "cmd+shift+q", "cmd+alt+escape", "cmd+space", "cmd+tab", "cmd+shift+4", "ctrl+right"]
    {
        for who in [&owner, &agent] {
            let e = who.call("computer.key", json!({"pid": PID, "key": key})).await.unwrap_err();
            assert_eq!(e.code, Code::Denied, "{key}: {e:?}");
        }
    }
    // A menu command with such keys is the owner's too, and so is the Apple menu.
    let e = agent.call("computer.key", json!({"pid": PID, "key": "ctrl+cmd+q"})).await.unwrap_err();
    assert_eq!(e.code, Code::Denied);
    assert!(app.did().is_empty(), "{:?}", app.did());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn keys_that_do_things_are_asked_and_name_the_keys_and_the_app() {
    let app = mail();
    let (k, owner, agent) = fresh(&app, Autonomy::Prepare).await;
    // Space on a focused Send button is a press of Send.
    app.focus("a.2");
    let e = agent.call("computer.key", json!({"pid": PID, "key": "space"})).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    // Command+Shift+D in a message is what the menu says: Message > Send.
    app.focus("a.1");
    let e = agent.call("computer.key", json!({"pid": PID, "key": "cmd+shift+d"})).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired);
    let q = owner.call("approvals.get", json!({"id": approval(&e)})).await.unwrap();
    let s = said(&q);
    assert!(
        s.contains("Command+Shift+D") && s.contains("Fixture Mail") && s.contains("Message > Send"),
        "{s}"
    );
    assert!(q["facts"]["summary"].as_str().unwrap().contains("Command+Shift+D"), "{q}");
    // A shortcut the menu does not explain still asks; a kind name never makes one free.
    for key in ["cmd+s", "cmd+q", "cmd+k", "f5"] {
        let e = agent.call("computer.key", json!({"pid": PID, "key": key})).await.unwrap_err();
        assert_eq!(e.code, Code::ApprovalRequired, "{key}");
    }
    // Deleting outside a text field is deleting.
    app.focus("a.3");
    let e = agent.call("computer.key", json!({"pid": PID, "key": "cmd+delete"})).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired);
    let q = owner.call("approvals.get", json!({"id": approval(&e)})).await.unwrap();
    assert_eq!(q["tool"], "computer.delete", "{q}");
    // Typing letters where no text field has the keyboard can work shortcuts.
    let e = agent.call("computer.type", json!({"pid": PID, "text": "e"})).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired);
    assert!(app.did().is_empty(), "{:?}", app.did());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn moving_and_editing_in_a_field_is_free() {
    let app = mail();
    app.focus("a.1");
    let (k, _owner, agent) = fresh(&app, Autonomy::Prepare).await;
    for key in [
        "left",
        "shift+right",
        "tab",
        "escape",
        "end",
        "delete",
        "cmd+a",
        "cmd+c",
        "cmd+x",
        "cmd+z",
        "cmd+f",
        "a",
    ] {
        agent
            .call("computer.key", json!({"pid": PID, "key": key}))
            .await
            .unwrap_or_else(|e| panic!("{key}: {e:?}"));
    }
    agent.call("computer.type", json!({"pid": PID, "text": "hello"})).await.unwrap();
    // A paste of plain text is free; one with a line break asks; one that cannot be read asks.
    app.0.lock().unwrap().clip = Some("plain words".into());
    agent.call("computer.key", json!({"pid": PID, "key": "cmd+v"})).await.unwrap();
    app.0.lock().unwrap().clip = Some("hi\nthere".into());
    let e = agent.call("computer.key", json!({"pid": PID, "key": "cmd+v"})).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "a pasted line break can send");
    app.0.lock().unwrap().clip = None;
    let e = agent.call("computer.key", json!({"pid": PID, "key": "cmd+v"})).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired);
    let pasted = app.did().iter().filter(|d| d.as_str() == "key cmd+v").count();
    assert_eq!(pasted, 1);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn secrets_tabs_and_held_keys_are_not_typed() {
    let app = mail();
    let (k, owner, agent) = fresh(&app, Autonomy::Autonomous).await;
    app.focus("a.5");
    for who in [&owner, &agent] {
        let e = who.call("computer.type", json!({"pid": PID, "text": "hunter2"})).await.unwrap_err();
        assert_eq!(e.code, Code::Denied, "a password field");
        let e =
            who.call("computer.set_value", json!({"pid": PID, "ref": "a.5", "text": "x"})).await.unwrap_err();
        assert_eq!(e.code, Code::Denied);
    }
    app.focus("a.1");
    let e = agent
        .call("computer.type", json!({"pid": PID, "text": "card 4111 1111 1111 1111"}))
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::Denied, "a card number");
    let e = agent.call("computer.type", json!({"pid": PID, "text": "a\tb"})).await.unwrap_err();
    assert_eq!(e.code, Code::InvalidInput, "a tab moves to another control mid-text");
    assert!(e.message.contains("one field at a time"), "{e:?}");
    let e = agent.call("computer.type", json!({"pid": PID, "text": "a\u{1b}b"})).await.unwrap_err();
    assert_eq!(e.code, Code::InvalidInput);
    app.0.lock().unwrap().held = true;
    let e = agent.call("computer.type", json!({"pid": PID, "text": "q"})).await.unwrap_err();
    assert_eq!(e.code, Code::NotAllowedNow, "the owner holds Command: q would quit");
    assert!(app.did().is_empty(), "{:?}", app.did());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn right_clicks_double_clicks_values_and_launching_do_only_what_they_say() {
    let app = mail();
    let (k, owner, agent) = fresh(&app, Autonomy::Prepare).await;
    // A right click by ref opens the control's menu; it never presses it.
    agent.call("computer.click", json!({"pid": PID, "ref": "a.2", "right": true})).await.unwrap();
    assert_eq!(app.did(), ["show menu a.2"]);
    // A double click opens what is under it: asked.
    let e = agent
        .call("computer.click", json!({"pid": PID, "x": 50.0, "y": 210.0, "double": true}))
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired);
    // A value goes only into a text field.
    let e =
        agent.call("computer.set_value", json!({"pid": PID, "ref": "a.4", "text": "1"})).await.unwrap_err();
    assert_eq!(e.code, Code::InvalidInput, "a tick box is not filled in");
    // Only an app is opened: never a document or an address.
    for what in [
        "https://example.test/pay",
        "/tmp/invoice.pdf",
        "file:///etc/hosts",
        "-a",
        "/Applications/../tmp/x.app",
    ] {
        owner.call("computer.allow_app", json!({"app": what, "name": "X", "allowed": true})).await.unwrap();
        let e = agent.call("computer.launch", json!({"app": what})).await.unwrap_err();
        assert_eq!(e.code, Code::InvalidInput, "{what}");
    }
    // Handed to the owner, nothing is opened either.
    agent.call("computer.hand_over", json!({"reason": "sign in"})).await.unwrap();
    let e = agent.call("computer.launch", json!({"app": "dev.example.fixture"})).await.unwrap_err();
    assert_eq!(e.code, Code::NotAllowedNow);
    assert_eq!(app.did(), ["show menu a.2"]);
    let _ = testkit::owner(&k);
    k.shutdown().await;
}
