//! A synthetic PDF exercises the Desk recipient gate independently of invoice issuance.

use base64::{Engine, engine::general_purpose::STANDARD};
use chausar_connect::{
    attach::Attached,
    inbox::{EmailSend, SendGuard},
};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Ctx, Result, testkit};
use chausar_market::{Modules, load, scratch_engine};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

const ORIGINAL: &str = "leena+desk@example.test";
const REPLACEMENT: &str = "leena+private@example.test";

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

fn dispatch(c: &Ctx, db: &Connection, sequence: &Value, to: &str) -> Result<()> {
    let step = &sequence["steps"][0];
    let key = format!("outreach:{}:0", step["id"].as_str().unwrap());
    let files: Vec<Attached> = serde_json::from_value(step["files"].clone()).unwrap();
    assert_eq!(files.len(), 1);
    let proof: Vec<_> = files.into_iter().map(Some).collect();
    let mail = EmailSend {
        key: &key,
        from: "con_desk",
        thread: "synthetic_desk_thread",
        about: Some(("js_client", sequence["about"]["id"].as_str().unwrap())),
        subject: step["subject"].as_str().unwrap(),
        text: step["text"].as_str().unwrap(),
        attachments: &proof,
    };
    let guard = c.k.ext::<SendGuard>().unwrap();
    (guard.0)(c, db, sequence["recipient"]["channel"].as_str().unwrap(), to, Some("service"), Some(&mail))
}

// Probe the connector's last check after Outreach has claimed the approved step. Leave the
// normal countdown in place and do not call a transport.
fn probe(c: &Ctx, sequence: &Value, to: &str) -> Result<()> {
    c.write(|tx| {
        assert_eq!(sequence["steps"][0]["state"], "approved");
        tx.execute_batch("SAVEPOINT dispatch_probe")?;
        tx.execute(
            "UPDATE outreach_steps SET state='sending' WHERE id=?",
            [sequence["steps"][0]["id"].as_str()],
        )?;
        let result = dispatch(c, tx, sequence, to);
        tx.execute_batch("ROLLBACK TO dispatch_probe; RELEASE dispatch_probe")?;
        Ok(result)
    })?
}

async fn change_address(c: &Ctx, client: &Value, candidate: &Value, email: &str) {
    call(
        c,
        "objects.update",
        json!({"id": client, "fields": {"email": email, "service_email_confirmed": false}}),
    )
    .await;
    call(c, "careers.candidate_contact_set", json!({"id": candidate, "email": email})).await;
    call(c, "objects.update", json!({"id": client, "fields": {"service_email_confirmed": true}})).await;
}

async fn approve(c: &Ctx, draft: &Value) -> Value {
    let step = &draft["steps"][0];
    call(
        c,
        "outreach.approve",
        json!({"id": draft["id"], "step": step["id"], "fingerprint": step["fingerprint"]}),
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approved_desk_attachment_needs_the_current_unambiguous_service_address() {
    let modules: Modules = Arc::new(chausar_engine::modules);
    let (k, home) = scratch_engine(&modules).await;
    let c = testkit::owner(&k);
    call(&c, "sandbox.connect", json!({"ids": ["con_desk"]})).await;
    let files =
        load::read_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../playbooks/job-search-service"))
            .unwrap();
    let answers = json!({
        "business_name": "Practice Desk", "owner_name": "Mira Example", "city": "Pune",
        "desk_mailbox": "con_desk", "form_link": "https://desk.example/join",
        "payment_details": "Practice Desk account", "accounts_kept_years": "8"
    });
    let plan = call(&c, "playbooks.preview", json!({"files": files, "answers": answers})).await;
    call(
        &c,
        "playbooks.install",
        json!({"files": files, "answers": answers, "fingerprint": plan["fingerprint"]}),
    )
    .await;
    let candidate = call(
        &c,
        "careers.candidate_create",
        json!({"name": "Leena Example", "email": ORIGINAL, "is_test": true}),
    )
    .await;
    let client = call(
        &c,
        "objects.create",
        json!({"type": "js_client", "fields": {
            "name": candidate["name"], "candidate": candidate["id"], "ref": candidate["ref"],
            "email": ORIGINAL, "service_email_confirmed": true
        }}),
    )
    .await;
    let id = &client["id"];
    c.write(|tx| {
        tx.execute("UPDATE objects SET state='active' WHERE id=?", [id.as_str()])?;
        Ok(())
    })
    .unwrap();
    let pdf = call(
        &c,
        "files.write",
        json!({"path": "candidate-paper.pdf", "base64": STANDARD.encode(b"%PDF-1.4\n%%EOF\n")}),
    )
    .await;
    let about = json!({"type": "js_client", "id": id});
    let request = json!({
        "recipient": {"address": ORIGINAL, "channel": "email"}, "from": {"connection_id": "con_desk"},
        "about": about, "purpose": "service", "basis": about, "approval": "each",
        "steps": [{"subject": "Your document", "text": "Here is your document from the desk.", "files": [pdf["id"]]}]
    });
    let draft = call(&c, "outreach.start", request.clone()).await;
    assert_eq!(call(&c, "outreach.start", request.clone()).await["id"], draft["id"]);
    let approved = approve(&c, &draft).await;
    probe(&c, &approved, ORIGINAL).unwrap();
    assert_eq!(probe(&c, &approved, REPLACEMENT).unwrap_err().data.unwrap()["block"], "cannot_go");

    let now = k.now();
    change_address(&c, id, &candidate["id"], REPLACEMENT).await;
    assert_eq!(probe(&c, &approved, ORIGINAL).unwrap_err().data.unwrap()["block"], "cannot_go");
    change_address(&c, id, &candidate["id"], ORIGINAL).await;
    assert_eq!(k.now(), now);
    assert_eq!(probe(&c, &approved, ORIGINAL).unwrap_err().data.unwrap()["block"], "cannot_go");

    let due = approved["next_at"].as_i64().unwrap();
    assert!(due > now);
    k.clock().advance(due - now + 1);
    testkit::eventually("the stale attachment loses its approval at the end of the countdown", || {
        c.read(|db| {
            Ok(db.query_row(
                "SELECT state='draft' AND approved_fingerprint IS NULL FROM outreach_steps WHERE id=?",
                [approved["steps"][0]["id"].as_str()],
                |r| r.get::<_, bool>(0),
            )?)
        })
        .unwrap()
    })
    .await;
    call(&c, "outreach.stop", json!({"id": approved["id"]})).await;
    let fresh = call(&c, "outreach.start", request).await;
    let fresh = approve(&c, &fresh).await;
    probe(&c, &fresh, ORIGINAL).unwrap();
    call(
        &c,
        "objects.create",
        json!({"type": "js_client", "fields": {
            "name": "Duplicate Example", "candidate": candidate["id"], "ref": "other-reference",
            "email": ORIGINAL, "service_email_confirmed": true
        }}),
    )
    .await;
    assert_eq!(probe(&c, &fresh, ORIGINAL).unwrap_err().data.unwrap()["block"], "cannot_go");
    assert_eq!(call(&c, "sandbox.outbox", json!({})).await["count"], 0);

    k.shutdown().await;
    std::fs::remove_dir_all(home).unwrap();
}
