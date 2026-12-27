use chausar_business::Business;
use chausar_kernel::testkit::{self, owner};
use chausar_kernel::{Code, Ctx, Kernel};
use serde_json::{Value, json};

async fn engine() -> (Kernel, Ctx) {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = owner(&k);
    (k, c)
}
async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}
async fn fails(c: &Ctx, op: &str, input: Value) -> chausar_kernel::Error {
    c.call(op, input).await.expect_err(op)
}
fn mn(v: &Value, k: &str) -> i64 {
    v["fields"][k]["minor"].as_i64().unwrap_or_else(|| panic!("{k} in {v}"))
}
async fn customer(c: &Ctx, name: &str) -> String {
    call(c, "objects.create", json!({"type": "customer", "fields": {"name": name, "email": format!("{}@example.test", name.to_lowercase().replace(' ', "."))}})).await["id"]
        .as_str()
        .unwrap()
        .to_string()
}
async fn invoice(c: &Ctx, cust: &str, unit: i64, tax: i64) -> Value {
    call(c, "money.invoice_create", json!({"customer": cust, "lines": [{"description": "Website build", "unit_minor": unit, "tax_bps": tax}]})).await
}

#[tokio::test]
async fn invoice_life_matches_legacy_numbers() {
    let (_k, c) = engine().await;
    let cust = customer(&c, "Asha Rao").await;
    let d = invoice(&c, &cust, 249_900, 1800).await;
    assert_eq!((mn(&d, "taxable"), mn(&d, "tax"), mn(&d, "total")), (249_900, 44_982, 294_882));
    assert_eq!(d["state"], "draft");
    let id = d["id"].as_str().unwrap();
    // Managed: objects.update and objects.move refuse money documents.
    let e =
        fails(&c, "objects.update", json!({"id": id, "fields": {"total": {"minor": 1, "currency": "INR"}}}))
            .await;
    assert_eq!(e.code, Code::NotAllowedNow);
    assert!(e.recovery.unwrap().contains("money."));
    let e = fails(&c, "money.invoice_issue", json!({"id": id, "version": 99})).await;
    assert_eq!(e.code, Code::Conflict);
    let inv = call(&c, "money.invoice_issue", json!({"id": id})).await;
    assert_eq!(inv["fields"]["number"], "INV/2025-26/0001", "January 2026 is in the Indian year 2025-26");
    assert_eq!(inv["fields"]["issue_date"], "2026-01-05");
    assert_eq!(inv["fields"]["due_date"], "2026-01-12", "seven days by default");
    assert_eq!(mn(&inv, "balance"), 294_882);
    let e = fails(&c, "money.invoice_update", json!({"id": id, "customer": cust, "lines": []})).await;
    assert_eq!(e.code, Code::NotAllowedNow, "issued invoices are locked");

    let p = call(&c, "money.payment_record", json!({"invoice": id, "amount_minor": 100_000})).await;
    assert_eq!(p["state"], "cleared");
    let inv = call(&c, "objects.get", json!({"id": id})).await;
    assert_eq!(inv["state"], "part_paid");
    assert_eq!(mn(&inv, "balance"), 194_882);
    let e = fails(&c, "money.payment_record", json!({"invoice": id, "amount_minor": 194_883})).await;
    assert_eq!(e.data.unwrap()["code"], "PAYMENT_TOO_LARGE");
    let e = fails(&c, "money.invoice_void", json!({"id": id, "reason": "typo"})).await;
    assert_eq!(e.code, Code::NotAllowedNow, "void only when nothing is settled");
    // TDS settles beside cash: 1,848.82 in cash plus 100.00 deducted.
    call(&c, "money.payment_record", json!({"invoice": id, "amount": "1848.82", "tds_minor": 10_000})).await;
    let inv = call(&c, "objects.get", json!({"id": id})).await;
    assert_eq!(inv["state"], "paid");
    assert_eq!(mn(&inv, "balance"), 0);

    // Credit the whole invoice and refund the cash: balance stays exact.
    let cn = call(&c, "money.credit_note_issue", json!({"invoice": id, "reason": "Project cancelled"})).await;
    assert_eq!(cn["fields"]["number"], "CN/2025-26/0001");
    assert_eq!(mn(&cn, "total"), 294_882);
    let inv = call(&c, "objects.get", json!({"id": id})).await;
    assert_eq!(mn(&inv, "balance"), -294_882, "overpaid until refunded");
    call(&c, "money.refund_record", json!({"payment": p["id"], "amount_minor": 100_000})).await;
    let e = fails(&c, "money.refund_record", json!({"payment": p["id"], "amount_minor": 1})).await;
    assert_eq!(e.code, Code::InvalidInput, "cannot refund more than was paid");

    // A second invoice takes the next number; a voided one keeps its number.
    let d2 = invoice(&c, &cust, 1000, 0).await;
    let i2 = call(&c, "money.invoice_issue", json!({"id": d2["id"]})).await;
    assert_eq!(i2["fields"]["number"], "INV/2025-26/0002");
    let v = call(&c, "money.invoice_void", json!({"id": d2["id"], "reason": "Duplicate"})).await;
    assert_eq!(v["state"], "void");
    assert_eq!(v["fields"]["number"], "INV/2025-26/0002");
    let html = call(&c, "money.render", json!({"id": d2["id"]})).await;
    assert!(html["html"].as_str().unwrap().contains("Void."));
    assert_eq!(html["filename"], "INV-2025-26-0002.html");
}

