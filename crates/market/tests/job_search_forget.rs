//! A pending deletion approval is tied to the letter the departing candidate was sent.

#[path = "job_search_forget/legacy.rs"]
mod legacy;

use chausar_kernel::{Actor, Code, Ctx, Module, testkit};
use chausar_market::{Market, Modules, check, load, scratch_engine};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc, time::Duration};

const EMAIL: &str = "nisha@rao-family.example";

fn modules() -> Vec<Box<dyn Module>> {
    let mut modules = chausar_engine::modules();
    modules.retain(|module| module.name() != "market");
    modules.push(Box::new(Market::new(self::modules)));
    modules
}

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|error| panic!("{op}: {error:?}"))
}

async fn pending_erase(c: &Ctx, workflow: &Value) -> Value {
    let run = call(c, "workflows.run", json!({"id": workflow, "input": {}})).await;
    let id = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let run = call(c, "workflows.run_get", json!({"id": run["id"]})).await;
            for step in run["steps"].as_array().unwrap() {
                if step["node_id"] == "erase"
                    && step["state"] == "waiting"
                    && let Some(id) = step["wait"]["key"].as_str().and_then(|s| s.strip_prefix("approval:"))
                {
                    return id.to_string();
                }
            }
            assert!(!matches!(run["state"].as_str(), Some("done" | "failed" | "cancelled")), "{run:#}");
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("erasure asks for approval");
    let request = call(c, "approvals.get", json!({"id": id})).await;
    assert_eq!(request["tool"], "playbooks.erase_departing_client");
    assert_eq!(request["state"], "pending");
    request
}

fn answer(request: &Value, approve: bool) -> Value {
    json!({"id": request["id"], "approve": approve, "seen": request["facts"]["bound"]})
}

