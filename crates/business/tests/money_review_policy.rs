use chausar_business::Business;
use chausar_kernel::approval::{self, Approval, ApprovalState};
use chausar_kernel::policy::{self, PolicyInput, Rule, Scope};
use chausar_kernel::{Code, Ctx, Db, Effect, Kernel, Module, Result, Setup, Tx, testkit};
use rusqlite::OptionalExtension;
use serde_json::{Value, json};
use std::sync::{Arc, OnceLock};

const REVIEW: &str = "money.bank_review";
const REFUND: &str = "money.refund_record";
const STEP: &str = "money.payment_step";
const ACTOR: &str = "agt_money_review_policy";
const AT_DISPATCH: &str = "Restrict at dispatch: ";

fn deny(tx: &Tx, ws: &str, tool: &str, effect: Effect, id: &str) -> Result<()> {
    policy::save(
        tx,
        ws,
        None,
        PolicyInput {
            title: "Restricted fixture record".into(),
            rule: Rule::Deny,
            scope: Scope {
                tools: vec![tool.into()],
                effects: vec![effect],
                agent_ids: vec![ACTOR.into()],
                object_ids: vec![id.into()],
                ..Default::default()
            },
            limits: Default::default(),
            enabled: true,
        },
        "owner",
    )?;
    Ok(())
}

struct DispatchGate(Arc<OnceLock<Db>>);

#[async_trait::async_trait]
impl Module for DispatchGate {
    fn name(&self) -> &'static str {
        "money_review_policy_gate"
    }

    fn register(&self, setup: &mut Setup) {
        let writer = self.0.clone();
        setup.gate(move |db, actor| {
            if actor.agent_id() == Some(ACTOR) {
                // An approved job reaches this gate after its policy check and before the write.
                let target = db
                    .query_row(
                        "SELECT workspace_id, tool, answer_note FROM approvals
                         WHERE state='approved' AND answer_note LIKE 'Restrict at dispatch: %'",
                        [],
                        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)),
                    )
                    .optional()?;
                if let Some((ws, tool, note)) = target
                    && let Some(id) = note.strip_prefix(AT_DISPATCH)
                {
                    let effect = if tool == REVIEW { Effect::Read } else { Effect::Write };
                    writer.get().unwrap().write(|tx| deny(tx, &ws, &tool, effect, id))?;
                }
            }
            Ok(None)
        });
    }
}

async fn ok(c: &Ctx, tool: &str, input: Value) -> Value {
    c.call(tool, input).await.unwrap_or_else(|e| panic!("{tool}: {e:?}"))
}

async fn refuse(c: &Ctx, tool: &str, input: Value, code: Code) -> chausar_kernel::Error {
    let err = c.call(tool, input).await.expect_err(tool);
    assert_eq!(err.code, code, "{tool}: {err:?}");
    err
}

async fn customer(c: &Ctx, name: &str) -> Value {
    ok(c, "objects.create", json!({"type":"customer", "fields":{"name":name}})).await["id"].clone()
}

async fn invoice(c: &Ctx, buyer: &Value, minor: i64) -> Value {
    let draft = ok(
        c,
        "money.invoice_create",
        json!({
            "customer":buyer,"lines":[{"description":"Fixture work","unit_minor":minor}]
        }),
    )
    .await;
    ok(c, "money.invoice_issue", json!({"id":draft["id"]})).await["id"].clone()
}

async fn line(c: &Ctx, description: &str, amount: &str) -> Value {
    let csv = format!("Date,Description,Credit,Reference\n2026-01-06,{description},{amount},TEST-TRANSFER\n");
    ok(c, "money.bank_import", json!({"csv":csv})).await["lines"][0]["id"].clone()
}

struct Split {
    k: Kernel,
    owner: Ctx,
    agent: Ctx,
    buyer: Value,
    invoices: [Value; 2],
    payment: Value,
}

