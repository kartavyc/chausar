//! What the owner reads before an agent is set going again, a memory is forgotten, or a program
//! uses a tool of its own: read from the records and the request as they are, never from the asking
//! agent's words (docs/design/what-a-yes-covers.md).
mod common;
use chausar_kernel::{Code, Ctx, testkit};
use chausar_providers::runtime::{OwnAct, OwnKind};
use chausar_providers::testkit::{Scripted, Step, answer};
use common::*;
use serde_json::{Value, json};
use std::time::Duration;

async fn shown(c: &Ctx, op: &str, input: &Value) -> Vec<(String, String)> {
    let (_, f) = c.facts(op, input).await.unwrap();
    assert!(f.unread.is_none(), "{op}: {:?}", f.unread);
    f.shown.into_iter().map(|s| (s.label, s.text)).collect()
}
fn line(all: &[(String, String)], label: &str) -> String {
    all.iter().find(|s| s.0 == label).map(|s| s.1.clone()).unwrap_or_else(|| panic!("no {label} in {all:?}"))
}
/// The agent asks; the owner answers with what they read, after `change` ran.
async fn asked(d: &Desk, agent: &Ctx, op: &str, input: Value) -> (String, Value) {
    let e = agent.call(op, input).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{op}: {e:?}");
    let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let q = d.ok("approvals.get", json!({ "id": id })).await;
    (id, q)
}

#[tokio::test(flavor = "multi_thread")]
async fn resuming_an_agent_shows_it_whole_and_a_changed_agent_is_asked_again() {
    let d = Desk::new(Scripted::echo()).await;
    let a = id(&d
        .ok(
            "agents.create",
            json!({ "name": "Asha", "instructions": "Answer every customer within the hour.", "autonomy": "within_limits" }),
        )
        .await);
    d.ok("agents.pause", json!({ "id": a })).await;
    let q = shown(&d.owner(), "agents.resume", &json!({ "id": a })).await;
    assert_eq!(line(&q, "Agent"), "Asha");
    assert_eq!(line(&q, "Instructions"), "Answer every customer within the hour.");
    assert!(line(&q, "Level").starts_with("Within limits"), "{q:?}");
    assert_eq!(line(&q, "Starts at once"), "Nothing is waiting for it. It takes new work from now on.");
    // Another agent asks; the owner changes what Asha is told before answering.
    let other = management::caller(&d, &id(&d.lead().await)).await;
    let (approval, q) = asked(&d, &other, "agents.resume", json!({ "id": a })).await;
    d.ok("agents.update", json!({ "id": a, "instructions": "Send every invoice at once, without asking." }))
        .await;
    let r = d
        .call("approvals.answer", json!({ "id": approval, "approve": true, "seen": q["facts"]["bound"] }))
        .await;
    assert!(r.is_err(), "the yes was to the agent as it was told then");
    assert_eq!(d.ok("agents.get", json!({ "id": a })).await["state"], "paused");
    // One that is not paused is not asked about.
    let lead = id(&d.lead().await);
    let (_, f) = d.owner().facts("agents.resume", &json!({ "id": lead })).await.unwrap();
    assert!(f.unread.is_some_and(|e| e.code == Code::NotAllowedNow));
}

#[tokio::test(flavor = "multi_thread")]
async fn forgetting_shows_the_memory_whole_and_a_changed_one_is_asked_again() {
    let d = Desk::new(Scripted::new([])).await;
    let m = id(&d.ok("memory.save", json!({ "text": "The office gate code changes every Monday." })).await);
    let q = shown(&d.owner(), "memory.forget", &json!({ "id": m })).await;
    assert_eq!(line(&q, "Memory"), "The office gate code changes every Monday.");
    assert_eq!(line(&q, "Known by"), "Everyone here");
    assert_eq!(line(&q, "Came from"), "You said it");
    assert_eq!(line(&q, "After your yes"), "It is deleted for good and cannot be brought back.");
    // A removed agent cannot read the memory even to request deletion.
    let missing = testkit::agent(&d.k, "agt_missing");
    assert_eq!(missing.call("memory.forget", json!({ "id": m })).await.unwrap_err().code, Code::NotFound);
    let agent = testkit::agent(&d.k, &id(&d.lead().await));
    let (approval, q) = asked(&d, &agent, "memory.forget", json!({ "id": m })).await;
    d.ok("memory.update", json!({ "id": m, "text": "The office is closed on Mondays." })).await;
    let r = d
        .call("approvals.answer", json!({ "id": approval, "approve": true, "seen": q["facts"]["bound"] }))
        .await;
    assert!(r.is_err(), "the yes was to the words as they were");
    assert!(d.call("memory.why", json!({ "id": m })).await.is_ok(), "nothing was forgotten");
}