#[tokio::test(flavor = "multi_thread")]
async fn erasure_requires_the_last_letter_still_linked_at_approval() {
    let all: Modules = Arc::new(modules);
    let (k, home) = scratch_engine(&all).await;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../playbooks/job-search-service");
    let mut files = load::read_dir(&path).unwrap();
    files.retain(|name, _| !name.starts_with("tests/") || name == "tests/the-story.yaml");
    let story = files.get_mut("tests/the-story.yaml").unwrap();
    story.truncate(story.find("  # The confirmed send is the evidence for the erasure request.").unwrap());
    let report = check::check(&k, &files, &[]).await;
    let story = report.scenarios.iter().find(|s| s.id == "the-story").expect("the departure ran");
    assert_eq!((story.failed, story.blocked), (0, 0), "{:?}", report.problems);

    let c = testkit::owner(&k);
    let flows = call(&c, "workflows.list", json!({})).await;
    let flow = flows["workflows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|flow| flow["title"] == "Erase people who have left")
        .unwrap();
    let clients = call(
        &c,
        "objects.query",
        json!({"type": "js_client", "where": [
            {"field": "state", "op": "eq", "value": "leaving"}
        ]}),
    )
    .await;
    let desk = &clients["rows"][0];
    let id = &desk["id"];
    let candidate = &desk["fields"]["candidate"];
    let sequence = &desk["fields"]["final_notice_sequence"];
    let step = &desk["fields"]["final_notice_step"];
    assert!(sequence.is_string() && step.is_string(), "{desk}");
    let customer = desk["fields"]["customer"].as_str().expect("the desk billed its customer record");
    let invoices = call(
        &c,
        "objects.query",
        json!({"type": "invoice", "where": [{"field": "customer", "op": "eq", "value": customer}]}),
    )
    .await;
    let invoice = &invoices["rows"][0];
    assert_eq!(invoice["state"], "issued", "{invoices}");

    let first = pending_erase(&c, &flow["id"]).await;
    call(
        &c,
        "objects.update",
        json!({"id": id, "fields": {
            "final_notice_sequence": null, "final_notice_step": null
        }}),
    )
    .await;
    let err = c.call("approvals.answer", answer(&first, true)).await.unwrap_err();
    assert_eq!(err.code, Code::NotAllowedNow, "{err:?}");
    assert_eq!(call(&c, "objects.get", json!({"id": id})).await["state"], "leaving");
    assert_eq!(
        call(&c, "careers.candidate", json!({"id": candidate})).await["candidate"]["name"],
        "Nisha Rao"
    );
    call(&c, "approvals.answer", answer(&first, false)).await;

    let mut actor = serde_json::from_value(first["actor"].clone()).unwrap();
    if let Actor::Workflow { reach, .. } = &mut actor {
        *reach = None;
    }
    let old_desk = k.ctx(actor, Some(c.workspace().unwrap()));
    let err = old_desk
        .call("careers.candidate_erase", json!({"id": candidate, "why": "They left."}))
        .await
        .unwrap_err();
    assert_eq!(err.code, Code::NotAllowedNow, "{err:?}");

    call(
        &c,
        "objects.update",
        json!({"id": id, "fields": {
            "final_notice_sequence": sequence, "final_notice_step": step
        }}),
    )
    .await;
    let second = pending_erase(&c, &flow["id"]).await;
    let sent = call(&c, "outreach.get", json!({"id": sequence})).await;
    let receipt = sent["steps"][0]["receipt_id"].as_str().unwrap();
    let receipt_state = |state| {
        c.write(|tx| {
            tx.execute("UPDATE receipts SET state=? WHERE id=?", [state, receipt])?;
            Ok(())
        })
        .unwrap();
    };
    receipt_state("uncertain");
    let err = c.call("approvals.answer", answer(&second, true)).await.unwrap_err();
    assert_eq!(err.code, Code::NotAllowedNow, "{err:?}");
    call(&c, "approvals.answer", answer(&second, false)).await;
    receipt_state("confirmed");

    // Hold a valid approval open while Job search reopens and closes this same person.
    let old_closure = pending_erase(&c, &flow["id"]).await;
    let when = k.now();
    let reopened =
        call(&c, "careers.candidate_reopen", json!({"id": candidate, "why": "They returned."})).await;
    assert_eq!(reopened["stage"], "onboarded");
    testkit::eventually("the desk file is reopened", || {
        c.read(|db| {
            Ok(db.query_row(
                "SELECT state='active' AND fields ->> '$.final_notice_sequence' IS NULL
                     AND fields ->> '$.final_notice_step' IS NULL
                   FROM objects WHERE id=?",
                [id.as_str()],
                |row| row.get::<_, bool>(0),
            )?)
        })
        .unwrap()
    })
    .await;
    call(&c, "careers.candidate_close", json!({"id": candidate, "why": "They left again."})).await;
    assert_eq!(k.now(), when, "the two lifecycle changes share the same clock tick");
    testkit::eventually("a new closure gets its own draft", || {
        c.read(|db| {
            Ok(db
                .query_row(
                    "SELECT state='leaving' AND fields ->> '$.final_notice_sequence'<>?2
                   FROM objects WHERE id=?1 AND fields ->> '$.final_notice_step' IS NOT NULL",
                    [id.as_str(), sequence.as_str()],
                    |row| row.get::<_, bool>(0),
                )
                .unwrap_or(false))
        })
        .unwrap()
    })
    .await;
    let departing = call(&c, "objects.get", json!({"id": id})).await;
    let check = || {
        call(
            &c,
            "playbooks.run_check",
            json!({
                "installation": old_closure["input"]["installation"], "record": id, "check": "was_told"
            }),
        )
    };
    let point_to = |seq: &Value, message: &Value| {
        call(
            &c,
            "objects.update",
            json!({
                "id": id, "fields": {"final_notice_sequence": seq, "final_notice_step": message}
            }),
        )
    };
    point_to(sequence, step).await;
    assert_eq!(check().await["pass"], false, "the confirmed letter from the previous closure is stale");
    assert_eq!(
        c.call("playbooks.erase_departing_client", old_closure["input"].clone()).await.unwrap_err().code,
        Code::NotAllowedNow
    );
    let new_sequence = &departing["fields"]["final_notice_sequence"];
    point_to(new_sequence, &departing["fields"]["final_notice_step"]).await;
    let draft = call(&c, "outreach.get", json!({"id": new_sequence})).await;
    let new_step = &draft["steps"][0];
    assert_eq!(new_step["text"], sent["steps"][0]["text"]);
    call(
        &c,
        "outreach.approve",
        json!({
            "id": new_sequence, "step": new_step["id"], "fingerprint": new_step["fingerprint"]
        }),
    )
    .await;
    tokio::time::timeout(Duration::from_secs(10), async {
        while check().await["pass"] != true {
            let current = call(&c, "outreach.get", json!({"id": new_sequence})).await;
            if let Some(at) = current["next_at"].as_i64().filter(|at| *at > k.now()) {
                k.clock().advance(at - k.now() + 1);
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("the second closure's letter was sent");
    let error = c.call("approvals.answer", answer(&old_closure, true)).await.unwrap_err();
    assert_eq!(error.code, Code::Conflict, "{error:?}");
    assert_eq!(
        call(&c, "careers.candidate", json!({"id": candidate})).await["candidate"]["name"],
        "Nisha Rao"
    );
    call(&c, "approvals.answer", answer(&old_closure, false)).await;

    let consent = call(
        &c,
        "consent.record",
        json!({"address": EMAIL, "channel": "email", "purpose": "newsletter", "granted": true,
            "about": {"type": "js_client", "id": id},
            "evidence": {"source": "test form", "text": "Yes, send me the newsletter.", "given_by": "person"}
        }),
    )
    .await;
    let consent_id = consent["id"].as_str().unwrap();
    let ws = c.workspace().unwrap();
    let consent_copy_exists = || {
        c.read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM objects WHERE workspace_id=? AND type='consent' AND project_key=?)",
                [ws, consent_id],
                |row| row.get::<_, bool>(0),
            )?)
        })
        .unwrap()
    };
    testkit::eventually("the consent copy is filed", consent_copy_exists).await;

    let fresh = pending_erase(&c, &flow["id"]).await;
    call(&c, "approvals.answer", answer(&fresh, true)).await;
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let request = call(&c, "approvals.get", json!({"id": fresh["id"]})).await;
            match request["state"].as_str() {
                Some("done") => break,
                Some("approved") => tokio::time::sleep(Duration::from_millis(25)).await,
                _ => panic!("{request:#}"),
            }
        }
    })
    .await
    .expect("the fresh approval clears the person's records");
    assert_eq!(call(&c, "careers.candidate", json!({"id": candidate})).await["candidate"]["name"], "Erased");
    assert_eq!(c.call("objects.get", json!({"id": id})).await.unwrap_err().code, Code::NotFound);
    assert!(!consent_copy_exists());
    assert!(
        c.read(|db| {
            Ok(db.query_row(
                "SELECT address IS NULL AND exact_key IS NULL AND match_key IS NULL
                 AND about_id IS NULL AND about_type IS NULL AND text='[forgotten]' AND source='[forgotten]'
                 AND granted=1 AND purpose='newsletter'
             FROM consent_records WHERE workspace_id=? AND id=?",
                [ws, consent_id],
                |row| row.get::<_, bool>(0),
            )?)
        })
        .unwrap()
    );
    let suppression = call(&c, "suppression.check", json!({"addresses": [EMAIL], "channel": "email"})).await;
    assert_eq!(suppression[0]["suppressed"], true);
    let kept = call(&c, "objects.get", json!({"id": invoice["id"]})).await;
    assert_eq!(kept["state"], "issued");
    assert_eq!(kept["fields"]["number"], invoice["fields"]["number"]);
    assert_eq!(kept["fields"]["customer"], customer);
    assert_eq!(c.call("objects.get", json!({"id": customer})).await.unwrap_err().code, Code::NotFound);
    let paper = call(&c, "money.render", json!({"id":kept["id"]})).await;
    assert!(paper["html"].as_str().unwrap().contains("Nisha Rao"));
    assert!(!paper["html"].as_str().unwrap().contains(EMAIL));

    legacy::check(&c, id.as_str().unwrap(), candidate.as_str().unwrap(), &fresh["id"], &kept, &paper).await;

    let other = call(
        &c,
        "careers.candidate_create",
        json!({"name": "Kai Okafor", "email": "kai@privacy.example", "is_test": true}),
    )
    .await;
    call(&c, "privacy.forget", json!({"subject": "kai@privacy.example"})).await;
    assert_eq!(
        call(&c, "careers.candidate", json!({"id": other["id"]})).await["candidate"]["name"],
        "Erased"
    );

    k.shutdown().await;
    let _ = std::fs::remove_dir_all(home);
}
