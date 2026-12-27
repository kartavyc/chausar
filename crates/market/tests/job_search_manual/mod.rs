//! Recorded replies use the approval in Careers and the pending question on the desk.

use super::{modules, playbook, shown};
use chausar_kernel::{Ctx, Kernel, testkit};
use chausar_market::{
    Modules,
    check::{self, standins},
};
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc, time::Duration};

const EMAIL: &str = "nisha@rao-family.example";

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|error| panic!("{op}: {error:?}"))
}

async fn desk(checkpoint: &str, pause_before_clear: bool) -> (Kernel, PathBuf, Value) {
    let modules: Modules = Arc::new(modules);
    let (k, home) = chausar_market::scratch_engine(&modules).await;
    let mut files = playbook();
    files.retain(|name, _| !name.starts_with("tests/") || name == "tests/the-story.yaml");
    let story = files.get_mut("tests/the-story.yaml").unwrap();
    story.truncate(story.find(checkpoint).expect("story checkpoint"));

    if pause_before_clear {
        // Hold the step after it reads the pending question and verifies the approval,
        // so the owner can edit the file before the versioned write.
        let flow = files.get_mut("workflows/client-replies.json").unwrap();
        let mut w: Value = serde_json::from_str(flow).unwrap();
        w["definition"]["nodes"].as_array_mut().unwrap().push(json!({
            "id": "before_clear", "kind": "human", "title": "Pause before the test write",
            "config": {"question": "Ready for the test write?", "choices": [{"id": "go", "label": "Continue"}]},
            "position": {"x": 2640, "y": 1000}
        }));
        let edges = w["definition"]["edges"].as_array_mut().unwrap();
        let edge =
            edges.iter_mut().find(|e| e["from"] == "review_papers_confirmed" && e["port"] == "yes").unwrap();
        edge["to"] = "before_clear".into();
        edges.push(json!({"from": "before_clear", "to": "clear_reviewed", "port": "go"}));
        *flow = w.to_string();
    }

    let report = check::check(&k, &files, &[]).await;
    let scenario = report.scenarios.iter().find(|s| s.id == "the-story").unwrap();
    assert_eq!((scenario.failed, scenario.blocked), (0, 0), "{}", shown(&report));
    let c = testkit::owner(&k);
    let clients = call(
        &c,
        "objects.query",
        json!({"type": "js_client", "where": [
            {"field": "name", "op": "eq", "value": "Nisha Rao"}
        ]}),
    )
    .await;
    let id = clients["rows"][0]["id"].clone();
    assert!(id.is_string(), "{clients}");

    k.ext::<standins::Model>().unwrap().set(serde_json::from_value(json!([
        {"when": "- not_now:", "data": {"intent": "interested", "summary": "She replied yes.", "asks_to_stop": false}},
        {"when": "Say what they mean", "data": {"intent": "yes", "summary": "She replied yes.", "asks_to_stop": false}}
    ])).unwrap());
    (k, home, id)
}

async fn question(c: &Ctx, node: &str) -> Value {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let list = call(c, "workflows.questions", json!({})).await;
            for q in list.as_array().unwrap() {
                let step = call(c, "workflows.step_get", json!({"id": q["id"]})).await;
                if step["node_id"] == node {
                    return q.clone();
                }
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("No question at {node}"))
}

async fn reply(k: &Kernel, c: &Ctx, subject: &str) -> Value {
    k.clock().advance(1);
    call(
        c,
        "sandbox.receive",
        json!({
            "from": EMAIL, "text": "Yes", "unverified": true, "reply_to_subject": subject
        }),
    )
    .await;
    question(c, "review_version").await
}

async fn answer(c: &Ctx, q: &Value, choice: &str) {
    call(c, "workflows.answer", json!({"id": q["id"], "choice": choice})).await;
}

async fn finish(c: &Ctx, q: &Value) {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let run = call(c, "workflows.run_get", json!({"id": q["run_id"]})).await;
            match run["state"].as_str() {
                Some("done") => return,
                Some("failed" | "cancelled") => panic!("{run:#}"),
                _ => tokio::time::sleep(Duration::from_millis(25)).await,
            }
        }
    })
    .await
    .expect("the reply finishes");
}

fn question_cleared(file: &Value) {
    assert_eq!(file["fields"]["asked"], "nothing");
    for field in ["asked_about", "asked_version", "asked_sequence", "asked_message_version"] {
        assert!(file["fields"][field].is_null(), "{file}");
    }
}

async fn desk_caught_up(k: &Kernel) {
    let through = k.db().last_seq().unwrap();
    testkit::eventually("the desk to check the recorded approval", || {
        k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT seq>=? FROM event_cursors WHERE name='market.candidate_review'",
                    [through],
                    |r| r.get(0),
                )?)
            })
            .unwrap()
    })
    .await;
}

