use chausar_business::Business;
use chausar_kernel::{Actor, Clock, Code, Ctx, DAY, testkit};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::Barrier;

const RECORD: &str = "money.payment_record";

fn entry() -> Value {
    json!({"method":"payment_link","reference":"plink_cedar","amount_minor":12345,"currency":"INR"})
}

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn duplicate(c: &Ctx, input: Value) -> Value {
    let err = c.call(RECORD, input).await.unwrap_err();
    assert_eq!(err.code, Code::Conflict, "{err:?}");
    assert!(err.recovery.is_some());
    let data = err.data.unwrap();
    assert_eq!(data["code"], "PAYMENT_DUPLICATE");
    assert!(data["review"].is_string());
    data
}

async fn received(c: &Ctx) -> Value {
    call(c, "money.summary", json!({})).await["received"]["INR"].clone()
}

#[tokio::test]
async fn repeated_manual_receipt_needs_fresh_review_even_after_restart() {
    let home = testkit::temp_home();
    let clock = Clock::manual(testkit::START);
    let k = testkit::open(home.clone(), clock.clone(), vec![Box::new(Business)]);
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    let first = call(&c, RECORD, entry()).await;
    let original = json!({"currency":"INR","minor":12345,"ids":[first["id"]]});
    let conflict = duplicate(&c, entry()).await;
    assert_eq!(conflict["matches"][0]["payment"], first["id"]);
    assert_eq!(received(&c).await, original);
    k.shutdown().await;
    clock.advance(DAY);
    let k = testkit::open(home, clock, vec![Box::new(Business)]);
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    let mut again = entry();
    again["reviewed_duplicate"] = conflict["review"].clone();
    let current = duplicate(&c, again.clone()).await;
    assert_eq!(received(&c).await, original);
    again["reviewed_duplicate"] = current["review"].clone();
    let second = call(&c, RECORD, again.clone()).await;
    assert_ne!(first["id"], second["id"]);
    assert_eq!(duplicate(&c, again.clone()).await["matches"].as_array().unwrap().len(), 2);
    assert_eq!(received(&c).await["minor"], 24690);
    for payment in [&second, &first] {
        call(
            &c,
            "money.payment_step",
            json!({"id":payment["id"],"event":"reverse","reason":"Fixture correction"}),
        )
        .await;
        if payment == &second {
            assert_eq!(received(&c).await, original);
            duplicate(&c, again.clone()).await;
        }
    }
    assert_eq!(c.call(RECORD, again).await.unwrap_err().code, Code::Conflict);
    call(&c, RECORD, entry()).await;
    assert_eq!(received(&c).await["minor"], 12345);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_entries_and_concurrent_confirmations_each_post_once() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = testkit::owner(&k);
    let mut input = entry();
    for expected in [12345, 24690] {
        let barrier = Arc::new(Barrier::new(2));
        let submit = || {
            let (barrier, c, input) = (barrier.clone(), c.clone(), input.clone());
            tokio::spawn(async move {
                barrier.wait().await;
                c.call(RECORD, input).await
            })
        };
        let (a, b) = tokio::join!(submit(), submit());
        let error = match (a.unwrap(), b.unwrap()) {
            (Err(e), Ok(_)) | (Ok(_), Err(e)) => e,
            other => panic!("expected exactly one posting, got {other:?}"),
        };
        assert_eq!(error.code, Code::Conflict);
        let data = error.data.unwrap();
        assert_eq!(data["code"], "PAYMENT_DUPLICATE");
        input["reviewed_duplicate"] = data["review"].clone();
        assert_eq!(received(&c).await["minor"], expected);
    }
}

