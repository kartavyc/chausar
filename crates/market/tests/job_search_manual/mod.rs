//! Recorded replies use the approval in Careers and the pending question on the desk.

use super::{modules, playbook, shown};
use chausar_kernel::{Ctx, Kernel, NewEvent, rusqlite::params, testkit};
use chausar_market::{
    Modules,
    check::{self, standins},
};
use serde_json::{Value, json};
use std::{io::ErrorKind, path::PathBuf, sync::Arc, time::Duration};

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

async fn tap_page(c: &Ctx, candidate: &Value, action: &str) {
    let link = call(c, "careers.page_link", json!({"candidate_id": candidate})).await;
    let token = link["url"].as_str().unwrap().rsplit('/').next().unwrap();
    let page = call(c, "careers.page", json!({"candidate_id": candidate})).await;
    let review = page["view"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| {
            item["choices"].as_array().unwrap().iter().any(|choice| choice["action"] == action)
                && (item["title"] == "Is this right?"
                    || item["id"].as_str().unwrap().starts_with("application:"))
        })
        .unwrap_or_else(|| panic!("No review item on {page}"));
    let routes =
        chausar_engine::routes().iter().fold(axum::Router::new(), |app, route| app.merge(route.routes(&c.k)));
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = socket.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(socket, routes).await.unwrap() });
    let response = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
        .post(format!("http://{address}/c/{token}/answer"))
        .form(&[
            ("item", review["id"].as_str().unwrap()),
            ("version", review["version"].as_str().unwrap()),
            ("action", action),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::SEE_OTHER, "{}", response.text().await.unwrap());
    server.abort();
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
    let sequence = &file["fields"]["asked_sequence"];
    let sent = call(&c, "outreach.get", json!({"id": sequence})).await;
    assert_eq!(sent["steps"][0]["state"], "sent");
    let app = approve_pack(&c, &file).await;
    assert_eq!(app["approved"], file["fields"]["asked_version"]);
    assert_eq!(app["approved_by"], "owner");

    desk_caught_up(&k).await;
    let file = call(&c, "objects.get", json!({"id": id})).await;
    assert_eq!(file["state"], "active");
    question_cleared(&file);
    let after = call(&c, "outreach.get", json!({"id": sequence})).await;
    assert_eq!(after["state"], sent["state"]);
    assert_eq!(after["steps"][0]["receipt_id"], sent["steps"][0]["receipt_id"]);
    assert_eq!(after["steps"][0]["state"], "sent");
    k.shutdown().await;
    std::fs::remove_dir_all(home).unwrap();
}

const BEFORE_PAPERS_SEND: &str = "  - approve: {\"expect\": 1}\n  # A fresh Yes to the old profile email";

