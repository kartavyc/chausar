//! A quote and a receipt are different events. Keep their original records and buyer.
use chausar_business::Business;
use chausar_kernel::{Actor, Code, Ctx, testkit};
use serde_json::{Value, json};

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn customer(c: &Ctx, name: &str) -> Value {
    call(c, "objects.create", json!({"type":"customer","fields":{"name":name}})).await["id"].clone()
}

async fn opportunity(c: &Ctx, buyer: &Value) -> Value {
    call(
        c,
        "objects.create",
        json!({"type":"opportunity","fields":{
            "customer":buyer,"title":"Fair stall","source":"Market day"
        }}),
    )
    .await
}

fn quote(buyer: &Value, sale: &Value) -> Value {
    json!({"customer":buyer,"opportunity":sale["id"],"opportunity_version":sale["version"],
        "lines":[{"description":"Stall signs","unit_minor":100_000}]})
}

#[tokio::test]
async fn an_opportunity_must_still_be_open_and_belong_to_this_buyer_and_business() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = testkit::owner(&k);
    let ws = call(&c, "workspaces.create", json!({"name":"Other shop","kind":"business"})).await;
    let other = k.ctx(Actor::Owner, ws["id"].as_str());
    let buyer = customer(&c, "Asha").await;
    let wrong = customer(&c, "Nila").await;
    let far = customer(&other, "Asha").await;
    let foreign = opportunity(&other, &far).await;
    let sale = opportunity(&c, &buyer).await;
    for input in [
        quote(&wrong, &sale),
        quote(&buyer, &foreign),
        quote(&far, &foreign),
        quote(&buyer, &json!({"id":buyer})),
    ] {
        c.call("money.offer_save", input).await.unwrap_err();
    }
    let update = call(&c, "objects.update", json!({"id":sale["id"],"fields":{"source":"Referral"}})).await;
    assert_eq!(c.call("money.offer_save", quote(&buyer, &sale)).await.unwrap_err().code, Code::Conflict);
    let lost = opportunity(&c, &buyer).await;
    let lost = call(&c, "objects.move", json!({"id":lost["id"],"event":"lose"})).await;
    c.call("money.offer_save", quote(&buyer, &lost)).await.unwrap_err();
    let archived = opportunity(&c, &buyer).await;
    let archived = call(&c, "objects.archive", json!({"id":archived["id"]})).await;
    c.call("money.offer_save", quote(&buyer, &archived)).await.unwrap_err();
    assert_eq!(call(&c, "objects.query", json!({"type":"offer"})).await["total"], 0);
    let draft = call(&c, "money.offer_save", quote(&buyer, &update)).await;
    call(&c, "objects.update", json!({"id":sale["id"],"fields":{"customer":wrong}})).await;
    for op in ["money.offer_send", "money.offer_accept"] {
        c.call(op, json!({"id":draft["id"]})).await.unwrap_err();
    }
    let mut edit = json!({"id":draft["id"],"customer":buyer,"lines":quote(&buyer,&sale)["lines"]});
    c.call("money.offer_save", edit.clone()).await.unwrap_err();
    edit["clear_opportunity"] = json!(true);
    c.call("money.offer_save", edit.clone()).await.unwrap_err();
    edit["version"] = draft["version"].clone();
    let plain = call(&c, "money.offer_save", edit).await;
    assert!(plain["fields"]["opportunity"].is_null());
    assert_eq!(plain["state"], "draft");
    assert_eq!(call(&c, "objects.query", json!({"type":"order"})).await["total"], 0);
}