#[tokio::test]
async fn gst_split_and_books_for_october() {
    let (_k, c) = engine().await;
    let cust = customer(&c, "Ravi Traders").await;
    let d = call(
        &c,
        "money.invoice_create",
        json!({"customer": cust, "tax_treatment": "cgst_sgst", "supply_date": "2026-10-10",
        "lines": [{"description": "Retainer", "unit": "2,499.00", "tax_bps": 1800}]}),
    )
    .await;
    let tl = &d["fields"]["tax_lines"];
    assert_eq!((tl[0]["amount"].as_i64(), tl[1]["amount"].as_i64()), (Some(22_491), Some(22_491)));
    let id = d["id"].as_str().unwrap();
    let inv = call(&c, "money.invoice_issue", json!({"id": id, "issue_date": "2026-10-10"})).await;
    assert_eq!(inv["fields"]["number"], "INV/2026-27/0001");
    call(
        &c,
        "money.payment_record",
        json!({"invoice": id, "amount_minor": 294_882, "received_on": "2026-10-15", "method": "upi"}),
    )
    .await;
    call(&c, "money.expense_record", json!({"description": "Hosting", "amount_minor": 50_000, "spent_on": "2026-10-03", "about": cust, "category": "tools"})).await;
    let s = call(&c, "money.summary", json!({"from": "2026-10-01", "to": "2026-10-31"})).await;
    assert_eq!(s["billed"]["INR"]["minor"], 249_900);
    assert_eq!(s["received"]["INR"]["minor"], 294_882);
    assert_eq!(s["earned"]["INR"]["minor"], 249_900);
    assert_eq!(s["profit"]["INR"]["minor"], 199_900);
    assert_eq!(s["billed"]["INR"]["ids"][0], id, "every total names its records");
    let p = call(&c, "money.profit_by_customer", json!({"from": "2026-10-01", "to": "2026-10-31"})).await;
    assert_eq!(p[0]["id"], cust.as_str());
    assert_eq!(p[0]["profit"], 199_900);
    assert_eq!(p[0]["margin_bps"], 7999);
}

#[tokio::test]
async fn orders_split_into_parts_that_add_up() {
    let (_k, c) = engine().await;
    let cust = customer(&c, "Meera Shah").await;
    let o = call(&c, "money.order_create", json!({"customer": cust, "lines": [{"description": "App", "unit_minor": 333_333, "qty": 3, "tax_bps": 1800}]})).await;
    let oid = o["id"].as_str().unwrap();
    assert!(o["fields"]["number"].as_str().unwrap().starts_with("ORD/"));
    let adv = call(
        &c,
        "money.invoice_create",
        json!({"order": oid, "part": {"kind": "advance", "share_bps": 3000}}),
    )
    .await;
    let mid = call(
        &c,
        "money.invoice_create",
        json!({"order": oid, "part": {"kind": "partial", "taxable_minor": 123_457}}),
    )
    .await;
    let e = fails(
        &c,
        "money.invoice_create",
        json!({"order": oid, "part": {"kind": "partial", "taxable_minor": 999_999_999}}),
    )
    .await;
    assert_eq!(e.data.unwrap()["code"], "ORDER_OVER_INVOICED");
    let fin = call(&c, "money.invoice_create", json!({"order": oid, "part": {"kind": "final"}})).await;
    for k in ["taxable", "tax", "total"] {
        assert_eq!(mn(&adv, k) + mn(&mid, k) + mn(&fin, k), mn(&o, k), "{k} adds up exactly");
    }
    let o = call(&c, "objects.get", json!({"id": oid})).await;
    assert_eq!(mn(&o, "invoiced"), mn(&o, "taxable"));
    assert_eq!(
        fails(&c, "money.invoice_create", json!({"order": oid, "part": {"kind": "final"}})).await.code,
        Code::Conflict
    );
}

