use chausar_business::{Business, money::paper, objects};
use chausar_kernel::{Code, Ctx, approval, testkit};
use serde_json::{Value, json};

const BUYER: &str = "Juniper Instrument Co";
const TAX_ID: &str = "29ZZZZZ9999Z1Z4";
const REGION: &str = "Karnataka";
const EMAIL: &str = "juniper-instrument@example.test";
const STREET: &str = "12 Example Industrial Road";

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn refused(c: &Ctx, op: &str, input: Value, code: Code) {
    let e = c.call(op, input).await.expect_err(op);
    assert_eq!(e.code, code, "{op}: {e:?}");
    assert_private(&format!("{e:?}"));
}

fn assert_private(output: &str) {
    for secret in [BUYER, TAX_ID, REGION, EMAIL, STREET] {
        assert!(!output.contains(secret), "{output}");
    }
}

async fn buyer(c: &Ctx) -> Value {
    call(
        c,
        "objects.create",
        json!({"type":"customer","fields":{"name":BUYER,"tax_id":TAX_ID,"region":REGION,"email":EMAIL,"address":STREET}}),
    )
    .await["id"]
        .clone()
}

async fn issue(c: &Ctx, customer: &Value) -> Value {
    let draft = call(
        c,
        "money.invoice_create",
        json!({"customer":customer,"lines":[{"description":"Instrument hire","unit_minor":2500}]}),
    )
    .await;
    call(c, "money.invoice_issue", json!({"id":draft["id"]})).await["id"].clone()
}

#[tokio::test]
async fn forgotten_buyer_is_hidden_from_privacy_and_reports() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = testkit::owner(&k);
    let customer = buyer(&c).await;
    let invoice = issue(&c, &customer).await;
    let active = call(&c, "objects.create", json!({"type":"customer","fields":{"name":"Cedar Rental"}}))
        .await["id"]
        .clone();
    issue(&c, &active).await;
    let period = json!({"from":"2026-01-01","to":"2026-01-31"});

    let export = call(&c, "privacy.export", json!({"subject":customer})).await;
    assert_eq!(export["records"][0]["record"]["fields"]["tax_id"], TAX_ID);
    let profit = call(&c, "money.profit_by_customer", period.clone()).await;
    assert!(profit.as_array().unwrap().iter().any(|row| row["id"] == customer && row["title"] == BUYER));

    let preview = call(&c, "privacy.forget_preview", json!({"subject":customer})).await;
    let disclosure = preview["stays"][0]["what"].as_str().unwrap();
    assert!(
        disclosure.contains("original billing name, address") && disclosure.contains("only the payer's name")
    );
    let bot = testkit::agent(&k, "agt_test_erasure");
    let ask = bot.call("privacy.forget", json!({"subject":customer})).await.unwrap_err();
    assert_eq!(ask.code, Code::ApprovalRequired);
    let ask = ask.data.unwrap();
    let id = ask["approval_id"].as_str().unwrap();
    let shown = k.db().read(|db| approval::get(db, id)).unwrap().facts.shown;
    let shown = serde_json::to_string(&shown).unwrap();
    assert!(shown.contains("original billing name, address") && shown.contains("only the payer's name"));
    let forgotten = call(&c, "privacy.forget", json!({"subject":customer})).await;
    assert_eq!(forgotten["kept"][0], preview["stays"][0]);
    for op in ["privacy.export", "privacy.forget_preview"] {
        refused(&c, op, json!({"subject":customer}), Code::NotFound).await;
    }
    let email_export = call(&c, "privacy.export", json!({"subject":EMAIL})).await;
    assert_eq!(email_export["records"], json!([]));
    assert_eq!(email_export["related"], json!([]));

    let profit = call(&c, "money.profit_by_customer", period.clone()).await;
    let rows = profit.as_array().unwrap();
    assert_private(&profit.to_string());
    assert!(rows.iter().all(|row| row["id"] != customer));
    let anonymous = rows.iter().find(|row| row["id"] == "").unwrap();
    assert_eq!(anonymous["earned"]["minor"], 2500);
    assert_eq!(anonymous["earned"]["ids"], json!([invoice]));
    assert!(rows.iter().any(|row| row["id"] == active && row["title"] == "Cedar Rental"));

    let owed = call(&c, "money.receivables", json!({})).await;
    let historical =
        owed["invoices"].as_array().unwrap().iter().find(|row| row["invoice"] == invoice).unwrap();
    assert!(historical["customer"].is_null());
    assert_eq!(historical["minor"], 2500);

    let economics = call(&c, "money.customer_economics", period.clone()).await;
    assert_eq!(economics["won"], json!({"n":2,"ids":[active]}));
    let units = call(&c, "money.unit_economics", period).await;
    assert_eq!(units["per_customer"]["INR"]["customers"], 2);

    let csv = format!("Txn Date,Narration,Ref No,Debit,Credit\n06/01/2026,{BUYER},SYNTH1,,25.00\n");
    call(&c, "money.bank_import", json!({"csv":csv})).await;
    let suggestions = call(&c, "money.bank_suggest", json!({})).await;
    let historical = suggestions.as_array().unwrap().iter().find(|row| row["invoice"] == invoice).unwrap();
    assert_eq!(historical["score"], 60);
    assert_private(&suggestions.to_string());
    k.shutdown().await;
}

