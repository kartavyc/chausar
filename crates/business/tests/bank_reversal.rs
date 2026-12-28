use chausar_business::Business;
use chausar_files::FilesModule;
use chausar_kernel::approval::{self, Approval, ApprovalState};
use chausar_kernel::{Code, Ctx, testkit};
use serde_json::{Value, json};

const IMPORT: &str = "money.bank_import";
const REVIEW: &str = "money.bank_review";
const LINK: &str = "money.bank_link";
const CONFIRM: &str = "money.bank_confirm";
const RECORD: &str = "money.payment_record";
const STEP: &str = "money.payment_step";
const CSV: &str = "Date,Description,Credit,Reference\n2026-01-06,Fixture transfer,25.00,TEST-25\n";

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|err| panic!("{op}: {err:?}"))
}

async fn refuse(c: &Ctx, op: &str, input: Value, code: Code) {
    let err = c.call(op, input).await.expect_err(op);
    assert_eq!(err.code, code, "{op}: {err:?}");
}

async fn invoice(c: &Ctx) -> Value {
    let buyer =
        call(c, "objects.create", json!({"type":"customer","fields":{"name":"Fixture Foundry"}})).await;
    let draft = call(
        c,
        "money.invoice_create",
        json!({"customer":buyer["id"],"lines":[{"description":"Fixture work","unit_minor":2500}]}),
    )
    .await;
    call(c, "money.invoice_issue", json!({"id":draft["id"]})).await["id"].clone()
}

async fn approval_request(c: &Ctx, op: &str, request: &Value) -> Approval {
    let error = c.call(op, request.clone()).await.expect_err("payment change needs approval");
    assert_eq!(error.code, Code::ApprovalRequired, "{error:?}");
    let data = error.data.unwrap();
    c.read(|db| approval::get(db, data["approval_id"].as_str().unwrap())).unwrap()
}

fn answer(a: &Approval) -> Value {
    json!({"id":a.id,"approve":true,"seen":a.facts.bound})
}

#[tokio::test]
async fn reviewed_reversal_releases_only_the_later_match_and_requires_fresh_bank_review() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(FilesModule::default())]).await;
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "agt_bank_reversal");
    let invoice = invoice(&owner).await;
    let other_invoice = self::invoice(&owner).await;
    let evidence = call(&owner, "files.write", json!({"path":"receipt.txt","text":"Synthetic receipt"}))
        .await["id"]
        .clone();
    let original = call(
        &owner,
        RECORD,
        json!({"invoice":invoice,"evidence":evidence,"amount_minor":2500,"received_on":"2025-12-28","reference":"fixture order number"}),
    )
    .await;
    let line = call(&owner, IMPORT, json!({"csv":CSV})).await["lines"][0]["id"].clone();
    let duplicate_csv = CSV
        .replace("Fixture transfer", "The same transfer from another CSV")
        .replace("2026-01-06", "2026-01-07");
    let duplicate = call(&owner, IMPORT, json!({"csv":duplicate_csv})).await["lines"][0]["id"].clone();
    let before = call(&owner, REVIEW, json!({"line":line})).await;
    let link = json!({"line":line,"receipt":before["receipts"][0]["choice"],"review":before["proof"]});
    let reverse = json!({"id":original["id"],"event":"reverse","reason":"Fixture allocation was incorrect"});
    let old_record = approval_request(
        &agent,
        RECORD,
        &json!({"bank_line":line,"invoice":other_invoice,"amount_minor":2500}),
    )
    .await;
    let stale = approval_request(&agent, STEP, &reverse).await;
    let matched = call(&owner, LINK, link.clone()).await;
    assert_eq!(matched["payment_id"], original["id"]);
    refuse(&owner, "approvals.answer", answer(&stale), Code::Conflict).await;
    let after_refusal = call(&owner, "objects.get", json!({"id":invoice})).await;
    assert_eq!(after_refusal["state"], "paid");
    assert_eq!(call(&owner, "money.bank_lines", json!({"state":"matched"})).await, json!([matched]));

    let reviewed = approval_request(&agent, STEP, &reverse).await;
    assert!(reviewed.facts.shown.iter().any(|shown| {
        shown.label == "Bank statement line" && shown.text.contains(line.as_str().unwrap())
    }));
    call(&owner, "approvals.answer", answer(&reviewed)).await;
    let saved = || owner.read(|db| approval::get(db, &reviewed.id)).unwrap();
    testkit::eventually("reviewed reversal to finish", || {
        matches!(saved().state, ApprovalState::Done | ApprovalState::Failed)
    })
    .await;
    let done = saved();
    assert_eq!(done.state, ApprovalState::Done, "{done:?}");
    let reversed = done.result.unwrap();
    assert_eq!(reversed["state"], "reversed");
    assert_eq!(reversed["fields"], original["fields"]);
    let reopened = call(&owner, "objects.get", json!({"id":invoice})).await;
    assert_eq!(reopened["state"], "issued");
    assert_eq!(reopened["fields"]["balance"]["minor"], 2500);
    let released = call(&owner, REVIEW, json!({"line":line})).await;
    assert_eq!(released["line"]["state"], "unmatched");
    assert!(released["line"]["payment_id"].is_null());
    for field in ["id", "reference", "description", "on_date", "amount_minor", "currency", "source"] {
        assert_eq!(released["line"][field], before["line"][field]);
    }
    assert_eq!(released["receipts"], json!([]));
    assert_ne!(released["proof"], before["proof"]);
    refuse(&owner, "approvals.answer", answer(&old_record), Code::Conflict).await;
    assert_eq!(call(&owner, "objects.get", json!({"id":other_invoice})).await["state"], "issued");
    assert_eq!(call(&owner, IMPORT, json!({"csv":CSV})).await["already_there"], 1);
    refuse(&owner, LINK, link, Code::Conflict).await;
    refuse(&owner, CONFIRM, json!({"line":line,"invoice":invoice,"review":before["proof"]}), Code::Conflict)
        .await;
    refuse(
        &owner,
        RECORD,
        json!({"bank_line":duplicate,"invoice":invoice,"amount_minor":2500}),
        Code::Conflict,
    )
    .await;
    refuse(
        &owner,
        RECORD,
        json!({"evidence":evidence,"invoice":invoice,"amount_minor":2500}),
        Code::Conflict,
    )
    .await;

    let audit = owner
        .read(|db| {
            Ok(db.query_row(
                "SELECT reason FROM transitions WHERE workspace_id=?1 AND machine='bank_line'
                   AND entity_id=?2 AND event='unmatch'",
                [owner.workspace()?, line.as_str().unwrap()],
                |r| r.get::<_, String>(0),
            )?)
        })
        .unwrap();
    assert_eq!(json!(audit), original["id"]);
    let replacement =
        call(&owner, CONFIRM, json!({"line":line,"invoice":invoice,"review":released["proof"]})).await;
    assert_ne!(replacement["id"], original["id"]);
    refuse(&owner, STEP, reverse, Code::NotAllowedNow).await;
    refuse(&owner, CONFIRM, json!({"line":line}), Code::NotAllowedNow).await;
    let lines = call(&owner, "money.bank_lines", json!({"state":"matched"})).await;
    assert_eq!(lines[0]["payment_id"], replacement["id"]);
    assert_eq!(call(&owner, "objects.get", json!({"id":invoice})).await["state"], "paid");
    assert_eq!(call(&owner, "objects.query", json!({"type":"payment"})).await["total"], 2);
    k.shutdown().await;
}

