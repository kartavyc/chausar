use chausar_business::Business;
use chausar_kernel::approval::{self, Approval, ApprovalState, RecordAnswerOrigin};
use chausar_kernel::policy::{self, PolicyInput, Rule, Scope};
use chausar_kernel::{Code, Ctx, Db, Kernel, Module, Result, Setup, Tx, testkit};
use rusqlite::OptionalExtension;
use serde_json::{Value, json};
use std::sync::{Arc, OnceLock};

const RECORD: &str = "money.payment_record";
const CONFIRM: &str = "money.bank_confirm";
const LEGACY: &str = "Legacy approval fixture";
const DENY_AT_POSTING: &str = "Add a refusal at posting";

fn deny_invoice(tx: &Tx, workspace: &str, tool: &str, invoice: &str) -> Result<()> {
    policy::save(
        tx,
        workspace,
        None,
        PolicyInput {
            title: "Restricted invoice".into(),
            rule: Rule::Deny,
            scope: Scope { tools: vec![tool.into()], object_ids: vec![invoice.into()], ..Default::default() },
            limits: Default::default(),
            enabled: true,
        },
        "owner",
    )?;
    Ok(())
}

fn legacy_facts(tx: &Tx, id: &str) -> Result<()> {
    tx.execute("UPDATE approvals SET facts=json_remove(facts, '$.object_ids') WHERE id=?", [id])?;
    Ok(())
}

struct PostingGate(Arc<OnceLock<Db>>);

#[async_trait::async_trait]
impl Module for PostingGate {
    fn name(&self) -> &'static str {
        "payment_policy_test_gate"
    }

    fn register(&self, setup: &mut Setup) {
        setup.provide(Arc::new(RecordAnswerOrigin(|_, tx, a| {
            if matches!(a.answer_note.as_deref(), Some(LEGACY | DENY_AT_POSTING)) {
                legacy_facts(tx, &a.id)?;
            }
            Ok(())
        })));
        let writer = self.0.clone();
        setup.gate(move |db, actor| {
            if actor.agent_id() == Some("agt_split_payment_policy") {
                // An approved job reaches this gate after its policy recheck, just before dispatch.
                let target = db
                    .query_row(
                        "SELECT workspace_id, tool, json_extract(input, '$.allocations[1].invoice')
                         FROM approvals WHERE state='approved' AND answer_note=?",
                        [DENY_AT_POSTING],
                        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)),
                    )
                    .optional()?;
                if let Some((ws, tool, invoice)) = target {
                    writer.get().unwrap().write(|tx| deny_invoice(tx, &ws, &tool, &invoice))?;
                }
            }
            Ok(None)
        });
    }
}

async fn ok(c: &Ctx, tool: &str, input: Value) -> Value {
    c.call(tool, input).await.unwrap_or_else(|e| panic!("{tool}: {e:?}"))
}

struct Split {
    k: Kernel,
    owner: Ctx,
    agent: Ctx,
    invoices: [Value; 2],
    line: Value,
}

impl Split {
    async fn new() -> Self {
        let writer = Arc::new(OnceLock::new());
        let k = testkit::kernel(vec![Box::new(Business), Box::new(PostingGate(writer.clone()))]).await;
        assert!(writer.set(k.db().clone()).is_ok());
        let owner = testkit::owner(&k);
        let agent = testkit::agent(&k, "agt_split_payment_policy");
        let customer =
            ok(&owner, "objects.create", json!({"type":"customer", "fields":{"name":"Synthetic buyer"}}))
                .await;
        let mut invoices = [Value::Null, Value::Null];
        for id in &mut invoices {
            let draft = ok(
                &owner,
                "money.invoice_create",
                json!({"customer":customer["id"],"lines":[{"description":"Fixture","unit_minor":10_000}]}),
            )
            .await;
            *id = ok(&owner, "money.invoice_issue", json!({"id":draft["id"]})).await["id"].clone();
        }
        let imported = ok(&owner, "money.bank_import", json!({
            "csv":"Txn Date,Narration,Ref No,Debit,Credit\n06/01/2026,Synthetic split,TEST-SPLIT,,200.00\n"
        })).await;
        Self { k, owner, agent, invoices, line: imported["lines"][0]["id"].clone() }
    }

    fn input(&self, tool: &str, reversed: bool) -> Value {
        let [a, b] = &self.invoices;
        let [first, second] = if reversed { [b, a] } else { [a, b] };
        let allocations = json!([{"invoice":first,"minor":10_000}, {"invoice":second,"minor":10_000}]);
        if tool == RECORD {
            json!({"bank_line":self.line,"amount_minor":20_000,"allocations":allocations})
        } else {
            json!({"line":self.line,"allocations":allocations})
        }
    }

