use chausar_business::Business;
use chausar_files::FilesModule;
use chausar_kernel::approval::{self, Approval, ApprovalState, RecordAnswerOrigin};
use chausar_kernel::people::Theirs;
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Error, Kernel, Module, Role, Setup, testkit};
use serde_json::{Value, json};
use std::sync::Arc;

const RECORD: &str = "money.payment_record";
const CONFIRM: &str = "money.bank_confirm";
const STEP: &str = "money.payment_step";
const REFUND: &str = "money.refund_record";

struct Access(Autonomy);

#[async_trait::async_trait]
impl Module for Access {
    fn name(&self) -> &'static str {
        "payment_test_access"
    }

    fn register(&self, s: &mut Setup) {
        let level = self.0;
        s.autonomy(move |_, _, _| Ok(level));
        s.people(|db, device| {
            if device != "dev_payment_test" {
                return Ok(None);
            }
            let ws: String =
                db.query_row("SELECT id FROM workspaces WHERE name='Payment register'", [], |r| r.get(0))?;
            Ok(Some(Theirs::These([ws].into())))
        });
        s.provide(Arc::new(RecordAnswerOrigin(|_, tx, approval| {
            if approval.tool == RECORD && approval.input["reference"] == "withdraw proof during approval" {
                tx.execute(
                    "UPDATE files SET withheld='Synthetic withdrawal' WHERE workspace_id=? AND id=?",
                    [approval.workspace_id.as_str(), approval.input["evidence"].as_str().unwrap()],
                )?;
            }
            Ok(())
        })));
    }
}

async fn ok(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|err| panic!("{op}: {err:?}"))
}

async fn fails(c: &Ctx, op: &str, input: Value, code: Code) -> Error {
    let err = c.call(op, input).await.expect_err(op);
    assert_eq!(err.code, code, "{op}: {err:?}");
    err
}

async fn bench(level: Autonomy) -> (Kernel, Ctx, Ctx) {
    let k =
        testkit::kernel(vec![Box::new(Business), Box::new(FilesModule::default()), Box::new(Access(level))])
            .await;
    let workspace =
        ok(&testkit::owner(&k), "workspaces.create", json!({"name": "Payment register", "kind":"business"}))
            .await;
    let ws = workspace["id"].as_str().unwrap();
    let me = k.ctx(Actor::Owner, Some(ws));
    let bot = k.ctx(
        Actor::Agent { agent_id: "agt_payment_test".into(), run_id: "run_payment_test".into() },
        Some(ws),
    );
    ok(
        &me,
        "permissions.save",
        json!({"policy":{"title":"Bookkeeping grant", "rule":"allow", "scope":{"tools":["money.*"]}}}),
    )
    .await;
    (k, me, bot)
}

async fn issue_invoice(c: &Ctx) -> Value {
    let customer =
        ok(c, "objects.create", json!({"type":"customer", "fields":{"name":"Cedar Fixtures"}})).await;
    let draft = ok(c, "money.invoice_create", json!({"customer": customer["id"], "lines":[{"description":"Synthetic order", "unit_minor":100_000}]})).await;
    ok(c, "money.invoice_issue", json!({"id": draft["id"]})).await["id"].clone()
}

async fn proof(c: &Ctx, path: &str, text: &str) -> Value {
    ok(c, "files.write", json!({"path":path,"text":text})).await["id"].clone()
}

fn saved(c: &Ctx, id: &str) -> Approval {
    c.read(|db| approval::get(db, id)).unwrap()
}

async fn request(c: &Ctx, op: &str, input: Value) -> Approval {
    let data = fails(c, op, input, Code::ApprovalRequired).await.data.unwrap();
    saved(c, data["approval_id"].as_str().unwrap())
}

fn answer(a: &Approval) -> Value {
    json!({"id":a.id,"approve":true,"seen":a.facts.bound})
}

