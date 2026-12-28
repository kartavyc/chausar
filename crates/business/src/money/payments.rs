//! Payments, partial payments, cheques that clear or bounce, refunds and expenses. An invoice's
//! paid, credited, refunded and balance are always recomputed from the records, never typed.

use super::docs::{billing_party, credits_of, currency, load_typed, m, minor, step, text};
use super::machines::*;
use crate::objects::{self, Fields, Managed, NewObject, Object, Source};
use crate::util;
use chausar_kernel::{Code, Error, Money, Result, Tx};
use rusqlite::params;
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

pub fn record(tx: &Tx, ws: &str, i: PaymentInput) -> Result<Object> {
    if i.invoice.is_some() && !i.allocations.is_empty() {
        return Err(Error::invalid("Choose one invoice or split the payment across invoices."));
    }
    let place = util::place(tx, ws)?;
    let first_inv = i.invoice.clone().or_else(|| i.allocations.first().map(|a| a.invoice.clone()));
    let inv0 = first_inv.as_deref().map(|id| load_typed(tx, ws, id, "invoice")).transpose()?;
    let cur = i
        .currency
        .clone()
        .or_else(|| inv0.as_ref().map(currency))
        .unwrap_or(place.currency.clone())
        .to_uppercase();
    let amount = i.amount.get(&cur, "amount received")?;
    let tds = i.tds_minor.unwrap_or(0);
    if amount <= 0 || tds < 0 {
        return Err(Error::invalid("A payment must be more than zero."));
    }
    let settles = amount + tds;
    let mut allocs = i.allocations.clone();
    if let (Some(inv), true) = (&inv0, allocs.is_empty()) {
        allocs.push(Allocation { invoice: inv.id.clone(), minor: settles });
    } else if !allocs.is_empty() && allocs.iter().map(|a| a.minor).sum::<i64>() != settles {
        return Err(Error::invalid(format!(
            "The split must add up to exactly {} (received plus tax deducted).",
            Money::new(settles, &cur)?.display()
        )));
    }
    let mut customer = inv0.as_ref().and_then(|inv| text(&inv.fields, "customer"));
    let mut seen = Vec::new();
    for a in &allocs {
        let inv = load_typed(tx, ws, &a.invoice, "invoice")?;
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
        let free = minor(&inv.fields, "balance") - super::docs::pending_on(tx, ws, &inv.id)?;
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
        if customer != text(&inv.fields, "customer") {
            customer = None;
        }
    }
    // A retained buyer can be used only through the issued invoices this payment settles.
    let payer = if allocs.is_empty() {
        i.customer.as_deref().map(|id| billing_party(tx, ws, id)).transpose()?
    } else {
        if i.customer.as_deref().is_some_and(|id| Some(id) != customer) {
            return Err(Error::invalid("The payment customer must match every invoice it pays."));
        }
        None
    };
    let customer = payer.as_ref().map(|o| o.id.as_str()).or(customer);
    let method = i.method.clone().unwrap_or_else(|| "bank_transfer".into());
    let day = match &i.received_on {
        Some(d) => util::parse_date(d)?,
        None => place.day(tx.now),
    };
    let mut f = Fields::new();
    f.insert("amount".into(), m(amount, &cur));
    if tds > 0 {
        f.insert("tds".into(), m(tds, &cur));
    }
    f.insert("method".into(), json!(method));
    f.insert("received_on".into(), json!(util::fmt_date(day)));
    f.insert("customer".into(), json!(customer));
    f.insert("invoices".into(), json!(allocs.iter().map(|a| a.invoice.clone()).collect::<Vec<_>>()));
    f.insert(
        "allocations".into(),
        json!(allocs.iter().map(|a| json!({"invoice": a.invoice, "minor": a.minor})).collect::<Vec<_>>()),
    );
    f.insert("reference".into(), i.reference.map_or(Value::Null, Value::String));
    f.insert("bank_line".into(), i.bank_line.map_or(Value::Null, Value::String));
    f.insert("evidence".into(), i.evidence.map_or(Value::Null, Value::String));
    let p = objects::create(
        tx,
        ws,
        NewObject { type_: "payment".into(), fields: f, links: vec![], origin: None, state: None },
        &src("money.payment_record"),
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
    if method != "cheque" {
        step::<PaymentMachine>(tx, ws, &p.id, PaymentEvent::Clear, None)?;
    }
    for a in &allocs {
        settle(tx, ws, &a.invoice)?;
    }
    objects::load(tx, ws, &p.id)
}

/// Clear, bounce or reverse a payment, then settle every invoice it touched.
pub fn payment_step(tx: &Tx, ws: &str, id: &str, ev: PaymentEvent, reason: Option<&str>) -> Result<Object> {
    let p = load_typed(tx, ws, id, "payment")?;
    step::<PaymentMachine>(tx, ws, id, ev, reason)?;
    for inv in allocations(&p) {
        settle(tx, ws, &inv.0)?;
    }
    objects::load(tx, ws, id)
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
    /// The invoice it goes against; the payment's only invoice if left out.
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

pub fn refund(tx: &Tx, ws: &str, i: RefundInput) -> Result<Object> {
    let p = load_typed(tx, ws, &i.payment, "payment")?;
    if p.state.as_deref() != Some("cleared") {
        return Err(Error::new(Code::NotAllowedNow, "Only money that has cleared can be refunded."));
    }
    let cur = currency_of_payment(&p);
    let amount = i.amount.get(&cur, "amount refunded")?;
    let before: i64 = tx.query_row(
        "SELECT coalesce(sum(json_extract(fields,'$.amount.minor')),0) FROM objects WHERE workspace_id=? AND type='refund' AND json_extract(fields,'$.payment')=?",
        params![ws, p.id],
        |r| r.get(0),
    )?;
    let received = minor(&p.fields, "amount");
    if amount <= 0 || before + amount > received {
        return Err(Error::invalid(format!(
            "At most {} of this payment can still be refunded.",
            Money::new(received - before, &cur)?.display()
        )));
    }
    let allocs = allocations(&p);
    let invoice = i.invoice.or_else(|| (allocs.len() == 1).then(|| allocs[0].0.clone()));
    if let Some(inv) = &invoice
        && !allocs.iter().any(|a| &a.0 == inv)
    {
        return Err(Error::invalid("That payment did not go to that invoice."));
    }
    let place = util::place(tx, ws)?;
    let day = match &i.refunded_on {
        Some(d) => util::parse_date(d)?,
        None => place.day(tx.now),
    };
    let mut f = Fields::new();
    f.insert("amount".into(), m(amount, &cur));
    f.insert("payment".into(), json!(p.id));
    f.insert("invoice".into(), invoice.clone().map_or(Value::Null, Value::String));
    f.insert("credit_note".into(), i.credit_note.map_or(Value::Null, Value::String));
    f.insert("refunded_on".into(), json!(util::fmt_date(day)));
    f.insert("method".into(), i.method.map_or(Value::Null, Value::String));
    f.insert("reference".into(), i.reference.map_or(Value::Null, Value::String));
    let r = objects::create(
        tx,
        ws,
        NewObject { type_: "refund".into(), fields: f, links: vec![], origin: None, state: None },
        &src("money.refund_record"),
        Managed::Yes,
    )?;
    if let Some(inv) = invoice {
        settle(tx, ws, &inv)?;
    }
    Ok(r)
}

fn currency_of_payment(p: &Object) -> String {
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