#[tokio::test]
async fn numbering_is_gapless_under_concurrency() {
    let (_k, c) = engine().await;
    let cust = customer(&c, "Kiran").await;
    let mut ids = Vec::new();
    for _ in 0..30 {
        ids.push(invoice(&c, &cust, 1000, 0).await["id"].as_str().unwrap().to_string());
    }
    let tasks: Vec<_> = ids
        .iter()
        .map(|id| {
            let c = c.clone();
            let id = id.clone();
            tokio::spawn(async move { c.call("money.invoice_issue", json!({"id": id})).await })
        })
        .collect();
    let mut nums = Vec::new();
    for t in tasks {
        nums.push(t.await.unwrap().unwrap()["fields"]["number"].as_str().unwrap().to_string());
    }
    nums.sort();
    let want: Vec<String> = (1..=30).map(|n| format!("INV/2025-26/{n:04}")).collect();
    assert_eq!(nums, want);
    // Racing issues of the same draft: it is issued once; the others get that same invoice back,
    // or are told it is already under way. No number is burnt.
    let d = invoice(&c, &cust, 1000, 0).await["id"].as_str().unwrap().to_string();
    let races: Vec<_> = (0..8)
        .map(|_| {
            let c = c.clone();
            let d = d.clone();
            tokio::spawn(async move { c.call("money.invoice_issue", json!({"id": d})).await })
        })
        .collect();
    let mut numbers = std::collections::BTreeSet::new();
    for r in races {
        if let Ok(v) = r.await.unwrap() {
            numbers.insert(v["fields"]["number"].as_str().unwrap().to_string());
        }
    }
    assert_eq!(numbers.into_iter().collect::<Vec<_>>(), vec!["INV/2025-26/0031".to_string()]);
    let next = call(&c, "money.invoice_issue", json!({"id": invoice(&c, &cust, 1000, 0).await["id"]})).await;
    assert_eq!(next["fields"]["number"], "INV/2025-26/0032");
}

