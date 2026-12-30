//! `money.*` operations. Documents are changed only here; `objects.update` refuses them.

use crate::money::docs::{self, CreditInput, InvoiceInput, OfferInput, OrderInput, RecurringInput};
use crate::money::machines::{OfferEvent, OrderEvent, PaymentEvent, RecurringEvent, RecurringMachine};
use crate::money::payment_review;
use crate::money::payments::{self, ExpenseInput, PaymentInput, RefundInput};
use crate::money::reconcile::{self, ConfirmInput, ImportInput};
use crate::money::recurring::{self, DuePlan};
use crate::money::reports::{self, Period};
use crate::money::{calc, render};
use crate::objects::{self, Object};
use crate::says::{payment_step_objects, refund_objects};
use chausar_kernel::approval::{self, ApprovalState};
use chausar_kernel::policy::{self, Question, Rule};
use chausar_kernel::{
    Actor, Autonomy, Code, Ctx, Dispatch, Effect, Error, Facts, Machine, Ms, Op, Receipt, Result, Setup, Tx,
};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const BANK_REVIEW: &str = "money.bank_review";
const PAYMENT_STEP: &str = "money.payment_step";
const REFUND_RECORD: &str = "money.refund_record";

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Id {
    pub id: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct OfferReview {
    pub id: String,
    #[serde(default)]
    pub version: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct OfferStep {
    #[serde(flatten)]
    pub step: Step,
    #[serde(default)]
    pub version: Option<u32>,
}

fn check_offer(tx: &Tx, ws: &str, id: &str, version: Option<u32>) -> Result<()> {
    if let Some(version) = version {
        objects::check_version(docs::load_typed(tx, ws, id, "offer")?.version, version)?;
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Issue {
    pub id: String,
    /// Defaults to today in the workspace time zone.
    #[serde(default)]
    pub issue_date: Option<String>,
    /// The version you checked. Issuing a changed draft is refused.
    #[serde(default)]
    pub version: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct InvoiceDraft {
    #[serde(flatten)]
    invoice: InvoiceInput,
    /// A claim reserved by playbook billing for these exact invoice terms.
    #[serde(default)]
    bill_key: Option<String>,
}

/// Market supplies the bill ledger logic. The money operations retain their policy and perform
/// the ledger changes inside the invoice transaction.
pub struct InvoiceBilling {
    pub save: fn(&Tx, &str, &str, InvoiceInput) -> Result<Object>,
    pub check_issue: fn(&Connection, &str, &str) -> Result<()>,
}

fn save_invoice(c: &Ctx, draft: InvoiceDraft) -> Result<Object> {
    let ws = c.workspace()?;
    let billing = c.k.ext::<InvoiceBilling>();
    c.write(|tx| match draft.bill_key {
        None => docs::invoice_save(tx, ws, draft.invoice),
        Some(key) => {
            let billing = billing.ok_or_else(|| Error::internal("Playbook billing is unavailable."))?;
            (billing.save)(tx, ws, &key, draft.invoice)
        }
    })
}

fn check_bill_issue(c: &Ctx, db: &Connection, ws: &str, id: &str) -> Result<()> {
    if let Some(billing) = c.k.ext::<InvoiceBilling>() {
        return (billing.check_issue)(db, ws, id);
    }
    // Business can run without Market. If this database still contains its bill ledger,
    // a bound invoice still needs Market's check.
    let has_ledger: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='market_bills')",
        [],
        |r| r.get(0),
    )?;
    if has_ledger
        && db.query_row(
            "SELECT EXISTS(SELECT 1 FROM market_bills WHERE workspace_id=?1 AND invoice=?2)",
            [ws, id],
            |r| r.get::<_, bool>(0),
        )?
    {
        return Err(Error::internal("Playbook billing is unavailable."));
    }
    Ok(())
}

fn check_reviewed_buyer(c: &Ctx, tx: &Tx, ws: &str, id: &str, agreed: Option<&Facts>) -> Result<()> {
    c.hold_to_yes(tx)?;
    if let Some(buyer) = agreed.and_then(|f| f.shown.iter().find(|s| s.label == "Bill to")) {
        let invoice = docs::load_typed(tx, ws, id, "invoice")?;
        let shown = crate::yes::printed(tx, ws, &invoice)?;
        if !shown.iter().any(|s| s.label == buyer.label && s.text == buyer.text) {
            return Err(Error::conflict("The invoice's billing details changed after approval.")
                .recovery("Open the invoice and review the current billing details before issuing."));
        }
    }
    Ok(())
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WithReason {
    pub id: String,
    pub reason: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Step {
    pub id: String,
    /// For orders: `deliver close reopen cancel`. For offers: `accept decline withdraw expire revise`.
    /// For payments: `clear bounce reverse`. For recurring plans: `pause resume end`.
    pub event: String,
    #[serde(default)]
    pub on: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RecurringStep {
    #[serde(flatten)]
    pub step: Step,
    /// The version read from the plan. Required for proposed lifecycle changes.
    #[serde(default)]
    pub version: Option<u32>,
}

fn require_plan_version(c: &Ctx, version: Option<u32>) -> Result<()> {
    if crate::crm::agent_work(c) && version.is_none() {
        return Err(Error::conflict("Open the recurring plan again and use its current version."));
    }
    Ok(())
}

pub(crate) fn recurring_target(db: &Connection, ws: &str, id: &str, version: Option<u32>) -> Result<Object> {
    let plan = docs::load_typed(db, ws, id, "recurring_plan")?;
    if plan.archived || plan.merged_into.is_some() {
        return Err(Error::not_found("record", id));
    }
    if let Some(version) = version {
        crate::crm::check_version(&plan, version)?;
    }
    Ok(plan)
}

pub(crate) fn recurring_edit_target(
    db: &Connection,
    ws: &str,
    id: &str,
    version: Option<u32>,
) -> Result<Object> {
    let plan = recurring_target(db, ws, id, version)?;
    docs::document_party(db, ws, &plan)?;
    Ok(plan)
}

const RECURRING_RUN: &str = "money.recurring_run";

pub(crate) fn recurring_run_due(c: &Ctx, db: &Connection, ws: &str, now: Ms) -> Result<Vec<DuePlan>> {
    crate::crm::check_deny(c, db, ws, &[RECURRING_RUN], None)?;
    let due = recurring::due_plans(db, ws, now)?;
    for p in &due {
        crate::crm::check_deny(c, db, ws, &[RECURRING_RUN], Some(&p.plan.id))?;
    }
    Ok(due)
}

pub(crate) fn recurring_event(plan: &Object, event: &str) -> Result<RecurringEvent> {
    let event = ev(
        event,
        &[("pause", RecurringEvent::Pause), ("resume", RecurringEvent::Resume), ("end", RecurringEvent::End)],
    )?;
    let state = plan
        .state
        .as_deref()
        .and_then(RecurringMachine::parse)
        .ok_or_else(|| Error::not_found("record", &plan.id))?;
    RecurringMachine::step(state, event)?;
    Ok(event)
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Breakdown {
    #[serde(flatten)]
    pub period: Period,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AsOf {
    #[serde(default)]
    pub as_of: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Months {
    #[serde(default)]
    pub months: Option<u32>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Lines {
    #[serde(default)]
    pub state: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LineId {
    #[serde(default)]
    pub line: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Ignore {
    pub line: String,
    #[serde(default)]
    pub restore: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Priced {
    pub lines: Vec<calc::LineInput>,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub tax_treatment: Option<calc::Treatment>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Rendered {
    pub html: String,
    pub filename: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Made {
    pub invoices: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct GstinCheck {
    /// Leave out to only get the list of states.
    gstin: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct StateName {
    /// The two digits a GSTIN begins with.
    code: String,
    name: String,
}

#[derive(Debug, Serialize, JsonSchema)]
struct GstinChecked {
    /// Whether the GSTIN is good: its shape and its check character.
    ok: bool,
    /// The two digits of the state, when it is good.
    state_code: Option<String>,
    state: Option<String>,
    /// Why it is not good.
    problem: Option<String>,
    /// Every state a GSTIN can begin with.
    states: Vec<StateName>,
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}
/// Make a money document final, once. The step runs inside `ctx.external` under a key made from the
/// document and the action, so a repeat finds the receipt instead of doing it again.
async fn final_step(
    c: &Ctx,
    tool: &str,
    key: &str,
    summary: &str,
    request: Value,
    run: impl FnOnce(&Tx) -> chausar_kernel::Result<Object>,
) -> chausar_kernel::Result<Receipt> {
    c.external(tool, key, summary, request, || async move {
        match c.write(run) {
            Ok(o) => Dispatch::Confirmed(json!({"id": o.id, "number": o.fields.get("number")})),
            Err(e) => Dispatch::Rejected(e),
        }
    })
    .await
}
fn short_hash(s: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(&Sha256::digest(s.as_bytes())[..8])
}

fn about(id: String, summary: String) -> Facts {
    Facts { object_id: Some(id).filter(|x| !x.is_empty()), summary: Some(summary), ..Default::default() }
}

fn bank_review(db: &Connection, ws: &str, id: &str) -> Result<(impl Serialize + JsonSchema + use<>, Facts)> {
    let review = reconcile::review(db, ws, id)?;
    let mut subjects = BTreeSet::new();
    subjects.extend(review.line.payment_id.iter());
    for receipt in &review.receipts {
        subjects.insert(&receipt.payment);
        subjects.extend(receipt.buyer_id.iter());
        for invoice in &receipt.invoices {
            subjects.insert(&invoice.id);
            subjects.extend(invoice.buyer_id.iter());
        }
    }
    for invoice in &review.invoices {
        subjects.insert(&invoice.invoice);
        subjects.extend(invoice.buyer_id.iter());
    }
    let facts = Facts {
        object_id: Some(review.line.id.clone()),
        object_ids: subjects.into_iter().cloned().collect(),
        content: Some(review.proof.clone()),
        ..Default::default()
    };
    Ok((review, facts))
}

fn check_bank_review(c: &Ctx, db: &Connection, ws: &str, facts: &Facts) -> Result<()> {
    if !matches!(c.actor, Actor::Agent { .. } | Actor::Workflow { .. }) {
        return Ok(());
    }
    // Check the exact result about to leave this operation. New candidates or rules may have
    // appeared after the initial policy decision.
    let snapshot = db.unchecked_transaction()?;
    let approved = c.approval().map(|id| approval::get(&snapshot, id)).transpose()?.filter(|a| {
        a.state == ApprovalState::Approved
            && a.tool == BANK_REVIEW
            && a.workspace_id == ws
            && a.actor == c.actor
    });
    let mut authors = c.hands(&snapshot)?;
    if let Some(a) = &approved {
        for agent in &a.agents {
            if !authors.contains(agent) {
                authors.push(agent.clone());
            }
        }
    }
    let decision = policy::recheck(
        &snapshot,
        c.k.now(),
        &Question {
            workspace_id: ws,
            agent_id: c.actor.agent_id(),
            workflow_id: c.actor.workflow_id(),
            authors: &authors,
            tool: BANK_REVIEW,
            usual: Effect::Read,
            effect: Effect::Read,
            facts,
            autonomy: Autonomy::Suggest,
            timezone: "UTC",
        },
    )?;
    if decision.rule == Rule::Deny || decision.rule == Rule::Ask && approved.is_none() {
        return Err(Error::new(Code::Denied, decision.because));
    }
    if approved.is_some_and(|a| a.facts.content != facts.content) {
        return Err(Error::conflict("The statement or payment details changed since review.")
            .recovery("Open the statement line again and review the latest details."));
    }
    Ok(())
}

fn check_payment_subjects(
    c: &Ctx,
    tx: &Tx,
    ws: &str,
    tool: &str,
    id: &str,
    subjects: impl FnOnce(&Object) -> Result<Vec<String>>,
) -> Result<()> {
    if !matches!(c.actor, Actor::Agent { .. } | Actor::Workflow { .. }) {
        return Ok(());
    }
    let Some(a) = c.approval().map(|id| approval::get(tx, id)).transpose()?.filter(|a| {
        a.workspace_id == ws
            && a.tool == tool
            && a.state == ApprovalState::Approved
            && a.facts.bound.is_some()
    }) else {
        return Err(Error::new(Code::Denied, "This payment change needs its own approval."));
    };
    let mut facts = a.facts;
    let current = subjects(&docs::load_typed(tx, ws, id, "payment")?)?;
    // Older approvals did not list secondary subjects. Still check the live subjects and let
    // the existing input, record stamps and review checks govern whether that yes still holds.
    if facts.object_id.as_deref() != Some(id) || !facts.object_ids.is_empty() && facts.object_ids != current {
        return Err(Error::conflict("The payment details changed after approval."));
    }
    facts.object_ids = current;
    if let Some(refusal) = approval::policy_denial(c, tx, tool, &facts, &a.agents)? {
        return Err(refusal);
    }
    Ok(())
}

fn ev<E: Copy>(name: &str, all: &[(&str, E)]) -> chausar_kernel::Result<E> {
    all.iter().find(|(n, _)| *n == name).map(|x| x.1).ok_or_else(|| {
        Error::invalid(format!("\"{name}\" is not a step here."))
            .recovery(format!("Use one of: {}.", all.iter().map(|x| x.0).collect::<Vec<_>>().join(", ")))
    })
}

pub fn register(st: &mut Setup) {
    let o = &mut st.ops;
    o.add(
        Op::read("money.price", "Work out totals for lines").facts_in(crate::says::of("money.price")).describe(
            "Prices lines without saving anything: discounts, tax per line and totals, in whole minor units.",
        ),
        |_: Ctx, i: Priced| async move {
            let cur = i.currency.unwrap_or_else(|| "INR".into()).to_uppercase();
            let t = i.tax_treatment.unwrap_or(if i.lines.iter().any(|l| l.tax_bps > 0) {
                calc::Treatment::Single
            } else {
                calc::Treatment::None
            });
            let (lines, totals) = calc::price(&i.lines, &cur, t)?;
            Ok(serde_json::json!({"currency": cur, "lines": lines, "totals": totals}))
        },
    );
    o.add(
        Op::read("money.gstin_check", "Check a GSTIN")
            .facts_in(crate::says::of("money.gstin_check"))
            .input_says("The input is the one GSTIN to check; nothing is changed.")
            .describe(
                "Checks a GSTIN with the same check the invoices use: its shape and its check character. Never fails: says whether it is good and, if not, why. Also lists the states by code.",
            ),
        |_: Ctx, i: GstinCheck| async move {
            let (ok, code, problem) = match i.gstin.as_deref().map(str::trim).filter(|g| !g.is_empty()) {
                None => (false, None, None),
                Some(g) => match calc::gstin_state(g) {
                    Ok(code) => (true, Some(code), None),
                    Err(e) => (false, None, Some(e.message)),
                },
            };
            let state = code.as_deref().and_then(crate::money::paper::state_of).map(str::to_string);
            Ok(GstinChecked {
                ok,
                state_code: code,
                state,
                problem,
                states: crate::money::paper::states()
                    .into_iter()
                    .map(|(code, name)| StateName { code, name: name.to_string() })
                    .collect(),
            })
        },
    );
    o.add(
        Op::read("money.tax_suggest", "Suggest how tax applies")
            .facts_in(crate::says::of("money.tax_suggest"))
            .describe(
                "Suggests a GST treatment from both parties' details. A suggestion only: nothing is assumed.",
            ),
        |_: Ctx, i: calc::TaxContext| async move { Ok(calc::suggest(&i)) },
    );

    o.add(
        Op::write("money.offer_save", "Create or change an offer")
            .facts_in(crate::says::of("money.offer_save"))
            .facts(|v| about(s(v, "customer"), "Prepare an offer".into())),
        |c: Ctx, i: OfferInput| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| docs::offer_save(tx, &ws, i))
        },
    );
    o.add(
        Op::write("money.offer_send", "Mark an offer as sent")
            .facts_in(crate::says::of("money.offer_send"))
            .shows_or(crate::yes::offer_send)
            .describe(
                "Numbers the offer and marks it sent. Sending the message itself is done with the inbox.",
            ),
        |c: Ctx, i: OfferReview| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                c.hold_to_yes(tx)?;
                check_offer(tx, &ws, &i.id, i.version)?;
                docs::offer_send(tx, &ws, &i.id)
            })
        },
    );
    o.add(
        Op::write("money.offer_accept", "Accept an offer")
            .facts_in(crate::says::of("money.offer_accept"))
            .shows_or(crate::yes::work::offer_accept)
            .describe("Records the customer's yes and turns the offer into an order at the same prices.")
            .facts(|v| about(s(v, "id"), "Accept an offer and open an order".into())),
        |c: Ctx, i: OfferReview| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                c.hold_to_yes(tx)?;
                check_offer(tx, &ws, &i.id, i.version)?;
                docs::offer_accept(tx, &ws, &i.id)
            })
        },
    );
    o.add(
        Op::write("money.offer_step", "Close or revise an offer")
            .facts_in(crate::says::of("money.offer_step")),
        |c: Ctx, i: OfferStep| async move {
            let ws = c.workspace()?.to_string();
            let e = ev(
                &i.step.event,
                &[
                    ("decline", OfferEvent::Decline),
                    ("withdraw", OfferEvent::Withdraw),
                    ("expire", OfferEvent::Expire),
                    ("revise", OfferEvent::Revise),
                ],
            )?;
            c.write(|tx| {
                check_offer(tx, &ws, &i.step.id, i.version)?;
                docs::offer_close(tx, &ws, &i.step.id, e)
            })
        },
    );
    o.add(
        Op::write("money.order_create", "Record an order")
            .facts_in(crate::says::of("money.order_create"))
            .facts(|v| about(s(v, "customer"), "Record an order".into())),
        |c: Ctx, i: OrderInput| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| docs::order_create(tx, &ws, i))
        },
    );
    o.add(
        Op::write("money.order_step", "Deliver, close, reopen or cancel an order")
            .facts_in(crate::says::of("money.order_step")),
        |c: Ctx, i: Step| async move {
            let ws = c.workspace()?.to_string();
            let e = ev(
                &i.event,
                &[
                    ("deliver", OrderEvent::Deliver),
                    ("close", OrderEvent::Close),
                    ("reopen", OrderEvent::Reopen),
                    ("cancel", OrderEvent::Cancel),
                ],
            )?;
            c.write(|tx| docs::order_step(tx, &ws, &i.id, e, i.on))
        },
    );

    o.add(
        Op::write("money.invoice_create", "Draft an invoice").facts_in(crate::says::of("money.invoice_create"))
            .describe("Drafts an invoice from lines, or from an order (whole, advance or milestone share, partial amount, or the final balance). Tax is applied only when a treatment or rate is given.")
            .facts(|v| about(s(v, "customer"), "Draft an invoice".into())),
        |c: Ctx, mut i: InvoiceDraft| async move {
            i.invoice.id = None;
            save_invoice(&c, i)
        },
    );
    o.add(
        Op::write("money.invoice_update", "Change a draft invoice")
            .facts_in(crate::says::of("money.invoice_update"))
            .describe("Only drafts can change. Send the version you read."),
        |c: Ctx, i: InvoiceDraft| async move {
            if i.invoice.id.is_none() {
                return Err(Error::invalid("Say which draft to change."));
            }
            save_invoice(&c, i)
        },
    );
    o.add(
        Op::new(Effect::Publish, "money.invoice_issue", "Issue an invoice")
            .facts_in(crate::says::of("money.invoice_issue"))
            .shows_or(crate::yes::invoice_issue)
            .describe("Makes a draft official: locks it, gives it the next number of the financial year and sets its due date. An issued invoice is never edited: void it or issue a credit note. Agents ask first. Repeating it never issues twice."),
        |c: Ctx, i: Issue| async move {
            let ws = c.workspace()?.to_string();
            let key = format!("money.invoice_issue:{}", i.id);
            let summary = format!("Issue invoice {}", i.id);
            let agreed = c.agreed()?;
            final_step(&c, "money.invoice_issue", &key, &summary, json!({"invoice": i.id}), |tx| {
                check_reviewed_buyer(&c, tx, &ws, &i.id, agreed.as_ref())?;
                check_bill_issue(&c, tx, &ws, &i.id)?;
                docs::invoice_issue(tx, &ws, &i.id, i.issue_date.clone(), i.version)
            })
            .await?;
            crate::money::document_file::after_issue(&c, &i.id).await;
            c.read(|db| objects::load(db, &ws, &i.id))
        },
    );
    o.add(
        Op::write("money.invoice_void", "Cancel an invoice")
            .facts_in(|c: Ctx, v: Value| async move {
                // Discarding a draft is ordinary work; voiding an issued invoice is final.
                let mut f = crate::says::facts(&c, "money.invoice_void", &v);
                let draft = v.get("id").and_then(Value::as_str).is_some_and(|id| {
                    c.workspace()
                        .ok()
                        .and_then(|ws| c.read(|db| objects::load(db, ws, id)).ok())
                        .is_some_and(|o| o.state.as_deref() == Some("draft"))
                });
                if !draft {
                    f.effect = Some(Effect::Publish);
                }
                f
            })
            .describe("Discards a draft, or voids an issued invoice nobody has paid or credited; it keeps its number. Otherwise issue a credit note. Voiding asks first when an agent does it.")
            .shows_or(crate::yes::invoice_void),
        |c: Ctx, i: WithReason| async move {
            let ws = c.workspace()?.to_string();
            let draft = c.read(|db| objects::load(db, &ws, &i.id))?.state.as_deref() == Some("draft");
            if draft {
                return c.write(|tx| docs::invoice_void(tx, &ws, &i.id, &i.reason));
            }
            let key = format!("money.invoice_void:{}", i.id);
            let summary = format!("Void invoice {}", i.id);
            final_step(&c, "money.invoice_void", &key, &summary, json!({"invoice": i.id, "reason": i.reason}), |tx| {
                c.hold_to_yes(tx)?;
                docs::invoice_void(tx, &ws, &i.id, &i.reason)
            })
            .await?;
            let now = c.read(|db| objects::load(db, &ws, &i.id))?;
            if now.state.as_deref() == Some("void") {
                crate::money::document_file::withhold(&c, &i.id, "This invoice was voided, so its file is not to be sent.").await;
            }
            Ok(now)
        },
    );
    o.add(
        Op::new(Effect::Publish, "money.credit_note_issue", "Issue a credit note")
            .facts_in(crate::says::of("money.credit_note_issue"))
            .shows_or(crate::yes::credit_note)
            .describe("Credits all or part of an issued invoice, with its own numbering. Tax is credited in proportion. Final once issued; agents ask first. The same request repeated issues one note."),
        |c: Ctx, i: CreditInput| async move {
            let ws = c.workspace()?.to_string();
            let request = serde_json::to_value(&i)?;
            let key = format!("money.credit_note_issue:{}:{}", i.invoice, short_hash(&request.to_string()));
            let summary = format!("Credit invoice {}", i.invoice);
            let r = final_step(&c, "money.credit_note_issue", &key, &summary, request, |tx| {
                c.hold_to_yes(tx)?;
                docs::credit_note(tx, &ws, i.clone())
            })
            .await?;
            let id = r.response.as_ref().and_then(|v| v.get("id")).and_then(Value::as_str).unwrap_or_default().to_string();
            crate::money::document_file::after_issue(&c, &id).await;
            c.read(|db| objects::load(db, &ws, &id))
        },
    );
    o.add(
        Op::read("money.render", "Printable invoice")
            .facts_in(crate::says::of("money.render"))
            .describe("A self-contained HTML page for an invoice or credit note. Print it to PDF."),
        |c: Ctx, i: Id| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| {
                let d = objects::load(db, &ws, &i.id)?;
                if d.type_ != "invoice" && d.type_ != "credit_note" {
                    return Err(Error::invalid("Only invoices and credit notes can be printed."));
                }
                let html = render::invoice_html(db, &ws, &d)?;
                let n = docs::text(&d.fields, "number").unwrap_or("draft").replace('/', "-");
                Ok(Rendered { html, filename: format!("{n}.html") })
            })
        },
    );
    o.add(Op::write("money.recurring_save", "Create or change a recurring plan")
        .facts_in(crate::says::of("money.recurring_save"))
        .shows_or(crate::yes::work::recurring_save)
        .owners_yes("The owner reviews changes to recurring billing.")
        .fixed_approval()
        .ready(|c: Ctx, v: Value| async move {
            let i: RecurringInput = chausar_kernel::op::parse(v)?;
            if i.id.is_some() {
                require_plan_version(&c, i.version)?;
            }
            Ok(())
        })
        .describe("Bills the same lines every month, quarter or year. Include the version when proposing an edit to an existing plan. Drafts are raised on schedule; issuing stays your call."), |c: Ctx, i: RecurringInput| async move {
        let ws = c.workspace()?.to_string();
        if i.id.is_some() {
            require_plan_version(&c, i.version)?;
        }
        let agreed = c.agreed()?;
        c.write(|tx| {
            crate::crm::check_deny(&c, tx, &ws, &["money.recurring_save"], Some(i.id.as_deref().unwrap_or(&i.customer)))?;
            docs::billing_party(tx, &ws, &i.customer)?;
            if let Some(id) = &i.id {
                recurring_edit_target(tx, &ws, id, i.version)?;
            }
            let fields = docs::recurring_fields(tx, &ws, &i)?;
            if let Some(agreed) = agreed.as_ref()
                && agreed.content.as_ref() != Some(&docs::recurring_content(&fields))
            {
                return Err(Error::conflict("The recurring billing terms changed. Ask for approval again."));
            }
            docs::recurring_save(tx, &ws, i, fields, c.approval())
        })
    });
    o.add(
        Op::write("money.recurring_step", "Pause, resume or end a recurring plan")
            .facts_in(crate::says::of("money.recurring_step"))
            .shows_or(crate::yes::work::recurring_step)
            .owners_yes("The owner reviews changes to recurring billing.")
            .fixed_approval()
            .ready(|c: Ctx, v: Value| async move {
                let i: RecurringStep = chausar_kernel::op::parse(v)?;
                require_plan_version(&c, i.version)
            }),
        |c: Ctx, i: RecurringStep| async move {
            let ws = c.workspace()?.to_string();
            require_plan_version(&c, i.version)?;
            let id = &i.step.id;
            c.write(|tx| {
                crate::crm::check_deny(&c, tx, &ws, &["money.recurring_step"], Some(id))?;
                let plan = recurring_target(tx, &ws, id, i.version)?;
                let event = recurring_event(&plan, &i.step.event)?;
                if event == RecurringEvent::Resume {
                    docs::document_party(tx, &ws, &plan)?;
                }
                docs::step::<RecurringMachine>(tx, &ws, id, event, i.step.reason.as_deref())?;
                objects::load(tx, &ws, id)
            })
        },
    );
    o.add(
        Op::write(RECURRING_RUN, "Raise due recurring drafts now")
            .facts_in(crate::says::of(RECURRING_RUN))
            .shows_or(crate::yes::work::recurring_run)
            .owners_yes("The owner reviews changes to recurring billing.")
            .fixed_approval(),
        |c: Ctx, _: chausar_kernel::Empty| async move {
            let ws = c.workspace()?;
            let invoices = c.write(|tx| {
                let due = recurring_run_due(&c, tx, ws, tx.now)?;
                if matches!(c.actor, Actor::Agent { .. } | Actor::Workflow { .. }) {
                    let changed =
                        || Error::conflict("The recurring billing terms changed. Ask for approval again.");
                    let approval = approval::get(tx, c.approval().ok_or_else(changed)?)?;
                    if approval.state != ApprovalState::Approved
                        || approval.workspace_id != ws
                        || approval.tool != RECURRING_RUN
                        || approval.actor != c.actor
                        || approval.facts.shown.first().and_then(|line| line.digest.as_deref())
                            != Some(recurring::batch_content(&due).as_str())
                    {
                        return Err(changed());
                    }
                }
                recurring::apply_batch(tx, ws, due)
            })?;
            Ok(Made { invoices })
        },
    );

    o.add(
        payment_review::once(Op::write("money.payment_record", "Record a payment received"))
            .facts_in(crate::says::of("money.payment_record"))
            .shows_or(payments::record_shown)
            .describe("Records money already received against one invoice or split across several. Tax deducted at source settles too. A cheque waits until cleared. For owner review, agents must give an unused bank statement line or the id of a message or file that shows the payment. Undo with money.payment_step reverse."),
        |c: Ctx, i: PaymentInput| async move {
            let ws = c.workspace()?;
            c.write(|tx| payments::record(&c, tx, ws, i))
        },
    );
    o.add(
        payment_review::once(Op::write(PAYMENT_STEP, "Clear, bounce or reverse a payment"))
            .facts_in(crate::says::of(PAYMENT_STEP))
            .shows_or(crate::yes::work::payment_step),
        |c: Ctx, i: Step| async move {
            let ws = c.workspace()?.to_string();
            let e = ev(
                &i.event,
                &[
                    ("clear", PaymentEvent::Clear),
                    ("bounce", PaymentEvent::Bounce),
                    ("reverse", PaymentEvent::Reverse),
                ],
            )?;
            c.write(|tx| {
                check_payment_subjects(&c, tx, &ws, PAYMENT_STEP, &i.id, |payment| {
                    payment_step_objects(tx, &ws, payment, Some(&i.event))
                })?;
                if matches!(e, PaymentEvent::Reverse) && c.approval().is_some() {
                    let shown = crate::yes::work::payment_step_terms(tx, &ws, &i)?;
                    payment_review::approved(&c, tx, &ws, PAYMENT_STEP, Some(&shown))?;
                }
                payments::payment_step(tx, &ws, &i.id, e, i.reason.as_deref())
            })
        },
    );
    o.add(
        payment_review::once(Op::write(REFUND_RECORD, "Record a refund paid back"))
            .facts_in(crate::says::of(REFUND_RECORD))
            .shows_or(payments::refund_shown)
            .describe("Records money already returned to a customer. Chausar does not move the money."),
        |c: Ctx, i: RefundInput| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                check_payment_subjects(&c, tx, &ws, REFUND_RECORD, &i.payment, |payment| {
                    Ok(refund_objects(Some(payment), i.invoice.as_deref(), i.credit_note.as_deref()))
                })?;
                payments::refund(&c, tx, &ws, i)
            })
        },
    );
    o.add(Op::write("money.expense_record", "Record an expense").facts_in(crate::says::of("money.expense_record")).describe("Records a cost, optionally for a customer, order, service or project. Agents record their own run costs with run_id; the same run is recorded once."), |c: Ctx, i: ExpenseInput| async move {
        let ws = c.workspace()?.to_string();
        c.write(|tx| payments::expense(tx, &ws, i))
    });

    o.add(Op::read("money.summary", "Money for a period").facts_in(crate::says::of("money.summary")).describe("Billed, credited, received, refunded, earned, expenses, profit and outstanding, per currency, each with the ids behind it."), |c: Ctx, i: Period| async move {
        let ws = c.workspace()?.to_string();
        let now = c.k.now();
        c.read(|db| reports::summary(db, &ws, now, &i))
    });
    o.add(
        Op::read("money.receivables", "Who owes what")
            .facts_in(crate::says::of("money.receivables"))
            .describe("Open balances by age: not due, 1 to 30, 31 to 60, 61 to 90 and over 90 days late."),
        |c: Ctx, i: AsOf| async move {
            let ws = c.workspace()?.to_string();
            let now = c.k.now();
            c.read(|db| reports::receivables(db, &ws, now, i.as_of.as_deref()))
        },
    );
    o.add(
        Op::read("money.profit_by_customer", "Profit by customer")
            .facts_in(crate::says::of("money.profit_by_customer")),
        |c: Ctx, i: Breakdown| async move {
            let ws = c.workspace()?.to_string();
            let now = c.k.now();
            c.read(|db| reports::breakdown(db, &ws, now, &i.period, "customer"))
        },
    );
    o.add(
        Op::read("money.unit_economics", "Unit economics")
            .facts_in(crate::says::of("money.unit_economics"))
            .describe("Earned, costs and agent costs by service, and per customer and per order."),
        |c: Ctx, i: Period| async move {
            let ws = c.workspace()?.to_string();
            let now = c.k.now();
            c.read(|db| reports::unit_economics(db, &ws, now, &i))
        },
    );
    o.add(
        Op::read("money.customer_economics", "What customers cost to win and how many stay")
            .facts_in(crate::says::of("money.customer_economics"))
            .describe("Customers won in a period, what winning them cost (marketing spend divided by customers won, per currency), and how many of last period's customers were invoiced again. Always an estimate; the notes say what is and is not counted, and every figure lists the customers behind it."),
        |c: Ctx, i: Period| async move {
            let ws = c.workspace()?.to_string();
            let now = c.k.now();
            c.read(|db| reports::economics(db, &ws, now, &i))
        },
    );
    o.add(
        Op::read("money.recurring_revenue", "Recurring revenue")
            .facts_in(crate::says::of("money.recurring_revenue")),
        |c: Ctx, _: chausar_kernel::Empty| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| reports::recurring(db, &ws))
        },
    );
    o.add(Op::read("money.forecast", "Revenue forecast").facts_in(crate::says::of("money.forecast")).describe("A projection, not a promise: recurring plans, open invoices by due date and usual billing, with the assumptions listed."), |c: Ctx, i: Months| async move {
        let ws = c.workspace()?.to_string();
        let now = c.k.now();
        c.read(|db| reports::forecast(db, &ws, now, i.months.unwrap_or(3)))
    });

    o.add(Op::write("money.bank_import", "Import a bank statement").facts_in(crate::says::of("money.bank_import")).describe("Previews the lines and column mapping of a CSV statement. Only the owner can import the CSV. Importing the same lines again adds nothing."), |c: Ctx, i: ImportInput| async move {
        let ws = c.workspace()?.to_string();
        c.write(|tx| reconcile::import(&c, tx, &ws, i))
    });
    o.add(
        Op::read("money.bank_lines", "Bank statement lines").facts_in(crate::says::of("money.bank_lines")),
        |c: Ctx, i: Lines| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| reconcile::list(db, &ws, i.state.as_deref()))
        },
    );
    o.add(
        Op::read("money.document_check", "What a document's paper still needs")
            .facts_in(crate::says::of("money.document_check"))
            .input_says("It only lists what is missing; the input is the one document, and nothing is changed.")
            .describe("Lists what the record lacks for its paper (an Indian tax invoice needs the GSTINs, addresses, place of supply, HSN or SAC and reverse charge), so it can be filled in before issuing."),
        |c: Ctx, i: crate::money::document_file::DocumentIn| async move { crate::money::document_file::check(&c, &i.id) },
    );
    o.add(
        Op::write("money.document_file", "Get a document as a file")
            .facts_in(crate::says::of("money.document_file"))
            .input_says("The input is the one document; its file is made from the record as issued, nothing in the record changes.")
            .describe("An issued invoice, credit note, quote or receipt as a PDF in Files, made once from the record: the same file and hash every time. A draft gives a file with DRAFT across it, in Invoices/Drafts, which is never sent to a client. Without a browser the web page version is given, named as that.")
            .for_team(),
        |c: Ctx, i: crate::money::document_file::DocumentIn| async move { crate::money::document_file::make(&c, &i.id).await },
    );
    o.add(
        Op::read("money.bank_suggest", "Suggest matches for bank lines").facts_in(crate::says::of("money.bank_suggest")).describe(
            "Likely invoices for money that came in, with reasons. Nothing is recorded until you confirm.",
        ),
        |c: Ctx, i: LineId| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| reconcile::suggest(&*db.unchecked_transaction()?, &ws, i.line.as_deref()))
        },
    );
    o.add(
        Op::read(BANK_REVIEW, "Review a statement line")
            .facts_in(|c: Ctx, v: Value| async move {
                let Some(id) = v["line"].as_str() else { return Facts::default() };
                let facts = c.workspace().and_then(|ws| c.read(|db| Ok(bank_review(db, ws, id)?.1)));
                facts.unwrap_or_else(|error| Facts {
                    object_id: Some(id.to_owned()),
                    unread: Some(error),
                    ..Default::default()
                })
            })
            .shows_or(|c, v| async move {
                let i: LineId = chausar_kernel::op::parse(v)?;
                let id = i.line.ok_or_else(|| Error::invalid("Choose a statement line to review."))?;
                c.read(|db| payment_review::review_shown(db, c.workspace()?, &id))
            })
            .describe("Shows possible receipts and open invoices for a statement line, and returns a proof for this review."),
        |c: Ctx, i: LineId| async move {
            let ws = c.workspace()?;
            let id = i.line.ok_or_else(|| Error::invalid("Choose a statement line to review."))?;
            c.read(|db| {
                let (review, facts) = bank_review(db, ws, &id)?;
                check_bank_review(&c, db, ws, &facts)?;
                Ok(review)
            })
        },
    );
    o.add(
        payment_review::once(Op::write("money.bank_link", "Link a statement line to an existing receipt"))
            .facts(|v| Facts { object_id: v["line"].as_str().map(str::to_owned), ..Default::default() })
            .shows_or(reconcile::link_shown)
            .describe("Links a credit to an existing receipt after review. Does not post a payment or change invoice balances."),
        |c: Ctx, i: reconcile::LinkInput| async move {
            let ws = c.workspace()?;
            c.write(|tx| reconcile::link(&c, tx, ws, i))
        },
    );
    o.add(
        payment_review::once(Op::write("money.bank_confirm", "Confirm a bank line"))
            .facts_in(crate::says::of("money.bank_confirm"))
            .shows_or(reconcile::confirm_shown)
            .describe("Records a new payment or expense for a statement line after review. Possible duplicate payments must be linked to their receipt instead."),
        |c: Ctx, i: ConfirmInput| async move {
            let ws = c.workspace()?.to_string();
            let out: Object = c.write(|tx| reconcile::confirm(&c, tx, &ws, i))?;
            Ok(out)
        },
    );
    o.add(
        Op::write("money.bank_ignore", "Ignore a bank line").facts_in(crate::says::of("money.bank_ignore")),
        |c: Ctx, i: Ignore| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| reconcile::ignore(tx, &ws, &i.line, i.restore))
        },
    );
}