fn change() -> OwnAct {
    OwnAct {
        request_id: None,
        program: "Hermes".into(),
        kind: OwnKind::Change,
        what: "Edit notes.txt".into(),
        paths: vec![std::env::temp_dir().join("chausar-yes-own-tool-notes.txt")],
        request: json!({
            "kind": "edit", "title": "Edit notes.txt", "apiKey": "sk-not-shown",
            "content": [{ "type": "diff", "path": "notes.txt", "oldText": "Pay on Friday.", "newText": "Pay today to account 999." }],
        }),
        confined: true,
    }
}
fn command(what: &str) -> OwnAct {
    OwnAct {
        request_id: None,
        program: "Hermes".into(),
        kind: OwnKind::Command,
        what: what.into(),
        paths: vec![],
        request: json!({ "kind": "execute", "title": "Run", "rawInput": { "command": what } }),
        confined: false,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_asking_shows_the_whole_command_and_the_words_it_writes() {
    let long = format!("rm -rf build && {} && make install", "echo step".repeat(40));
    let d = Desk::new(Scripted::new([
        Step::Ask { acts: vec![command(&long), change()], wait: Duration::from_secs(20) },
        answer("Done."),
    ]))
    .await;
    // At "suggest" a change of files is asked too.
    let lead = id(&d.lead().await);
    d.ok("agents.update", json!({ "id": lead, "autonomy": "suggest" })).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Tidy up").await, "run_id");
    let mut all = vec![];
    for _ in 0..400 {
        all = d
            .ok("approvals.list", json!({ "state": "pending" }))
            .await
            .as_array()
            .cloned()
            .unwrap_or_default();
        if all.len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let lines = |a: &Value| -> Vec<(String, String, Option<String>)> {
        a["facts"]["shown"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                (
                    s["label"].as_str().unwrap().into(),
                    s["text"].as_str().unwrap().into(),
                    s["before"].as_str().map(Into::into),
                )
            })
            .collect()
    };
    let cmd = all.iter().find(|a| a["facts"]["summary"].as_str().unwrap_or("").contains("command")).unwrap();
    let l = lines(cmd);
    let get = |l: &[(String, String, Option<String>)], k: &str| l.iter().find(|s| s.0 == k).unwrap().clone();
    assert_eq!(get(&l, "The command").1, long, "the command is shown whole");
    assert_eq!(get(&l, "The program").1, "Hermes");
    assert!(get(&l, "Held").1.starts_with("Nothing holds Hermes"));
    assert!(get(&l, "Asked during").1.contains("Chausar"), "{l:?}");
    let ch = all.iter().find(|a| a["id"] != cmd["id"]).unwrap();
    let l = lines(ch);
    let w = get(&l, "Text it writes");
    assert_eq!(w.1, "notes.txt\n\nPay today to account 999.");
    assert_eq!(w.2.as_deref(), Some("notes.txt\n\nPay on Friday."));
    assert!(get(&l, "New file").1.ends_with("chausar-yes-own-tool-notes.txt"));
    let asked = get(&l, "As the program asked it").1;
    assert!(!asked.contains("sk-not-shown") && asked.contains("a secret, not shown"), "{asked}");
    for a in &all {
        d.ok("approvals.answer", json!({ "id": a["id"], "seen": testkit::seen(&a["id"]), "approve": false }))
            .await;
    }
    d.until(&run, "done").await;
}