async fn approve(c: &Ctx, a: &Approval) -> Value {
    ok(c, "approvals.answer", answer(a)).await;
    testkit::eventually("payment approval to finish", || {
        matches!(saved(c, &a.id).state, ApprovalState::Done | ApprovalState::Failed)
    })
    .await;
    let done = saved(c, &a.id);
    assert_eq!(done.state, ApprovalState::Done, "{done:?}");
    done.result.unwrap()
}

fn payment_count(c: &Ctx) -> i64 {
    c.read(|db| {
        Ok(db.query_row(
            "SELECT count(*) FROM objects WHERE workspace_id=? AND type='payment'",
            [c.workspace()?],
            |r| r.get(0),
        )?)
    })
    .unwrap()
}

#[tokio::test]
async fn a_grant_cannot_record_invented_evidence_or_replace_one_time_review() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let (k, me, bot) = bench(level).await;
        let invoice = issue_invoice(&me).await;
        let missing = json!({"invoice":invoice, "amount_minor":25_000, "evidence":"msg_00000000000000000000000000000000"});
        for _ in 0..2 {
            fails(&bot, RECORD, missing.clone(), Code::NotFound).await;
        }
        fails(&bot, RECORD, json!({"invoice":invoice, "amount_minor":25_000, "evidence":" "}), Code::Missing)
            .await;
        assert_eq!(payment_count(&me), 0);
        let other = testkit::owner(&k);
        let foreign = proof(&other, "foreign.txt", "Payment receipt in a different workspace.").await;
        fails(
            &bot,
            RECORD,
            json!({"invoice":invoice,"amount_minor":25_000,"evidence":foreign}),
            Code::NotFound,
        )
        .await;
        let evidence = proof(&me, "installment.txt", "Synthetic receipt for ₹250.").await;
        let input = json!({"invoice":invoice, "amount":"250.00", "evidence":evidence});
        let a = request(&bot, RECORD, input.clone()).await;
        assert_eq!(request(&bot, RECORD, input.clone()).await.id, a.id);
        assert_eq!(a.facts.amount.as_ref().unwrap().minor, 25_000);
        assert!(a.facts.bound.is_some());
        assert!(a.facts.shown.iter().any(|item| item.text.contains("Cedar Fixtures")));
        assert!(a.facts.shown.iter().any(|item| item.label == "File" && item.digest.is_some()));
        let mut edit = answer(&a);
        edit["input"] = json!({"invoice":invoice,"amount_minor":25_001,"evidence":evidence});
        fails(&me, "approvals.answer", edit, Code::InvalidInput).await;
        let mut always = answer(&a);
        always["remember"] = json!("tool");
        fails(&me, "approvals.answer", always, Code::InvalidInput).await;
        assert_eq!(payment_count(&me), 0);
        let recorded = approve(&me, &a).await;
        assert_eq!(recorded["state"], "cleared");
        assert_eq!(recorded["fields"]["evidence"], evidence);
        assert_eq!(recorded["origin"], format!("approval:{}", a.id));
        fails(&bot, RECORD, input, Code::Conflict).await;
        assert_eq!(payment_count(&me), 1);
        k.shutdown().await;
    }
}