impl Split {
    async fn new() -> Self {
        let writer = Arc::new(OnceLock::new());
        let k = testkit::kernel(vec![Box::new(Business), Box::new(DispatchGate(writer.clone()))]).await;
        assert!(writer.set(k.db().clone()).is_ok());
        let owner = testkit::owner(&k);
        let agent = testkit::agent(&k, ACTOR);
        let buyer = customer(&owner, "Synthetic receipt buyer").await;
        let a = invoice(&owner, &buyer, 10_000).await;
        let b = invoice(&owner, &buyer, 10_000).await;
        let payment = ok(
            &owner,
            "money.payment_record",
            json!({
                "allocations":[{"invoice":a,"minor":10_000},{"invoice":b,"minor":10_000}],
                "amount_minor":20_000,"received_on":"2026-01-06"
            }),
        )
        .await["id"]
            .clone();
        Self { k, owner, agent, buyer, invoices: [a, b], payment }
    }

    fn deny(&self, tool: &str, effect: Effect, id: &Value) {
        self.owner.write(|tx| deny(tx, self.owner.workspace()?, tool, effect, id.as_str().unwrap())).unwrap();
    }

    fn saved(&self, id: &str) -> Approval {
        self.owner.read(|db| approval::get(db, id)).unwrap()
    }

    async fn request(&self, tool: &str, input: Value) -> Approval {
        let err = refuse(&self.agent, tool, input, Code::ApprovalRequired).await;
        self.saved(err.data.unwrap()["approval_id"].as_str().unwrap())
    }

    async fn denied_at_dispatch(&self, a: &Approval, subject: &Value) {
        let note = format!("{AT_DISPATCH}{}", subject.as_str().unwrap());
        ok(&self.owner, "approvals.answer", answer(a, Some(note))).await;
        testkit::eventually("approved operation refused at dispatch", || {
            matches!(self.saved(&a.id).state, ApprovalState::Failed | ApprovalState::Done)
        })
        .await;
        let saved = self.saved(&a.id);
        assert_eq!(saved.state, ApprovalState::Failed, "{}: {saved:?}", a.tool);
        let refusal = saved.result.unwrap();
        assert_eq!(refusal["code"], json!(Code::Denied));
        assert!(refusal["message"].as_str().unwrap().contains("Restricted fixture record"));
    }

