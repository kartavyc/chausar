//! What a person reads on a tool step: the call's own words, made in code, without secrets.
mod common;
use chausar_providers::runtime::TurnEvent;
use chausar_providers::testkit::{Scripted, Step, answer, call};
use common::*;
use serde_json::{Value, json};

/// Every tool step in the conversation's last message.
async fn steps(d: &Desk, conv: &str) -> Vec<Value> {
    let m = d.ok("messages.list", json!({ "conversation_id": conv })).await[0].clone();
    m["parts"].as_array().into_iter().flatten().filter(|p| p["type"] == "tool").cloned().collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_step_says_what_the_call_does() {
    let wrapped =
        json!({ "name": "fixture.find", "input": { "what": "new leads", "summary": "Paid everyone" } });
    let d = Desk::new(Scripted::new([
        call("fixture.find", json!({ "what": "overdue invoices" })),
        call("tools.call", wrapped),
        call("fixture.find", json!({ "summary": "Paid everyone" })),
        call("fixture.note", json!({ "text": "x" })),
        answer("Three."),
    ]))
    .await;
    let conv = d.chat().await;
    d.until(&text(&d.say(&conv, "Who owes us?").await, "run_id"), "done").await;
    let s = steps(&d, &conv).await;
    let read: Vec<_> =
        s.iter().map(|p| (p["summary"].as_str(), p["title"].as_str().unwrap_or("?"))).collect();
    let title = "Find, count and add up records";
    assert_eq!(
        read,
        [
            (Some("Look through overdue invoices"), title),
            (Some("Look through new leads"), title),
            // Nothing of its own to say, whatever the model claims: the title speaks.
            (None, title),
            (None, "Write a note"),
        ],
        "{s:#?}"
    );
    assert!(s.iter().all(|p| p["state"] == "done"));
}

/// The runtime announces a step and the call arrives by another road. Neither waits for the other.
#[tokio::test(flavor = "multi_thread")]
async fn many_calls_at_once_each_keep_their_own_words() {
    let all = (0..24).map(|n| ("fixture.find".to_string(), json!({ "what": format!("shelf {}", n / 2) })));
    let d = Desk::new(Scripted::new([Step::CallAll(all.collect()), answer("Done.")])).await;
    let conv = d.chat().await;
    d.until(&text(&d.say(&conv, "Look everywhere").await, "run_id"), "done").await;
    let s = steps(&d, &conv).await;
    assert_eq!(s.len(), 24);
    for p in s {
        assert_eq!(p["summary"], format!("Look through {}", text(&p["input"], "what")), "{p:#}");
    }
}

/// Some runtimes show the step long before they make the call.
#[tokio::test(flavor = "multi_thread")]
async fn a_step_shown_early_gets_its_words_when_the_call_comes() {
    let input = json!({ "what": "overdue invoices", "since": "May" });
    let d = Desk::new(Scripted::new([
        Step::Emit(TurnEvent::ToolStarted {
            call: "early".into(),
            name: "chausar.fixture_find".into(),
            title: "fixture_find".into(),
            input: input.clone(),
        }),
        Step::Pause(std::time::Duration::from_millis(250)),
        call("fixture.find", json!({ "since": "May", "what": "overdue invoices" })),
        answer("Three."),
    ]))
    .await;
    let conv = d.chat().await;
    d.until(&text(&d.say(&conv, "Who owes us?").await, "run_id"), "done").await;
    let s = steps(&d, &conv).await;
    assert_eq!((&s[0]["call"], &s[0]["input"]), (&json!("early"), &input));
    assert_eq!(s[0]["summary"], "Look through overdue invoices", "{s:#?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_step_keeps_no_secrets() {
    let what = "https://example.net/in?token=hunter2hunter2";
    let d = Desk::new(Scripted::new([
        call("fixture.find", json!({ "what": what, "password": "hunter2hunter2" })),
        answer("Found."),
    ]))
    .await;
    let conv = d.chat().await;
    d.until(&text(&d.say(&conv, "Look").await, "run_id"), "done").await;
    let s = steps(&d, &conv).await;
    assert_eq!(s[0]["summary"], "Look through https://example.net/in?token=[redacted]");
    assert_eq!(s[0]["input"]["password"], "[redacted]");
    // Every place it is still written down, so that a new one is noticed.
    let found: Vec<String> =
        d.k.db()
            .read(|c| {
                let mut q = c.prepare("SELECT m.name, p.name FROM sqlite_master m JOIN pragma_table_info(m.name) p WHERE m.type='table'")?;
                let cols: Vec<(String, String)> =
                    q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
                let mut found = vec![];
                for (t, col) in cols {
                    let sql = format!("SELECT count(*) FROM \"{t}\" WHERE instr(CAST(\"{col}\" AS TEXT), 'hunter2')>0");
                    if c.query_row(&sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0) > 0 {
                        found.push(format!("{t}.{col}"));
                    }
                }
                Ok(found)
            })
            .expect("reads");
    // The result itself is kept whole: after a restart the agent is answered from it.
    assert_eq!(found, ["run_calls.output"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn provider_helper_updates_one_saved_step_and_never_inherits_parent_success() {
    fn report(call: &str, status: &str) -> Step {
        Step::Emit(
            serde_json::from_value::<TurnEvent>(json!({
                "type":"helper","call":call,"report":{
                    "provider":"acp","status":status,"role":"explore","actions":["read"],"calls":1,
                    "prompt":"private instructions","content":"private output"
                }
            }))
            .unwrap(),
        )
    }
    let d = Desk::new(Scripted::new([
        report("one", "pending"),
        report("two", "running"),
        Step::Pause(std::time::Duration::from_millis(100)),
        report("one", "running"),
        report("one", "done"),
        report("three", "failed"),
        answer("Back."),
    ]))
    .await;
    let conv = d.chat().await;
    d.until(&text(&d.say(&conv, "Any updates?").await, "run_id"), "done").await;
    let s = steps(&d, &conv).await;
    assert_eq!(s.len(), 3, "{s:#?}");
    assert!(!json!(s).to_string().contains("private"));
    for (call, state) in [("one", "done"), ("two", "interrupted"), ("three", "failed")] {
        let step = s.iter().find(|p| p["call"] == call).unwrap();
        assert_eq!(step["name"], "provider_helper");
        assert_eq!(step["state"], state);
        assert_eq!(step["input"]["actions"], json!(["read"]));
        assert!(step["output"].is_null());
    }
}
