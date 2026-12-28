use chausar_business::Business;
use chausar_kernel::approval::{self, ApprovalState};
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Module, Setup, testkit};
use serde_json::{Value, json};

const IMPORT: &str = "money.bank_import";
const REVIEW: &str = "money.bank_review";
const LINK: &str = "money.bank_link";
const CONFIRM: &str = "money.bank_confirm";
const RECORD: &str = "money.payment_record";
const CSV: &str = "Date,Description,Credit,Reference\n2026-01-06,Fixture transfer,250.00,TEST-25\n";

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|err| panic!("{op}: {err:?}"))
}

async fn refuse(c: &Ctx, op: &str, input: Value, code: Code) {
    let err = c.call(op, input).await.expect_err(op);
    assert_eq!(err.code, code, "{op}: {err:?}");
}

async fn customer(c: &Ctx, name: &str) -> Value {
    call(c, "objects.create", json!({"type":"customer","fields":{"name":name}})).await["id"].clone()
}

async fn invoice(c: &Ctx, buyer: &Value) -> Value {
    let draft = call(
        c,
        "money.invoice_create",
        json!({
            "customer":buyer, "lines":[{"description":"Fixture work","unit_minor":100_000}]
        }),
    )
    .await;
    call(c, "money.invoice_issue", json!({"id":draft["id"]})).await["id"].clone()
}

async fn receipt(c: &Ctx, invoice: &Value, reference: Option<&str>) -> Value {
    call(
        c,
        RECORD,
        json!({
            "invoice":invoice,"amount_minor":25_000,"received_on":"2026-01-06","reference":reference,
        }),
    )
    .await
}

fn link(review: &Value, payment: &Value) -> Value {
    let choice = review["receipts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|receipt| &receipt["payment"] == payment)
        .map(|receipt| receipt["choice"].as_str().unwrap())
        .unwrap_or("invalid receipt");
    json!({"line":review["line"]["id"], "receipt":choice, "review":review["proof"]})
}

#[tokio::test]
async fn existing_receipt_reconciles_without_posting_a_second_installment() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = testkit::owner(&k);
    let invoice = invoice(&c, &customer(&c, "Cedar Fixtures").await).await;
    let payment = receipt(&c, &invoice, Some("fixture order number")).await;
    let imported = call(&c, IMPORT, json!({"csv":CSV})).await;
    let line = &imported["lines"][0]["id"];
    assert_eq!(imported["lines"][0]["source"], "owner_csv");
    assert_eq!(call(&c, IMPORT, json!({"csv":CSV})).await["already_there"], 1);
    let before = call(&c, "objects.get", json!({"id":invoice})).await;
    assert_eq!(before["fields"]["balance"]["minor"], 75_000);
    let review = call(&c, REVIEW, json!({"line":line})).await;
    assert_eq!(review["receipts"][0]["payment"], payment["id"]);
    assert_eq!(review["receipts"][0]["invoices"][0]["id"], invoice);
    assert_eq!(review["receipts"][0]["reference_matches"], false);
    assert_eq!(review["receipts"][0]["reference_differs"], true);
    assert_eq!(review["invoices"], json!([]));
    assert_eq!(review["line"]["state"], "unmatched");
    let other = call(&c, "workspaces.create", json!({"name":"Separate ledger","kind":"business"})).await;
    let outsider = k.ctx(Actor::Owner, other["id"].as_str());
    refuse(&outsider, REVIEW, json!({"line":line}), Code::NotFound).await;
    refuse(&outsider, LINK, link(&review, &payment["id"]), Code::NotFound).await;
    refuse(&c, CONFIRM, json!({"line":line,"invoice":invoice}), Code::Conflict).await;
    refuse(&c, RECORD, json!({"bank_line":line,"invoice":invoice,"amount_minor":25_000}), Code::Conflict)
        .await;
    refuse(&c, LINK, link(&review, &invoice), Code::Conflict).await;
    let matched = call(&c, LINK, link(&review, &payment["id"])).await;
    assert_eq!(matched["state"], "matched");
    assert_eq!(matched["payment_id"], payment["id"]);
    refuse(&c, LINK, link(&review, &payment["id"]), Code::NotAllowedNow).await;
    assert_eq!(call(&c, "objects.get", json!({"id":invoice})).await, before);
    assert_eq!(call(&c, "objects.get", json!({"id":payment["id"]})).await["version"], payment["version"]);
    assert_eq!(call(&c, "objects.query", json!({"type":"payment"})).await["total"], 1);

    // A second bank reference on the same date and for the same amount can be a new transfer.
    let second_transfer = CSV.replace("TEST-25", "TEST-26");
    let imported = call(&c, IMPORT, json!({"csv":second_transfer})).await;
    let line = &imported["lines"][0]["id"];
    let review = call(&c, REVIEW, json!({"line":line})).await;
    assert_eq!(review["receipts"], json!([]));
    let second = call(&c, CONFIRM, json!({"line":line,"invoice":invoice,"review":review["proof"]})).await;
    assert_ne!(second["id"], payment["id"]);
    assert_eq!(call(&c, "objects.get", json!({"id":invoice})).await["fields"]["balance"]["minor"], 50_000);

    let manual = call(&c, RECORD, json!({"invoice":invoice,"amount_minor":25_000})).await;
    let older_statement = CSV.replace("2026-01-06", "2025-12-21").replace("TEST-25", "TEST-27");
    let imported = call(&c, IMPORT, json!({"csv":older_statement})).await;
    let line = &imported["lines"][0]["id"];
    let review = call(&c, REVIEW, json!({"line":line})).await;
    assert_eq!(review["receipts"][0]["payment"], manual["id"]);
    assert_eq!(review["receipts"][0]["date_matches"], false);
    refuse(&c, CONFIRM, json!({"line":line,"invoice":invoice}), Code::Conflict).await;
    call(&c, LINK, link(&review, &manual["id"])).await;
    assert_eq!(call(&c, "objects.get", json!({"id":invoice})).await["fields"]["balance"]["minor"], 25_000);
    assert_eq!(call(&c, "objects.query", json!({"type":"payment"})).await["total"], 3);
    k.shutdown().await;
}

