//! Payments, partial payments, cheques that clear or bounce, refunds and expenses. An invoice's
//! paid, credited, refunded and balance are always recomputed from the records, never typed.

use super::docs::{billing_party, credits_of, currency, load_typed, m, minor, step, text};
use super::machines::*;
use super::payment_review::{self, Evidence};
use crate::objects::{self, Fields, Managed, NewObject, Object, Source};
use crate::util;
use chausar_kernel::shown::Shown;
use chausar_kernel::{Actor, Code, Ctx, Error, Money, Ms, Result, Tx};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// An amount as minor units, or as text in the currency's own form (`2499.00`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Amount {
    #[serde(default)]
    pub amount_minor: Option<i64>,
    #[serde(default)]
    pub amount: Option<String>,
}
impl Amount {
    pub fn get(&self, cur: &str, what: &str) -> Result<i64> {
        match (self.amount_minor, &self.amount) {
            (Some(i64::MIN), _) => Err(Error::invalid("That amount is too large.")),
            (Some(n), _) => Ok(Money::new(n, cur)?.minor),
            (None, Some(t)) => Ok(Money::parse(t, cur)?.minor),
            (None, None) => Err(Error::invalid(format!("Give the {what}."))),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Allocation {
    pub invoice: String,
    /// How much of this payment (with tax deducted at source) settles that invoice, in minor units.
    pub minor: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct PaymentInput {
    #[serde(flatten)]
    pub amount: Amount,
    #[serde(default)]
    pub currency: Option<String>,
    /// Tax the customer deducted and paid to the government for you; it settles the invoice too.
    #[serde(default)]
    pub tds_minor: Option<i64>,
    /// `bank_transfer upi card cash cheque payment_link other`. A cheque waits until it clears.
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub received_on: Option<String>,
    /// The payer of a standalone payment. For invoice payments the invoices determine the customer.
    #[serde(default)]
    pub customer: Option<String>,
    /// Settle this one invoice, up to what is left on it.
    #[serde(default)]
    pub invoice: Option<String>,
    /// Or split it across several invoices.
    #[serde(default)]
    pub allocations: Vec<Allocation>,
    #[serde(default)]
    pub reference: Option<String>,
    /// Only for a separate manual payment you verified. Pass data.review from the duplicate conflict.
    #[serde(default)]
    pub reviewed_duplicate: Option<String>,
    #[serde(default)]
    pub bank_line: Option<String>,
    /// What shows the money arrived when there is no bank line: the id of the message that says
    /// so, or of a stored file such as a receipt. Agents must give one or the other.
    #[serde(default)]
    pub evidence: Option<String>,
}

fn src(s: &str) -> Source {
    Source { source: Some(s.into()) }
}

pub(super) struct PreparedPayment {
    fields: Fields,
    payer: Option<Object>,
    allocations: Vec<Allocation>,
    evidence: Evidence,
    pub(super) shown: Vec<Shown>,
}

pub(super) fn prepare(
    c: &Ctx,
    db: &Connection,
    ws: &str,
    now: Ms,
    i: PaymentInput,
) -> Result<PreparedPayment> {
    prepare_with_bank_review(c, db, ws, now, i, None)
}

pub(super) fn prepare_with_bank_review(
    c: &Ctx,
    db: &Connection,
    ws: &str,
    now: Ms,
    i: PaymentInput,
    review: Option<&str>,
) -> Result<PreparedPayment> {
    if i.invoice.is_some() && !i.allocations.is_empty() {
        return Err(Error::invalid("Choose one invoice or split the payment across invoices."));
    }
    let evidence = Evidence::read(c, db, ws, i.bank_line.as_deref(), i.evidence.as_deref())?;
    let place = util::place(db, ws)?;
    let first_inv = i.invoice.clone().or_else(|| i.allocations.first().map(|a| a.invoice.clone()));
    let inv0 = first_inv.as_deref().map(|id| load_typed(db, ws, id, "invoice")).transpose()?;
    let cur = i
        .currency
        .clone()
        .or_else(|| inv0.as_ref().map(currency))
        .or_else(|| evidence.bank_currency())
        .unwrap_or(place.currency.clone());
    let cur = Money::zero(&cur)?.currency;
    let amount = i.amount.get(&cur, "amount received")?;
    let tds = i.tds_minor.unwrap_or(0);
    if amount <= 0 || tds < 0 {
        return Err(Error::invalid("A payment must be more than zero."));
    }
    let too_large = || Error::invalid("The payment amount is too large.");
    let settles = Money::new(amount.checked_add(tds).ok_or_else(too_large)?, &cur)?.minor;
    let mut allocs = i.allocations.clone();
    if let (Some(inv), true) = (&inv0, allocs.is_empty()) {
        allocs.push(Allocation { invoice: inv.id.clone(), minor: settles });
    } else if !allocs.is_empty()
        && allocs.iter().try_fold(0i64, |sum, a| sum.checked_add(a.minor)).ok_or_else(too_large)? != settles
    {
        return Err(Error::invalid(format!(
            "The split must add up to exactly {} (received plus tax deducted).",
            Money::new(settles, &cur)?.display()
        )));
    }
    let from_statement = evidence.bank_id().is_some();
    let mut customer = inv0.as_ref().and_then(|inv| text(&inv.fields, "customer")).map(str::to_owned);
    let mut requested_customer_matches = true;
    let mut seen = Vec::new();
    let mut invoices = Vec::new();
    for a in &allocs {
        let inv = load_typed(db, ws, &a.invoice, "invoice")?;
        if !matches!(inv.state.as_deref(), Some("issued" | "part_paid")) {
            return Err(Error::new(
                Code::NotAllowedNow,
                format!(
                    "Invoice {} is not open for payment.",
                    text(&inv.fields, "number").unwrap_or("draft")
                ),
            )
            .recovery("Issue it first. A paid or voided invoice takes no more payments."));
        }
        if currency(&inv) != cur {
            return Err(Error::invalid(format!(
                "Invoice {} is in {}, not {cur}.",
                text(&inv.fields, "number").unwrap_or(""),
                currency(&inv)
            )));
        }
        let free = minor(&inv.fields, "balance") - super::docs::pending_on(db, ws, &inv.id)?;
        if a.minor <= 0 || a.minor > free {
            return Err(Error::new(
                Code::Conflict,
                format!(
                    "Invoice {} has {} left to pay, after cheques still waiting to clear.",
                    text(&inv.fields, "number").unwrap_or(""),
                    Money::new(free.max(0), &cur)?.display()
                ),
            )
            .recovery(
                "Record the extra as a separate payment without an invoice, or split it across invoices.",
            )
            .data(json!({"code": "PAYMENT_TOO_LARGE", "free_minor": free})));
        }
        if seen.contains(&a.invoice) {
            return Err(Error::invalid("Each invoice can appear once in a split."));
        }
        seen.push(a.invoice.clone());
        let amount = Money::new(a.minor, &cur)?.display();
        // The receipt uses the issued invoices' payer. The bank review shows only a live buyer.
        let invoice_customer = text(&inv.fields, "customer");
        if customer.as_deref() != invoice_customer {
            customer = None;
        }
        let review_customer = if from_statement {
            let buyer = super::reconcile::current_buyer(db, ws, invoice_customer)?;
            let mut words = vec![text(&inv.fields, "number").unwrap_or(&inv.id), &amount];
            words.extend(buyer.as_ref().map(|b| b.title.as_str()));
            let mut shown = Shown::new("Invoice", words.join(" · "));
            shown.digest = invoice_customer.map(|id| {
                util::sha256_hex(json!([id, buyer.as_ref().map(|b| &b.id)]).to_string().as_bytes())
            });
            invoices.push(shown);
            buyer.map(|b| b.id)
        } else {
            invoices.push(Shown::new(
                "Invoice",
                format!("{} · {} · {amount}", inv.title, crate::yes::customer(db, ws, &inv.fields)),
            ));
            None
        };
        if let Some(requested) = i.customer.as_deref() {
            requested_customer_matches &= review_customer.as_deref().or(invoice_customer) == Some(requested);
        }
    }
    // A retained buyer can be used only through the issued invoices this payment settles.
    let payer = if allocs.is_empty() {
        i.customer.as_deref().map(|id| billing_party(db, ws, id)).transpose()?
    } else {
        if !requested_customer_matches {
            return Err(Error::invalid("The payment customer must match every invoice it pays."));
        }
        None
    };
    let customer = payer.as_ref().map(|o| o.id.as_str()).or(customer.as_deref());
    let method = i.method.clone().unwrap_or_else(|| "bank_transfer".into());
    let day = util::fmt_date(match i.received_on.as_deref().or(evidence.bank_date()) {
        Some(d) => util::parse_date(d)?,
        None => place.day(now),
    });
    let received = Money::new(amount, &cur)?;
    let review_shown = evidence.check_payment(db, ws, &received, &day, &allocs, review)?;
    let mut shown = vec![
        Shown::money("Amount received", &received),
        Shown::new("Received", &day),
        Shown::new("Payment method", &method),
    ];
    if let Some(payer) = &payer {
        shown.push(Shown::new("Customer", &payer.title));
    }
    if tds > 0 {
        shown.push(Shown::money("Tax deducted at source", &Money::new(tds, &cur)?));
    }
    shown.extend(i.reference.as_deref().map(|reference| Shown::new("Reference", reference)));
    shown.extend(invoices);
    let mut evidence_shown = evidence.shown();
    if let (Some(line), Some(source)) = (evidence.bank_id(), evidence_shown.first_mut()) {
        // Bind recording approvals to this use of the statement line, including the direct
        // payment operation, whose input does not carry a bank review proof.
        let transition: Option<i64> = db.query_row(
            "SELECT max(id) FROM transitions WHERE workspace_id=?1 AND machine='bank_line' AND entity_id=?2",
            params![ws, line],
            |r| r.get(0),
        )?;
        source.digest = transition.map(|id| util::sha256_hex(id.to_string().as_bytes()));
    }
    shown.extend(evidence_shown);
    shown.extend(review_shown);
    shown.push(Shown::new(
        "After your yes",
        match (method.as_str(), allocs.is_empty()) {
            ("cheque", _) => "The payment waits for the cheque to clear.",
            (_, true) => "Record a payment without an invoice.",
            _ => "Record a payment and apply it to the invoices shown.",
        },
    ));
    let mut f = Fields::new();
    f.insert("amount".into(), m(amount, &cur));
    if tds > 0 {
        f.insert("tds".into(), m(tds, &cur));
    }
    f.insert("method".into(), json!(method));
    f.insert("received_on".into(), json!(day));
    f.insert("customer".into(), json!(customer));
    f.insert("invoices".into(), json!(allocs.iter().map(|a| a.invoice.clone()).collect::<Vec<_>>()));
    f.insert(
        "allocations".into(),
        json!(allocs.iter().map(|a| json!({"invoice": a.invoice, "minor": a.minor})).collect::<Vec<_>>()),
    );
    f.insert("reference".into(), i.reference.map_or(Value::Null, Value::String));
    f.insert("bank_line".into(), json!(evidence.bank_id()));
    f.insert("evidence".into(), json!(evidence.document_id()));
    Ok(PreparedPayment { fields: f, payer, allocations: allocs, evidence, shown })
}

pub(super) fn save(c: &Ctx, tx: &Tx, ws: &str, prepared: PreparedPayment, tool: &str) -> Result<Object> {
    let PreparedPayment { fields, payer, allocations, evidence, shown } = prepared;
    let origin = payment_review::approved_with_allocations(c, tx, ws, tool, Some(&shown), &allocations)?
        .or_else(|| {
            evidence.is_manual().then(|| match &c.actor {
                Actor::Owner => "owner_attestation".into(),
                Actor::Person { .. } => "member_attestation".into(),
                _ => "system_attestation".into(),
            })
        });
    let cheque = text(&fields, "method") == Some("cheque");
    let amount = minor(&fields, "amount");
    let cur = fields["amount"]["currency"].as_str().unwrap_or_default().to_owned();
    let p = objects::create(
        tx,
        ws,
        NewObject { type_: "payment".into(), fields, links: vec![], origin, state: None },
        &src(tool),
        Managed::Yes,
    )?;
    if let Some(payer) = &payer {
        super::buyer::remember_payer(tx, ws, &p.id, payer)?;
    }
    // A recorded payment is not a draft: without a reference it is named by what it was.
    let name = match text(&p.fields, "reference") {
        Some(r) if !r.trim().is_empty() => r.to_string(),
        _ => format!("Payment of {}", Money::new(amount, &cur)?.display()),
    };
    tx.execute("UPDATE objects SET title=?1 WHERE id=?2", params![name, p.id])?;
    objects::reindex(tx, ws, &p.id)?;
    if !cheque {
        step::<PaymentMachine>(tx, ws, &p.id, PaymentEvent::Clear, None)?;
    }
    for a in &allocations {
        settle(tx, ws, &a.invoice)?;
    }
    if let Evidence::Bank(line) = evidence {
        super::reconcile::mark_matched(tx, ws, &line, &p.id)?;
    }
    objects::load(tx, ws, &p.id)
}

pub(crate) async fn record_shown(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i = chausar_kernel::op::parse(v)?;
    let ws = c.workspace()?;
    c.read(|db| Ok(prepare(&c, db, ws, c.k.now(), i)?.shown))
}

pub(crate) fn record(c: &Ctx, tx: &Tx, ws: &str, mut i: PaymentInput) -> Result<Object> {
    let review = i.reviewed_duplicate.take();
    let payment = prepare(c, tx, ws, tx.now, i)?;
    if payment.evidence.is_manual() {
        payment_review::check_manual(tx, ws, &payment.fields, &payment.allocations, review.as_deref())?;
    }
    save(c, tx, ws, payment, "money.payment_record")
}

/// The lines attached when reconciling an existing receipt. Original bank evidence stays claimed.
pub(crate) fn linked_statement_lines(db: &Connection, ws: &str, payment: &Object) -> Result<Vec<String>> {
    let original = text(&payment.fields, "bank_line").map(str::trim);
    let mut query = db.prepare_cached(
        "SELECT id FROM bank_lines WHERE workspace_id=?1 AND payment_id=?2 AND state='matched'
           AND id IS NOT ?3 ORDER BY id",
    )?;
    Ok(query.query_map(params![ws, payment.id, original], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}

/// Clear, bounce or reverse a payment, then settle every invoice it touched.
pub fn payment_step(tx: &Tx, ws: &str, id: &str, ev: PaymentEvent, reason: Option<&str>) -> Result<Object> {
    let p = load_typed(tx, ws, id, "payment")?;
    if matches!(ev, PaymentEvent::Reverse) {
        ensure_reversible(tx, ws, id)?;
    }
    step::<PaymentMachine>(tx, ws, id, ev, reason)?;
    if matches!(ev, PaymentEvent::Reverse) {
        for line in linked_statement_lines(tx, ws, &p)? {
            // Retain the exact old claim in the transition. The new transition also invalidates
            // review proofs made before the line was matched.
            tx.advance::<BankLineMachine>(&line, BankLineEvent::Unmatch, Some(id))?;
            tx.execute(
                "UPDATE bank_lines SET payment_id=NULL WHERE workspace_id=?1 AND id=?2",
                params![ws, line],
            )?;
            tx.emit(chausar_kernel::NewEvent::new(
                ws,
                "money",
                "line_restored",
                &line,
                json!({"record": id}),
            ))?;
        }
    }
    for inv in allocations(&p) {
        settle(tx, ws, &inv.0)?;
    }
    objects::load(tx, ws, id)
}

pub(crate) fn ensure_reversible(db: &Connection, ws: &str, payment: &str) -> Result<()> {
    if refund_totals(db, ws, payment, None)?.0 > 0 {
        return Err(Error::new(
            Code::NotAllowedNow,
            "This payment already has a refund and cannot be reversed.",
        ));
    }
    Ok(())
}

pub fn allocations(p: &Object) -> Vec<(String, i64)> {
    p.fields
        .get("allocations")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| Some((x.get("invoice")?.as_str()?.to_string(), x.get("minor")?.as_i64()?)))
                .collect()
        })
        .unwrap_or_default()
}

/// Recompute what was paid, credited and refunded on an invoice, and move it to the state those
/// numbers say. Writes nothing when nothing changed.
pub fn settle(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    let inv = load_typed(tx, ws, id, "invoice")?;
    let state = inv.state.clone().unwrap_or_default();
    if !matches!(state.as_str(), "issued" | "part_paid" | "paid") {
        return Ok(());
    }
    let cur = currency(&inv);
    let paid: i64 = tx.query_row(
        "SELECT coalesce(sum(json_extract(a.value,'$.minor')),0) FROM objects p, json_each(p.fields,'$.allocations') a
         WHERE p.workspace_id=? AND p.type='payment' AND p.state='cleared' AND json_extract(a.value,'$.invoice')=?",
        params![ws, id],
        |r| r.get(0),
    )?;
    let credited: i64 = credits_of(tx, ws, id)?.iter().map(|c| minor(&c.fields, "total")).sum();
    let refunded: i64 = tx.query_row(
        "SELECT coalesce(sum(json_extract(fields,'$.amount.minor')),0) FROM objects WHERE workspace_id=? AND type='refund' AND json_extract(fields,'$.invoice')=?",
        params![ws, id],
        |r| r.get(0),
    )?;
    let total = minor(&inv.fields, "total");
    let balance = total - credited - (paid - refunded);
    let mut f = Map::new();
    for (k, v) in [("paid", paid), ("credited", credited), ("refunded", refunded), ("balance", balance)] {
        let v = m(v, &cur);
        if inv.fields.get(k) != Some(&v) {
            f.insert(k.into(), v);
        }
    }
    if !f.is_empty() {
        objects::patch(tx, ws, id, f, None, &src("money.settle"), Managed::Yes)?;
    }
    let target = if balance <= 0 && (paid - refunded + credited) > 0 {
        "paid"
    } else if paid - refunded + credited > 0 {
        "part_paid"
    } else {
        "issued"
    };
    let ev = match (state.as_str(), target) {
        (a, b) if a == b => None,
        (_, "paid") => Some(InvoiceEvent::SettleFull),
        (_, "part_paid") => Some(InvoiceEvent::SettlePart),
        _ => Some(InvoiceEvent::Reopen),
    };
    if let Some(ev) = ev {
        step::<InvoiceMachine>(tx, ws, id, ev, None)?;
    }
    Ok(())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct RefundInput {
    pub payment: String,
    #[serde(flatten)]
    pub amount: Amount,
    /// Required for a split payment. A single-invoice payment defaults to its invoice.
    #[serde(default)]
    pub invoice: Option<String>,
    #[serde(default)]
    pub credit_note: Option<String>,
    #[serde(default)]
    pub refunded_on: Option<String>,
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub reference: Option<String>,
}

/// Cash already returned from this payment, and the part recorded against the chosen invoice.
fn refund_totals(db: &Connection, ws: &str, payment: &str, invoice: Option<&str>) -> Result<(i64, i64)> {
    Ok(db.query_row(
        "SELECT coalesce(sum(minor), 0), coalesce(sum(CASE WHEN invoice=?3 THEN minor END), 0)
         FROM (SELECT json_extract(fields,'$.amount.minor') AS minor, json_extract(fields,'$.invoice') AS invoice
               FROM objects WHERE workspace_id=?1 AND type='refund' AND json_extract(fields,'$.payment')=?2)
         WHERE minor > 0",
        params![ws, payment, invoice],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}

fn prepare_refund(db: &Connection, ws: &str, now: Ms, i: RefundInput) -> Result<(Fields, Vec<Shown>)> {
    let p = load_typed(db, ws, &i.payment, "payment")?;
    if p.state.as_deref() != Some("cleared") {
        return Err(Error::new(Code::NotAllowedNow, "Only money that has cleared can be refunded."));
    }
    let cur = currency_of_payment(&p);
    let amount = i.amount.get(&cur, "amount refunded")?;
    let allocs = allocations(&p);
    let allocation = match (i.invoice.as_deref(), allocs.as_slice()) {
        (Some(id), _) => Some(
            allocs
                .iter()
                .find(|(invoice, _)| invoice == id)
                .ok_or_else(|| Error::invalid("That payment did not go to that invoice."))?,
        ),
        (None, []) => None,
        (None, [only]) => Some(only),
        (None, _) => return Err(Error::invalid("Choose an invoice for this split payment.")),
    };
    let invoice = allocation.map(|(id, _)| id.as_str());
    let (refunded, refunded_to_invoice) = refund_totals(db, ws, &p.id, invoice)?;
    let received = minor(&p.fields, "amount");
    let cash_left = (received - refunded).max(0);
    if amount <= 0 || amount > cash_left {
        return Err(Error::invalid(format!(
            "At most {} of this payment can still be refunded.",
            Money::new(cash_left, &cur)?.display()
        )));
    }
    if let Some((_, allocated)) = allocation {
        let invoice_left = (allocated - refunded_to_invoice).max(0);
        if amount > invoice_left {
            return Err(Error::invalid(format!(
                "At most {} can still be refunded to this invoice.",
                Money::new(invoice_left, &cur)?.display()
            )));
        }
    }
    let place = util::place(db, ws)?;
    let day = util::fmt_date(match &i.refunded_on {
        Some(d) => util::parse_date(d)?,
        None => place.day(now),
    });
    let mut shown = vec![
        Shown::new(
            "Payment",
            format!(
                "{} · {} from {}",
                p.id,
                Money::new(received, &cur)?.display(),
                crate::yes::customer(db, ws, &p.fields)
            ),
        ),
        Shown::money("Paid back", &Money::new(amount, &cur)?),
        Shown::new("Refunded", &day),
    ];
    if let Some(id) = invoice {
        shown.push(Shown::new("Invoice", load_typed(db, ws, id, "invoice")?.title));
    }
    if let Some(id) = &i.credit_note {
        shown.push(Shown::new("Credit note", load_typed(db, ws, id, "credit_note")?.title));
    }
    shown.extend(i.method.as_deref().map(|method| Shown::new("Refund method", method)));
    shown.extend(i.reference.as_deref().map(|reference| Shown::new("Reference", reference)));
    shown.push(Shown::new("Money", "Chausar records it. It does not move the money"));
    let mut f = Fields::new();
    f.insert("amount".into(), m(amount, &cur));
    f.insert("payment".into(), json!(p.id));
    f.insert("invoice".into(), json!(invoice));
    f.insert("credit_note".into(), i.credit_note.map_or(Value::Null, Value::String));
    f.insert("refunded_on".into(), json!(day));
    f.insert("method".into(), i.method.map_or(Value::Null, Value::String));
    f.insert("reference".into(), i.reference.map_or(Value::Null, Value::String));
    Ok((f, shown))
}

pub(crate) async fn refund_shown(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i = serde_json::from_value(v)
        .map_err(|_| Error::invalid("Say which payment and how much was paid back."))?;
    let ws = c.workspace()?;
    c.read(|db| Ok(prepare_refund(db, ws, c.k.now(), i)?.1))
}

pub(crate) fn refund(c: &Ctx, tx: &Tx, ws: &str, i: RefundInput) -> Result<Object> {
    let tool = "money.refund_record";
    // A retry of a committed approval has already consumed its share of the payment.
    let origin = payment_review::approved(c, tx, ws, tool, None)?;
    if let Some(origin) = &origin
        && let Some(id) = tx
            .query_row(
                "SELECT id FROM objects WHERE workspace_id=? AND type='refund' AND origin=?",
                params![ws, origin],
                |r| r.get::<_, String>(0),
            )
            .optional()?
    {
        return objects::load(tx, ws, &id);
    }
    let (fields, shown) = prepare_refund(tx, ws, tx.now, i)?;
    payment_review::approved(c, tx, ws, tool, Some(&shown))?;
    let r = objects::create(
        tx,
        ws,
        NewObject { type_: "refund".into(), fields, links: vec![], origin, state: None },
        &src(tool),
        Managed::Yes,
    )?;
    if let Some(inv) = text(&r.fields, "invoice") {
        settle(tx, ws, inv)?;
    }
    Ok(r)
}

pub(crate) fn currency_of_payment(p: &Object) -> String {
    p.fields
        .get("amount")
        .and_then(|v| v.get("currency"))
        .and_then(Value::as_str)
        .unwrap_or("INR")
        .to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct ExpenseInput {
    pub description: String,
    #[serde(flatten)]
    pub amount: Amount,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub tax_minor: Option<i64>,
    #[serde(default)]
    pub spent_on: Option<String>,
    /// `agents tools contractors marketing travel office fees other`.
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub vendor: Option<String>,
    /// The customer, order, service or project this cost belongs to.
    #[serde(default)]
    pub about: Option<String>,
    /// The agent run that spent it. Recording the same run twice keeps one expense.
    #[serde(default)]
    pub run_id: Option<String>,
    #[serde(default)]
    pub receipt: Option<String>,
}

pub fn expense(tx: &Tx, ws: &str, i: ExpenseInput) -> Result<Object> {
    if let Some(run) = &i.run_id {
        let found: Option<String> = rusqlite::OptionalExtension::optional(tx.query_row(
            "SELECT id FROM objects WHERE workspace_id=? AND type='expense' AND json_extract(fields,'$.run_id')=?",
            params![ws, run],
            |r| r.get(0),
        ))?;
        if let Some(id) = found {
            return objects::load(tx, ws, &id);
        }
    }
    if let Some(about) = &i.about {
        objects::check_not_forgotten(tx, ws, about)?;
    }
    let place = util::place(tx, ws)?;
    let cur = i.currency.unwrap_or(place.currency.clone()).to_uppercase();
    let amount = i.amount.get(&cur, "amount spent")?;
    if amount <= 0 {
        return Err(Error::invalid("An expense must be more than zero."));
    }
    let day = match &i.spent_on {
        Some(d) => util::parse_date(d)?,
        None => place.day(tx.now),
    };
    let mut f = Fields::new();
    f.insert("description".into(), json!(i.description));
    f.insert("amount".into(), m(amount, &cur));
    if let Some(t) = i.tax_minor.filter(|t| *t > 0) {
        f.insert("tax".into(), m(t, &cur));
    }
    f.insert("spent_on".into(), json!(util::fmt_date(day)));
    f.insert("category".into(), json!(i.category.unwrap_or_else(|| "other".into())));
    for (k, v) in [("vendor", i.vendor), ("about", i.about), ("run_id", i.run_id), ("receipt", i.receipt)] {
        f.insert(k.into(), v.map_or(Value::Null, Value::String));
    }
    objects::create(
        tx,
        ws,
        NewObject { type_: "expense".into(), fields: f, links: vec![], origin: None, state: None },
        &src("money.expense_record"),
        Managed::Yes,
    )
}
