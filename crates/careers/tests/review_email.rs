//! The desk prepares review emails through real Outreach. Its inbox and all mailboxes are local fixtures.

mod common;

use chausar_connect::{
    attach::Attached,
    inbox::{EmailSend, SendGuard},
};
use chausar_kernel::{Code, HOUR, MINUTE, Result, testkit::START};
use common::{Make, World, post::Post};
use serde_json::{Value, json};

const TO: &str = "aya@mail.example";
const STALE: &str = "This review email is out of date. Prepare it again.";

async fn desk() -> (World, Post) {
    let post = Post::default();
    let w = Make { post: Some(post.clone()), at: Some(START + 6 * HOUR), ..Default::default() }.go().await;
    let mut fields: Vec<Value> = [
        "name",
        "candidate",
        "ref",
        "asked",
        "asked_about",
        "asked_version",
        "asked_sequence",
        "asked_message_version",
    ]
    .into_iter()
    .map(|key| json!({"key": key, "title": key, "kind": "text"}))
    .collect();
    fields.extend([
        json!({"key": "asked_on", "title": "Date", "kind": "date"}),
        json!({"key": "email", "title": "Email", "kind": "email"}),
        json!({"key": "service_email_confirmed", "title": "Confirmed email", "kind": "boolean"}),
    ]);
    w.ok(
        "objects.type_save",
        json!({
            "name": "js_client", "title": "Candidate file", "plural": "Candidate files",
            "title_field": "name", "fields": fields
        }),
    )
    .await;
    (w, post)
}

async fn client(w: &World, candidate: &str) -> Value {
    let reference: String =
        w.c.read(|db| {
            Ok(db.query_row("SELECT ref FROM careers_candidates WHERE id=?", [candidate], |r| r.get(0))?)
        })
        .unwrap();
    w.ok(
        "objects.create",
        json!({"type": "js_client", "fields": {
            "name": "Aya Test", "email": TO, "ref": reference, "service_email_confirmed": true, "candidate": candidate,
            "asked": "answers"
        }}),
    )
    .await
}

fn prepare(client: &Value, review: &Value, kind: &str) -> Value {
    json!({
        "client_id": client["id"], "client_version": client["version"],
        "kind": kind, "review_id": review["id"], "review_version": review.get("fingerprint").unwrap_or(&review["id"]),
        "connection_id": "con_one", "subject": "Please review this", "text": "Hello Aya, please check this.",
        "asked_on": "2026-12-17"
    })
}

fn approval(sequence: &Value) -> Value {
    json!({
        "id": sequence["id"], "step": sequence["steps"][0]["id"], "fingerprint": sequence["steps"][0]["fingerprint"]
    })
}