    fn changes(&self) -> [(&'static str, Value); 2] {
        [
            (REFUND, json!({"payment":self.payment,"invoice":self.invoices[1],"amount_minor":500})),
            (STEP, json!({"id":self.payment,"event":"reverse"})),
        ]
    }

    async fn assert_unchanged(&self) {
        let payment = ok(&self.owner, "objects.get", json!({"id":self.payment})).await;
        assert_eq!(payment["state"], "cleared");
        for id in &self.invoices {
            let invoice = ok(&self.owner, "objects.get", json!({"id":id})).await;
            assert_eq!(invoice["state"], "paid");
            assert_eq!(invoice["fields"]["balance"]["minor"], 0);
        }
        assert_eq!(ok(&self.owner, "objects.query", json!({"type":"refund"})).await["total"], 0);
    }
}

fn answer(a: &Approval, note: Option<String>) -> Value {
    json!({"id":a.id,"approve":true,"seen":a.facts.bound,"note":note})
}

#[tokio::test]
async fn bank_review_respects_read_denials_on_the_line_and_receipt_subjects() {
    for index in 0..4 {
        let split = Split::new().await;
        let line = line(&split.owner, "Synthetic receipt buyer", "200.00").await;
        let input = json!({"line":line});
        split.deny(REVIEW, Effect::Write, &line);
        let view = ok(&split.agent, REVIEW, input.clone()).await;
        assert_eq!(view["line"]["id"], line);
        assert_eq!(view["receipts"][0]["payment"], split.payment);
        assert_eq!(view["receipts"][0]["invoices"][1]["id"], split.invoices[1]);
        assert_eq!(view["receipts"][0]["buyer_id"], split.buyer);
        let subject = [&line, &split.payment, &split.invoices[1], &split.buyer][index];
        split.deny(REVIEW, Effect::Read, subject);
        refuse(&split.agent, REVIEW, input.clone(), Code::Denied).await;
        assert_eq!(ok(&split.owner, REVIEW, input).await, view);
        split.k.shutdown().await;
    }
}

#[tokio::test]
async fn bank_review_respects_read_denials_on_an_open_invoice_and_its_buyer() {
    for buyer_scope in [false, true] {
        let split = Split::new().await;
        let buyer = customer(&split.owner, "Synthetic open invoice buyer").await;
        let invoice = invoice(&split.owner, &buyer, 30_000).await;
        let line = line(&split.owner, "Synthetic open invoice buyer", "300.00").await;
        let input = json!({"line":line});
        let view = ok(&split.agent, REVIEW, input.clone()).await;
        assert_eq!(view["invoices"][0]["invoice"], invoice);
        assert_eq!(view["invoices"][0]["buyer_id"], buyer);
        split.deny(REVIEW, Effect::Read, if buyer_scope { &buyer } else { &invoice });
        refuse(&split.agent, REVIEW, input, Code::Denied).await;
        split.k.shutdown().await;
    }
}

#[tokio::test]
async fn a_receipt_denial_after_approved_dispatch_blocks_bank_review() {
    let split = Split::new().await;
    let line = line(&split.owner, "Synthetic receipt buyer", "200.00").await;
    ok(
        &split.owner,
        "permissions.save",
        json!({
            "policy":{"title":"Review this statement line", "rule":"ask", "scope":{
                "tools":[REVIEW], "effects":["read"], "object_ids":[line]
            }}
        }),
    )
    .await;
    let a = split.request(REVIEW, json!({"line":line})).await;
    split.denied_at_dispatch(&a, &split.payment).await;
    split.k.shutdown().await;
}

#[tokio::test]
async fn a_second_invoice_denial_refuses_split_changes_at_request_and_owner_answer() {
    let split = Split::new().await;
    for (tool, input) in split.changes() {
        let a = split.request(tool, input.clone()).await;
        assert!(a.facts.object_ids.iter().any(|id| Some(id.as_str()) == split.invoices[1].as_str()));
        split.deny(tool, Effect::Write, &split.invoices[1]);
        refuse(&split.agent, tool, input, Code::Denied).await;
        refuse(&split.owner, "approvals.answer", answer(&a, None), Code::Denied).await;
        assert_eq!(split.saved(&a.id).state, ApprovalState::Withdrawn);
    }
    split.assert_unchanged().await;
    split
        .request(REFUND, json!({"payment":split.payment,"invoice":split.invoices[0],"amount_minor":500}))
        .await;
    split.k.shutdown().await;
}

#[tokio::test]
async fn a_second_invoice_denial_after_approved_dispatch_blocks_the_split_write() {
    for index in 0..2 {
        let split = Split::new().await;
        let (tool, input) = split.changes().into_iter().nth(index).unwrap();
        let a = split.request(tool, input).await;
        split.denied_at_dispatch(&a, &split.invoices[1]).await;
        split.assert_unchanged().await;
        split.k.shutdown().await;
    }
}

#[tokio::test]
async fn refund_policy_covers_the_implicit_invoice_and_the_named_credit_note() {
    let split = Split::new().await;
    let invoice = invoice(&split.owner, &split.buyer, 5_000).await;
    let payment =
        ok(&split.owner, "money.payment_record", json!({"invoice":invoice,"amount_minor":5_000})).await;
    let credit = ok(
        &split.owner,
        "money.credit_note_issue",
        json!({
            "invoice":invoice,"reason":"Synthetic credit","taxable_minor":500
        }),
    )
    .await;
    let input = json!({"payment":payment["id"],"amount_minor":500});
    let with_credit = json!({"payment":payment["id"],"amount_minor":500,"credit_note":credit["id"]});
    split.deny(REFUND, Effect::Write, &credit["id"]);
    refuse(&split.agent, REFUND, with_credit, Code::Denied).await;
    split.request(REFUND, input.clone()).await;
    split.deny(REFUND, Effect::Write, &invoice);
    refuse(&split.agent, REFUND, input, Code::Denied).await;
    split.k.shutdown().await;
}

#[tokio::test]
async fn reverse_respects_a_write_denial_on_the_exact_statement_line_it_releases() {
    let split = Split::new().await;
    let line = line(&split.owner, "Synthetic receipt buyer", "200.00").await;
    let view = ok(&split.owner, REVIEW, json!({"line":line})).await;
    ok(
        &split.owner,
        "money.bank_link",
        json!({
            "line":line,"receipt":view["receipts"][0]["choice"],"review":view["proof"]
        }),
    )
    .await;
    let input = json!({"id":split.payment,"event":"reverse"});
    let a = split.request(STEP, input.clone()).await;
    assert!(a.facts.object_ids.iter().any(|id| Some(id.as_str()) == line.as_str()));
    split.deny(STEP, Effect::Write, &line);
    refuse(&split.agent, STEP, input, Code::Denied).await;
    refuse(&split.owner, "approvals.answer", answer(&a, None), Code::Denied).await;
    let lines = ok(&split.owner, "money.bank_lines", json!({"state":"matched"})).await;
    assert_eq!(lines[0]["id"], line);
    assert_eq!(lines[0]["payment_id"], split.payment);
    split.assert_unchanged().await;
    split.k.shutdown().await;
}

#[tokio::test]
async fn bank_review_shows_the_line_and_binds_matches_without_copying_their_details() {
    let split = Split::new().await;
    let id = line(&split.owner, "Branch deposit", "200.00").await;
    let input = json!({"line":id});
    let review = ok(&split.owner, REVIEW, input.clone()).await;
    assert_eq!(review["receipts"][0]["payment"], split.payment);
    ok(
        &split.owner,
        "permissions.save",
        json!({"policy":{
            "title":"Review statement access", "rule":"ask", "scope":{"tools":[REVIEW],"effects":["read"]}
        }}),
    )
    .await;
    let a = split.request(REVIEW, input.clone()).await;
    assert_eq!(a.effect, Effect::Read);
    assert_eq!(json!(a.facts.content), review["proof"]);
    assert_eq!(approval::now(&split.owner, &a, &input).await.unwrap().bound, a.facts.bound);
    let rows = &a.facts.shown;
    let text = |label: &str| rows.iter().find(|row| row.label == label).unwrap().text.as_str();
    assert_eq!(text("Bank statement line"), format!("{} · Branch deposit", id.as_str().unwrap()));
    assert_eq!(text("Statement source"), "Owner-supplied CSV");
    assert_eq!(text("Bank reference"), "TEST-TRANSFER");
    assert_eq!(text("Statement date"), "2026-01-06");
    assert_eq!(text("Statement amount"), "₹200");
    assert!(text("After your yes").contains("No records will change"));
    let shown = json!(rows).to_string();
    assert!(!shown.contains("Synthetic receipt buyer"));
    for hidden in
        [&split.payment, &split.buyer, &split.invoices[0], &review["proof"], &review["receipts"][0]["choice"]]
    {
        assert!(!shown.contains(hidden.as_str().unwrap()));
    }
    split.assert_unchanged().await;

    // The displayed statement is unchanged, but the receipt has changed.
    ok(&split.owner, STEP, json!({"id":split.payment,"event":"reverse"})).await;
    let updated = approval::now(&split.owner, &a, &input).await.unwrap();
    assert_eq!(updated.shown, a.facts.shown);
    assert_ne!(updated.content, a.facts.content);
    assert_ne!(updated.bound, a.facts.bound);
    refuse(&split.owner, "approvals.answer", answer(&a, None), Code::Conflict).await;
    assert_eq!(split.saved(&a.id).state, ApprovalState::Pending);
    split.k.shutdown().await;
}

#[tokio::test]
async fn bank_review_preserves_the_debit_sign_and_refuses_closed_lines() {
    let split = Split::new().await;
    let import = ok(
        &split.owner,
        "money.bank_import",
        json!({
            "csv":"Date,Description,Amount\n2026-02-10,Service fee,-18.25\n","currency":"USD"
        }),
    )
    .await;
    let input = json!({"line":import["lines"][0]["id"]});
    let (_, facts) = split.agent.facts(REVIEW, &input).await.unwrap();
    assert!(facts.shown.iter().any(|row| row.label == "Statement amount" && row.text == "-$18.25"));
    ok(&split.owner, "money.bank_ignore", input.clone()).await;
    let (_, facts) = split.agent.facts(REVIEW, &input).await.unwrap();
    assert!(facts.shown.is_empty());
    assert_eq!(facts.unread.unwrap().code, Code::NotAllowedNow);
    split.k.shutdown().await;
}