#[tokio::test]
async fn edited_evidence_and_an_approval_for_another_installment_cannot_be_reused() {
    let (k, me, bot) = bench(Autonomy::Autonomous).await;
    let invoice = issue_invoice(&me).await;
    let a_file = proof(&me, "installment-one.txt", "Synthetic receipt A.").await;
    let first = json!({"invoice":invoice,"amount_minor":25_000,"evidence":a_file});
    let stale = request(&bot, RECORD, first.clone()).await;
    assert_eq!(proof(&me, "installment-one.txt", "Corrected synthetic receipt A.").await, a_file);
    fails(&me, "approvals.answer", answer(&stale), Code::Conflict).await;
    assert_eq!(payment_count(&me), 0);

    let reviewed = request(&bot, RECORD, first).await;
    let recorded = approve(&me, &reviewed).await;
    let other = issue_invoice(&me).await;
    let recycled = format!(" {} ", a_file.as_str().unwrap());
    fails(&bot, RECORD, json!({"invoice":other,"amount_minor":40_000,"evidence":recycled}), Code::Conflict)
        .await;
    let b_file = proof(&me, "installment-two.txt", "Synthetic receipt B.").await;
    let second = json!({"invoice":invoice,"amount_minor":25_000,"evidence":b_file});
    let err = bot.call_under(Some(&reviewed.id), RECORD, second).await.unwrap_err();
    assert_eq!(err.code, Code::ApprovalRequired, "{err:?}");
    let data = err.data.unwrap();
    let pending = saved(&me, data["approval_id"].as_str().unwrap());
    assert_ne!(pending.id, reviewed.id);
    assert_eq!(payment_count(&me), 1);
    approve(&me, &pending).await;
    assert_eq!(payment_count(&me), 2);
    let inv = ok(&me, "objects.get", json!({"id":invoice})).await;
    assert_eq!(inv["fields"]["balance"]["minor"], 50_000);
    let reverse = request(&bot, STEP, json!({"id":recorded["id"],"event":"reverse"})).await;
    approve(&me, &reverse).await;
    fails(&me, RECORD, json!({"invoice":invoice,"amount_minor":25_000,"evidence":a_file}), Code::Conflict)
        .await;
    assert_eq!(payment_count(&me), 2);
    k.shutdown().await;
}

#[tokio::test]
async fn evidence_withdrawn_as_approval_is_saved_cannot_be_posted() {
    let (k, me, _) = bench(Autonomy::Autonomous).await;
    let flow = k.ctx(
        Actor::Workflow {
            workflow_id: "wf_payment_test".into(),
            run_id: "run_payment_test".into(),
            step: Some("book".into()),
            reach: None,
        },
        Some(me.workspace().unwrap()),
    );
    let invoice = issue_invoice(&me).await;
    let file = proof(&me, "withheld.txt", "Synthetic receipt pending review.").await;
    let a = request(
        &flow,
        RECORD,
        json!({"invoice":invoice, "amount_minor":25_000, "evidence":file,
        "reference":"withdraw proof during approval"}),
    )
    .await;
    ok(&me, "approvals.answer", answer(&a)).await;
    testkit::eventually("withdrawn evidence to stop the payment", || {
        saved(&me, &a.id).state == ApprovalState::Failed
    })
    .await;
    assert_eq!(payment_count(&me), 0);
    let inv = ok(&me, "objects.get", json!({"id":invoice})).await;
    assert_eq!(inv["state"], "issued");
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn bank_confirmation_and_recording_share_the_same_single_use_line() {
    let (k, me, bot) = bench(Autonomy::Autonomous).await;
    let invoice = issue_invoice(&me).await;
    let imported = ok(&me, "money.bank_import", json!({
            "csv":"Txn Date,Narration,Ref No,Debit,Credit\n06/01/2026,Installment A,TESTA,,250.00\n06/01/2026,Installment B,TESTB,,250.00\n06/01/2026,Debit fixture,TESTC,250.00,\n06/01/2026,Concurrent installment,TESTD,,250.00\n"
    })).await;
    let lines = imported["lines"].as_array().unwrap();
    let line = |reference: &str| lines.iter().find(|l| l["reference"] == reference).unwrap()["id"].clone();
    let a = line("TESTA");
    let b = line("TESTB");
    let debit = line("TESTC");
    for forged in [
        json!({"amount_minor":24_999,"bank_line":a}),
        json!({"amount_minor":25_000,"bank_line":a,"currency":"USD"}),
        json!({"amount_minor":25_000,"bank_line":a,"received_on":"2026-01-07"}),
        json!({"amount_minor":25_000,"bank_line":debit}),
    ] {
        fails(&bot, RECORD, forged, Code::InvalidInput).await;
    }

    let direct = request(&bot, RECORD, json!({"invoice":invoice,"bank_line":a,"amount_minor":25_000})).await;
    let confirm = request(&bot, CONFIRM, json!({"invoice":invoice,"line":a})).await;
    assert_ne!(direct.id, confirm.id);
    let p = approve(&me, &direct).await;
    let err = me.call("approvals.answer", answer(&confirm)).await.unwrap_err();
    assert!(matches!(err.code, Code::Conflict | Code::NotAllowedNow), "{err:?}");
    assert_eq!(p["fields"]["received_on"], "2026-01-06");
    assert_eq!(payment_count(&me), 1);
    let reverse = request(&bot, STEP, json!({"id":p["id"],"event":"reverse"})).await;
    assert_eq!(approve(&me, &reverse).await["state"], "reversed");
    fails(&me, CONFIRM, json!({"line":a}), Code::NotAllowedNow).await;
    let second = request(&bot, CONFIRM, json!({"invoice":invoice,"line":b})).await;
    approve(&me, &second).await;
    fails(&me, RECORD, json!({"invoice":invoice,"bank_line":b,"amount_minor":25_000}), Code::NotAllowedNow)
        .await;
    assert_eq!(payment_count(&me), 2);
    let matched = ok(&me, "money.bank_lines", json!({"state":"matched"})).await;
    assert_eq!(matched.as_array().unwrap().len(), 2);

    let concurrent = line("TESTD");
    let spawn = |tool: &'static str, input: Value| {
        let ctx = me.clone();
        tokio::spawn(async move { ctx.call(tool, input).await })
    };
    let direct = spawn(RECORD, json!({"bank_line":concurrent,"amount_minor":25_000}));
    let match_line = spawn(CONFIRM, json!({"line":concurrent}));
    let (direct, match_line) = tokio::join!(direct, match_line);
    let results = [direct.unwrap(), match_line.unwrap()];
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1, "{results:?}");
    assert_eq!(results.iter().find_map(|r| r.as_ref().err()).unwrap().code, Code::NotAllowedNow);
    assert_eq!(payment_count(&me), 3);
    k.shutdown().await;
}