#[tokio::test]
async fn cheques_receivables_recurring_and_reconciliation() {
    let (k, c) = engine().await;
    let cust = customer(&c, "Dev Patel").await;
    let d = invoice(&c, &cust, 50_000, 0).await;
    let id = d["id"].as_str().unwrap();
    call(&c, "money.invoice_issue", json!({"id": id, "issue_date": "2025-11-01"})).await;
    let chq =
        call(&c, "money.payment_record", json!({"invoice": id, "amount_minor": 20_000, "method": "cheque"}))
            .await;
    assert_eq!(chq["state"], "pending");
    assert_eq!(call(&c, "objects.get", json!({"id": id})).await["state"], "issued");
    let e = fails(&c, "money.payment_record", json!({"invoice": id, "amount_minor": 40_000})).await;
    assert_eq!(e.data.unwrap()["code"], "PAYMENT_TOO_LARGE", "pending cheques hold their share");
    call(&c, "money.payment_step", json!({"id": chq["id"], "event": "bounce"})).await;
    assert_eq!(call(&c, "objects.get", json!({"id": id})).await["state"], "issued");

    let r = call(&c, "money.receivables", json!({})).await;
    assert_eq!(r["total"]["INR"]["minor"], 50_000);
    let b = r["buckets"]["INR"].as_array().unwrap();
    assert_eq!(b[2]["name"], "31_60");
    assert_eq!(b[2]["minor"], 50_000);
    assert_eq!(b.iter().map(|x| x["per_mille"].as_i64().unwrap()).sum::<i64>(), 1000);

    // Recurring plan on the 31st: short months use their last day; drafts only.
    let plan = call(
        &c,
        "money.recurring_save",
        json!({"title": "Care plan", "customer": cust, "every": "month", "day": 31, "starts_on": "2025-12-31",
        "lines": [{"description": "Care", "unit_minor": 300_000}]}),
    )
    .await;
    let made = call(&c, "money.recurring_run", json!({})).await;
    assert_eq!(made["invoices"].as_array().unwrap().len(), 1);
    assert_eq!(
        call(&c, "money.recurring_run", json!({})).await["invoices"].as_array().unwrap().len(),
        0,
        "never twice"
    );
    let plan = call(&c, "objects.get", json!({"id": plan["id"]})).await;
    assert_eq!(plan["fields"]["next_on"], "2026-01-31");
    let rr = call(&c, "money.recurring_revenue", json!({})).await;
    assert_eq!(rr["monthly"]["INR"]["minor"], 300_000);
    let f = call(&c, "money.forecast", json!({"months": 3})).await;
    assert_eq!(f["projection"], true);
    assert!(!f["assumptions"].as_array().unwrap().is_empty());
    assert_eq!(f["months"][0]["recurring"]["INR"]["minor"], 300_000);

    // Bank CSV: preview saves nothing, import twice adds once, owner confirms the suggestion.
    let csv = "Txn Date,Narration,Ref No,Debit,Credit\n06/01/2026,NEFT DEV PATEL INV/2025-26/0001,UTR1,,500.00\n06/01/2026,AWS hosting,UTR2,1200.00,\n";
    let pv = call(&c, "money.bank_import", json!({"csv": csv, "preview": true})).await;
    assert_eq!(pv["lines"].as_array().unwrap().len(), 2);
    assert_eq!(pv["added"], 0);
    let im = call(&c, "money.bank_import", json!({"csv": csv})).await;
    assert_eq!(im["added"], 2);
    assert_eq!(call(&c, "money.bank_import", json!({"csv": csv})).await["added"], 0);
    let s = call(&c, "money.bank_suggest", json!({})).await;
    assert_eq!(s[0]["invoice"], id);
    assert!(s[0]["score"].as_u64().unwrap() >= 80);
    assert_eq!(
        call(&c, "objects.get", json!({"id": id})).await["state"],
        "issued",
        "nothing recorded before the owner confirms"
    );
    call(&c, "money.bank_confirm", json!({"line": s[0]["line"], "invoice": id})).await;
    assert_eq!(call(&c, "objects.get", json!({"id": id})).await["state"], "paid");
    let out_line = im["lines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["amount_minor"].as_i64().unwrap() < 0)
        .unwrap()
        .clone();
    let exp = call(&c, "money.bank_confirm", json!({"line": out_line["id"], "category": "tools"})).await;
    assert_eq!(exp["type"], "expense");
    assert_eq!(mn(&exp, "amount"), 120_000);
    let _ = k;
}

#[tokio::test]
async fn insights_never_repeat_and_go_stale() {
    let (_k, c) = engine().await;
    let cust = customer(&c, "Late Payer").await;
    let d = invoice(&c, &cust, 70_000, 0).await;
    let id = d["id"].as_str().unwrap();
    call(&c, "money.invoice_issue", json!({"id": id, "issue_date": "2025-12-01"})).await;
    let s1 = call(&c, "insights.scan", json!({})).await;
    assert!(!s1["new"].as_array().unwrap().is_empty());
    let s2 = call(&c, "insights.scan", json!({})).await;
    assert!(s2["new"].as_array().unwrap().is_empty(), "the same alarm is not raised twice");
    let list = call(&c, "insights.list", json!({})).await;
    let ins = list.as_array().unwrap().iter().find(|i| i["kind"] == "overdue_invoice").unwrap().clone();
    assert!(ins["evidence"].as_array().unwrap().contains(&json!(id)));
    assert_eq!(ins["suggestion"]["op"], "inbox.draft");
    call(&c, "insights.dismiss", json!({"id": ins["id"]})).await;
    call(&c, "insights.scan", json!({})).await;
    assert!(
        call(&c, "insights.list", json!({}))
            .await
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["kind"] != "overdue_invoice"),
        "dismissed stays dismissed"
    );
    // A second overdue invoice that then gets paid goes stale.
    let d2 = invoice(&c, &cust, 10_000, 0).await;
    call(&c, "money.invoice_issue", json!({"id": d2["id"], "issue_date": "2025-12-20"})).await;
    call(&c, "insights.scan", json!({})).await;
    call(&c, "money.payment_record", json!({"invoice": d2["id"], "amount_minor": 10_000})).await;
    let s = call(&c, "insights.scan", json!({})).await;
    assert_eq!(s["cleared"], 1);
    let stale = call(&c, "insights.list", json!({"states": ["stale"]})).await;
    assert_eq!(stale.as_array().unwrap().len(), 1);
    let b = call(&c, "briefings.today", json!({})).await;
    assert_eq!(b["day"], "2026-01-05");
    assert!(b["summary"].is_null(), "no model connected, no written summary");
    assert_eq!(b["outstanding"]["INR"]["minor"], 70_000);
}

