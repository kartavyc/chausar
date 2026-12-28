//! Fees from the installed playbook, with only synthetic records and the local sandbox mailbox.

use chausar_business::{objects, ops_objects::JOB_SEARCH_FEE_REVIEW_SOURCE};
use chausar_kernel::{Actor, Clock, Code, Ctx, DAY, HOUR, Module, NewEvent, rusqlite::params, testkit};
use chausar_market::check::{senders::Senders, standins};
use chausar_market::{format::DEFAULT_TODAY, load};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const OLD_SOURCE: &str = "playbooks.job_search_fee_bind";
const EMAIL: &str = "leena@practice.example";

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

struct Desk {
    c: Ctx,
    home: PathBuf,
    installation: Value,
    record: Value,
}

impl Desk {
    async fn install() -> Self {
        let mut modules: Vec<Box<dyn Module>> = chausar_engine::modules()
            .into_iter()
            .filter_map(|m| match m.name() {
                "files" => Some(Box::new(standins::Files(m)) as Box<dyn Module>),
                "careers" => Some(Box::new(standins::Careers(m))),
                "content" => Some(Box::new(standins::Library(m))),
                name if standins::MODULES.contains(&name) => Some(m),
                _ => None,
            })
            .collect();
        modules.push(Box::new(Senders::default()));
        modules.extend(standins::model());
        let home = testkit::temp_home();
        let path = home.root().to_path_buf();
        let today = chausar_market::show::day(DEFAULT_TODAY).unwrap();
        let k = testkit::open(home, Clock::manual(today * DAY + 10 * HOUR), modules);
        k.start().await.unwrap();
        let c = testkit::owner(&k);
        call(&c, "sandbox.connect", json!({"ids": ["con_fee_desk"]})).await;
        let files =
            load::read_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../playbooks/job-search-service"))
                .unwrap();
        let answers = json!({
            "business_name": "Practice Desk", "owner_name": "Mira Example", "city": "Pune",
            "desk_mailbox": "con_fee_desk", "form_link": "https://desk.example/join", "service_fee": "3000",
            "payment_details": "Practice Desk account", "accounts_kept_years": "8"
        });
        let plan = call(&c, "playbooks.preview", json!({"files": files, "answers": answers})).await;
        let inst = call(
            &c,
            "playbooks.install",
            json!({
                "files": files, "answers": answers, "fingerprint": plan["fingerprint"]
            }),
        )
        .await;
        let installation = inst["installation"].clone();
        call(&c, "playbooks.activate", json!({"installation": installation})).await;
        let candidate = call(
            &c,
            "careers.candidate_create",
            json!({
                "name": "Leena Example", "email": EMAIL, "is_test": true
            }),
        )
        .await;
        let client = call(
            &c,
            "objects.create",
            json!({"type": "js_client", "fields": {
                "name": candidate["name"], "candidate": candidate["id"], "ref": candidate["ref"],
                "email": EMAIL, "service_email_confirmed": true
            }}),
        )
        .await;
        let record = client["id"].clone();
        // Start after the profile and papers have been confirmed.
        c.write(|tx| {
            tx.execute("UPDATE objects SET state='active' WHERE id=?", [record.as_str().unwrap()])?;
            Ok(())
        })
        .unwrap();
        Self { c, home: path, installation, record }
    }

    async fn close(self) {
        self.c.k.shutdown().await;
        std::fs::remove_dir_all(self.home).unwrap();
    }