#[tokio::test(flavor = "multi_thread")]
async fn a_page_approval_retires_the_matching_papers_draft_and_leaves_other_mail_waiting() {
    let (k, home, id) = desk(BEFORE_PAPERS_SEND, false).await;
    let c = testkit::owner(&k);
    let file = call(&c, "objects.get", json!({"id": id})).await;
    let fields = &file["fields"];
    assert_eq!(fields["asked"], "papers");
    let sequence = &fields["asked_sequence"];
    let draft = call(&c, "outreach.get", json!({"id": sequence})).await;
    assert_eq!(draft["steps"][0]["state"], "draft");
    let about = json!({"type": "js_client", "id": id});
    let other = call(
        &c,
        "outreach.start",
        json!({
            "recipient": {"channel": "email", "address": EMAIL},
            "from": {"connection_id": "con_desk"},
            "purpose": "support", "basis": about, "about": about, "approval": "each",
            "steps": [{"subject": "Your note to the desk", "text": "We have read your note."}]
        }),
    )
    .await;

    tap_page(&c, &fields["candidate"], "approve").await;
    desk_caught_up(&k).await;

    question_cleared(&call(&c, "objects.get", json!({"id": id})).await);
    let stopped = call(&c, "outreach.get", json!({"id": sequence})).await;
    assert_eq!(stopped["state"], "stopped");
    assert_eq!(stopped["steps"][0]["state"], "cancelled");
    let untouched = call(&c, "outreach.get", json!({"id": other["id"]})).await;
    assert_eq!(untouched["steps"][0]["state"], "draft");
    assert_eq!(untouched["steps"][0]["fingerprint"], other["steps"][0]["fingerprint"]);
    assert_eq!(call(&c, "outreach.about", about).await["waiting"], 1);
    k.shutdown().await;
    std::fs::remove_dir_all(home).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_review_attempt_that_did_not_leave_is_retired_when_it_returns_to_pending() {
    let (k, home, id) = desk(BEFORE_PAPERS_SEND, false).await;
    let c = testkit::owner(&k);
    let file = call(&c, "objects.get", json!({"id": id})).await;
    let fields = &file["fields"];
    let sequence = fields["asked_sequence"].as_str().unwrap();
    let workspace = c.workspace().unwrap();

    // Hold dispatch at its recorded in-flight state without calling a connector.
    c.write(|tx| {
        tx.execute("UPDATE outreach_sequences SET state='active' WHERE id=?", [sequence])?;
        tx.execute(
            "UPDATE outreach_steps SET state='sending', sending_at=? WHERE sequence_id=?",
            params![tx.now, sequence],
        )?;
        Ok(())
    })
    .unwrap();
    tap_page(&c, &fields["candidate"], "approve").await;
    desk_caught_up(&k).await;
    question_cleared(&call(&c, "objects.get", json!({"id": id})).await);
    let in_flight = call(&c, "outreach.get", json!({"id": sequence})).await;
    assert_eq!(in_flight["state"], "active");
    assert_eq!(in_flight["steps"][0]["state"], "sending");

    // The last send check refused it and Outreach recorded that no message left.
    c.write(|tx| {
        tx.execute("UPDATE outreach_sequences SET state='attention' WHERE id=?", [sequence])?;
        tx.execute(
            "UPDATE outreach_steps SET state='approved', sending_at=NULL WHERE sequence_id=?",
            [sequence],
        )?;
        tx.emit(NewEvent::new(workspace, "outreach_sequences", "updated", sequence, json!({})))?;
        Ok(())
    })
    .unwrap();
    desk_caught_up(&k).await;
    let stopped = call(&c, "outreach.get", json!({"id": sequence})).await;
    assert_eq!(stopped["state"], "stopped");
    assert_eq!(stopped["steps"][0]["state"], "cancelled");
    assert_eq!(call(&c, "outreach.about", json!({"type": "js_client", "id": id})).await["waiting"], 0);
    k.shutdown().await;
    drop(c);
    drop(k);
    // Kernel shutdown signals background work to stop. A final write can overlap removal.
    testkit::eventually("the scratch home to be removed", || match std::fs::remove_dir_all(&home) {
        Ok(()) => true,
        Err(error) if error.kind() == ErrorKind::NotFound => true,
        Err(error) if error.kind() == ErrorKind::DirectoryNotEmpty => false,
        Err(error) => panic!("remove {}: {error}", home.display()),
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_confirmation_starts_the_desk_before_the_profile_email_is_bound() {
    let (k, home, id) =
        desk("  - approve: {\"expect\": 1}\n  # A fresh Yes to the intake questions", false).await;
    let c = testkit::owner(&k);
    let file = call(&c, "objects.get", json!({"id": id})).await;
    assert_eq!(file["state"], "joining");
    let fields = &file["fields"];
    let sequence = &fields["asked_sequence"];
    let draft = call(&c, "outreach.get", json!({"id": sequence})).await;
    assert_eq!(draft["steps"][0]["state"], "draft");

    // Recreate the persisted state with the draft written and the binding write interrupted.
    call(
        &c,
        "objects.update",
        json!({"id": id, "fields": {
            "asked": "answers", "asked_about": null, "asked_version": null, "asked_sequence": null,
            "asked_message_version": null
        }}),
    )
    .await;
    tap_page(&c, &fields["candidate"], "option_0").await;
    desk_caught_up(&k).await;

    let active = call(&c, "objects.get", json!({"id": id})).await;
    assert_eq!(active["state"], "active");
    question_cleared(&active);
    let stopped = call(&c, "outreach.get", json!({"id": sequence})).await;
    assert_eq!(stopped["state"], "stopped");
    assert_eq!(stopped["steps"][0]["state"], "cancelled");
    assert_eq!(call(&c, "outreach.about", json!({"type": "js_client", "id": id})).await["waiting"], 0);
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