#[tokio::test]
async fn corrected_offer_keeps_its_buyer_and_source_through_two_receipts() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = testkit::owner(&k);
    let buyer = customer(&c, "Asha").await;
    let wrong = customer(&c, "Nila").await;
    let sale = opportunity(&c, &buyer).await;
    let draft = call(&c, "money.offer_save", quote(&buyer, &sale)).await;
    let id = &draft["id"];
    let sent = call(&c, "money.offer_send", json!({"id":id,"version":draft["version"]})).await;
    let revise = |version: &Value| json!({"id":id,"event":"revise","version":version});
    c.call("money.offer_step", revise(&draft["version"])).await.unwrap_err();
    let reopened = call(&c, "money.offer_step", revise(&sent["version"])).await;
    let lines = json!([{"description":"Two signs","unit_minor":60_000,"qty":2,"tax_bps":500}]);
    let edit = json!({"id":id,"version":reopened["version"],"customer":buyer,"lines":lines});
    let corrected = call(&c, "money.offer_save", edit.clone()).await;
    assert_eq!(corrected["fields"]["opportunity"], sale["id"]);
    assert_eq!(corrected["fields"]["number"], sent["fields"]["number"]);
    assert_eq!(c.call("money.offer_save", edit).await.unwrap_err().code, Code::Conflict);
    for op in ["money.offer_send", "money.offer_accept"] {
        assert_eq!(
            c.call(op, json!({"id":id,"version":reopened["version"]})).await.unwrap_err().code,
            Code::Conflict
        );
    }
    let order = call(&c, "money.offer_accept", json!({"id":id,"version":corrected["version"]})).await;
    assert_eq!(order["fields"]["offer"], *id);
    let order_id = &order["id"];
    c.call("money.offer_accept", json!({"id":id})).await.unwrap_err();
    c.call("money.invoice_create", json!({"order":order_id,"customer":wrong})).await.unwrap_err();
    let invoice = call(&c, "money.invoice_create", json!({"order":order_id})).await;
    let invoice_id = &invoice["id"];
    assert_eq!(invoice["fields"]["customer"], buyer);
    assert_eq!(invoice["fields"]["order"], *order_id);
    assert_eq!(invoice["fields"]["total"]["minor"], 126_000);
    c.call("money.invoice_create", json!({"order":order_id})).await.unwrap_err();
    c.call("money.invoice_update", json!({"id":invoice_id,"customer":wrong,"lines":lines}))
        .await
        .unwrap_err();
    c.call("money.invoice_update", json!({"id":invoice_id,"customer":wrong,"order":order_id}))
        .await
        .unwrap_err();
    call(
        &c,
        "money.expense_record",
        json!({"description":"Flyers","amount_minor":5000,"category":"marketing"}),
    )
    .await;
    let report = "money.customer_economics";
    let before = call(&c, report, json!({})).await;
    assert_eq!(before["won"]["n"], 0);
    assert_eq!(before["cost_per_customer"], json!({}));
    call(&c, "money.invoice_issue", json!({"id":invoice_id})).await;
    let issued = call(&c, report, json!({})).await;
    assert_eq!(issued["won"]["ids"], json!([buyer]));
    assert_eq!(issued["first_paid"]["n"], 0);
    assert_eq!(issued["cost_per_customer"]["INR"], 5000);
    let summary = call(&c, "money.summary", json!({})).await;
    assert_eq!(summary["billed"]["INR"]["minor"], 120_000);
    assert_eq!(summary["received"], json!({}));
    assert_eq!(summary["profit"]["INR"]["minor"], 115_000);
    let payment = json!({"invoice":invoice_id,"amount_minor":40_000,"method":"cheque"});
    let cheque = call(&c, "money.payment_record", payment).await;
    assert_eq!(call(&c, report, json!({})).await["first_paid"]["n"], 0);
    call(&c, "money.payment_step", json!({"id":cheque["id"],"event":"clear"})).await;
    let partial = call(&c, "objects.get", json!({"id":invoice_id})).await;
    assert_eq!(partial["state"], "part_paid");
    assert_eq!(partial["fields"]["balance"]["minor"], 86_000);
    assert_eq!(call(&c, report, json!({})).await["first_paid"]["ids"], json!([buyer]));
    k.clock().advance(chausar_kernel::DAY);
    let rest = json!({"invoice":invoice_id,"amount_minor":86_000});
    call(&c, "money.payment_record", rest.clone()).await;
    c.call("money.payment_record", rest).await.unwrap_err();
    let paid = call(&c, "objects.get", json!({"id":invoice_id})).await;
    assert_eq!(paid["state"], "paid");
    assert_eq!(paid["fields"]["balance"]["minor"], 0);
    let all = call(&c, "money.summary", json!({})).await;
    assert_eq!(all["received"]["INR"]["minor"], 126_000);
    assert_eq!(all["profit"], summary["profit"]);
    let final_report = call(&c, report, json!({})).await;
    assert_eq!(final_report["first_paid"]["n"], 1);
    assert_eq!(final_report["won"], issued["won"]);
    assert_eq!(final_report["cost_per_customer"], issued["cost_per_customer"]);
    let later = call(&c, report, json!({"from":all["to"]})).await;
    assert_eq!(later["first_paid"]["n"], 0);
    assert_eq!(later["won"]["n"], 0);
}

#[tokio::test]
async fn editing_terms_cannot_turn_an_advance_into_the_whole_order() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = testkit::owner(&k);
    let buyer = customer(&c, "Asha").await;
    let sale = opportunity(&c, &buyer).await;
    let draft = call(&c, "money.offer_save", quote(&buyer, &sale)).await;
    let order = call(&c, "money.offer_accept", json!({"id":draft["id"]})).await;
    let advance = call(
        &c,
        "money.invoice_create",
        json!({"order":order["id"],"part":{"kind":"advance","share_bps":2500}}),
    )
    .await;
    let edit = call(
        &c,
        "money.invoice_update",
        json!({"id":advance["id"],"version":advance["version"],"due_days":3}),
    )
    .await;
    assert_eq!(edit["fields"]["customer"], buyer);
    assert_eq!(edit["fields"]["order"], order["id"]);
    assert_eq!(edit["fields"]["total"]["minor"], 25_000);
    assert_eq!(edit["fields"]["part"], "advance");
    let remaining =
        call(&c, "money.invoice_create", json!({"order":order["id"],"part":{"kind":"final"}})).await;
    assert_eq!(remaining["fields"]["total"]["minor"], 75_000);
    call(&c, "money.order_step", json!({"id":order["id"],"event":"cancel"})).await;
    c.call("money.invoice_issue", json!({"id":advance["id"]})).await.unwrap_err();
    assert_eq!(call(&c, "money.summary", json!({})).await["billed"], json!({}));
}
