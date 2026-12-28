//! Fees from the installed playbook, with only synthetic records and the local sandbox mailbox.

use chausar_business::ops_objects::JOB_SEARCH_FEE_REVIEW_SOURCE;
use chausar_kernel::{Actor, Clock, Code, Ctx, DAY, HOUR, Module, rusqlite::params, testkit};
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
