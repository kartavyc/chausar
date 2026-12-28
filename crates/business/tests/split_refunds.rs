use chausar_business::Business;
use chausar_kernel::{Code, Ctx, Error, Kernel, testkit};
use serde_json::{Value, json};

const RECORD: &str = "money.payment_record";
const REFUND: &str = "money.refund_record";
const STEP: &str = "money.payment_step";

async fn setup() -> (Kernel, Ctx) {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = testkit::owner(&k);
    (k, c)
}

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|err| panic!("{op}: {err:?}"))
}

async fn reject(c: &Ctx, op: &str, input: Value, code: Code) -> Error {
    let error = c.call(op, input).await.expect_err(op);
    assert_eq!(error.code, code, "{op}: {error:?}");
    error
}

async fn buyer(c: &Ctx, name: &str, email: &str) -> Value {
    call(c, "objects.create", json!({"type":"customer", "fields":{"name":name, "email":email}})).await["id"]
        .clone()
}

async fn invoice(c: &Ctx, buyer: &Value, minor: i64) -> Value {
    let d = call(
        c,
        "money.invoice_create",
        json!({"customer":buyer,"lines":[{"description":"Fixture order","unit_minor":minor}]}),
    )
    .await;
    call(c, "money.invoice_issue", json!({"id":d["id"]})).await["id"].clone()
}

async fn balance(c: &Ctx, invoice: &Value) -> Value {
    call(c, "objects.get", json!({"id":invoice})).await["fields"]["balance"]["minor"].clone()
}

#[tokio::test]
async fn a_split_refund_requires_a_destination_and_updates_only_its_invoice() {
    let (_k, c) = setup().await;
    let buyer = buyer(&c, "Juniper Fixtures", "juniper@example.test").await;
    let a = invoice(&c, &buyer, 1_000).await;
    let b = invoice(&c, &buyer, 9_000).await;
    let other = invoice(&c, &buyer, 3_000).await;
    let p = call(&c, RECORD, json!({"amount_minor":10_000,"allocations":[{"invoice":a,"minor":1_000},{"invoice":b,"minor":9_000}]})).await;
    let payment = &p["id"];

    let missing = json!({"payment":payment,"amount_minor":300});
    let (_, facts) = c.facts(REFUND, &missing).await.unwrap();
    assert_eq!(facts.unread.unwrap().code, Code::InvalidInput);
    for input in [
        missing,
        json!({"payment":payment,"invoice":other,"amount_minor":300}),
        json!({"payment":payment,"invoice":a,"amount_minor":3_000}),
    ] {
        reject(&c, REFUND, input, Code::InvalidInput).await;
    }
    assert_eq!(call(&c, "objects.query", json!({"type":"refund"})).await["total"], 0);
    assert_eq!(balance(&c, &a).await, 0);
    assert_eq!(balance(&c, &b).await, 0);

    let first = call(&c, REFUND, json!({"payment":payment,"invoice":a,"amount_minor":600})).await;
    assert_eq!(first["fields"]["invoice"], a);
    assert_eq!(balance(&c, &a).await, 600);
    assert_eq!(balance(&c, &b).await, 0);
    reject(&c, REFUND, json!({"payment":payment,"invoice":a,"amount_minor":401}), Code::InvalidInput).await;
    call(&c, REFUND, json!({"payment":payment,"invoice":a,"amount_minor":400})).await;
    call(&c, REFUND, json!({"payment":payment,"invoice":b,"amount_minor":3_000})).await;
    reject(&c, STEP, json!({"id":payment,"event":"reverse"}), Code::NotAllowedNow).await;
    assert_eq!(call(&c, "objects.get", json!({"id":payment})).await["state"], "cleared");
    assert_eq!(balance(&c, &a).await, 1_000);
    assert_eq!(balance(&c, &b).await, 3_000);
}

#[tokio::test]
async fn split_refunds_cannot_return_tax_withheld_as_cash() {
    let (_k, c) = setup().await;
    let buyer = buyer(&c, "Aspen Fixtures", "aspen@example.test").await;
    let a = invoice(&c, &buyer, 1_000).await;
    let b = invoice(&c, &buyer, 11_000).await;
    let p = call(&c, RECORD, json!({"amount_minor":10_000,"tds_minor":2_000,"allocations":[{"invoice":a,"minor":1_000},{"invoice":b,"minor":11_000}]})).await;
    let payment = &p["id"];
    call(&c, REFUND, json!({"payment":payment,"invoice":a,"amount_minor":1_000})).await;
    reject(&c, REFUND, json!({"payment":payment,"invoice":b,"amount_minor":9_001}), Code::InvalidInput).await;
    call(&c, REFUND, json!({"payment":payment,"invoice":b,"amount_minor":9_000})).await;
    assert_eq!(balance(&c, &a).await, 1_000);
    assert_eq!(balance(&c, &b).await, 9_000);
}

