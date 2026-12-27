//! Employer email consent through the real Careers and Outreach operations.

mod common;

use chausar_connect::inbox::{EmailSend, SendGuard};
use chausar_kernel::Code;
use chausar_kernel::rusqlite::params;
use common::{Make, Ready, World, post::Post};
use serde_json::{Value, json};

const TO: &str = "recruiter@orbitlabs.example";

async fn desk() -> (World, Ready, String) {
    let w = Make { post: Some(Post::default()), ..Default::default() }.go().await;
    let candidate = w.ready("Asha Nair", "+447700900142").await;
    let opportunity = w.chosen(&candidate, "Orbit Labs").await;
    (w, candidate, opportunity)
}

async fn approach(w: &World, opportunity: &str) -> Value {
    w.ok("careers.approach_start", json!({"opportunity_id": opportunity, "email": TO, "connection_id": "con_one", "emails": [
        {"subject": "Product Manager role", "text": "Hello, I would like to discuss the Product Manager role."},
        {"working_days": 4, "text": "Hello, did you have a moment to look at my note?"}
    ]})).await
}

fn generic(s: &Value, n: usize) -> Value {
    json!({ "id": s["id"], "step": s["steps"][n - 1]["id"], "fingerprint": s["steps"][n - 1]["fingerprint"] })
}

fn answer(s: &Value, n: usize, said: &str, quote: &str) -> Value {
    json!({ "sequence_id": s["id"], "step": n, "fingerprint": s["steps"][n - 1]["fingerprint"], "statement_id": said, "quote": quote })
}

#[tokio::test(flavor = "multi_thread")]
async fn generic_single_and_bulk_approval_require_a_fresh_unambiguous_answer() {
    let (w, p, opportunity) = desk().await;
    let too_early = w.says(&p.id, "Yes").await;
    w.k.clock().advance(1);
    let s = approach(&w, &opportunity).await;
    let one = generic(&s, 1);
    assert_eq!(w.no("outreach.approve", one.clone()).await.code, Code::NotAllowedNow);
    let many = w.ok("outreach.approve_many", json!({ "messages": [one] })).await;
    assert_eq!(many["approved"], 0, "{many}");
    let missing = json!({"sequence_id": s["id"], "step": 1, "fingerprint": s["steps"][0]["fingerprint"]});
    assert_eq!(w.no("careers.approach_approve", missing).await.code, Code::Conflict);
    assert_eq!(w.no("careers.approach_approve", answer(&s, 1, &too_early, "Yes")).await.code, Code::Conflict);

    w.k.clock().advance(1);
    for (reply, quote) in [("No", "No"), ("Yes, but wait", "Yes"), ("Yes, but wait", "Yes, but wait")] {
        let said = w.says(&p.id, reply).await;
        assert!(matches!(
            w.no("careers.approach_approve", answer(&s, 1, &said, quote)).await.code,
            Code::Conflict | Code::InvalidInput
        ));
    }
    let yes = w.says(&p.id, "हाँ!").await;
    w.ok("careers.approach_approve", answer(&s, 1, &yes, "हाँ!")).await;
    assert_eq!(w.no("careers.approach_approve", answer(&s, 2, &yes, "हाँ!")).await.code, Code::Conflict);
    assert_eq!(w.no("outreach.approve", generic(&s, 2)).await.code, Code::NotAllowedNow);
}

#[tokio::test(flavor = "multi_thread")]
async fn edits_create_a_new_version_and_attachments_cannot_be_added() {
    let (w, p, opportunity) = desk().await;
    let s = approach(&w, &opportunity).await;
    let id = &s["id"];
    let e = w.no("outreach.revise", json!({ "id": id, "step": "1", "files": ["fil_local_cv"] })).await;
    assert!(e.message.contains("attachments"), "{e:?}");
    w.k.clock().advance(1);
    let yes = w.says(&p.id, "Yes").await;
    w.ok("careers.approach_approve", answer(&s, 1, &yes, "Yes")).await;
    w.ok(
        "outreach.revise",
        json!({ "id": id, "step": "1", "text": "Hello, could we speak about the role?" }),
    )
    .await;
    let restored =
        w.ok("outreach.revise", json!({ "id": id, "step": "1", "text": s["steps"][0]["text"] })).await;
    assert_ne!(s["steps"][0]["fingerprint"], restored["steps"][0]["fingerprint"]);
    assert_eq!(w.no("careers.approach_approve", answer(&s, 1, &yes, "Yes")).await.code, Code::Conflict);
    assert_eq!(
        w.no("careers.approach_approve", answer(&restored, 1, &yes, "Yes")).await.code,
        Code::Conflict
    );
    assert_eq!(w.no("outreach.approve", generic(&restored, 1)).await.code, Code::NotAllowedNow);
    assert_eq!(w.approve_email(id, 1).await["steps"][0]["state"], "approved");
}