#[tokio::test]
async fn forgotten_buyer_can_only_be_used_to_settle_their_original_invoices() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = testkit::owner(&k);
    let customer = buyer(&c).await;
    let invoice = issue(&c, &customer).await;
    let second = issue(&c, &customer).await;
    let active = call(&c, "objects.create", json!({"type":"customer","fields":{"name":"Cedar Rental"}}))
        .await["id"]
        .clone();
    let other = issue(&c, &active).await;

    let standalone = call(&c, "money.payment_record", json!({"customer":customer,"amount_minor":500})).await;
    call(&c, "objects.update", json!({"id":customer,"fields":{"name":"Spruce Workshop"}})).await;
    call(&c, "privacy.forget", json!({"subject":customer})).await;

    refused(&c, "money.payment_record", json!({"customer":customer,"amount_minor":500}), Code::NotFound)
        .await;
    refused(
        &c,
        "money.expense_record",
        json!({"about":customer,"description":"Unearned association","amount_minor":500}),
        Code::NotFound,
    )
    .await;
    for input in [
        json!({"invoice":other,"customer":customer,"amount_minor":500}),
        json!({"invoice":invoice,"customer":active,"amount_minor":500}),
        json!({"customer":customer,"amount_minor":500,"allocations":[
            {"invoice":invoice,"minor":250},{"invoice":other,"minor":250}
        ]}),
        json!({"invoice":invoice,"amount_minor":500,"allocations":[{"invoice":other,"minor":500}]}),
    ] {
        refused(&c, "money.payment_record", input, Code::InvalidInput).await;
    }
    for id in [&invoice, &second, &other] {
        let record = call(&c, "objects.get", json!({"id":id})).await;
        assert_eq!(record["state"], "issued");
        assert_eq!(record["fields"]["balance"]["minor"], 2500);
    }
    assert_eq!(call(&c, "objects.query", json!({"type":"payment"})).await["total"], 1);

    let partial = call(&c, "money.payment_record", json!({"invoice":invoice,"amount_minor":500})).await;
    assert_eq!(partial["fields"]["customer"], customer);
    let settlement = call(
        &c,
        "money.payment_record",
        json!({"customer":customer,"amount_minor":4500,"allocations":[
            {"invoice":invoice,"minor":2000},{"invoice":second,"minor":2500}
        ]}),
    )
    .await;
    assert_eq!(settlement["fields"]["customer"], customer);
    assert_eq!(settlement["state"], "cleared");
    for id in [&invoice, &second] {
        let record = call(&c, "objects.get", json!({"id":id})).await;
        assert_eq!(record["state"], "paid");
        assert_eq!(record["fields"]["balance"]["minor"], 0);
    }
    for id in [&standalone["id"], &settlement["id"]] {
        let check = call(&c, "money.document_check", json!({"id":id})).await;
        assert_eq!(check["missing"], json!([]));
        let html = c
            .read(|db| {
                let ws = c.workspace()?;
                let payment = objects::load(db, ws, id.as_str().unwrap())?;
                paper::html(db, ws, &payment)
            })
            .unwrap();
        assert!(html.contains(BUYER), "{html}");
        for value in ["Spruce Workshop", TAX_ID, REGION, EMAIL, STREET] {
            assert!(!html.contains(value), "{html}");
        }
    }
    k.shutdown().await;
}

#[tokio::test]
async fn bank_settlement_uses_only_the_issued_invoices_retained_payer() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = testkit::owner(&k);
    let customer = buyer(&c).await;
    let first = issue(&c, &customer).await;
    let second = issue(&c, &customer).await;
    let third = issue(&c, &customer).await;
    let renamed = "Spruce Workshop";
    call(&c, "objects.update", json!({"id":customer,"fields":{"name":renamed}})).await;
    call(&c, "privacy.forget", json!({"subject":customer})).await;

    let statement = call(
        &c,
        "money.bank_import",
        json!({"csv":"Date,Description,Credit,Reference\n2026-01-06,Test transfer,50.00,TEST-A\n2026-01-08,Another transfer,25.00,TEST-B\n"}),
    )
    .await;
    let split = &statement["lines"][0]["id"];
    let single = &statement["lines"][1]["id"];
    let review = call(&c, "money.bank_review", json!({"line":split})).await;
    assert_private(&review.to_string());
    let confirm = json!({"line":split,"review":review["proof"],"allocations":[
        {"invoice":first,"minor":2500},{"invoice":second,"minor":2500}
    ]});
    let (_, facts) = c.facts("money.bank_confirm", &confirm).await.unwrap();
    assert!(facts.unread.is_none(), "{:?}", facts.unread);
    assert_private(&serde_json::to_string(&facts.shown).unwrap());
    let split_payment = call(&c, "money.bank_confirm", confirm).await;

    refused(
        &c,
        "money.payment_record",
        json!({"bank_line":single,"customer":customer,"amount_minor":2500}),
        Code::NotFound,
    )
    .await;
    let single_payment = call(
        &c,
        "money.payment_record",
        json!({"bank_line":single,"invoice":third,"customer":customer,"amount_minor":2500}),
    )
    .await;

    for payment in [split_payment, single_payment] {
        assert_eq!(payment["fields"]["customer"], customer);
        assert_eq!(payment["state"], "cleared");
        let id = payment["id"].as_str().unwrap();
        let check = call(&c, "money.document_check", json!({"id":id})).await;
        assert_eq!(check["missing"], json!([]));
        let html = c
            .read(|db| {
                let ws = c.workspace()?;
                let payment = objects::load(db, ws, id)?;
                paper::html(db, ws, &payment)
            })
            .unwrap();
        assert!(html.contains(BUYER), "{html}");
        for erased in [renamed, TAX_ID, REGION, EMAIL, STREET] {
            assert!(!html.contains(erased), "{html}");
        }
    }
    for id in [first, second, third] {
        assert_eq!(call(&c, "objects.get", json!({"id":id})).await["state"], "paid");
    }
    refused(&c, "objects.get", json!({"id":customer}), Code::NotFound).await;
    k.shutdown().await;
}