#[tokio::test]
async fn reversing_a_payment_posted_from_the_statement_keeps_its_original_claim() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = testkit::owner(&k);
    let invoice = invoice(&c).await;
    let line = call(&c, IMPORT, json!({"csv":CSV})).await["lines"][0]["id"].clone();
    let original = call(&c, RECORD, json!({"bank_line":line,"invoice":invoice,"amount_minor":2500})).await;
    let changed = call(&c, STEP, json!({"id":original["id"],"event":"reverse"})).await;
    assert_eq!(changed["state"], "reversed");
    assert_eq!(changed["fields"]["bank_line"], line);
    assert_eq!(call(&c, "objects.get", json!({"id":invoice})).await["state"], "issued");
    let lines = call(&c, "money.bank_lines", json!({"state":"matched"})).await;
    assert_eq!(lines[0]["id"], line);
    assert_eq!(lines[0]["payment_id"], original["id"]);
    refuse(&c, REVIEW, json!({"line":line}), Code::NotAllowedNow).await;
    refuse(&c, RECORD, json!({"bank_line":line,"invoice":invoice,"amount_minor":2500}), Code::NotAllowedNow)
        .await;
    k.shutdown().await;
}

#[tokio::test]
async fn failed_release_rolls_back_the_reversal_and_keeps_the_invoice_paid() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = testkit::owner(&k);
    let invoice = invoice(&c).await;
    let payment =
        call(&c, RECORD, json!({"invoice":invoice,"amount_minor":2500,"received_on":"2026-01-06"})).await;
    let line = call(&c, IMPORT, json!({"csv":CSV})).await["lines"][0]["id"].clone();
    let review = call(&c, REVIEW, json!({"line":line})).await;
    call(&c, LINK, json!({"line":line,"receipt":review["receipts"][0]["choice"],"review":review["proof"]}))
        .await;
    c.write(|tx| {
        tx.execute_batch(
            "CREATE TRIGGER fixture_failed_release BEFORE UPDATE OF payment_id ON bank_lines
             WHEN NEW.payment_id IS NULL BEGIN SELECT RAISE(ABORT, 'fixture failed release'); END;",
        )?;
        Ok(())
    })
    .unwrap();
    c.call(STEP, json!({"id":payment["id"],"event":"reverse"})).await.expect_err("the release must fail");
    assert_eq!(call(&c, "objects.get", json!({"id":payment["id"]})).await["state"], "cleared");
    assert_eq!(call(&c, "objects.get", json!({"id":invoice})).await["state"], "paid");
    assert_eq!(
        call(&c, "money.bank_lines", json!({"state":"matched"})).await[0]["payment_id"],
        payment["id"]
    );
    let released = c
        .read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM transitions WHERE entity_id=?1 AND event='unmatch')",
                [line.as_str().unwrap()],
                |r| r.get::<_, bool>(0),
            )?)
        })
        .unwrap();
    assert!(!released);
    k.shutdown().await;
}
