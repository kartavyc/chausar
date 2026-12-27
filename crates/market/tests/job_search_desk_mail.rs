//! Exercise the desk's dispatch guard with synthetic messages and a local sandbox mailbox.

use chausar_connect::inbox::{EmailSend, SendGuard};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Code, Ctx, Result, testkit};
use chausar_market::{Modules, load, scratch_engine};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

const TO: &str = "aniya@desk.example";
const ENDED: &str = "The service has ended for this candidate.";

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

fn approval(sequence: &Value) -> Value {
    let step = &sequence["steps"][0];
    json!({"id": sequence["id"], "step": step["id"], "fingerprint": step["fingerprint"]})
}

fn dispatch(c: &Ctx, db: &Connection, sequence: &Value, text: &str) -> Result<()> {
    let step = &sequence["steps"][0];
    let key = format!("outreach:{}:0", step["id"].as_str().unwrap());
    let msg = EmailSend {
        key: &key,
        from: "con_desk",
        thread: "existing_conversation",
        about: Some(("js_client", sequence["about"]["id"].as_str().unwrap())),
        subject: step["subject"].as_str().unwrap(),
        text,
        attachments: &[],
    };
    let guard = c.k.ext::<SendGuard>().unwrap();
    (guard.0)(
        c,
        db,
        sequence["recipient"]["channel"].as_str().unwrap(),
        TO,
        sequence["purpose"].as_str(),
        Some(&msg),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn closing_stops_desk_mail_and_only_the_bound_last_letter_can_leave() {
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
    let installed = call(
        &c,
        "playbooks.install",
        json!({"files": files, "answers": answers, "fingerprint": plan["fingerprint"]}),
    )
    .await;
    let installation = &installed["installation"];
    let candidate =
        call(&c, "careers.candidate_create", json!({"name": "Aniya Example", "email": TO, "is_test": true}))
            .await;
    let desk = call(
        &c,
        "objects.create",
        json!({"type": "js_client", "fields": {
            "name": candidate["name"], "candidate": candidate["id"], "ref": candidate["ref"],
            "email": TO, "service_email_confirmed": true
        }}),
    )
    .await;
    let client = desk["id"].as_str().unwrap();
    let about = json!({"type": "js_client", "id": client});
    c.write(|tx| {
        tx.execute("UPDATE objects SET state='active' WHERE id=?", [client])?;
        Ok(())
    })
    .unwrap();

    let report = json!({
        "recipient": {"address": TO, "channel": "email"}, "from": {"connection_id": "con_desk"},
        "about": about, "purpose": "service", "basis": about, "approval": "each",
        "steps": [{"subject": "Your week at the desk", "text": "Here is this week's report."},
                  {"text": "Here is the copy you asked for.", "after_days": 2}]
    });
    let draft = call(&c, "outreach.start", report.clone()).await;
    let approved = call(&c, "outreach.approve", approval(&draft)).await;
    let draft_step = approved["steps"][0]["id"].as_str().unwrap();
    let report_text = approved["steps"][0]["text"].as_str().unwrap();

    // The inbox has already accepted the message for dispatch. Check the same approved message
    // in both race windows before the stop job gets a chance to change Outreach's records.
    c.write(|tx| {
        tx.execute("UPDATE outreach_steps SET state='sending' WHERE id=?", [draft_step])?;
        dispatch(&c, tx, &approved, report_text)?;
        tx.execute("UPDATE careers_candidates SET state='closed' WHERE id=?", [candidate["id"].as_str()])?;
        assert_eq!(dispatch(&c, tx, &approved, report_text).unwrap_err().message, ENDED);
        tx.execute("UPDATE careers_candidates SET state='picked' WHERE id=?", [candidate["id"].as_str()])?;
        for stage in ["leaving", "left", "declined"] {
            tx.execute("UPDATE objects SET state=? WHERE id=?", params![stage, client])?;
            assert_eq!(dispatch(&c, tx, &approved, report_text).unwrap_err().message, ENDED);
        }
        tx.execute("UPDATE objects SET state='active' WHERE id=?", [client])?;
        tx.execute("UPDATE outreach_steps SET state='approved' WHERE id=?", [draft_step])?;
        Ok(())
    })
    .unwrap();

    let mut standalone = report.clone();
    standalone.as_object_mut().unwrap().remove("about");
    let standalone = call(&c, "outreach.start", standalone).await;
    call(
        &c,
        "careers.candidate_close",
        json!({"id": candidate["id"], "why": "The candidate asked to leave."}),
    )
    .await;
    let stopped = call(&c, "outreach.get", json!({"id": approved["id"]})).await;
    assert_eq!(stopped["state"], "stopped");
    assert_eq!(stopped["steps"][0]["state"], "cancelled");
    assert_eq!(stopped["steps"][1]["state"], "cancelled");
    let untouched = call(&c, "outreach.get", json!({"id": standalone["id"]})).await;
    assert_eq!(untouched["steps"][0]["state"], "draft");
    assert_eq!(c.call("outreach.start", report.clone()).await.unwrap_err().message, ENDED);

    let departing = || async {
        testkit::eventually("the last letter is prepared for approval", || {
            c.read(|db| {
                Ok(db.query_row(
                    "SELECT state='leaving' AND fields ->> '$.final_notice_step' IS NOT NULL FROM objects WHERE id=?",
                    [client],
                    |r| r.get::<_, bool>(0),
                )?)
            })
            .unwrap()
        })
        .await;
        call(&c, "objects.get", json!({"id": client})).await
    };

    // This candidate has no confirmed profile, so starting again returns them to the invitation.
    let first = departing().await;
    let old_notice = call(&c, "outreach.get", json!({"id": first["fields"]["final_notice_sequence"]})).await;
    let restarted = call(
        &c,
        "careers.candidate_reopen",
        json!({"id": candidate["id"], "why": "They asked us to start again."}),
    )
    .await;
    assert_eq!(restarted["stage"], "picked");
    testkit::eventually("the desk restarts at the invitation and clears the last letter", || {
        c.read(|db| {
            Ok(db.query_row(
                "SELECT state='invited' AND fields ->> '$.final_notice_sequence' IS NULL
                     AND fields ->> '$.final_notice_step' IS NULL FROM objects WHERE id=?",
                [client],
                |r| r.get::<_, bool>(0),
            )?)
        })
        .unwrap()
    })
    .await;
    let err = c.call("outreach.approve", approval(&old_notice)).await.unwrap_err();
    assert_eq!(err.message, ENDED);

    call(&c, "careers.candidate_close", json!({"id": candidate["id"], "why": "They left again."})).await;
    let departing = departing().await;
    assert_ne!(departing["fields"]["final_notice_sequence"], old_notice["id"]);
    let notice = call(&c, "outreach.get", json!({"id": departing["fields"]["final_notice_sequence"]})).await;
    let notice_step = notice["steps"][0]["id"].as_str().unwrap();
    assert_eq!(notice["steps"][0]["state"], "draft");
    let letter = call(
        &c,
        "playbooks.render",
        json!({"installation": installation, "record": client, "message": "last-letter"}),
    )
    .await;
    assert_eq!(notice["steps"][0]["text"], letter["body"]);
    let save = |step: Value| {
        call(&c, "objects.update", json!({"id": client, "fields": {"final_notice_step": step}}))
    };
    save(Value::Null).await;
    let err = c.call("outreach.approve", approval(&notice)).await.unwrap_err();
    assert_eq!(err.data.unwrap()["block"], "yes_missing");
    save(json!(notice_step)).await;
    let notice = call(&c, "outreach.approve", approval(&notice)).await;
    let text = notice["steps"][0]["text"].as_str().unwrap();
    c.write(|tx| {
        tx.execute("UPDATE outreach_steps SET state='sending' WHERE id=?", [notice_step])?;
        dispatch(&c, tx, &notice, text)?;
        assert_eq!(dispatch(&c, tx, &notice, "Different words.").unwrap_err().code, Code::NotAllowedNow);
        tx.execute(
            "UPDATE objects SET fields=json_set(fields,'$.name','Aniya Changed') WHERE id=?",
            [client],
        )?;
        assert_eq!(dispatch(&c, tx, &notice, text).unwrap_err().message, ENDED);
        tx.execute(
            "UPDATE objects SET fields=json_set(fields,'$.name',?1) WHERE id=?2",
            params![candidate["name"].as_str(), client],
        )?;
        tx.execute(
            "UPDATE objects SET fields=json_set(fields,'$.final_notice_step',?1) WHERE id=?2",
            params![draft_step, client],
        )?;
        assert_eq!(dispatch(&c, tx, &notice, text).unwrap_err().data.unwrap()["block"], "yes_missing");
        Ok(())
    })
    .unwrap();
    let cutoff = k.now() - 183 * chausar_kernel::DAY;
    let activity = |at| {
        c.write(|tx| {
            tx.execute(
                "UPDATE careers_candidates SET last_activity_at=? WHERE id=?",
                params![at, candidate["id"].as_str()],
            )?;
            Ok(())
        })
        .unwrap();
    };
    activity(cutoff + 1);
    call(&c, "careers.tick", json!({})).await;
    assert_eq!(call(&c, "objects.get", json!({"id": client})).await["state"], "leaving");
    activity(cutoff);
    call(&c, "careers.tick", json!({})).await;
    assert_eq!(c.call("objects.get", json!({"id": client})).await.unwrap_err().code, Code::NotFound);
    assert_eq!(
        call(&c, "careers.candidate", json!({"id": candidate["id"]})).await["candidate"]["name"],
        "Erased"
    );

    k.shutdown().await;
    std::fs::remove_dir_all(home).unwrap();
}