#[tokio::test]
async fn cheque_reference_blocks_new_income_and_links_after_clearing() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = testkit::owner(&k);
    let invoice = invoice(&c, &customer(&c, "Cedar Fixtures").await).await;
    let cheque = call(
        &c,
        RECORD,
        json!({"invoice":invoice,"amount_minor":25_000,"method":"cheque", "reference":"test-25",
            "received_on":"2026-01-02"}),
    )
    .await;
    let imported = call(&c, IMPORT, json!({"csv":CSV})).await;
    let line = &imported["lines"][0]["id"];
    let pending = call(&c, REVIEW, json!({"line":line})).await;
    assert_eq!(pending["receipts"][0]["payment"], cheque["id"]);
    assert_eq!(pending["receipts"][0]["status"], "not_cleared");
    assert_eq!(pending["invoices"], json!([]));
    refuse(&c, LINK, link(&pending, &cheque["id"]), Code::Conflict).await;
    refuse(&c, CONFIRM, json!({"line":line,"invoice":invoice,"review":pending["proof"]}), Code::Conflict)
        .await;

    call(&c, "money.payment_step", json!({"id":cheque["id"],"event":"clear"})).await;
    let cleared = call(&c, REVIEW, json!({"line":line})).await;
    assert_eq!(cleared["receipts"][0]["status"], "can_link");
    assert_eq!(cleared["receipts"][0]["reference_matches"], true);
    assert_eq!(cleared["receipts"][0]["date_matches"], false);
    refuse(&c, LINK, link(&pending, &cheque["id"]), Code::Conflict).await;
    refuse(&c, CONFIRM, json!({"line":line,"invoice":invoice,"review":cleared["proof"]}), Code::Conflict)
        .await;
    refuse(&c, RECORD, json!({"bank_line":line,"invoice":invoice,"amount_minor":25_000}), Code::Conflict)
        .await;
    let matched = call(&c, LINK, link(&cleared, &cheque["id"])).await;
    assert_eq!(matched["payment_id"], cheque["id"]);

    let second_csv = CSV.replace("Fixture transfer", "Cheque deposit from corrected export");
    let second = call(&c, IMPORT, json!({"csv":second_csv})).await;
    let line = &second["lines"][0]["id"];
    let duplicate = call(&c, REVIEW, json!({"line":line})).await;
    assert_eq!(duplicate["receipts"][0]["status"], "already_linked");
    refuse(&c, CONFIRM, json!({"line":line,"invoice":invoice,"review":duplicate["proof"]}), Code::Conflict)
        .await;
    assert_eq!(call(&c, "objects.get", json!({"id":invoice})).await["fields"]["balance"]["minor"], 75_000);
    assert_eq!(call(&c, "objects.query", json!({"type":"payment"})).await["total"], 1);
    k.shutdown().await;
}