#[tokio::test]
async fn a_legacy_refund_without_an_invoice_still_counts_against_the_payment() {
    let (_k, c) = setup().await;
    let buyer = buyer(&c, "Birch Fixtures", "birch@example.test").await;
    let a = invoice(&c, &buyer, 1_000).await;
    let b = invoice(&c, &buyer, 9_000).await;
    let p = call(&c, RECORD, json!({"amount_minor":10_000,"allocations":[{"invoice":a,"minor":1_000},{"invoice":b,"minor":9_000}]})).await;
    let payment = &p["id"];
    let standalone = call(&c, RECORD, json!({"amount_minor":2_000})).await;
    let old = call(&c, REFUND, json!({"payment":standalone["id"],"amount_minor":2_000})).await;
    // Older versions allowed a split refund with no invoice and applied it to cash alone.
    c.write(|tx| {
        tx.execute(
            "UPDATE objects SET fields=json_set(fields,'$.payment',?1) WHERE id=?2",
            [payment.as_str().unwrap(), old["id"].as_str().unwrap()],
        )?;
        Ok(())
    })
    .unwrap();

    reject(&c, REFUND, json!({"payment":payment,"invoice":b,"amount_minor":8_001}), Code::InvalidInput).await;
    reject(&c, STEP, json!({"id":payment,"event":"reverse"}), Code::NotAllowedNow).await;
    assert_eq!(balance(&c, &a).await, 0);
    assert_eq!(balance(&c, &b).await, 0);
    call(&c, REFUND, json!({"payment":payment,"invoice":b,"amount_minor":8_000})).await;
    assert_eq!(balance(&c, &b).await, 8_000);
}

#[tokio::test]
async fn a_reversal_review_cannot_outlive_a_refund() {
    let (k, c) = setup().await;
    let buyer = buyer(&c, "Cedar Fixtures", "cedar@example.test").await;
    let a = invoice(&c, &buyer, 1_000).await;
    let p = call(&c, RECORD, json!({"amount_minor":1_000,"invoice":a})).await;
    let payment = &p["id"];
    let bot = testkit::agent(&k, "agt_refund_ledger");
    let reverse = json!({"id":payment,"event":"reverse"});
    let ask = reject(&bot, STEP, reverse.clone(), Code::ApprovalRequired).await.data.unwrap();
    let id = ask["approval_id"].as_str().unwrap();

    let refund = call(&c, REFUND, json!({"payment":payment,"amount_minor":400})).await;
    assert_eq!(refund["fields"]["invoice"], a, "an unsplit invoice remains implicit");
    let err = c
        .call("approvals.answer", json!({"id":id,"approve":true,"seen":testkit::seen(id)}))
        .await
        .expect_err("stale reversal approval");
    assert!(matches!(err.code, Code::Conflict | Code::NotAllowedNow), "{err:?}");
    let (_, facts) = c.facts(STEP, &reverse).await.unwrap();
    assert_eq!(facts.unread.unwrap().code, Code::NotAllowedNow);
    assert_eq!(balance(&c, &a).await, 400);

    let fresh = call(&c, RECORD, json!({"amount_minor":400,"invoice":a})).await;
    let reversed = call(&c, STEP, json!({"id":fresh["id"],"event":"reverse"})).await;
    assert_eq!(reversed["state"], "reversed", "another payment can still be taken back");
    assert_eq!(balance(&c, &a).await, 400);

    let standalone = call(&c, RECORD, json!({"amount_minor":300})).await;
    let refund = call(&c, REFUND, json!({"payment":standalone["id"],"amount_minor":300})).await;
    assert!(refund["fields"]["invoice"].is_null());
    reject(&c, STEP, json!({"id":standalone["id"],"event":"reverse"}), Code::NotAllowedNow).await;
}

#[tokio::test]
async fn forgetting_a_buyer_keeps_split_refund_accounting_and_scrubs_contact_details() {
    let (_k, c) = setup().await;
    let email = "maple@example.test";
    let maple = buyer(&c, "Maple Fixtures", email).await;
    let willow = buyer(&c, "Willow Fixtures", "willow@example.test").await;
    let a = invoice(&c, &maple, 1_000).await;
    let b = invoice(&c, &willow, 9_000).await;
    let p = call(&c, RECORD, json!({"amount_minor":10_000,"allocations":[{"invoice":a,"minor":1_000},{"invoice":b,"minor":9_000}]})).await;
    let payment = &p["id"];
    let refund =
        call(&c, REFUND, json!({"payment":payment,"invoice":a,"amount_minor":600,"reference":email})).await;

    call(&c, "privacy.forget", json!({"subject":maple})).await;
    let saved = call(&c, "objects.get", json!({"id":refund["id"]})).await;
    assert!(!saved.to_string().contains(email));
    assert_eq!(saved["fields"]["invoice"], a);
    assert_eq!(saved["fields"]["payment"], *payment);
    reject(&c, REFUND, json!({"payment":payment,"invoice":a,"amount_minor":401}), Code::InvalidInput).await;
    call(&c, REFUND, json!({"payment":payment,"invoice":a,"amount_minor":400})).await;
    reject(&c, STEP, json!({"id":payment,"event":"reverse"}), Code::NotAllowedNow).await;
    assert_eq!(balance(&c, &a).await, 1_000);
    assert_eq!(balance(&c, &b).await, 0);
}