async fn read_client(w: &World, client: &Value) -> Value {
    w.ok("objects.get", json!({"id": client["id"]})).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_retry_reuses_the_draft_whose_binding_failed_and_profile_changes_hold_it() {
    let (w, post) = desk().await;
    let candidate = w.person("Aya Test", "+447700900197").await;
    w.opt_in(&candidate).await;
    w.claim(&candidate, "Wrote release notes", "Wrote release notes").await;
    let client = client(&w, &candidate).await;
    post.receive(&w.k, TO, None, "Here are my answers.", false);
    w.calm().await;
    let message = w.one::<String>("SELECT id FROM outreach_replies");
    let card = w.ok("careers.profile_card", json!({"id": candidate})).await;
    let mut input = prepare(&client, &card, "profile");
    input["message_id"] = json!(message);
    let mut interrupted = input.clone();
    interrupted["asked_on"] = json!("not a date");
    w.no("careers.review_email_prepare", interrupted).await;
    assert_eq!(read_client(&w, &client).await["fields"]["asked"], "answers");
    let draft_id = w.one::<String>("SELECT id FROM outreach_sequences WHERE about_type='js_client'");
    let unbound = w.ok("outreach.get", json!({"id": draft_id})).await;
    let blocked = w.no("outreach.approve", approval(&unbound)).await;
    assert_eq!(blocked.data.unwrap()["block"], "yes_missing");

    let bound = w.ok("careers.review_email_prepare", input.clone()).await;
    assert_eq!(bound["id"], draft_id);
    assert_eq!(w.ok("careers.review_email_prepare", input).await["id"], draft_id);
    let saved = read_client(&w, &client).await;
    assert_eq!(saved["fields"]["asked_sequence"], bound["id"]);
    assert_eq!(saved["fields"]["asked_message_version"], bound["steps"][0]["fingerprint"]);
    w.claim(&candidate, "Wrote training notes", "Wrote training notes").await;
    assert_eq!(read_client(&w, &client).await["fields"], saved["fields"]);
    let stale = w.no("outreach.approve", approval(&bound)).await;
    assert_eq!(stale.message, STALE);
    assert!(post.left(TO).is_empty());
    w.k.shutdown().await;
}

fn last_look(w: &World, client: &Value, sequence: &Value) -> Result<()> {
    let step = &sequence["steps"][0];
    let file: Attached = serde_json::from_value(step["files"][0].clone()).unwrap();
    let key = format!("outreach:{}:0", step["id"].as_str().unwrap());
    let guard = w.k.ext::<SendGuard>().unwrap();
    let email = EmailSend {
        key: &key,
        from: "con_one",
        thread: "fresh-thread",
        about: Some(("js_client", client["id"].as_str().unwrap())),
        subject: step["subject"].as_str().unwrap(),
        text: step["text"].as_str().unwrap(),
        attachments: &[Some(file)],
    };
    w.k.db().read(|db| (guard.0)(&w.c, db, "gmail", TO, Some("service"), Some(&email)))
}

#[tokio::test(flavor = "multi_thread")]
async fn replacing_the_document_blocks_a_queued_pack_and_the_last_inbox_check() {
    let (w, post) = desk().await;
    let p = w.ready("Aya Test", "+447700900198").await;
    let opportunity = w.chosen(&p, "Orbit Labs").await;
    let client = client(&w, &p.id).await;
    let cv = w.cv(&p, &opportunity).await;
    w.ok("careers.document_file", json!({"id": cv["id"]})).await;
    let pack =
        w.ok("careers.application_prepare", json!({"opportunity_id": opportunity, "cv_id": cv["id"]})).await;

    let draft = w.ok("careers.review_email_prepare", prepare(&client, &pack, "papers")).await;
    let approved = w.ok("outreach.approve", approval(&draft)).await;
    assert_eq!(approved["steps"][0]["state"], "approved", "{approved}");
    let saved = read_client(&w, &client).await;
    // The fixture uses the final dispatch guard directly so the check runs after preflight.
    step_state(&w, &approved, "sending");
    last_look(&w, &client, &approved).unwrap();
    let changed = w.ok("careers.document_draft", json!({
        "candidate_id": p.id, "opportunity_id": opportunity, "kind": "cv",
        "lines": [{"kind": "claim", "text": "Cut refund time by 18% using SQL", "evidence_ids": [p.cut]}]
    })).await;
    assert_eq!(changed["state"], "ready", "{changed}");
    let invalidated = w.ok("careers.application", json!({"id": pack["id"]})).await;
    assert_eq!(invalidated["state"], "preparing");
    assert_eq!(invalidated["fingerprint"], pack["fingerprint"]);
    assert_eq!(read_client(&w, &client).await["fields"], saved["fields"]);
    let blocked = last_look(&w, &client, &approved).unwrap_err();
    assert_eq!((blocked.code, blocked.message.as_str()), (Code::NotAllowedNow, STALE));
    step_state(&w, &approved, "approved");
    w.later(30 * MINUTE).await;
    assert!(post.left(TO).is_empty());
    let held = w.ok("outreach.get", json!({"id": draft["id"]})).await;
    assert_eq!(held["reason"], STALE, "{held}");

    w.ok("careers.document_file", json!({"id": changed["id"]})).await;
    let replacement = w
        .ok("careers.application_prepare", json!({"opportunity_id": opportunity, "cv_id": changed["id"]}))
        .await;
    let fresh = w.ok("careers.review_email_prepare", prepare(&saved, &replacement, "papers")).await;
    assert_eq!(fresh["id"], draft["id"]);
    assert_eq!(fresh["steps"][0]["state"], "draft");
    assert_ne!(fresh["steps"][0]["files"][0]["sha256"], draft["steps"][0]["files"][0]["sha256"]);
    assert_ne!(fresh["steps"][0]["fingerprint"], draft["steps"][0]["fingerprint"]);
    w.k.shutdown().await;
}

fn step_state(w: &World, sequence: &Value, state: &str) {
    let id = sequence["steps"][0]["id"].as_str().unwrap();
    w.c.write(|tx| {
        tx.execute("UPDATE outreach_steps SET state=? WHERE id=?", [state, id])?;
        Ok(())
    })
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn taking_back_an_application_holds_its_approved_handoff_email() {
    let (w, post) = desk().await;
    let candidate = w.ready("Aya Test", "+447700900199").await;
    let opportunity = w.chosen(&candidate, "Orbit Labs").await;
    let client = client(&w, &candidate.id).await;
    let cv = w.cv(&candidate, &opportunity).await;
    w.ok("careers.document_file", json!({"id": cv["id"]})).await;
    let app = w
        .ok(
            "careers.application_prepare",
            json!({
                "opportunity_id": opportunity, "cv_id": cv["id"]
            }),
        )
        .await;
    let yes = w.says(&candidate.id, "Yes").await;
    let handed = w
        .ok(
            "careers.application_approve",
            json!({
                "id": app["id"], "fingerprint": app["fingerprint"], "statement_id": yes, "quote": "Yes"
            }),
        )
        .await;
    assert_eq!(handed["state"], "handed_over");
    w.calm().await;
    let todos = w.todos("apply_yourself").await;
    let [todo] = todos.as_slice() else { panic!("{todos:?}") };
    assert_eq!(todo["data"]["application_id"], app["id"]);
    assert_eq!(todo["data"]["fingerprint"], app["fingerprint"]);

    let mut input = json!({
        "recipient": {"address": TO, "channel": "email"},
        "from": {"connection_id": "con_one"},
        "about": {"type": "js_client", "id": client["id"]},
        "basis": {"type": "js_client", "id": client["id"]},
        "approval": "each",
        "purpose": "service",
        "steps": [{
            "subject": "Ready to send: Product Manager at Orbit Labs",
            "text": "The papers you said yes to are attached. Please send the application yourself.",
            "files": [handed["pack"]["cv"]["file_id"]]
        }]
    });
    const WITHDRAWN: &str = "This application changed after it was shown.";
    // Old desk drafts with application files and no binding must also be held.
    assert_eq!(w.no("outreach.start", input.clone()).await.message, WITHDRAWN);
    input["basis"]["requires"] =
        json!({"type": "application", "id": "app_other", "version": todo["data"]["fingerprint"]});
    assert_eq!(w.no("outreach.start", input.clone()).await.message, WITHDRAWN);
    input["basis"]["requires"]["id"] = todo["data"]["application_id"].clone();
    input["basis"]["requires"]["version"] = json!("old");
    assert_eq!(w.no("outreach.start", input.clone()).await.message, WITHDRAWN);
    input["basis"]["requires"]["version"] = todo["data"]["fingerprint"].clone();
    let draft = w.ok("outreach.start", input).await;
    assert_eq!(draft["basis"]["requires"]["version"], app["fingerprint"]);
    w.ok("careers.todo_finish", json!({"id": todo["id"], "note": "The letter is prepared."})).await;
    let approved = w.ok("outreach.approve", approval(&draft)).await;
    assert_eq!(approved["steps"][0]["state"], "approved", "{approved}");
    assert!(post.left(TO).is_empty());

    // Use the real inbox guard with a synthetic in-flight state to cover a withdrawal
    // after the sequence has already passed its check.
    step_state(&w, &approved, "sending");
    last_look(&w, &client, &approved).unwrap();
    let withdrawn =
        w.ok("careers.application_withdraw", json!({"id": app["id"], "why": "Take it back"})).await;
    assert_eq!(withdrawn["state"], "withdrawn");
    let error = last_look(&w, &client, &approved).unwrap_err();
    assert_eq!((error.code, error.message.as_str()), (Code::NotAllowedNow, WITHDRAWN));

    // Restore the approved queue state so the worker also checks the withdrawal after the delay.
    step_state(&w, &approved, "approved");
    w.later(30 * MINUTE).await;
    assert!(post.left(TO).is_empty());
    let held = w.ok("outreach.get", json!({"id": draft["id"]})).await;
    assert_eq!(held["reason"], WITHDRAWN, "{held}");
    w.k.shutdown().await;
}