#[tokio::test]
async fn a_different_buyer_and_reference_allow_an_explicitly_reviewed_bank_credit() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = testkit::owner(&k);
    let cedar = customer(&c, "Cedar Fixtures").await;
    let birch = customer(&c, "Birch Supplies").await;
    let a = invoice(&c, &cedar).await;
    let another_a = invoice(&c, &cedar).await;
    let b = invoice(&c, &birch).await;
    let recorded = receipt(&c, &a, Some("BANK-A")).await;
    let csv = "Date,Description,Credit,Reference\n2026-01-06,Cedar Birch credit,250.00,BANK-B\n";
    let imported = call(&c, IMPORT, json!({"csv":csv})).await;
    let line = &imported["lines"][0]["id"];
    let review = call(&c, REVIEW, json!({"line":line})).await;
    assert_eq!(review["receipts"][0]["payment"], recorded["id"]);
    assert_eq!(review["receipts"][0]["reference_differs"], true);
    let offered = review["invoices"].as_array().unwrap();
    assert_eq!(offered.len(), 1);
    assert_eq!(offered[0]["invoice"], b);
    refuse(&c, CONFIRM, json!({"line":line,"invoice":b}), Code::Conflict).await;
    refuse(&c, RECORD, json!({"bank_line":line,"invoice":b,"amount_minor":25_000}), Code::Conflict).await;
    for wrong in [&a, &another_a] {
        refuse(&c, CONFIRM, json!({"line":line,"invoice":wrong,"review":review["proof"]}), Code::Conflict)
            .await;
    }

    call(&c, "objects.update", json!({"id":cedar,"fields":{"name":"Cedar Workshop"}})).await;
    refuse(&c, CONFIRM, json!({"line":line,"invoice":b,"review":review["proof"]}), Code::Conflict).await;
    let review = call(&c, REVIEW, json!({"line":line})).await;
    let paid = call(&c, CONFIRM, json!({"line":line,"invoice":b,"review":review["proof"]})).await;
    assert_ne!(paid["id"], recorded["id"]);
    assert_eq!(call(&c, "money.bank_lines", json!({"state":"matched"})).await[0]["payment_id"], paid["id"]);
    assert_eq!(call(&c, "objects.get", json!({"id":a})).await["fields"]["balance"]["minor"], 75_000);
    assert_eq!(call(&c, "objects.get", json!({"id":b})).await["fields"]["balance"]["minor"], 75_000);
    assert_eq!(call(&c, "objects.query", json!({"type":"payment"})).await["total"], 2);
    k.shutdown().await;
}