    async fn issued_invoice(&self) -> (Value, Value) {
        let c = &self.c;
        let ws = c.workspace().unwrap();
        let words = "सेवा का शुल्क ₹३,००० है।";
        let price = json!({"minor": 300000, "currency": "INR"});
        call(c, "careers.terms_set", json!({"term": "price", "value": price, "sentence": words})).await;
        let buyer = call(
            c,
            "objects.create",
            json!({"type":"customer", "fields": {
                "name": "Leena Example", "email": EMAIL, "address": "14 Lake Road, Pune 411001",
                "region": "Maharashtra"
            }}),
        )
        .await;
        call(c, "workspaces.update", json!({"id": ws, "settings": {"address": "3 Mill Lane, Pune 411001"}}))
            .await;
        // The letter workflow writes the wording. An unchanged sentence is absent from the bind's delta.
        call(c, "objects.update", json!({"id": self.record, "fields": {"fee_words": words}})).await;
        let charge =
            hex::encode(Sha256::digest(json!([JOB_SEARCH_FEE_REVIEW_SOURCE, price, null]).to_string()));
        call(
            c,
            "objects.update",
            json!({"id": self.record, "source": OLD_SOURCE, "fields": {
                "customer": buyer["id"], "fee_agreed_on": DEFAULT_TODAY, "fee_charge": charge
            }}),
        )
        .await;
        c.write(|tx| {
            let n = tx.execute(
                "UPDATE object_changes SET source=?1 WHERE workspace_id=?2 AND object_id=?3 AND source=?4",
                params![JOB_SEARCH_FEE_REVIEW_SOURCE, ws, self.record.as_str(), OLD_SOURCE],
            )?;
            assert_eq!(n, 1);
            Ok(())
        })
        .unwrap();
        c.k.clock().advance(40 * DAY);
        let bill = json!({"installation": self.installation, "record": self.record,
            "period": &DEFAULT_TODAY[..7], "rule": "service"});
        let prepared = call(c, "playbooks.bill", bill.clone()).await;
        assert_eq!(prepared["installations"][0]["drafts"][0]["amount_minor"], 300000, "{prepared:#}");
        let invoice = call(
            c,
            "money.invoice_issue",
            json!({"id": prepared["installations"][0]["drafts"][0]["invoice"]}),
        )
        .await;
        assert_eq!(invoice["state"], "issued");
        (bill, invoice)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_fee_quote_and_reply_review_recheck_decisions_saved_before_the_wording_check() {
    let desk = Desk::install().await;
    let words = "सेवा का शुल्क ₹३,००० है।";
    call(
        &desk.c,
        "careers.terms_set",
        json!({
            "term": "price", "value": {"minor": 300000, "currency": "INR"}, "sentence": words
        }),
    )
    .await;
    let input = json!({"installation": desk.installation, "record": desk.record});
    let quote = call(&desk.c, "playbooks.job_search_fee_quote", input.clone()).await;
    assert_eq!(quote["sentence"], words);
    assert!(quote["body"].as_str().unwrap().contains(words));
    let client = call(&desk.c, "objects.get", json!({"id": desk.record})).await;
    let candidate = client["fields"]["candidate"].as_str().unwrap();
    desk.c
        .write(|tx| {
            tx.execute(
                "INSERT INTO careers_terms(workspace_id,candidate_id,term,value,sentence,set_by,at)
                 SELECT workspace_id,?1,term,value,?2,set_by,at FROM careers_terms WHERE workspace_id=?3 AND term='price'",
                params![candidate, "The service costs ₹2,500.", desk.c.workspace()?],
            )?;
            Ok(())
        })
        .unwrap();
    let quote_error = desk.c.call("playbooks.job_search_fee_quote", input.clone()).await.unwrap_err();
    assert_eq!(quote_error.code, Code::Conflict);
    let workflow = desk.c.k.ctx(
        Actor::Workflow {
            workflow_id: "wfl_fee".into(),
            run_id: "run_fee".into(),
            step: Some("fee_yes".into()),
            reach: None,
        },
        desk.c.workspace().ok(),
    );
    let reply_error = workflow
        .call(
            OLD_SOURCE,
            json!({
                "installation": desk.installation, "record": desk.record, "version": 1,
                "statement": "st_old_quote", "thread": "thr_old_quote", "message": "msg_old_quote",
                "address": "14 Lake Road, Pune 411001", "region": "Maharashtra"
            }),
        )
        .await
        .unwrap_err();
    assert_eq!(reply_error.message, quote_error.message);
    desk.c.write(|tx| {
        tx.execute("UPDATE careers_terms SET sentence=NULL WHERE workspace_id=?1 AND candidate_id=?2 AND term='price'",
            params![desk.c.workspace()?, candidate])?;
        Ok(())
    }).unwrap();
    let missing = desk.c.call("playbooks.job_search_fee_quote", input).await.unwrap_err();
    assert_eq!(missing.message, quote_error.message);
    desk.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_old_fee_audit_cannot_draft_or_issue_a_job_search_invoice() {
    let desk = Desk::install().await;
    let c = &desk.c;
    let ws = c.workspace().unwrap();
    let fields = json!({"name": "Leena Example", "email": EMAIL, "address": "14 Lake Road, Pune 411001",
        "region": "Maharashtra"});
    assert_eq!(
        c.call(
            "objects.create",
            json!({
                "type": "customer", "fields": fields, "source": JOB_SEARCH_FEE_REVIEW_SOURCE
            })
        )
        .await
        .unwrap_err()
        .code,
        Code::InvalidInput
    );
    let buyer = call(c, "objects.create", json!({"type": "customer", "fields": fields})).await;
    let charge = hex::encode(Sha256::digest(
        json!([
            JOB_SEARCH_FEE_REVIEW_SOURCE, {"minor": 300000, "currency": "INR"}, null
        ])
        .to_string(),
    ));
    let fee_fields = json!({"customer": buyer["id"], "fee_agreed_on": DEFAULT_TODAY, "fee_charge": charge});
    assert_eq!(
        c.call(
            "objects.update",
            json!({
                "id": desk.record, "fields": fee_fields, "source": JOB_SEARCH_FEE_REVIEW_SOURCE
            })
        )
        .await
        .unwrap_err()
        .code,
        Code::InvalidInput
    );
    // The former source, even with the new checksum, cannot stand for the internal review.
    call(c, "objects.update", json!({"id": desk.record, "fields": fee_fields, "source": OLD_SOURCE})).await;
    call(c, "workspaces.update", json!({"id": ws, "settings": {"address": "3 Mill Lane, Pune 411001"}}))
        .await;
    c.k.clock().advance(40 * DAY);

    let bill = json!({"installation": desk.installation, "record": desk.record,
        "period": &DEFAULT_TODAY[..7], "rule": "service"});
    let blocked = call(c, "playbooks.bill", bill.clone()).await;
    assert_eq!(blocked["installations"][0]["drafts"], json!([]), "{blocked:#}");
    assert_eq!(
        blocked["installations"][0]["problems"][0]["problem"],
        "This fee agreement needs review before an invoice can be issued."
    );

    let set_proof = |from: &str, to: &str| {
        c.write(|tx| {
            let n = tx.execute(
                "UPDATE object_changes SET source=?1 WHERE workspace_id=?2 AND object_id=?3 AND source=?4 AND kind='updated'",
                params![to, ws, desk.record.as_str().unwrap(), from],
            )?;
            assert_eq!(n, 1);
            Ok(())
        }).unwrap();
    };
    // Seed an agreement under the new source to produce an otherwise valid linked draft, then
    // restore the legacy audit so invoice issuance is checked independently of bill planning.
    set_proof(OLD_SOURCE, JOB_SEARCH_FEE_REVIEW_SOURCE);
    let drafted = call(c, "playbooks.bill", bill).await;
    let entry = &drafted["installations"][0]["drafts"][0];
    assert_eq!(entry["amount_minor"], 300000, "{drafted:#}");
    let invoice = &entry["invoice"];
    set_proof(JOB_SEARCH_FEE_REVIEW_SOURCE, OLD_SOURCE);
    let denied = c.call("money.invoice_issue", json!({"id": invoice})).await.unwrap_err();
    assert_eq!(denied.code, Code::Conflict, "{denied:?}");
    assert_eq!(denied.message, "This fee agreement needs review before an invoice can be issued.");
    let saved = call(c, "objects.get", json!({"id": invoice})).await;
    assert_eq!(saved["state"], "draft");
    assert!(saved["fields"]["number"].is_null());
    desk.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_issued_legacy_bill_keeps_its_number_and_requires_review_of_the_old_price() {
    let desk = Desk::install().await;
    let (bill, invoice) = desk.issued_invoice().await;
    let c = &desk.c;
    let ws = c.workspace().unwrap();
    c.write(|tx| {
        tx.execute("UPDATE market_bills SET invoice_terms=NULL WHERE workspace_id=?1 AND invoice=?2",
            params![ws, invoice["id"].as_str()])?;
        tx.execute("UPDATE object_changes SET source=?1 WHERE workspace_id=?2 AND object_id=?3 AND source=?4",
            params![OLD_SOURCE, ws, desk.record.as_str(), JOB_SEARCH_FEE_REVIEW_SOURCE])?;
        tx.execute("UPDATE object_changes SET changes=json_set(changes, '$.fee_words.to', 'The service costs ₹2,500.')
            WHERE workspace_id=?1 AND object_id=?2 AND json_type(changes, '$.fee_words.to')='text'",
            params![ws, desk.record.as_str()])?;
        Ok(())
    }).unwrap();

    // The live Terms now say ₹3,000. The earlier letter and unique claim are still unreconciled.
    for _ in 0..2 {
        let billed = call(c, "playbooks.bill", bill.clone()).await;
        let entry = &billed["installations"][0];
        assert_eq!(entry["to_go_on"], json!([]), "{entry:#}");
        assert_eq!(entry["drafts"], json!([]));
        assert_eq!(entry["issued"][0]["invoice"], invoice["id"]);
        assert_eq!(entry["issued"][0]["letter"], "review");
        assert_eq!(entry["problems"][0]["invoice"], invoice["id"]);
    }
    let retained = call(c, "objects.get", json!({"id": invoice["id"]})).await;
    assert_eq!(retained["state"], "issued");
    assert_eq!(retained["fields"]["number"], invoice["fields"]["number"]);
    let (claims, stamped, letters): (i64, i64, i64) = c
        .read(|db| {
            Ok(db.query_row(
        "SELECT count(*),count(invoice_terms),(SELECT count(*) FROM outreach_steps WHERE workspace_id=?1)
          FROM market_bills WHERE workspace_id=?1 AND invoice=?2", params![ws, invoice["id"].as_str()],
        |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
    )?)
        })
        .unwrap();
    assert_eq!((claims, stamped, letters), (1, 0, 0));
    assert!(call(c, "insights.list", json!({})).await.to_string().contains("Review an issued invoice"));
    desk.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn recovery_uses_the_pdf_and_current_recipient_and_replaces_only_unsent_work() {
    let desk = Desk::install().await;
    let (bill, invoice) = desk.issued_invoice().await;
    let c = &desk.c;
    let ws = c.workspace().unwrap();
    // Use a small local PDF and its actual file digest. The test engine has no browser renderer.
    let pdf =
        call(c, "files.write", json!({"path":"synthetic-invoice.pdf", "base64":"JVBERi0xLjQKJSVFT0YK"}))
            .await;
    c.write(|tx| {
        objects::create(
            tx,
            ws,
            objects::NewObject {
                type_: "document_file".into(),
                fields: serde_json::from_value(
                    json!({"title":"Synthetic invoice PDF", "document":invoice["id"],
                "file_id":pdf["id"], "path":pdf["path"], "sha256":pdf["sha256"], "format":"pdf"}),
                )?,
                links: vec![],
                origin: None,
                state: None,
            },
            &objects::Source { source: Some("money.document_file".into()) },
            objects::Managed::Yes,
        )?;
        Ok(())
    })
    .unwrap();
    let about = json!({"type":"js_client", "id": desk.record});
    let mut letter = json!({
        "recipient": {"address": EMAIL,"channel":"email"}, "from": {"connection_id":"con_fee_desk"},
        "about": about, "basis": about, "purpose":"service", "approval":"each",
        "steps": [{"subject":"Your invoice", "text":"Your invoice from Practice Desk is attached.", "files":[pdf["id"]]}],
    });
    let expected = &invoice["fields"]["number"].as_str().unwrap();
    let mut unrelated = letter.clone();
    unrelated["steps"] = json!([{"subject": format!("Question about {expected} and your records"),
        "text":"Please check the spelling of your postal address."}]);
    let unrelated = call(c, "outreach.start", unrelated).await;
    let recovered = call(c, "playbooks.bill", bill.clone()).await;
    assert_eq!(recovered["installations"][0]["to_go_on"][0]["invoice"], invoice["id"], "{recovered:#}");
    call(c, "outreach.stop", json!({"id": unrelated["id"]})).await;

    // A genuine managed PDF counts even when the subject bears no invoice number.
    let old = call(c, "outreach.start", letter.clone()).await;
    c.write(|tx| {
        tx.execute(
            "UPDATE outreach_sequences SET created_by=(SELECT 'workflow:' || (item.value ->> '$.id')
               FROM market_installations inst, json_each(inst.items) item
               WHERE inst.workspace_id=?1 AND inst.id=?2 AND item.value ->> '$.key'='workflow:bill-agreed-fees')
             WHERE workspace_id=?1 AND id=?3", params![ws, desk.installation.as_str(), old["id"].as_str()],
        )?;
        Ok(())
    }).unwrap();
    let approved = call(
        c,
        "outreach.approve",
        json!({"id":old["id"], "step":old["steps"][0]["id"],
        "fingerprint":old["steps"][0]["fingerprint"]}),
    )
    .await;
    assert_eq!(approved["steps"][0]["state"], "approved");
    let waiting = call(c, "playbooks.bill", bill.clone()).await;
    assert_eq!(waiting["installations"][0]["issued"][0]["letter"], "waiting", "{waiting:#}");
    assert_eq!(waiting["installations"][0]["to_go_on"], json!([]));

    // A same-address reconfirmation after an address change does not revive the old approval.
    c.write(|tx| {
        tx.emit(NewEvent::new(
            ws,
            "objects",
            "updated",
            desk.record.as_str().unwrap(),
            json!({"changed":["email","service_email_confirmed"]}),
        ))?;
        Ok(())
    })
    .unwrap();
    let ready = call(c, "playbooks.bill", bill.clone()).await;
    assert_eq!(ready["installations"][0]["to_go_on"][0]["invoice"], invoice["id"], "{ready:#}");
    let stopped = call(c, "outreach.get", json!({"id":old["id"]})).await;
    assert_eq!(stopped["state"], "stopped");
    assert_eq!(stopped["steps"][0]["state"], "cancelled");

    letter["steps"][0]["subject"] = json!(format!("Invoice {expected}"));
    let fresh = call(c, "outreach.start", letter).await;
    assert_ne!(fresh["id"], old["id"]);
    c.write(|tx| {
        tx.execute(
            "UPDATE outreach_steps SET state='uncertain', sending_at=?3 WHERE workspace_id=?1 AND id=?2",
            params![ws, fresh["steps"][0]["id"].as_str(), tx.now],
        )?;
        Ok(())
    })
    .unwrap();
    let unclear = call(c, "playbooks.bill", bill.clone()).await;
    assert_eq!(unclear["installations"][0]["to_go_on"], json!([]));
    assert_eq!(unclear["installations"][0]["issued"][0]["letter"], "review");
    assert!(unclear["installations"][0]["problems"][0]["problem"].as_str().unwrap().contains("Sent folder"));
    call(c, "outreach.settle", json!({"id":fresh["id"], "step":fresh["steps"][0]["id"], "sent":false})).await;
    let known_unsent = call(c, "playbooks.bill", bill).await;
    assert_eq!(known_unsent["installations"][0]["issued"][0]["letter"], "waiting");
    assert_eq!(call(c, "sandbox.outbox", json!({})).await["count"], 0);
    desk.close().await;
}
