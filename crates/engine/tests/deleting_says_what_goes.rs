//! Safety finding 56: deleting a workflow, an agent or a conversation is a question a person can
//! decide from: its name, when it was last used, what stops with it, what is gone for good and
//! what stays. The yes is held to exactly what was named: one thing more or changed, and nothing
//! is deleted.

use chausar_kernel::{Ctx, Kernel, testkit};
use serde_json::{Value, json};

async fn ok(c: &Ctx, op: &str, input: Value) -> Value {
    match c.call(op, input.clone()).await {
        Ok(v) => v,
        Err(e) => panic!("{op}: {} {:?} {:?}", e.message, e.recovery, e.data),
    }
}

/// An agent asks; the question waiting for the owner.
async fn asks(k: &Kernel, a: &Ctx, op: &str, input: Value) -> Value {
    let e = a.call(op, input).await.unwrap_err();
    assert_eq!(e.code, chausar_kernel::Code::ApprovalRequired, "{op}: {}", e.message);
    let all = ok(&testkit::owner(k), "approvals.list", json!({})).await;
    all.as_array().unwrap().iter().find(|q| q["state"] == "pending" && q["tool"] == op).cloned().unwrap()
}

/// The owner says yes to what they read, and the call runs.
async fn yes(c: &Ctx, q: &Value) -> Value {
    ok(c, "approvals.answer", json!({"id": q["id"], "approve": true, "seen": q["facts"]["bound"]})).await;
    for _ in 0..250 {
        let a = ok(c, "approvals.get", json!({"id": q["id"]})).await;
        if a["state"] != "approved" {
            return a;
        }
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
    }
    panic!("still running");
}

fn read(q: &Value) -> String {
    q["facts"]["shown"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| format!("{}: {}\n", s["label"].as_str().unwrap(), s["text"].as_str().unwrap()))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_an_agent_names_what_goes_and_is_held_to_it() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let c = testkit::owner(&k);
    let lead = ok(&c, "agents.lead", json!({})).await["id"].as_str().unwrap().to_string();
    let a = testkit::agent(&k, &lead);
    let mira = ok(&c, "agents.create", json!({"name": "Mira"})).await["id"].as_str().unwrap().to_string();
    ok(
        &c,
        "conversations.create",
        json!({"title": "Notes with Mira", "agent_ids": [mira], "kind": "direct"}),
    )
    .await;
    let m = testkit::agent(&k, &mira);
    ok(&m, "memory.save", json!({"text": "Asha likes invoices on Mondays.", "private": true})).await;

    let q = asks(&k, &a, "agents.remove", json!({"id": mira})).await;
    let said = read(&q);
    assert!(said.starts_with("Agent: Mira\nLast worked: Never\n"), "{said}");
    assert!(said.contains("Gone for good: 2 items"), "{said}");
    assert!(said.contains("Notes with Mira") && said.contains("What only it remembered"), "{said}");
    assert!(said.contains("Stays: Its folder of files"), "{said}");
    assert!(!said.contains("agent wrote"), "still the plain input: {said}");

    // It remembers one thing more after the question: that yes deletes nothing.
    ok(&m, "memory.save", json!({"text": "Asha's accountant is Ravi Kumar.", "private": true})).await;
    let _ = c
        .call("approvals.answer", json!({"id": q["id"], "approve": true, "seen": q["facts"]["bound"]}))
        .await;
    for _ in 0..50 {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    ok(&c, "agents.get", json!({"id": mira})).await;

    // Asked again, with what it holds now: the yes deletes it, and its conversation.
    let q = asks(&k, &a, "agents.remove", json!({"id": mira})).await;
    assert!(read(&q).contains("2 memories"), "{}", read(&q));
    let done = yes(&c, &q).await;
    assert_eq!(done["state"], "done", "{done:#}");
    assert!(c.call("agents.get", json!({"id": mira})).await.is_err());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_a_conversation_or_a_workflow_says_what_goes() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let c = testkit::owner(&k);
    let lead = ok(&c, "agents.lead", json!({})).await["id"].as_str().unwrap().to_string();
    let a = testkit::agent(&k, &lead);

    let conv = ok(&c, "conversations.create", json!({"title": "Plans for March"})).await["id"].clone();
    let q = asks(&k, &a, "conversations.remove", json!({"id": conv})).await;
    let said = read(&q);
    assert!(said.starts_with("Conversation: Plans for March\nLast used: "), "{said}");
    assert!(said.contains("Gone for good: 1 item") && said.contains("everything said in it"), "{said}");
    assert_eq!(yes(&c, &q).await["state"], "done");
    assert!(c.call("conversations.get", json!({"id": conv})).await.is_err());

    let w = ok(&c, "workflows.save", json!({"title": "Weekly tidy"})).await;
    let id = w["id"].clone();
    ok(&c, "workflows.archive", json!({"id": id})).await;
    let q = asks(&k, &a, "workflows.remove", json!({"id": id})).await;
    let said = read(&q);
    assert!(said.starts_with("Workflow: Weekly tidy\nLast ran: Never\n"), "{said}");
    assert!(said.contains("Gone for good: 1 item") && said.contains("saved versions"), "{said}");
    assert!(said.contains("Stays: Its 0 runs stay in the history."), "{said}");
    assert_eq!(yes(&c, &q).await["state"], "done");
    assert!(c.call("workflows.get", json!({"id": id})).await.is_err());
    k.shutdown().await;
}
