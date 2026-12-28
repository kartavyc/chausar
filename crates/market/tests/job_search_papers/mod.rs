//! Run the installed desk on the sandbox engine with an interruption between draft and binding.

use super::{modules, playbook, shown};
use chausar_kernel::{Ctx, testkit};
use chausar_market::{Modules, check, scratch_engine};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

const EMAIL: &str = "nisha@rao-family.example";

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|error| panic!("{op}: {error:?}"))
}

async fn round(c: &Ctx, workflow: &Value) {
    let started = call(c, "workflows.run", json!({"id": workflow})).await;
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let run = call(c, "workflows.run_get", json!({"id": started["id"]})).await;
            match run["state"].as_str() {
                Some("done") => return,
                Some("failed" | "cancelled") => panic!("{run:#}"),
                _ => tokio::time::sleep(Duration::from_millis(25)).await,
            }
        }
    })
    .await
    .expect("the workflow finishes");
}

async fn workflow(c: &Ctx, title: &str) -> Value {
    let list = call(c, "workflows.list", json!({"search": title})).await;
    list["workflows"].as_array().unwrap().iter().find(|w| w["title"] == title).unwrap()["id"].clone()
}

async fn wait_for_signup(c: &Ctx, workflow: &Value, lead: &Value) {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let list = call(c, "workflows.runs", json!({"workflow_id": workflow})).await;
            for row in list["runs"].as_array().unwrap() {
                if row["cause"]["source"] != "event" {
                    continue;
                }
                let run = call(c, "workflows.run_get", json!({"id": row["id"]})).await;
                if run["input"]["entity_id"] != *lead {
                    continue;
                }
                match run["state"].as_str() {
                    Some("done") => return,
                    Some("failed" | "cancelled") => panic!("{run:#}"),
                    _ => {}
                }
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("the new lead's signup workflow finishes");
}

async fn file(c: &Ctx, name: &str) -> Value {
    let rows = call(
        c,
        "objects.query",
        json!({
            "type": "js_client", "where": [{"field": "name", "op": "eq", "value": name}]
        }),
    )
    .await;
    assert_eq!(rows["total"], 1, "{rows}");
    rows["rows"][0].clone()
}

async fn about(c: &Ctx, client: &Value) -> Value {
    call(c, "outreach.about", json!({"type": "js_client", "id": client["id"]})).await
}

async fn pending(c: &Ctx, client: &Value) -> Value {
    let letters = about(c, client).await;
    assert_eq!(letters["waiting"], 1, "{letters}");
    let open = letters["sequences"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seq| seq["state"] == "needs_approval")
        .expect("the pending draft");
    call(c, "outreach.get", json!({"id": open["id"]})).await
}

async fn papers_due(c: &Ctx, client: &Value) -> bool {
    call(c, "careers.todos", json!({})).await.as_array().unwrap().iter().any(|todo| {
        todo["kind"] == "application_ready" && todo["candidate_id"] == client["fields"]["candidate"]
    })
}

fn approval(draft: &Value) -> Value {
    let step = &draft["steps"][0];
    json!({"id": draft["id"], "step": step["id"], "fingerprint": step["fingerprint"]})
}

async fn check_recovery(replace: bool) {
    let mut files = playbook();
    files.retain(|name, _| !name.starts_with("tests/") || name == "tests/the-story.yaml");
    let story = files.get_mut("tests/the-story.yaml").unwrap();
    story
        .truncate(story.find("  # This round writes the papers; the next one prepares the letter.").unwrap());
    story.push_str("  - workflow: {\"id\": \"desk-round\", \"expect\": {}}\n");

    // An invalid binding date fails objects.update after the real Outreach draft has been saved.
    let source = files.get_mut("workflows/desk-round.json").unwrap();
    let mut definition: Value = serde_json::from_str(source).unwrap();
    let send = definition["definition"]["nodes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|node| node["id"] == "papers_send")
        .unwrap();
    send["config"]["input"]["asked_on"] = json!(
        "{{ 'not a date' if nodes.file.output.rows.0.fields.city == 'Interrupted' else now | date('%Y-%m-%d') }}"
    );
    *source = definition.to_string();

    let modules: Modules = Arc::new(modules);
    let (k, home) = scratch_engine(&modules).await;
    let report = check::check(&k, &files, &[]).await;
    let scenario = report.scenarios.iter().find(|s| s.id == "the-story").unwrap();
    assert_eq!((scenario.failed, scenario.blocked), (0, 0), "{}", shown(&report));
    let c = testkit::owner(&k);
    let desk = workflow(&c, "Go round the desk").await;
    let client = file(&c, "Nisha Rao").await;
    assert!(papers_due(&c, &client).await);
    assert_eq!(about(&c, &client).await["waiting"], 0);
    let initial = &client["fields"];
    let about_client = json!({"type": "js_client", "id": client["id"]});
    let ordinary_letter = |purpose: &str| {
        json!({
            "recipient": {"address": EMAIL, "name": "Nisha Rao", "channel": "email"},
            "from": {"connection_id": "con_desk"}, "about": about_client,
            "purpose": purpose, "basis": about_client, "approval": "each",
            "steps": [{"subject": "An ordinary desk letter", "text": "Hello Nisha, we have read your note."}]
        })
    };
    let blocker = call(&c, "outreach.start", ordinary_letter("service")).await;
    round(&c, &desk).await;
    assert!(papers_due(&c, &client).await);
    assert_eq!(pending(&c, &client).await["steps"][0]["fingerprint"], blocker["steps"][0]["fingerprint"]);
    call(&c, "outreach.stop", json!({"id": blocker["id"]})).await;

    let mails_before = call(&c, "sandbox.outbox", json!({})).await["count"].clone();
    call(&c, "objects.update", json!({"id": client["id"], "fields": {"city": "Interrupted"}})).await;

    // Give the next candidate an invitation to prepare in the same desk round.
    call(&c, "careers.lead_submit", json!({
        "name": "Leena Das", "phone": "+447700900128", "is_adult": true,
        "consent_text": "Write to me about this by email.", "consent_version": "w1", "origin": "invented-form",
        "form": {"email": "leena@private.example", "city": "Bengaluru", "current_role": "Billing analyst", "years": 4}
    })).await;
    let leads = call(&c, "careers.leads", json!({})).await;
    let lead = leads.as_array().unwrap().iter().find(|lead| lead["name"] == "Leena Das").unwrap();
    assert!(lead["id"].is_string(), "{lead}");
    let signup = workflow(&c, "Open a file for a new sign-up").await;
    wait_for_signup(&c, &signup, &lead["id"]).await;
    let other = file(&c, "Leena Das").await;
    call(
        &c,
        "objects.update",
        json!({"id": other["id"], "fields": {
            "email": "leena@private.example", "service_email_confirmed": true
        }}),
    )
    .await;
    call(&c, "careers.lead_pick", json!({"id": lead["id"]})).await;

    round(&c, &desk).await;
    let unbound = pending(&c, &client).await;
    let invitation = pending(&c, &other).await;
    assert_eq!(invitation["recipient"]["address"], "leena@private.example");
    assert_eq!(file(&c, "Leena Das").await["state"], "invited");
    assert!(papers_due(&c, &client).await);
    assert_eq!(file(&c, "Nisha Rao").await["fields"]["asked_sequence"], initial["asked_sequence"]);
    let held = c.call("outreach.approve", approval(&unbound)).await.unwrap_err();
    assert_eq!(held.data.unwrap()["block"], "yes_missing");

    let apps = call(&c, "careers.applications", json!({"candidate_id": initial["candidate"]})).await;
    let mut app = apps.as_array().unwrap().iter().find(|a| a["state"] == "ready").unwrap().clone();
    if replace {
        let revised = call(&c, "careers.application_prepare", json!({
            "opportunity_id": app["opportunity_id"], "cv_id": app["pack"]["cv"]["document_id"],
            "letter_id": app["pack"]["letter"]["document_id"], "checklist": ["Read the updated checklist."]
        })).await;
        assert_eq!(revised["id"], app["id"]);
        assert_ne!(revised["fingerprint"], app["fingerprint"]);
        app = revised;
    }
    call(&c, "objects.update", json!({"id": client["id"], "fields": {"city": initial["city"]}})).await;

    let blocker = call(&c, "outreach.start", ordinary_letter("support")).await;
    assert_eq!(about(&c, &client).await["waiting"], 2);
    round(&c, &desk).await;
    assert!(papers_due(&c, &client).await);
    assert_eq!(file(&c, "Nisha Rao").await["fields"]["asked_sequence"], initial["asked_sequence"]);
    call(&c, "outreach.stop", json!({"id": blocker["id"]})).await;

    // A recent papers question can bypass the quiet period only for its own waiting letter.
    let today = chrono::DateTime::from_timestamp_millis(k.now()).unwrap().format("%Y-%m-%d").to_string();
    call(
        &c,
        "objects.update",
        json!({"id": client["id"], "fields": {
            "asked": "papers", "asked_on": today, "asked_sequence": blocker["id"]
        }}),
    )
    .await;
    round(&c, &desk).await;
    assert!(papers_due(&c, &client).await);
    assert_eq!(file(&c, "Nisha Rao").await["fields"]["asked_sequence"], blocker["id"]);
    assert_eq!(pending(&c, &client).await["steps"][0]["fingerprint"], unbound["steps"][0]["fingerprint"]);

    let question = if replace {
        json!({"asked": "papers", "asked_on": today, "asked_sequence": unbound["id"]})
    } else {
        json!({"asked": initial["asked"], "asked_on": initial["asked_on"], "asked_sequence": initial["asked_sequence"]})
    };
    call(&c, "objects.update", json!({"id": client["id"], "fields": question})).await;
    round(&c, &desk).await;

    let bound = pending(&c, &client).await;
    assert_eq!(bound["id"], unbound["id"]);
    assert_eq!(bound["steps"][0]["id"], unbound["steps"][0]["id"]);
    assert_eq!(bound["steps"][0]["state"], "draft");
    assert_eq!(bound["steps"][0]["fingerprint"] != unbound["steps"][0]["fingerprint"], replace);
    let saved = file(&c, "Nisha Rao").await;
    assert_eq!(saved["fields"]["asked_about"], app["id"]);
    assert_eq!(saved["fields"]["asked_version"], app["fingerprint"]);
    assert_eq!(saved["fields"]["asked_sequence"], bound["id"]);
    assert_eq!(saved["fields"]["asked_message_version"], bound["steps"][0]["fingerprint"]);
    assert!(!papers_due(&c, &client).await);
    if replace {
        assert!(c.call("outreach.approve", approval(&unbound)).await.is_err());
    }
    assert_eq!(call(&c, "sandbox.outbox", json!({})).await["count"], mails_before);
    k.shutdown().await;
    std::fs::remove_dir_all(home).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_round_binds_an_interrupted_papers_draft() {
    check_recovery(false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_round_replaces_an_interrupted_papers_draft_when_the_pack_changes() {
    check_recovery(true).await;
}