#[tokio::test(flavor = "multi_thread")]
async fn dispatch_rechecks_the_exact_email_and_the_candidate_answer() {
    let (w, p, opportunity) = desk().await;
    let s = approach(&w, &opportunity).await;
    // The attempt for a direct send is stopped by the same preflight the real inbox calls.
    let e = w.no("inbox.send", json!({"to": TO, "channel": "gmail", "from": s["from"], "purpose": s["purpose"], "about": s["about"], "text": s["steps"][0]["text"], "key": "direct-mail"})).await;
    assert_eq!(e.code, Code::Denied, "{e:?}");
    let approved = w.approve_email(&s["id"], 1).await;
    let st = &approved["steps"][0];
    let step = st["id"].as_str().unwrap();
    w.k.db()
        .write(|tx| {
            tx.execute("UPDATE outreach_steps SET state='sending' WHERE id=?", [step])?;
            Ok(())
        })
        .unwrap();
    let key = format!("outreach:{step}:0");
    let mut email = EmailSend {
        key: &key,
        from: "con_one",
        thread: "new-thread",
        about: Some(("candidate", s["about"]["id"].as_str().unwrap())),
        subject: st["subject"].as_str().unwrap(),
        text: st["text"].as_str().unwrap(),
        attachments: &[],
    };
    let guard = w.k.ext::<SendGuard>().unwrap();
    let last = |email: &EmailSend<'_>| {
        w.k.db().read(|db| (guard.0)(&w.c, db, "gmail", TO, Some("job_application"), Some(email)))
    };
    last(&email).unwrap();
    let inline = [None];
    email.attachments = &inline;
    assert_eq!(last(&email).unwrap_err().code, Code::NotAllowedNow);
    email.attachments = &[];
    email.subject = "Other words";
    assert_eq!(last(&email).unwrap_err().code, Code::NotAllowedNow);
    email.subject = st["subject"].as_str().unwrap();
    w.k.db()
        .write(|tx| {
            tx.execute("UPDATE careers_statements SET used_for=NULL WHERE candidate_id=?", [&p.id])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(last(&email).unwrap_err().code, Code::NotAllowedNow);
    w.k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE outreach_sequences SET thread_id=? WHERE id=?",
                [email.thread, s["id"].as_str().unwrap()],
            )?;
            Ok(())
        })
        .unwrap();
    email.key = "direct-reply";
    email.about = None;
    let e = w.k.db().read(|db| (guard.0)(&w.c, db, "gmail", TO, None, Some(&email))).unwrap_err();
    assert_eq!(e.code, Code::NotAllowedNow);
}

#[tokio::test(flavor = "multi_thread")]
async fn whole_sequence_approval_binds_one_answer_to_each_reviewed_email() {
    let (w, p, opportunity) = desk().await;
    w.ok("careers.candidate_approvals", json!({"id": p.id, "level": "sequence"})).await;
    let s = approach(&w, &opportunity).await;
    let whole = json!({ "id": s["id"], "fingerprint": s["fingerprint"] });
    assert_eq!(w.no("outreach.approve", whole).await.code, Code::NotAllowedNow);
    w.k.clock().advance(1);
    let yes = w.says(&p.id, "Yes").await;
    let approved = w
        .ok(
            "careers.approach_approve",
            json!({
                "sequence_id": s["id"], "fingerprint": s["fingerprint"], "statement_id": yes, "quote": "Yes"
            }),
        )
        .await;
    assert!(approved["steps"].as_array().unwrap().iter().all(|x| x["state"] == "approved"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_claim_in_another_workspace_does_not_block_an_approach() {
    let (w, _, opportunity) = desk().await;
    let other = w.ok("workspaces.create", json!({"name": "Another desk", "kind": "business"})).await;
    w.k.db().write(|tx| {
        tx.execute("INSERT INTO careers_outreach(sequence_id,workspace_id,candidate_id,opportunity_id,recipient,steps,created_at) VALUES('seq_elsewhere',?,'can_elsewhere','opp_elsewhere',?,1,?)", params![other["id"].as_str().unwrap(), TO, tx.now])?;
        Ok(())
    }).unwrap();
    assert_eq!(approach(&w, &opportunity).await["state"], "needs_approval");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_undated_email_cannot_use_an_earlier_unrelated_reply() {
    let (w, p, opportunity) = desk().await;
    let stale = w.says(&p.id, "Yes").await;
    w.k.clock().advance(5);
    let s = approach(&w, &opportunity).await;
    w.k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE outreach_steps SET revised_at=0 WHERE sequence_id=?",
                [s["id"].as_str().unwrap()],
            )?;
            Ok(())
        })
        .unwrap();
    let s = w.ok("outreach.get", json!({"id":s["id"]})).await;
    assert_eq!(w.no("careers.approach_approve", answer(&s, 1, &stale, "Yes")).await.code, Code::Conflict);
    w.k.clock().advance(1);
    let edited = w
        .ok("outreach.revise", json!({"id":s["id"], "step":"1", "text":"Hello, may I send more details?"}))
        .await;
    w.k.clock().advance(1);
    let yes = w.says(&p.id, "Yes").await;
    w.ok("careers.approach_approve", answer(&edited, 1, &yes, "Yes")).await;
}