#[tokio::test]
async fn manual_attestations_and_reviewed_cheque_and_refund_transitions_work() {
    let (k, me, bot) = bench(Autonomy::Autonomous).await;
    let ws = me.workspace().unwrap();
    let actor = |role| Actor::Person { device_id: "dev_payment_test".into(), role };
    let member = k.ctx(actor(Role::Member), Some(ws));
    let viewer = k.ctx(actor(Role::Viewer), Some(ws));
    let outsider = k.ctx(actor(Role::Member), Some(&testkit::first_workspace(&k)));
    let invoice = issue_invoice(&me).await;
    let manual = json!({"invoice":invoice,"amount_minor":25_000,"method":"cash"});
    fails(&viewer, RECORD, manual.clone(), Code::Denied).await;
    fails(&outsider, RECORD, manual.clone(), Code::NotFound).await;
    let owner_paid = ok(&me, RECORD, manual.clone()).await;
    assert_eq!(owner_paid["origin"], "owner_attestation");
    assert!(owner_paid["fields"]["evidence"].is_null());
    let member_paid = ok(&member, RECORD, manual).await;
    assert_eq!(member_paid["origin"], "member_attestation");
    assert_ne!(owner_paid["id"], member_paid["id"]);

    let cheque = ok(&me, RECORD, json!({"invoice":invoice,"amount_minor":25_000,"method":"cheque"})).await;
    assert_eq!(cheque["state"], "pending");
    let clear = request(&bot, STEP, json!({"id":cheque["id"],"event":"clear"})).await;
    fails(&member, "approvals.answer", answer(&clear), Code::Denied).await;
    assert_eq!(approve(&me, &clear).await["state"], "cleared");
    let refund = request(&bot, REFUND, json!({"payment":cheque["id"],"amount_minor":5_000})).await;
    assert_eq!(approve(&me, &refund).await["fields"]["invoice"], invoice);
    let inv = ok(&me, "objects.get", json!({"id":invoice})).await;
    assert_eq!(inv["fields"]["balance"]["minor"], 30_000);
    k.shutdown().await;
}