#[tokio::test]
async fn a_reference_alone_is_neither_a_capture_nor_a_unique_key() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = testkit::owner(&k);
    call(&c, RECORD, entry()).await;
    duplicate(
        &c,
        json!({"reference":"  plink_cedar\t","method":"payment_link","amount":"123.45","currency":"INR"}),
    )
    .await;
    let ws = call(&c, "workspaces.create", json!({"name":"Other shop","kind":"business"})).await;
    call(&k.ctx(Actor::Owner, ws["id"].as_str()), RECORD, entry()).await;
    for (field, value) in [
        ("amount_minor", json!(100)),
        ("currency", json!("USD")),
        ("method", json!("upi")),
        ("reference", json!("plink_elsewhere")),
    ] {
        let mut different = entry();
        different[field] = value;
        call(&c, RECORD, different).await;
    }
    for reference in [Value::Null, json!("  "), json!("N/A"), json!("—")] {
        for _ in 0..2 {
            call(&c, RECORD, json!({"method":"cash","amount_minor":12345,"reference":reference})).await;
        }
    }
    let cheque = json!({"method":"cheque","amount_minor":12345,"reference":"cheque-11"});
    let pending = call(&c, RECORD, cheque.clone()).await;
    duplicate(&c, cheque.clone()).await;
    call(&c, "money.payment_step", json!({"id":pending["id"],"event":"bounce"})).await;
    call(&c, RECORD, cheque).await;
}

#[tokio::test]
async fn customer_and_invoice_allocations_distinguish_installments_but_order_does_not() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = testkit::owner(&k);
    let mut buyer = Value::Null;
    for name in ["Mira Example", "Cedar Example"] {
        buyer =
            call(&c, "objects.create", json!({"type":"customer","fields":{"name":name}})).await["id"].clone();
        let mut input = entry();
        input["customer"] = buyer.clone();
        call(&c, RECORD, input.clone()).await;
        duplicate(&c, input).await;
    }
    let mut split = vec![];
    for _ in 0..2 {
        let draft = call(
            &c,
            "money.invoice_create",
            json!({"customer":buyer,"lines":[{"description":"Fixture work","unit_minor":50000}]}),
        )
        .await;
        let id = call(&c, "money.invoice_issue", json!({"id":draft["id"]})).await["id"].clone();
        let input = json!({"reference":"order-1","amount_minor":10000,"invoice":id});
        call(&c, RECORD, input.clone()).await;
        duplicate(&c, input).await;
        split.push(json!({"invoice":id,"minor":5000}));
    }
    call(&c, RECORD, json!({"reference":"order-1","amount_minor":10000,"allocations":split})).await;
    split.reverse();
    duplicate(&c, json!({"reference":"order-1","amount_minor":10000,"allocations":split})).await;
}

#[tokio::test]
async fn a_manual_copy_of_a_receipt_with_proof_also_needs_review() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(chausar_files::FilesModule::default())]).await;
    let c = testkit::owner(&k);
    let file =
        call(&c, "files.write", json!({"path":"cedar.txt","text":"Synthetic receipt for 123.45"})).await;
    let mut documented = entry();
    documented["evidence"] = file["id"].clone();
    let receipt = call(&c, RECORD, documented).await;
    let conflict = duplicate(&c, entry()).await;
    assert_eq!(conflict["matches"][0]["payment"], receipt["id"]);
    assert_eq!(received(&c).await["minor"], 12345);
    let mut separate = entry();
    separate["reviewed_duplicate"] = conflict["review"].clone();
    call(&c, RECORD, separate.clone()).await;
    assert_eq!(duplicate(&c, separate).await["matches"].as_array().unwrap().len(), 2);
    assert_eq!(received(&c).await["minor"], 24690);
}

#[tokio::test]
async fn entering_an_already_matched_bank_transfer_manually_does_not_double_income() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = testkit::owner(&k);
    let statement = call(
        &c,
        "money.bank_import",
        json!({
            "csv":"Txn Date,Narration,Ref No,Debit,Credit\n04/01/2026,Cedar shop,CT-102,,123.45\n"
        }),
    )
    .await;
    let manual = json!({"method":"bank_transfer","amount_minor":12345,"reference":"CT-102","currency":"INR"});
    let mut linked = manual.clone();
    linked["bank_line"] = statement["lines"][0]["id"].clone();
    let receipt = call(&c, RECORD, linked).await;
    let conflict = duplicate(&c, manual).await;
    assert_eq!(conflict["matches"][0]["payment"], receipt["id"]);
    assert_eq!(received(&c).await["minor"], 12345);
}
