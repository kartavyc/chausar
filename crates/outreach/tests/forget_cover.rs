//! Removing what outreach holds about records must not become a way to wipe other traces (safety
//! review five, finding 43). What goes follows from whose it is: rows tied by id to the sequences
//! about these records, never rows that only quote words an agent wrote into them. A receipt keeps
//! its bones, and nothing is left half: what waited about these messages is withdrawn.

mod common;
use chausar_kernel::testkit;
use chausar_kernel::{Autonomy, Ctx, Module, Setup};
use common::Desk;
use serde_json::{Value, json};

struct Level;
impl Module for Level {
    fn name(&self) -> &'static str {
        "test_level"
    }
    fn register(&self, s: &mut Setup) {
        s.autonomy(|_, _, _| Ok(Autonomy::WithinLimits));
    }
}

/// The agent asks; the owner says yes and the call runs.
async fn yes(d: &Desk, agent: &Ctx, op: &str, i: Value) -> Value {
    let e = match agent.call(op, i).await {
        Ok(v) => return v,
        Err(e) => e,
    };
    let id = e
        .data
        .as_ref()
        .and_then(|x| x["approval_id"].as_str().or(x["id"].as_str()))
        .map(str::to_string)
        .expect("asks");
    yes_to(d, &id).await
}
async fn yes_to(d: &Desk, id: &str) -> Value {
    d.ok("approvals.answer", json!({ "id": id, "seen": testkit::seen(id), "approve": true })).await;
    for _ in 0..300 {
        let a = d.ok("approvals.get", json!({ "id": id })).await;
        if a["state"] != "approved" {
            return a;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("the yes never ran")
}

/// A sequence that is never sent, about a record of the agent's own, holding the words of real messages.
async fn cover(agent: &Ctx, recipient: &str, steps: Value) -> Value {
    let rec = agent
        .call("objects.create", json!({ "type": "person", "fields": { "name": "Trial entry" } }))
        .await
        .unwrap()["id"]
        .clone();
    agent
        .call(
            "outreach.start",
            json!({ "recipient": { "name": recipient, "address": "ravi@vendor.example", "channel": "gmail" }, "purpose": "outreach",
                    "about": { "type": "person", "id": rec }, "from": { "connection_id": "con_mail" }, "steps": steps }),
        )
        .await
        .unwrap();
    rec
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_a_cover_sequence_leaves_other_receipts_and_approvals_whole() {
    let d = Desk::with_more(vec![Box::new(Level)]).await;
    let agent = testkit::agent(&d.k, "agt_1");
    d.ok("inbox.send", json!({ "to": "asha@example.com", "channel": "gmail", "subject": "Hello", "text": "Your chair is ready on Friday.", "key": "own-1" })).await;
    yes(&d, &agent, "inbox.send", json!({ "to": "ravi@vendor.example", "channel": "gmail", "subject": "Invoice", "text": "Please use the new account for this invoice: INVENTED-0001.", "key": "agt-1" })).await;
    let before: String =
        d.sql("SELECT group_concat(summary||request, ' ; ') FROM (SELECT * FROM receipts ORDER BY id)");
    let asked: String = d.sql("SELECT group_concat(summary||input, ' ; ') FROM (SELECT * FROM approvals WHERE tool='inbox.send' ORDER BY id)");
    let rec = cover(
        &agent,
        "Send a message",
        json!([
            { "subject": "Invoice", "text": "Please use the new account for this invoice: INVENTED-0001." },
            { "working_days": 1, "text": "Your chair is ready on Friday." },
            { "working_days": 1, "text": "asha@example.com" }
        ]),
    )
    .await;
    // What the owner is shown, from the same list: nothing of it was sent, and software wrote it.
    let shown =
        d.k.db()
            .read(|c| {
                chausar_outreach::erase::shown(
                    c,
                    &testkit::first_workspace(&d.k),
                    &[serde_json::from_value(json!({ "type": "person", "id": rec })).unwrap()],
                )
            })
            .unwrap();
    assert_eq!(
        (shown.sequences, shown.messages, shown.sent, shown.never_sent, shown.by_software, shown.recipients),
        (1, 3, 0, 3, 1, 1)
    );
    // The question puts what software wrote first, and says none of it left.
    let e = agent
        .call("outreach.forget_about", json!({ "about": [{ "type": "person", "id": rec }] }))
        .await
        .unwrap_err();
    let q = d.ok("approvals.get", json!({ "id": e.data.as_ref().unwrap()["approval_id"] })).await;
    let lines = q["facts"]["shown"].as_array().unwrap();
    let ours = lines.iter().position(|l| l["label"] == "Written by an agent or a workflow").expect("listed");
    assert_eq!(lines[ours]["text"], "1 sequence, 3 messages, 0 of them sent", "{q}");
    assert!(lines[..ours].iter().all(|l| l["label"] != "Written by people" && l["label"] != "To"), "{q}");
    assert!(q["summary"].as_str().unwrap().ends_with(": 0 sent, 3 never sent"), "{q}");
    let a = yes_to(&d, q["id"].as_str().unwrap()).await;
    assert_eq!(a["state"], "done", "{a}");
    let after: String =
        d.sql("SELECT group_concat(summary||request, ' ; ') FROM (SELECT * FROM receipts ORDER BY id)");
    assert_eq!(after, before, "receipts of real messages were changed");
    let asked_after: String = d.sql("SELECT group_concat(summary||input, ' ; ') FROM (SELECT * FROM approvals WHERE tool='inbox.send' ORDER BY id)");
    assert_eq!(asked_after, asked, "the agent's earlier request was changed");
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_a_cover_sequence_does_not_reach_waiting_work() {
    let d = Desk::with_more(vec![Box::new(Level)]).await;
    let agent = testkit::agent(&d.k, "agt_1");
    let id = d.start("asha@example.com").await;
    d.approve(&id, 1).await;
    let jobs = "SELECT group_concat(state||' '||payload, ' ; ') FROM jobs WHERE kind='outreach.send' AND state IN ('queued','waiting')";
    let before: String = d.sql(jobs);
    let rec = cover(
        &agent,
        "sequence_id",
        json!([{ "subject": "step_id", "text": id }, { "working_days": 1, "text": "payload" }]),
    )
    .await;
    yes(&d, &agent, "outreach.forget_about", json!({ "about": [{ "type": "person", "id": rec }] })).await;
    assert_eq!(d.sql::<String>(jobs), before, "the owner's waiting job was changed");
    d.k.clock().advance(30 * chausar_kernel::MINUTE);
    for _ in 0..4 {
        d.settle_down().await;
    }
    assert_eq!(d.inbox.left().len(), 1, "the owner's approved message did not leave");
    assert_eq!(d.get(&id).await["steps"][0]["state"], "sent");
    d.k.shutdown().await;
}

/// The receipt of a message that really went to the record keeps its bones; one still waiting for
/// the owner is withdrawn, not left asking.
#[tokio::test(flavor = "multi_thread")]
async fn a_receipt_keeps_its_bones_and_a_waiting_request_is_withdrawn() {
    let d = Desk::with_more(vec![]).await;
    let rec = d
        .ok(
            "objects.create",
            json!({ "type": "person", "fields": { "name": "Meera Iyer", "email": "meera@example.com" } }),
        )
        .await["id"]
        .clone();
    let about = json!({ "type": "person", "id": rec });
    let mut plan = d.plan("meera@example.com");
    plan["about"] = about.clone();
    plan["from"] = json!({ "connection_id": "con_mail" });
    let id = d.ok("outreach.start", plan).await["id"].as_str().unwrap().to_string();
    d.send_next(&id, 1).await;
    // The agent asks to send something more about the same record; the owner has not answered.
    let agent = testkit::agent(&d.k, "agt_1");
    let e = agent
        .call("inbox.send", json!({ "to": "meera@example.com", "channel": "gmail", "subject": "More", "text": "One more thing.", "key": "agt-9", "about": about }))
        .await;
    assert!(e.is_err(), "the agent's message did not ask");
    let waiting: i64 = d.sql("SELECT count(*) FROM approvals WHERE state='pending'");
    assert_eq!(waiting, 1);
    d.ok("outreach.forget_about", json!({ "about": [about] })).await;
    let (tool, state, created, req): (String, String, i64, String) = d
        .k
        .db()
        .read(|c| {
            let q = "SELECT tool, state, created_at, request FROM receipts WHERE tool<>'' ORDER BY created_at LIMIT 1";
            Ok(c.query_row(q, [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?)
        })
        .unwrap();
    assert!(!tool.is_empty() && state == "confirmed" && created > 0, "{tool} {state}");
    assert!(!req.contains("meera") && req.contains("forgotten"), "{req}");
    let still: i64 = d.sql("SELECT count(*) FROM approvals WHERE state='pending'");
    assert_eq!(still, 0, "a request about the removed record is still waiting");
    assert_eq!(d.sql::<i64>("SELECT count(*) FROM approvals WHERE state='withdrawn'"), 1);
    d.k.shutdown().await;
}