#[tokio::test]
async fn an_offer_is_sent_accepted_and_becomes_an_order() {
    let (_k, c) = engine().await;
    let cust = customer(&c, "Nisha Rao").await;
    let lines = json!([{"description": "Logo", "unit_minor": 400_000, "tax_bps": 1800}]);
    let o =
        call(&c, "money.offer_save", json!({"customer": cust, "lines": lines, "valid_until": "2099-01-31"}))
            .await;
    assert_eq!(o["state"], "draft");
    let sent = call(&c, "money.offer_send", json!({"id": o["id"]})).await;
    assert_eq!(sent["state"], "sent");
    assert!(sent["fields"]["number"].as_str().unwrap().starts_with("OFF/"), "{sent}");
    let order = call(&c, "money.offer_accept", json!({"id": o["id"]})).await;
    assert_eq!(order["type"], "order");
    assert_eq!(mn(&order, "taxable"), 400_000);
    assert_eq!(call(&c, "objects.get", json!({"id": o["id"]})).await["state"], "accepted");
    // A sent offer can be declined once, and not after it was accepted.
    let o2 = call(&c, "money.offer_save", json!({"customer": cust, "lines": lines})).await;
    call(&c, "money.offer_send", json!({"id": o2["id"]})).await;
    assert_eq!(
        call(&c, "money.offer_step", json!({"id": o2["id"], "event": "decline"})).await["state"],
        "declined"
    );
    assert_eq!(
        fails(&c, "money.offer_step", json!({"id": o["id"], "event": "decline"})).await.code,
        Code::NotAllowedNow
    );
}

#[tokio::test]
async fn a_recorded_payment_is_never_called_a_draft() {
    let (_k, c) = engine().await;
    let cust = customer(&c, "Omar Khan").await;
    let inv = invoice(&c, &cust, 100_000, 0).await;
    call(&c, "money.invoice_issue", json!({"id": inv["id"]})).await;
    let p = call(&c, "money.payment_record", json!({"invoice": inv["id"], "amount_minor": 40_000})).await;
    assert_eq!(p["title"], "Payment of ₹400");
    let named = call(
        &c,
        "money.payment_record",
        json!({"invoice": inv["id"], "amount_minor": 10_000, "reference": "UPI 4471"}),
    )
    .await;
    assert_eq!(named["title"], "UPI 4471");
    let found = call(&c, "objects.query", json!({"type": "payment", "search": "400"})).await;
    assert_eq!(found["total"], 1, "search finds it by its name");
}

