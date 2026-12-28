//! Making a money document final is a decision for the owner: agents at the default `prepare`
//! level ask first, and repeating the step never issues twice. An agent's payment needs evidence
//! and its reversal needs a separate approval.
use chausar_business::Business;
use chausar_kernel::approval::{self, ApprovalState};
use chausar_kernel::testkit::{self, agent, owner};
use chausar_kernel::{Code, Ctx};
use serde_json::{Value, json};

async fn ok(c: &Ctx, op: &str, v: Value) -> Value {
    c.call(op, v).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}
async fn code(c: &Ctx, op: &str, v: Value) -> Code {
    c.call(op, v).await.expect_err(op).code
}

async fn review(owner: &Ctx, bot: &Ctx, op: &str, input: Value) -> Value {
    let error = bot.call(op, input).await.expect_err(op);
    assert_eq!(error.code, Code::ApprovalRequired);
    let data = error.data.unwrap();
    let id = data["approval_id"].as_str().unwrap();
    let get = || owner.read(|db| approval::get(db, id)).unwrap();
    ok(owner, "approvals.answer", json!({"id": id, "approve": true, "seen": get().facts.bound})).await;
    testkit::eventually("payment review to finish", || {
        matches!(get().state, ApprovalState::Done | ApprovalState::Failed)
    })
    .await;
    let result = get();
    assert_eq!(result.state, ApprovalState::Done, "{result:?}");
    result.result.unwrap()
}

#[tokio::test]
async fn final_steps_ask_and_happen_once() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let (me, bot) = (owner(&k), agent(&k, "agt_books"));
    let cust =
        ok(&me, "objects.create", json!({"type": "customer", "fields": {"name": "Asha Traders"}})).await;
    let draft = |c: &Ctx| {
        let c = c.clone();
        let id = cust["id"].clone();
        async move {
            ok(
                &c,
                "money.invoice_create",
                json!({"customer": id, "lines": [{"description": "Work", "unit_minor": 100_000}]}),
            )
            .await
        }
    };

    // Drafting is ordinary work for an agent; issuing it is not.
    let inv = draft(&bot).await;
    let id = inv["id"].as_str().unwrap().to_string();
    assert_eq!(code(&bot, "money.invoice_issue", json!({"id": id})).await, Code::ApprovalRequired);
    assert_eq!(ok(&me, "objects.get", json!({"id": id})).await["state"], "draft");

    // The owner issues it; doing it again changes nothing and takes no second number.
    let first = ok(&me, "money.invoice_issue", json!({"id": id})).await;
    let again = ok(&me, "money.invoice_issue", json!({"id": id})).await;
    assert_eq!(first["fields"]["number"], again["fields"]["number"]);
    let next = draft(&me).await;
    let next = ok(&me, "money.invoice_issue", json!({"id": next["id"]})).await;
    assert!(next["fields"]["number"].as_str().unwrap().ends_with("/0002"), "{}", next["fields"]["number"]);
    let receipts: i64 = k
        .db()
        .read(|c| {
            Ok(c.query_row(
                "SELECT count(*) FROM receipts WHERE key=?",
                [format!("money.invoice_issue:{id}")],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(receipts, 1);

    // Voiding an issued invoice and crediting one ask; discarding a draft does not.
    assert_eq!(
        code(&bot, "money.invoice_void", json!({"id": id, "reason": "Wrong customer"})).await,
        Code::ApprovalRequired
    );
    assert_eq!(
        code(
            &bot,
            "money.credit_note_issue",
            json!({"invoice": id, "reason": "Discount", "taxable_minor": 10_000})
        )
        .await,
        Code::ApprovalRequired
    );
    let scrap = draft(&bot).await;
    assert_eq!(
        ok(&bot, "money.invoice_void", json!({"id": scrap["id"], "reason": "Duplicate"})).await["state"],
        "discarded"
    );
    let cn = json!({"invoice": id, "reason": "Discount", "taxable_minor": 10_000});
    let a = ok(&me, "money.credit_note_issue", cn.clone()).await;
    let b = ok(&me, "money.credit_note_issue", cn).await;
    assert_eq!(a["id"], b["id"], "the same credit repeated is one note");
    assert_eq!(ok(&me, "objects.get", json!({"id": id})).await["fields"]["credited"]["minor"], 10_000);

    // An agent's payment needs evidence, and it can be taken back.
    assert_eq!(
        code(&bot, "money.payment_record", json!({"invoice": id, "amount_minor": 50_000})).await,
        Code::Missing
    );
    let imported = ok(
        &me,
        "money.bank_import",
        json!({
            "csv": "Txn Date,Narration,Ref No,Debit,Credit\n06/01/2026,Synthetic transfer,TEST1,,500.00\n",
        }),
    )
    .await;
    let line = &imported["lines"][0]["id"];
    let p = review(
        &me,
        &bot,
        "money.payment_record",
        json!({"invoice": id, "amount_minor": 50_000, "bank_line": line}),
    )
    .await;
    assert_eq!(&p["fields"]["bank_line"], line);
    assert_eq!(ok(&me, "objects.get", json!({"id": id})).await["fields"]["balance"]["minor"], 40_000);
    review(&me, &bot, "money.payment_step", json!({"id": p["id"], "event": "reverse"})).await;
    let inv = ok(&me, "objects.get", json!({"id": id})).await;
    // Back to what the credit note alone left.
    assert_eq!(inv["state"], "part_paid");
    assert_eq!(inv["fields"]["balance"]["minor"], 90_000);
}