#[tokio::test]
async fn a_matching_or_missing_reference_still_blocks_a_new_payment_for_another_buyer() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = testkit::owner(&k);
    let a = invoice(&c, &customer(&c, "Cedar Fixtures").await).await;
    let b = invoice(&c, &customer(&c, "Birch Supplies").await).await;
    receipt(&c, &a, Some("BANK-A")).await;
    for reference in ["bank-a", "", "N/A"] {
        let csv = format!("Date,Description,Credit,Reference\n2026-01-06,Birch credit,250.00,{reference}\n");
        let imported = call(&c, IMPORT, json!({"csv":csv})).await;
        let line = &imported["lines"][0]["id"];
        let review = call(&c, REVIEW, json!({"line":line})).await;
        assert_eq!(review["invoices"], json!([]));
        assert_eq!(review["receipts"][0]["reference_differs"], false);
        refuse(&c, CONFIRM, json!({"line":line,"invoice":b,"review":review["proof"]}), Code::Conflict).await;
    }
    let csv = "Date,Description,Credit,Reference\n2026-01-06,Birch credit,250.00,BANK-B\n";
    let imported = call(&c, IMPORT, json!({"csv":csv})).await;
    let line = &imported["lines"][0]["id"];
    let before = call(&c, REVIEW, json!({"line":line})).await;
    assert_eq!(before["invoices"][0]["invoice"], b);
    receipt(&c, &a, None).await;
    refuse(&c, CONFIRM, json!({"line":line,"invoice":b,"review":before["proof"]}), Code::Conflict).await;
    let after = call(&c, REVIEW, json!({"line":line})).await;
    assert_eq!(after["invoices"], json!([]));
    refuse(&c, CONFIRM, json!({"line":line,"invoice":b,"review":after["proof"]}), Code::Conflict).await;
    assert_eq!(call(&c, "money.bank_lines", json!({"state":"matched"})).await, json!([]));
    assert_eq!(call(&c, "objects.query", json!({"type":"payment"})).await["total"], 2);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ambiguous_and_stale_reviews_write_nothing_and_a_receipt_can_only_be_linked_once() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = testkit::owner(&k);
    let buyer = customer(&c, "Fern Fixtures").await;
    let first = invoice(&c, &buyer).await;
    let second = invoice(&c, &buyer).await;
    let a = receipt(&c, &first, None).await;
    let other_csv = CSV.replace("Fixture transfer", "Same transfer from corrected export");
    let first_csv = call(&c, IMPORT, json!({"csv":CSV})).await;
    let second_csv = call(&c, IMPORT, json!({"csv":other_csv})).await;
    let left = &first_csv["lines"][0]["id"];
    let right = &second_csv["lines"][0]["id"];
    let early = call(&c, REVIEW, json!({"line":left})).await;
    receipt(&c, &second, Some("test-25")).await;
    refuse(&c, LINK, link(&early, &a["id"]), Code::Conflict).await;
    let ambiguous = call(&c, REVIEW, json!({"line":left})).await;
    assert_eq!(ambiguous["receipts"].as_array().unwrap().len(), 2);
    assert!(ambiguous["receipts"].as_array().unwrap().iter().any(|r| r["reference_matches"] == true));
    assert_eq!(ambiguous["line"]["state"], "unmatched");
    call(&c, "money.bank_ignore", json!({"line":left})).await;
    call(&c, "money.bank_ignore", json!({"line":left,"restore":true})).await;
    refuse(&c, LINK, link(&ambiguous, &a["id"]), Code::Conflict).await;

    let left = call(&c, REVIEW, json!({"line":left})).await;
    let right = call(&c, REVIEW, json!({"line":right})).await;
    let spawn_link = |input| {
        let c = c.clone();
        tokio::spawn(async move { c.call(LINK, input).await })
    };
    let (x, y) = tokio::join!(spawn_link(link(&left, &a["id"])), spawn_link(link(&right, &a["id"])));
    let (x, y) = (x.unwrap(), y.unwrap());
    assert_ne!(x.is_ok(), y.is_ok(), "{x:?}, {y:?}");
    assert_eq!(x.err().or_else(|| y.err()).unwrap().code, Code::Conflict);
    let remaining = call(&c, "money.bank_lines", json!({"state":"unmatched"})).await;
    let review = call(&c, REVIEW, json!({"line":remaining[0]["id"]})).await;
    assert!(
        review["receipts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| { r["payment"] == a["id"] && r["status"] == "already_linked" })
    );
    assert_eq!(call(&c, "objects.query", json!({"type":"payment"})).await["total"], 2);
    k.shutdown().await;
}

struct AutonomousBookkeeper;

#[async_trait::async_trait]
impl Module for AutonomousBookkeeper {
    fn name(&self) -> &'static str {
        "bank_test_access"
    }
    fn register(&self, s: &mut Setup) {
        s.autonomy(|_, _, _| Ok(Autonomy::Autonomous));
    }
}