async fn approve_pack(c: &Ctx, file: &Value) -> Value {
    let statement = call(
        c,
        "careers.statement_add",
        json!({
            "candidate_id": file["fields"]["candidate"], "kind": "call", "text": "Yes"
        }),
    )
    .await;
    call(
        c,
        "careers.application_approve",
        json!({
            "id": file["fields"]["asked_about"], "fingerprint": file["fields"]["asked_version"],
            "statement_id": statement["id"], "quote": "Yes"
        }),
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_recorded_in_job_search_starts_the_desk_without_an_inbox_reply() {
    let (k, home, id) = desk("  # A fresh Yes to the intake questions", false).await;
    let c = testkit::owner(&k);
    let file = call(&c, "objects.get", json!({"id": id})).await;
    let candidate = &file["fields"]["candidate"];
    assert_eq!(file["state"], "joining");

    // The candidate corrected their profile while the owner was checking their answer.
    let text = "I also trained new analysts.";
    let statement = call(
        &c,
        "careers.statement_add",
        json!({
            "candidate_id": candidate, "kind": "call", "text": text
        }),
    )
    .await;
    call(
        &c,
        "careers.evidence_add",
        json!({
            "candidate_id": candidate, "kind": "achievement", "text": text,
            "statement_id": statement["id"], "quote": text
        }),
    )
    .await;
    let card = call(&c, "careers.profile_card", json!({"id": candidate})).await;
    assert_ne!(card["id"], file["fields"]["asked_about"]);
    call(
        &c,
        "objects.update",
        json!({"id": id, "fields": {
            "asked_about": card["id"], "asked_version": card["id"], "city": "Mysuru"
        }}),
    )
    .await;
    let approved = call(
        &c,
        "careers.profile_answer",
        json!({
            "candidate_id": candidate, "card_id": card["id"], "answer": "Looks right"
        }),
    )
    .await;
    assert_eq!(approved["confirmed"], true);

    desk_caught_up(&k).await;
    let file = call(&c, "objects.get", json!({"id": id})).await;
    assert_eq!(file["state"], "active");
    assert_eq!(file["fields"]["city"], "Mysuru");
    question_cleared(&file);
    let weekly = call(
        &c,
        "objects.query",
        json!({
            "type": "js_client", "where": [{"field": "state", "op": "eq", "value": "active"}]
        }),
    )
    .await;
    assert!(weekly["rows"].as_array().unwrap().iter().any(|r| r["id"] == id));
    k.shutdown().await;
    std::fs::remove_dir_all(home).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pack_recorded_in_job_search_clears_its_question_without_an_inbox_reply() {
    let (k, home, id) = desk("  # A fresh Yes to the old profile email", false).await;
    let c = testkit::owner(&k);
    let file = call(&c, "objects.get", json!({"id": id})).await;
    assert_eq!(file["fields"]["asked"], "papers");
    let app = approve_pack(&c, &file).await;
    assert_eq!(app["approved"], file["fields"]["asked_version"]);
    assert_eq!(app["approved_by"], "owner");

    desk_caught_up(&k).await;
    let file = call(&c, "objects.get", json!({"id": id})).await;
    assert_eq!(file["state"], "active");
    question_cleared(&file);
    k.shutdown().await;
    std::fs::remove_dir_all(home).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn recorded_papers_require_the_same_pack_and_surface_a_conflicting_edit() {
    let (k, home, id) = desk("  # A fresh Yes to the old profile email", true).await;
    let c = testkit::owner(&k);
    let subject = "Your papers for Product Manager, Payments at Orbit Labs";
    let file = call(&c, "objects.get", json!({"id": id})).await;
    assert_eq!(file["fields"]["asked"], "papers");
    let review = reply(&k, &c, subject).await;
    call(&c, "objects.update", json!({"id": id, "fields": {"asked_version": "another-version"}})).await;
    let app = approve_pack(&c, &file).await;
    assert_eq!(app["state"], "handed_over");
    assert_eq!(app["approved_by"], "owner");
    desk_caught_up(&k).await;

    answer(&c, &review, "recorded").await;
    let recovery = question(&c, "review_recovery").await;
    let current = call(&c, "objects.get", json!({"id": id})).await;
    assert_eq!(current["fields"]["asked"], "papers");
    assert_eq!(current["fields"]["asked_version"], "another-version");
    answer(&c, &recovery, "done").await;
    finish(&c, &review).await;

    call(&c, "objects.update", json!({"id": id, "fields": {"asked_version": app["fingerprint"]}})).await;
    let review = reply(&k, &c, subject).await;
    answer(&c, &review, "recorded").await;
    let paused = question(&c, "before_clear").await;
    let edited = call(&c, "objects.update", json!({"id": id, "fields": {"city": "Mysuru"}})).await;
    answer(&c, &paused, "go").await;
    let recovery = question(&c, "review_recovery").await;
    assert!(recovery["question"].as_str().unwrap().contains("The Candidate file changed"), "{recovery}");
    let current = call(&c, "objects.get", json!({"id": id})).await;
    assert_eq!(current["version"], edited["version"]);
    assert_eq!(current["fields"], edited["fields"]);
    answer(&c, &recovery, "done").await;
    finish(&c, &review).await;

    let review = reply(&k, &c, subject).await;
    answer(&c, &review, "recorded").await;
    let paused = question(&c, "before_clear").await;
    answer(&c, &paused, "go").await;
    finish(&c, &review).await;
    let current = call(&c, "objects.get", json!({"id": id})).await;
    assert_eq!(current["state"], "active");
    assert_eq!(current["fields"]["city"], "Mysuru");
    question_cleared(&current);
    k.shutdown().await;
    std::fs::remove_dir_all(home).unwrap();
}
