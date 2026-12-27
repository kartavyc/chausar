//! Fifth safety review, finding 38, turned round: the yes to "Issue the draft invoice for Asha
//! Traders" must never issue another customer's invoice for another amount. The question says the
//! customer, every line, tax, total, the dates and the number; the yes is tied to exactly that.
use chausar_business::Business;
use chausar_kernel::approval::{self, ApprovalState};
use chausar_kernel::testkit::{self, agent, eventually, owner};
use chausar_kernel::{Code, Ctx};
use serde_json::{Value, json};

async fn ok(c: &Ctx, op: &str, v: Value) -> Value {
    c.call(op, v).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn an_invoice_changed_after_the_question_is_not_issued_on_that_yes() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let (me, bot) = (owner(&k), agent(&k, "agt_books"));
    let asha =
        ok(&me, "objects.create", json!({"type": "customer", "fields": {"name": "Asha Traders"}})).await;
    let ravi =
        ok(&me, "objects.create", json!({"type": "customer", "fields": {"name": "Ravi Stores"}})).await;
    let inv = ok(
        &bot,
        "money.invoice_create",
        json!({"customer": asha["id"], "lines": [{"description": "Work", "unit_minor": 100_000}]}),
    )
    .await;
    let id = inv["id"].as_str().unwrap().to_string();
    let e = bot.call("money.invoice_issue", json!({"id": id})).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired);
    let ask = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();

    // The question says who, every line, the total, the dates and the number it would take.
    let read = k.db().read(|c| approval::get(c, &ask)).unwrap();
    let words = serde_json::to_string(&read.facts.shown).unwrap();
    for part in ["Asha Traders", "Work: 1 ×", "Total", "Issue date", "Due", "INV/"] {
        assert!(words.contains(part), "{part} missing from {words}");
    }
    let screen = testkit::seen(&ask);

    // Between the question and the yes the agent rewrites the draft, unasked.
    ok(
        &bot,
        "money.invoice_update",
        json!({"id": id, "customer": ravi["id"], "lines": [{"description": "Something else", "unit_minor": 99_000_000}]}),
    )
    .await;
    let e = approval::answer(
        &me,
        approval::Answer {
            id: ask.clone(),
            approve: true,
            note: None,
            remember: None,
            limits: None,
            input: None,
            seen: Some(screen),
        },
    )
    .await
    .unwrap_err();
    assert_eq!(e.code, Code::Conflict, "{e:?}");
    let changes = e.data.unwrap()["changes"].to_string();
    assert!(changes.contains("Asha Traders") && changes.contains("Ravi Stores"), "{changes}");
    assert!(changes.contains("Something else"), "{changes}");
    assert_eq!(ok(&me, "objects.get", json!({"id": id})).await["state"], "draft", "nothing was issued");

    // What the owner reads now is what is issued.
    approval::answer(
        &me,
        approval::Answer {
            id: ask.clone(),
            approve: true,
            note: None,
            remember: None,
            limits: None,
            input: None,
            seen: Some(testkit::seen(&ask)),
        },
    )
    .await
    .unwrap();
    eventually("the issue to settle", || {
        matches!(
            k.db().read(|c| approval::get(c, &ask)).unwrap().state,
            ApprovalState::Done | ApprovalState::Failed
        )
    })
    .await;
    let done = ok(&me, "objects.get", json!({"id": id})).await;
    assert_eq!(done["state"], "issued", "{done}");
    assert_eq!(done["fields"]["customer"], ravi["id"]);
    k.shutdown().await;
}

/// Voiding and crediting say which invoice, for whom, how much and why.
#[tokio::test(flavor = "multi_thread")]
async fn voiding_and_crediting_say_which_invoice_and_how_much() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let (me, bot) = (owner(&k), agent(&k, "agt_books"));
    let asha =
        ok(&me, "objects.create", json!({"type": "customer", "fields": {"name": "Asha Traders"}})).await;
    let inv = ok(
        &me,
        "money.invoice_create",
        json!({"customer": asha["id"], "lines": [{"description": "Work", "unit_minor": 100_000}]}),
    )
    .await;
    let issued = ok(&me, "money.invoice_issue", json!({"id": inv["id"], "version": inv["version"]})).await;
    let number = issued["fields"]["number"].as_str().unwrap().to_string();
    for (op, input) in [
        ("money.invoice_void", json!({"id": inv["id"], "reason": "Duplicate"})),
        (
            "money.credit_note_issue",
            json!({"invoice": inv["id"], "reason": "Discount", "taxable_minor": 10_000}),
        ),
    ] {
        let e = bot.call(op, input).await.unwrap_err();
        assert_eq!(e.code, Code::ApprovalRequired, "{op}");
        let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
        let words =
            serde_json::to_string(&k.db().read(|c| approval::get(c, &id)).unwrap().facts.shown).unwrap();
        for part in [number.as_str(), "Asha Traders", "Total", "Reason"] {
            assert!(words.contains(part), "{op}: {part} missing from {words}");
        }
    }
    k.shutdown().await;
}

/// A question whose words cannot be read is not asked: the call is refused with the reason.
#[tokio::test(flavor = "multi_thread")]
async fn what_cannot_be_read_is_refused_not_asked_with_less() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let (me, bot) = (owner(&k), agent(&k, "agt_books"));
    let asha =
        ok(&me, "objects.create", json!({"type": "customer", "fields": {"name": "Asha Traders"}})).await;
    let inv = ok(
        &me,
        "money.invoice_create",
        json!({"customer": asha["id"], "lines": [{"description": "Work", "unit_minor": 100_000}]}),
    )
    .await;
    ok(&me, "money.invoice_issue", json!({"id": inv["id"], "version": inv["version"]})).await;
    for (op, input, why) in [
        ("money.invoice_issue", json!({"id": asha["id"]}), "not an invoice"),
        ("money.invoice_void", json!({"id": asha["id"], "reason": "x"}), "not an invoice"),
        ("money.credit_note_issue", json!({"invoice": asha["id"], "reason": "x"}), "not an invoice"),
        ("money.invoice_issue", json!({"id": inv["id"]}), "Only a draft"),
        ("money.invoice_issue", json!({"id": "obj_00000000000000000000000000000000"}), ""),
    ] {
        let e = bot.call(op, input).await.unwrap_err();
        assert_ne!(e.code, Code::ApprovalRequired, "{op} was asked: {e:?}");
        assert!(e.message.contains(why), "{op}: {e:?}");
    }
    let asked: i64 =
        k.db().read(|c| Ok(c.query_row("SELECT count(*) FROM approvals", [], |r| r.get(0))?)).unwrap();
    assert_eq!(asked, 0);
    k.shutdown().await;
}