    fn saved(&self, id: &str) -> Approval {
        self.owner.read(|db| approval::get(db, id)).unwrap()
    }

    async fn request(&self, tool: &str, reversed: bool) -> Approval {
        let err = self.agent.call(tool, self.input(tool, reversed)).await.unwrap_err();
        assert_eq!(err.code, Code::ApprovalRequired, "{err:?}");
        self.saved(err.data.unwrap()["approval_id"].as_str().unwrap())
    }

    fn deny(&self, tool: &str) {
        self.owner
            .write(|tx| deny_invoice(tx, self.owner.workspace()?, tool, self.invoices[1].as_str().unwrap()))
            .unwrap();
    }

    async fn assert_unposted(&self) {
        for id in &self.invoices {
            let invoice = ok(&self.owner, "objects.get", json!({"id":id})).await;
            assert_eq!(invoice["fields"]["balance"]["minor"], 10_000);
        }
        let lines = ok(&self.owner, "money.bank_lines", json!({"state":"unmatched"})).await;
        assert!(lines.as_array().unwrap().iter().any(|line| line["id"] == self.line));
        self.owner
            .read(|db| {
                let count: i64 = db.query_row(
                    "SELECT count(*) FROM objects WHERE type='payment' AND workspace_id=?",
                    [self.owner.workspace()?],
                    |r| r.get(0),
                )?;
                assert_eq!(count, 0);
                Ok(())
            })
            .unwrap();
    }
}

fn answer(a: &Approval, note: &str) -> Value {
    json!({"id":a.id,"approve":true,"seen":a.facts.bound,"note":note})
}

#[tokio::test]
async fn either_allocation_order_is_refused_at_request_and_at_owner_review() {
    for tool in [RECORD, CONFIRM] {
        let split = Split::new().await;
        let original = split.request(tool, false).await;
        let reversed = split.request(tool, true).await;
        split.owner.write(|tx| legacy_facts(tx, &original.id)).unwrap();
        split.deny(tool);

        for (a, reverse) in [(&original, false), (&reversed, true)] {
            let request = split.agent.call(tool, split.input(tool, reverse)).await.unwrap_err();
            assert_eq!(request.code, Code::Denied, "{tool}: {request:?}");
            let review = split.owner.call("approvals.answer", answer(a, "")).await.unwrap_err();
            assert_eq!(review.code, Code::Denied, "{tool}: {review:?}");
            assert_eq!(split.saved(&a.id).state, ApprovalState::Withdrawn);
        }
        split.assert_unposted().await;
        split.k.shutdown().await;
    }
}

#[tokio::test]
async fn a_new_refusal_between_approval_dispatch_and_posting_blocks_both_routes() {
    for tool in [RECORD, CONFIRM] {
        let split = Split::new().await;
        let a = split.request(tool, false).await;
        ok(&split.owner, "approvals.answer", answer(&a, DENY_AT_POSTING)).await;
        testkit::eventually("split payment refused inside posting", || {
            split.saved(&a.id).state == ApprovalState::Failed
        })
        .await;
        let refusal = split.saved(&a.id).result.unwrap();
        assert_eq!(refusal["code"], json!(Code::Denied));
        assert!(refusal["message"].as_str().unwrap().contains("Restricted invoice"));
        split.assert_unposted().await;
        split.k.shutdown().await;
    }
}

#[tokio::test]
async fn unchanged_legacy_approvals_can_still_post() {
    for tool in [RECORD, CONFIRM] {
        let split = Split::new().await;
        let a = split.request(tool, false).await;
        split.owner.write(|tx| legacy_facts(tx, &a.id)).unwrap();
        ok(&split.owner, "approvals.answer", answer(&a, LEGACY)).await;
        testkit::eventually("legacy split payment to finish", || {
            matches!(split.saved(&a.id).state, ApprovalState::Done | ApprovalState::Failed)
        })
        .await;
        let finished = split.saved(&a.id);
        assert_eq!(finished.state, ApprovalState::Done, "{tool}: {finished:?}");
        for id in &split.invoices {
            let invoice = ok(&split.owner, "objects.get", json!({"id":id})).await;
            assert_eq!(invoice["fields"]["balance"]["minor"], 0);
        }
        split.k.shutdown().await;
    }
}