#[tokio::test]
async fn winning_and_keeping_customers_are_worked_out_and_labelled() {
    let (k, c) = engine().await;
    let (old, gone) = (customer(&c, "Old Client").await, customer(&c, "Gone Client").await);
    let bill = |who: String| {
        let c = c.clone();
        async move {
            let i = call(
                &c,
                "money.invoice_create",
                json!({"customer": who, "lines": [{"description": "Work", "unit_minor": 100_000}]}),
            )
            .await;
            call(&c, "money.invoice_issue", json!({"id": i["id"]})).await;
        }
    };
    // Two customers are invoiced; 35 days later one of them and a new one are.
    bill(old.clone()).await;
    bill(gone.clone()).await;
    k.clock().advance(35 * chausar_kernel::DAY);
    let new = customer(&c, "New Client").await;
    bill(old.clone()).await;
    bill(new.clone()).await;
    call(
        &c,
        "money.expense_record",
        json!({"description": "Ads", "amount_minor": 30_000, "category": "marketing"}),
    )
    .await;
    call(
        &c,
        "money.expense_record",
        json!({"description": "Hosting", "amount_minor": 99_000, "category": "tools"}),
    )
    .await;

    let today = call(&c, "money.summary", json!({})).await["to"].as_str().unwrap().to_string();
    let day = chrono::NaiveDate::parse_from_str(&today, "%Y-%m-%d").unwrap();
    let from = (day - chrono::Duration::days(29)).to_string();
    let e = call(&c, "money.customer_economics", json!({"from": from, "to": today})).await;
    assert_eq!(e["estimate"], true);
    assert_eq!(e["won"]["ids"], json!([new]), "only the new customer was first invoiced in the period");
    assert_eq!(e["winning_spend"]["INR"]["minor"], 30_000, "only marketing counts");
    assert_eq!(e["cost_per_customer"]["INR"], 30_000);
    assert_eq!((e["kept"]["before"]["n"].as_i64(), e["kept"]["stayed"]["n"].as_i64()), (Some(2), Some(1)));
    assert_eq!(e["kept"]["stayed"]["ids"], json!([old]));
    assert_eq!(e["kept"]["rate_bps"], 5000);
    assert!(e["notes"].as_array().unwrap().iter().any(|n| n.as_str().unwrap().contains("estimates")));
    // Before anything was billed there is nobody to keep and no rate.
    let early = (day - chrono::Duration::days(400)).to_string();
    let e = call(
        &c,
        "money.customer_economics",
        json!({"from": early, "to": (day - chrono::Duration::days(371)).to_string()}),
    )
    .await;
    assert!(e["kept"]["rate_bps"].is_null() && e["cost_per_customer"].as_object().unwrap().is_empty());
}

#[tokio::test]
async fn a_statement_that_writes_dr_and_cr_books_money_out_as_out() {
    let (_k, c) = engine().await;
    // The amount carries the mark.
    let csv = "Date,Narration,Amount\n02/11/2026,UPI Asha Traders,5310.00 CR\n03/11/2026,Medico Supplies,14500.00 DR\n04/11/2026,Rent,(8000.00)\n";
    let pv = call(&c, "money.bank_import", json!({"csv": csv, "preview": true})).await;
    let got: Vec<i64> =
        pv["lines"].as_array().unwrap().iter().map(|l| l["amount_minor"].as_i64().unwrap()).collect();
    assert_eq!(got, vec![531_000, -1_450_000, -800_000], "{pv}");
    assert_eq!(pv["added"], 0, "a preview books nothing");
    // A separate Dr/Cr column beside an unsigned amount.
    let csv = "Date,Narration,Amount,Dr/Cr\n02/11/2026,Sale,100.00,Cr\n03/11/2026,Bill,40.00,Dr\n";
    let pv = call(&c, "money.bank_import", json!({"csv": csv, "preview": true})).await;
    assert_eq!(pv["mapping"]["mark"], 3);
    let got: Vec<i64> =
        pv["lines"].as_array().unwrap().iter().map(|l| l["amount_minor"].as_i64().unwrap()).collect();
    assert_eq!(got, vec![10_000, -4_000]);
    // A sign said twice is not guessed: that row is reported, the others still come in.
    let csv = "Date,Narration,Amount\n02/11/2026,Odd,-50.00 DR\n03/11/2026,Fine,20.00 CR\n";
    let im = call(&c, "money.bank_import", json!({"csv": csv})).await;
    assert_eq!(im["added"], 1);
    assert!(im["problems"][0].as_str().unwrap().contains("Row 2"), "{im}");
}

#[tokio::test]
async fn an_amount_that_is_not_one_is_said_in_plain_words_with_the_cell_kept() {
    let (_k, c) = engine().await;
    let mut types = call(&c, "objects.type_get", json!({"name": "lead"})).await;
    types["fields"]
        .as_array_mut()
        .unwrap()
        .push(json!({"key": "budget", "title": "Budget", "kind": "money"}));
    for k in ["builtin", "managed"] {
        types.as_object_mut().unwrap().remove(k);
    }
    call(&c, "objects.type_save", types).await;
    let e =
        fails(&c, "objects.create", json!({"type": "lead", "fields": {"name": "Zoya", "budget": "12,50"}}))
            .await;
    assert!(e.message.contains("\"12,50\" should be an amount, such as 1,250.50"), "{}", e.message);
    // What is written as an amount in the workspace's currency is read.
    let ok =
        call(&c, "objects.create", json!({"type": "lead", "fields": {"name": "Zoya", "budget": "1,250.50"}}))
            .await;
    assert_eq!(mn(&ok, "budget"), 125_050);
}