#[tokio::test]
async fn agent_import_cannot_assert_provenance_and_a_link_requires_an_exact_owner_yes() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(AutonomousBookkeeper)]).await;
    let c = testkit::owner(&k);
    let bot = testkit::agent(&k, "agt_bank_test");
    call(
        &c,
        "permissions.save",
        json!({
            "policy":{"title":"Fixture grant","rule":"allow","scope":{"tools":["money.*"]}}
        }),
    )
    .await;
    for actor in [bot.clone(), k.ctx(Actor::System { name: "fixture".into() }, c.workspace().ok())] {
        refuse(&actor, IMPORT, json!({"csv":CSV}), Code::Denied).await;
    }
    let preview = call(&bot, IMPORT, json!({"csv":CSV,"preview":true})).await;
    assert_eq!(preview["added"], 0);
    assert_eq!(call(&c, "money.bank_lines", json!({})).await, json!([]));
    let old = customer(&c, "Old Private Fixture Name").await;
    let kept = customer(&c, "Juniper Surveying").await;
    let invoice = invoice(&c, &old).await;
    let imported = call(
        &c,
        IMPORT,
        json!({
            "csv":"Date,Description,Credit,Reference\n2026-01-06,Juniper Surveying,250.00,TEST-25\n"
        }),
    )
    .await;
    let line = &imported["lines"][0]["id"];
    call(&c, "objects.merge", json!({"into":kept,"from":[old]})).await;
    let p = receipt(&c, &invoice, Some("TEST-25")).await;
    // A legacy invoice can retain a merged reference even though today's merge rewrites it.
    c.write(|tx| {
        tx.execute(
            "UPDATE objects SET fields=json_set(fields,'$.customer',?1) WHERE id=?2",
            [old.as_str().unwrap(), invoice.as_str().unwrap()],
        )?;
        tx.execute(
            "UPDATE objects SET title='Old Private Fixture Name' WHERE id=?1",
            [p["id"].as_str().unwrap()],
        )?;
        Ok(())
    })
    .unwrap();
    let suggestions = call(&bot, "money.bank_suggest", json!({"line":line})).await;
    assert_eq!(suggestions[0]["buyer_id"], kept);
    assert_eq!(suggestions[0]["buyer_title"], "Juniper Surveying");
    assert!(!suggestions.to_string().contains(old.as_str().unwrap()));
    let review = call(&bot, REVIEW, json!({"line":line})).await;
    assert_eq!(review["receipts"][0]["invoices"][0]["buyer_id"], kept);
    assert!(!review.to_string().contains("Old Private Fixture Name"));

    let request = |review: &Value| link(review, &p["id"]);
    let ask = async |input| {
        let err = bot.call(LINK, input).await.expect_err("link asked");
        assert_eq!(err.code, Code::ApprovalRequired, "{err:?}");
        let data = err.data.unwrap();
        let id = data["approval_id"].as_str().unwrap();
        c.read(|db| approval::get(db, id)).unwrap()
    };
    let consent = ask(request(&review)).await;
    let shown = serde_json::to_string(&consent.facts.shown).unwrap();
    assert!(shown.contains("Juniper Surveying"));
    assert!(shown.contains("Owner-supplied CSV"));
    assert!(!shown.contains("Old Private Fixture Name"));
    assert!(!serde_json::to_string(&consent).unwrap().contains("Old Private Fixture Name"));
    let refreshed =
        call(&c, "objects.update", json!({"id":kept,"fields":{"name":"Juniper Calibration"}})).await;
    assert_eq!(refreshed["title"], "Juniper Calibration");
    let answer = |id: &str, seen: Option<String>| json!({"id":id,"approve":true,"seen":seen});
    refuse(&c, "approvals.answer", answer(&consent.id, consent.facts.bound), Code::Conflict).await;
    let review = call(&bot, REVIEW, json!({"line":line})).await;
    let consent = ask(request(&review)).await;
    call(&c, "approvals.answer", answer(&consent.id, consent.facts.bound)).await;
    testkit::eventually("owner-approved receipt link", || {
        c.read(|db| Ok(approval::get(db, &consent.id)?.state == ApprovalState::Done)).unwrap()
    })
    .await;
    assert_eq!(call(&c, "money.bank_lines", json!({"state":"matched"})).await[0]["payment_id"], p["id"]);
    assert_eq!(call(&c, "objects.query", json!({"type":"payment"})).await["total"], 1);
    k.shutdown().await;
}
