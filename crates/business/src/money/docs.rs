//! Offers, orders, invoices, credit notes and recurring plans.
//!
//! Figures are priced once, from lines, and frozen: an order keeps the offer's lines, an invoice
//! takes its share of the order, and issuing locks it with a number from a per-year series taken in
//! the same transaction. Mistakes are fixed with a void or a credit note, never an edit.

use super::calc::{self, Line, LineInput, Totals, Treatment};
use super::machines::*;
use crate::objects::{self, Fields, Managed, NewObject, Object, Source};
use crate::util::{self, Place};
use chausar_kernel::machine::Machine;
use chausar_kernel::{Code, Error, Money, Ms, Result, Tx};
use chrono::NaiveDate;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

pub fn m(minor: i64, currency: &str) -> Value {
    json!({"minor": minor, "currency": currency})
}
pub fn minor(f: &Fields, k: &str) -> i64 {
    f.get(k).and_then(|v| v.get("minor")).and_then(Value::as_i64).unwrap_or(0)
}
pub fn text<'a>(f: &'a Fields, k: &str) -> Option<&'a str> {
    f.get(k).and_then(Value::as_str)
}
pub fn currency(o: &Object) -> String {
    text(&o.fields, "currency").unwrap_or("INR").to_string()
}
pub fn totals_of(f: &Fields) -> Totals {
    Totals {
        subtotal: minor(f, "subtotal"),
        discount: minor(f, "discount"),
        taxable: minor(f, "taxable"),
        tax: minor(f, "tax"),
        total: minor(f, "total"),
        tax_lines: f
            .get("tax_lines")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default(),
    }
}
fn treatment_of(f: &Fields) -> Treatment {
    f.get("tax_treatment").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
}
fn put_totals(f: &mut Fields, cur: &str, lines: &[Line], t: &Totals, tr: Treatment) -> Result<()> {
    f.insert("currency".into(), json!(cur));
    f.insert("lines".into(), serde_json::to_value(lines)?);
    for (k, v) in [
        ("subtotal", t.subtotal),
        ("discount", t.discount),
        ("taxable", t.taxable),
        ("tax", t.tax),
        ("total", t.total),
    ] {
        f.insert(k.into(), m(v, cur));
    }
    f.insert("tax_treatment".into(), serde_json::to_value(tr)?);
    f.insert("tax_lines".into(), serde_json::to_value(&t.tax_lines)?);
    Ok(())
}
fn cur_or(place: &Place, c: Option<String>) -> Result<String> {
    let c = c.unwrap_or_else(|| place.currency.clone()).to_uppercase();
    Money::zero(&c)?;
    Ok(c)
}
fn default_treatment(lines: &[LineInput], t: Option<Treatment>) -> Treatment {
    t.unwrap_or(if lines.iter().any(|l| l.tax_bps > 0) { Treatment::Single } else { Treatment::None })
}

/// Move a managed document through its Rust machine and keep its version and history in step.
pub fn step<M: Machine>(tx: &Tx, ws: &str, id: &str, ev: M::Event, reason: Option<&str>) -> Result<M::State> {
    let from: String = tx.query_row(
        "SELECT coalesce(state,'') FROM objects WHERE id=? AND workspace_id=?",
        params![id, ws],
        |r| r.get(0),
    )?;
    let to = tx.advance::<M>(id, ev, reason)?;
    objects::note_advance(tx, ws, id, &from, M::event_str(ev), M::state_str(to))?;
    Ok(to)
}
pub fn load_typed(tx: &rusqlite::Connection, ws: &str, id: &str, ty: &str) -> Result<Object> {
    let o = objects::load(tx, ws, id)?;
    if o.type_ != ty {
        return Err(Error::invalid(format!(
            "That is not {} {ty}.",
            if ty.starts_with(['a', 'e', 'i', 'o']) { "an" } else { "a" }
        )));
    }
    Ok(o)
}
fn src(s: &str) -> Source {
    Source { source: Some(s.into()) }
}

/// The next number of a series in the financial year of `day`: `INV/2026-27/0001`. Taken inside
/// the issuing transaction, so two issues can never share or skip a number.
pub fn next_number(
    tx: &Tx,
    ws: &str,
    series: &str,
    day: NaiveDate,
    place: &Place,
) -> Result<(String, String)> {
    let fy = place.fy(day);
    let n: i64 = tx.query_row(
        "INSERT INTO money_series(workspace_id,series,period,last) VALUES(?,?,?,1)
         ON CONFLICT(workspace_id,series,period) DO UPDATE SET last=last+1 RETURNING last",
        params![ws, series, fy],
        |r| r.get(0),
    )?;
    Ok((format!("{series}/{fy}/{n:04}"), fy))
}

// ---------- offers ----------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct OfferInput {
    /// Leave out to create; give it to change a draft.
    #[serde(default)]
    pub id: Option<String>,
    pub customer: String,
    pub lines: Vec<LineInput>,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub tax_treatment: Option<Treatment>,
    #[serde(default)]
    pub valid_until: Option<String>,
    #[serde(default)]
    pub terms: Option<String>,
    #[serde(default)]
    pub opportunity: Option<String>,
    #[serde(default)]
    pub version: Option<u32>,
}

pub fn offer_save(tx: &Tx, ws: &str, i: OfferInput) -> Result<Object> {
    let place = util::place(tx, ws)?;
    let cur = cur_or(&place, i.currency)?;
    let tr = default_treatment(&i.lines, i.tax_treatment);
    let (lines, tot) = calc::price(&i.lines, &cur, tr)?;
    let mut f = Fields::new();
    put_totals(&mut f, &cur, &lines, &tot, tr)?;
    f.insert("customer".into(), json!(i.customer));
    for (k, v) in [("valid_until", i.valid_until), ("terms", i.terms), ("opportunity", i.opportunity)] {
        f.insert(k.into(), v.map_or(Value::Null, Value::String));
    }
    match i.id {
        None => objects::create(
            tx,
            ws,
            NewObject { type_: "offer".into(), fields: f, links: vec![], origin: None, state: None },
            &src("money.offer_save"),
            Managed::Yes,
        ),
        Some(id) => {
            let o = load_typed(tx, ws, &id, "offer")?;
            if o.state.as_deref() != Some("draft") {
                return Err(Error::new(Code::NotAllowedNow, "Only a draft offer can be changed.")
                    .recovery("Revise it first, or make a new offer."));
            }
            objects::patch(tx, ws, &id, f, i.version, &src("money.offer_save"), Managed::Yes)
        }
    }
}

pub fn offer_send(tx: &Tx, ws: &str, id: &str) -> Result<Object> {
    let o = load_typed(tx, ws, id, "offer")?;
    if text(&o.fields, "number").is_none() {
        let place = util::place(tx, ws)?;
        let (n, _) = next_number(tx, ws, "OFF", place.day(tx.now), &place)?;
        objects::patch(
            tx,
            ws,
            id,
            Map::from_iter([("number".into(), json!(n))]),
            None,
            &src("money.offer_send"),
            Managed::Yes,
        )?;
    }
    step::<OfferMachine>(tx, ws, id, OfferEvent::Send, Some("marked as sent by the owner"))?;
    objects::load(tx, ws, id)
}

/// Accepting freezes the offer's lines into a new order.
pub fn offer_accept(tx: &Tx, ws: &str, id: &str) -> Result<Object> {
    let o = load_typed(tx, ws, id, "offer")?;
    step::<OfferMachine>(tx, ws, id, OfferEvent::Accept, None)?;
    let place = util::place(tx, ws)?;
    let mut f = Fields::new();
    for k in [
        "customer",
        "lines",
        "currency",
        "subtotal",
        "discount",
        "taxable",
        "tax",
        "total",
        "tax_treatment",
        "tax_lines",
    ] {
        if let Some(v) = o.fields.get(k) {
            f.insert(k.into(), v.clone());
        }
    }
    f.insert("offer".into(), json!(id));
    let order = order_new(tx, ws, &place, f)?;
    objects::patch(
        tx,
        ws,
        id,
        Map::from_iter([("order".into(), json!(order.id))]),
        None,
        &src("money.offer_accept"),
        Managed::Yes,
    )?;
    Ok(order)
}

pub fn offer_close(tx: &Tx, ws: &str, id: &str, ev: OfferEvent) -> Result<Object> {
    load_typed(tx, ws, id, "offer")?;
    step::<OfferMachine>(tx, ws, id, ev, None)?;
    objects::load(tx, ws, id)
}

// ---------- orders ----------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct OrderInput {
    pub customer: String,
    pub lines: Vec<LineInput>,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub tax_treatment: Option<Treatment>,
    #[serde(default)]
    pub service: Option<String>,
    #[serde(default)]
    pub ordered_on: Option<String>,
}

fn order_new(tx: &Tx, ws: &str, place: &Place, mut f: Fields) -> Result<Object> {
    let day = place.day(tx.now);
    let (n, _) = next_number(tx, ws, "ORD", day, place)?;
    f.insert("number".into(), json!(n));
    f.entry("ordered_on").or_insert_with(|| json!(util::fmt_date(day)));
    let cur = f.get("currency").and_then(Value::as_str).unwrap_or("INR").to_string();
    f.insert("invoiced".into(), m(0, &cur));
    objects::create(
        tx,
        ws,
        NewObject { type_: "order".into(), fields: f, links: vec![], origin: None, state: None },
        &src("money.order"),
        Managed::Yes,
    )
}

pub fn order_create(tx: &Tx, ws: &str, i: OrderInput) -> Result<Object> {
    let place = util::place(tx, ws)?;
    let cur = cur_or(&place, i.currency)?;
    let tr = default_treatment(&i.lines, i.tax_treatment);
    let (lines, tot) = calc::price(&i.lines, &cur, tr)?;
    let mut f = Fields::new();
    put_totals(&mut f, &cur, &lines, &tot, tr)?;
    f.insert("customer".into(), json!(i.customer));
    if let Some(s) = i.service {
        f.insert("service".into(), json!(s));
    }
    if let Some(d) = i.ordered_on {
        f.insert("ordered_on".into(), json!(d));
    }
    order_new(tx, ws, &place, f)
}

pub fn order_step(tx: &Tx, ws: &str, id: &str, ev: OrderEvent, on: Option<String>) -> Result<Object> {
    load_typed(tx, ws, id, "order")?;
    if ev == OrderEvent::Cancel {
        let live = invoices_of_order(tx, ws, id)?
            .into_iter()
            .filter(|o| o.state.as_deref() != Some("draft"))
            .count();
        if live > 0 {
            return Err(Error::new(Code::NotAllowedNow, "This order has issued invoices.")
                .recovery("Void them or issue credit notes first."));
        }
    }
    step::<OrderMachine>(tx, ws, id, ev, None)?;
    if ev == OrderEvent::Deliver {
        let place = util::place(tx, ws)?;
        let d = on.unwrap_or_else(|| util::fmt_date(place.day(tx.now)));
        objects::patch(
            tx,
            ws,
            id,
            Map::from_iter([("delivered_on".into(), json!(d))]),
            None,
            &src("money.order_deliver"),
            Managed::Yes,
        )?;
    }
    objects::load(tx, ws, id)
}

fn invoices_of_order(c: &rusqlite::Connection, ws: &str, order: &str) -> Result<Vec<Object>> {
    let mut q = c.prepare(&format!(
        "SELECT {} FROM objects WHERE workspace_id=? AND type='invoice' AND json_extract(fields,'$.order')=? AND state NOT IN ('void','discarded')",
        objects::COLS
    ))?;
    Ok(q.query_map(params![ws, order], objects::row)?.collect::<rusqlite::Result<_>>()?)
}

fn refresh_order_invoiced(tx: &Tx, ws: &str, order: &str) -> Result<()> {
    let o = load_typed(tx, ws, order, "order")?;
    let sum: i64 = invoices_of_order(tx, ws, order)?.iter().map(|i| minor(&i.fields, "taxable")).sum();
    let v = m(sum, &currency(&o));
    if o.fields.get("invoiced") != Some(&v) {
        objects::patch(
            tx,
            ws,
            order,
            Map::from_iter([("invoiced".into(), v)]),
            None,
            &src("money.invoices"),
            Managed::Yes,
        )?;
    }
    Ok(())
}

// ---------- invoices ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PartKind {
    /// The whole order on one invoice.
    Whole,
    /// A share in basis points (3000 = 30%) of every figure.
    Advance,
    Milestone,
    /// A typed amount before tax; tax follows in proportion.
    Partial,
    /// Exactly what is left, so the parts always add up to the order.
    Final,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PartInput {
    pub kind: PartKind,
    #[serde(default)]
    pub share_bps: Option<i64>,
    #[serde(default)]
    pub taxable_minor: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct InvoiceInput {
    /// Leave out to create a draft; give it to change one.
    #[serde(default)]
    pub id: Option<String>,
    /// Who pays. Taken from the order when invoicing one.
    #[serde(default)]
    pub customer: Option<String>,
    /// Invoice (part of) this order at its frozen prices.
    #[serde(default)]
    pub order: Option<String>,
    #[serde(default)]
    pub part: Option<PartInput>,
    #[serde(default)]
    pub lines: Vec<LineInput>,
    #[serde(default)]
    pub currency: Option<String>,
    /// Tax is never assumed: with no treatment and no rates there is no tax.
    #[serde(default)]
    pub tax_treatment: Option<Treatment>,
    /// Days to pay after issue; 7 unless given.
    #[serde(default)]
    pub due_days: Option<i64>,
    #[serde(default)]
    pub supply_date: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub seller_tax_id: Option<String>,
    #[serde(default)]
    pub buyer_tax_id: Option<String>,
    #[serde(default)]
    pub place_of_supply: Option<String>,
    /// Whether tax on this supply is payable by the buyer (reverse charge). Printed on the paper.
    #[serde(default)]
    pub reverse_charge: Option<bool>,
    #[serde(default)]
    pub version: Option<u32>,
}

fn order_part(
    tx: &Tx,
    ws: &str,
    order: &Object,
    part: &PartInput,
    skip: Option<&str>,
) -> Result<(Totals, String)> {
    let whole = totals_of(&order.fields);
    let prior: Vec<Totals> = invoices_of_order(tx, ws, &order.id)?
        .iter()
        .filter(|o| Some(o.id.as_str()) != skip)
        .map(|o| totals_of(&o.fields))
        .collect();
    let used: i64 = prior.iter().map(|t| t.taxable).sum();
    let number = text(&order.fields, "number").unwrap_or("the order").to_string();
    let (t, label) = match part.kind {
        PartKind::Whole => {
            if !prior.is_empty() {
                return Err(Error::new(Code::Conflict, "This order is already partly invoiced.")
                    .recovery("Invoice the rest with part kind final."));
            }
            (whole.clone(), format!("Order {number}"))
        }
        PartKind::Advance | PartKind::Milestone => {
            let s = part.share_bps.filter(|s| (1..10_000).contains(s)).ok_or_else(|| {
                Error::invalid("Give the share as basis points between 1 and 9,999 (3000 is 30%).")
            })?;
            let what = if part.kind == PartKind::Advance { "Advance" } else { "Milestone" };
            (calc::scale(&whole, s, 10_000)?, format!("{what} {} of order {number}", calc::pct(s)))
        }
        PartKind::Partial => {
            let a = part
                .taxable_minor
                .filter(|a| *a > 0)
                .ok_or_else(|| Error::invalid("Give the amount before tax, in minor units."))?;
            if whole.taxable == 0 {
                return Err(Error::invalid("This order has nothing to invoice."));
            }
            (calc::scale(&whole, a, whole.taxable)?, format!("Part payment for order {number}"))
        }
        PartKind::Final => (calc::remainder(&whole, &prior), format!("Balance of order {number}")),
    };
    if t.taxable <= 0 || used + t.taxable > whole.taxable || t.tax < 0 {
        return Err(Error::new(Code::Conflict, "That would invoice more than the order is worth.")
            .recovery(format!(
                "{} is left to invoice before tax.",
                Money::new(whole.taxable - used, &currency(order))?.display()
            ))
            .data(json!({"code": "ORDER_OVER_INVOICED"})));
    }
    Ok((t, label))
}

pub fn invoice_save(tx: &Tx, ws: &str, i: InvoiceInput) -> Result<Object> {
    if let Some(id) = &i.id
        && load_typed(tx, ws, id, "invoice")?.state.as_deref() != Some("draft")
    {
        return Err(Error::new(Code::NotAllowedNow, "An issued invoice is locked.")
            .recovery("Issue a credit note, or void it and issue a new one."));
    }
    let place = util::place(tx, ws)?;
    let mut f = Fields::new();
    let order = i.order.as_deref().map(|o| load_typed(tx, ws, o, "order")).transpose()?;
    let customer = match (&i.customer, &order) {
        (Some(c), _) => c.clone(),
        (None, Some(o)) => text(&o.fields, "customer").unwrap_or_default().to_string(),
        (None, None) => return Err(Error::invalid("Say who the invoice is for.")),
    };
    if let Some(o) = &order {
        if matches!(o.state.as_deref(), Some("cancelled")) {
            return Err(Error::new(Code::NotAllowedNow, "That order was cancelled."));
        }
        let part = i.part.clone().unwrap_or(PartInput {
            kind: PartKind::Whole,
            share_bps: None,
            taxable_minor: None,
        });
        let (t, label) = order_part(tx, ws, o, &part, i.id.as_deref())?;
        let cur = currency(o);
        let tr = treatment_of(&o.fields);
        let line = Line {
            description: label,
            service: None,
            code: None,
            unit_minor: t.subtotal,
            qty: 1,
            discount_bps: 0,
            tax_bps: t.tax_lines.iter().map(|l| l.rate_bps).sum(),
            subtotal: t.subtotal,
            discount: t.discount,
            taxable: t.taxable,
            tax: t.tax,
            total: t.total,
            tax_lines: t.tax_lines.clone(),
        };
        let lines = if part.kind == PartKind::Whole {
            serde_json::from_value(o.fields["lines"].clone()).unwrap_or(vec![line])
        } else {
            vec![line]
        };
        put_totals(&mut f, &cur, &lines, &t, tr)?;
        f.insert("order".into(), json!(o.id));
        f.insert("part".into(), serde_json::to_value(part.kind)?);
    } else {
        let cur = cur_or(&place, i.currency)?;
        let tr = default_treatment(&i.lines, i.tax_treatment);
        let (lines, tot) = calc::price(&i.lines, &cur, tr)?;
        put_totals(&mut f, &cur, &lines, &tot, tr)?;
    }
    if let Some(tr) = i.tax_treatment
        && matches!(tr, Treatment::Igst | Treatment::CgstSgst | Treatment::ZeroRatedLut)
    {
        for g in [&i.seller_tax_id, &i.buyer_tax_id].into_iter().flatten() {
            calc::gstin_state(g)?;
        }
    }
    f.insert("customer".into(), json!(customer));
    f.insert("due_days".into(), json!(i.due_days.unwrap_or(7)));
    for (k, v) in [
        ("supply_date", i.supply_date),
        ("notes", i.notes),
        ("seller_tax_id", i.seller_tax_id),
        ("buyer_tax_id", i.buyer_tax_id),
        ("place_of_supply", i.place_of_supply),
    ] {
        f.insert(k.into(), v.map_or(Value::Null, Value::String));
    }
    f.insert("reverse_charge".into(), i.reverse_charge.map_or(Value::Null, Value::Bool));
    let out = match i.id {
        None => objects::create(
            tx,
            ws,
            NewObject { type_: "invoice".into(), fields: f, links: vec![], origin: None, state: None },
            &src("money.invoice_create"),
            Managed::Yes,
        )?,
        Some(id) => {
            let old = load_typed(tx, ws, &id, "invoice")?;
            if old.state.as_deref() != Some("draft") {
                return Err(Error::new(Code::NotAllowedNow, "An issued invoice is locked.")
                    .recovery("Issue a credit note, or void it and issue a new one."));
            }
            objects::patch(tx, ws, &id, f, i.version, &src("money.invoice_update"), Managed::Yes)?
        }
    };
    if let Some(o) = order {
        refresh_order_invoiced(tx, ws, &o.id)?;
    }
    Ok(out)
}

pub fn invoice_issue(
    tx: &Tx,
    ws: &str,
    id: &str,
    issue_date: Option<String>,
    version: Option<u32>,
) -> Result<Object> {
    let o = load_typed(tx, ws, id, "invoice")?;
    if let Some(v) = version
        && v != o.version
    {
        return Err(Error::conflict("This invoice changed since you looked at it.")
            .recovery("Check the figures again before issuing."));
    }
    if o.state.as_deref() != Some("draft") {
        return Err(Error::new(Code::NotAllowedNow, "Only a draft can be issued."));
    }
    let total = minor(&o.fields, "total");
    if total <= 0 {
        return Err(Error::invalid("An invoice needs something to pay."));
    }
    let place = util::place(tx, ws)?;
    let day = match issue_date {
        Some(d) => util::parse_date(&d)?,
        None => place.day(tx.now),
    };
    let due_days = o.fields.get("due_days").and_then(Value::as_i64).unwrap_or(7);
    let due = day + chrono::Days::new(due_days.max(0) as u64);
    let (number, fy) = next_number(tx, ws, "INV", day, &place)?;
    let cur = currency(&o);
    let mut f = Map::from_iter([
        ("number".into(), json!(number)),
        ("issue_date".into(), json!(util::fmt_date(day))),
        ("due_date".into(), json!(util::fmt_date(due))),
        ("fy".into(), json!(fy)),
        ("paid".into(), m(0, &cur)),
        ("credited".into(), m(0, &cur)),
        ("refunded".into(), m(0, &cur)),
        ("balance".into(), m(total, &cur)),
    ]);
    if text(&o.fields, "supply_date").is_none() {
        f.insert("supply_date".into(), json!(util::fmt_date(day)));
    }
    objects::patch(tx, ws, id, f, None, &src("money.invoice_issue"), Managed::Yes)?;
    step::<InvoiceMachine>(tx, ws, id, InvoiceEvent::Issue, None)?;
    objects::load(tx, ws, id)
}

/// A draft is discarded; an issued invoice with nothing paid or credited is voided and keeps its number.
pub fn invoice_void(tx: &Tx, ws: &str, id: &str, reason: &str) -> Result<Object> {
    let o = load_typed(tx, ws, id, "invoice")?;
    if reason.trim().is_empty() {
        return Err(Error::invalid("Say why it is being cancelled."));
    }
    match o.state.as_deref() {
        Some("draft") => {
            step::<InvoiceMachine>(tx, ws, id, InvoiceEvent::Discard, Some(reason))?;
        }
        Some("issued")
            if minor(&o.fields, "paid") == 0
                && minor(&o.fields, "credited") == 0
                && pending_on(tx, ws, id)? == 0 =>
        {
            objects::patch(
                tx,
                ws,
                id,
                Map::from_iter([
                    ("void_reason".into(), json!(reason)),
                    ("balance".into(), m(0, &currency(&o))),
                ]),
                None,
                &src("money.invoice_void"),
                Managed::Yes,
            )?;
            step::<InvoiceMachine>(tx, ws, id, InvoiceEvent::Void, Some(reason))?;
        }
        _ => {
            return Err(Error::new(
                Code::NotAllowedNow,
                "Money has already been paid or credited on this invoice.",
            )
            .recovery(
                "Issue a credit note for what should not be charged, and record a refund if money goes back.",
            ));
        }
    }
    if let Some(order) = text(&o.fields, "order") {
        refresh_order_invoiced(tx, ws, order)?;
    }
    objects::load(tx, ws, id)
}

/// Payment allocations to an invoice from cheques that have not cleared.
pub fn pending_on(c: &rusqlite::Connection, ws: &str, invoice: &str) -> Result<i64> {
    Ok(c.query_row(
        "SELECT coalesce(sum(json_extract(a.value,'$.minor')),0) FROM objects p, json_each(p.fields,'$.allocations') a
         WHERE p.workspace_id=? AND p.type='payment' AND p.state='pending' AND json_extract(a.value,'$.invoice')=?",
        params![ws, invoice],
        |r| r.get(0),
    )?)
}

// ---------- credit notes ----------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CreditInput {
    pub invoice: String,
    pub reason: String,
    /// Amount before tax to credit, in minor units. Leave out to credit everything not yet credited.
    #[serde(default)]
    pub taxable_minor: Option<i64>,
}

pub fn credit_note(tx: &Tx, ws: &str, i: CreditInput) -> Result<Object> {
    let inv = load_typed(tx, ws, &i.invoice, "invoice")?;
    if !matches!(inv.state.as_deref(), Some("issued" | "part_paid" | "paid")) {
        return Err(Error::new(Code::NotAllowedNow, "Only an issued invoice can be credited."));
    }
    if i.reason.trim().is_empty() {
        return Err(Error::invalid("Say why the credit is given."));
    }
    let whole = totals_of(&inv.fields);
    let prior: Vec<Totals> = credits_of(tx, ws, &inv.id)?.iter().map(|o| totals_of(&o.fields)).collect();
    let left = calc::remainder(&whole, &prior);
    let t = match i.taxable_minor {
        None => left.clone(),
        Some(a) if a > 0 && a < left.taxable => calc::scale(&whole, a, whole.taxable)?,
        Some(a) if a == left.taxable => left.clone(),
        Some(_) => {
            return Err(Error::invalid(format!(
                "Credit between 1 and {} before tax.",
                Money::new(left.taxable, &currency(&inv))?.display()
            )));
        }
    };
    if t.taxable <= 0 {
        return Err(Error::new(Code::NotAllowedNow, "This invoice is already fully credited."));
    }
    let place = util::place(tx, ws)?;
    let day = place.day(tx.now);
    let (number, _) = next_number(tx, ws, "CN", day, &place)?;
    let cur = currency(&inv);
    let line = Line {
        description: format!(
            "Credit against {}: {}",
            text(&inv.fields, "number").unwrap_or(""),
            i.reason.trim()
        ),
        service: None,
        code: None,
        unit_minor: t.subtotal,
        qty: 1,
        discount_bps: 0,
        tax_bps: 0,
        subtotal: t.subtotal,
        discount: t.discount,
        taxable: t.taxable,
        tax: t.tax,
        total: t.total,
        tax_lines: t.tax_lines.clone(),
    };
    let mut f = Fields::new();
    put_totals(&mut f, &cur, &[line], &t, treatment_of(&inv.fields))?;
    f.insert("number".into(), json!(number));
    f.insert("invoice".into(), json!(inv.id));
    f.insert("customer".into(), inv.fields.get("customer").cloned().unwrap_or(Value::Null));
    f.insert("issue_date".into(), json!(util::fmt_date(day)));
    f.insert("reason".into(), json!(i.reason.trim()));
    let cn = objects::create(
        tx,
        ws,
        NewObject { type_: "credit_note".into(), fields: f, links: vec![], origin: None, state: None },
        &src("money.credit_note_issue"),
        Managed::Yes,
    )?;
    super::payments::settle(tx, ws, &inv.id)?;
    Ok(cn)
}

pub fn credits_of(c: &rusqlite::Connection, ws: &str, invoice: &str) -> Result<Vec<Object>> {
    let mut q = c.prepare(&format!("SELECT {} FROM objects WHERE workspace_id=? AND type='credit_note' AND json_extract(fields,'$.invoice')=?", objects::COLS))?;
    Ok(q.query_map(params![ws, invoice], objects::row)?.collect::<rusqlite::Result<_>>()?)
}

// ---------- recurring plans ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Every {
    Month,
    Quarter,
    Year,
}
impl Every {
    pub fn months(self) -> i32 {
        match self {
            Every::Month => 1,
            Every::Quarter => 3,
            Every::Year => 12,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RecurringInput {
    #[serde(default)]
    pub id: Option<String>,
    /// The version read from an existing plan. Required for proposed edits.
    #[serde(default)]
    pub version: Option<u32>,
    pub title: String,
    pub customer: String,
    pub lines: Vec<LineInput>,
    pub every: Every,
    /// Day of the month to invoice on; a short month uses its last day.
    #[serde(default)]
    pub day: Option<u32>,
    pub starts_on: String,
    #[serde(default)]
    pub ends_on: Option<String>,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub tax_treatment: Option<Treatment>,
    #[serde(default)]
    pub due_days: Option<i64>,
    #[serde(default)]
    pub service: Option<String>,
}

/// The plan's fields as they will be kept, worked out from what was asked for.
pub fn recurring_fields(c: &Connection, ws: &str, i: &RecurringInput) -> Result<Fields> {
    let place = util::place(c, ws)?;
    let cur = cur_or(&place, i.currency.clone())?;
    let tr = default_treatment(&i.lines, i.tax_treatment);
    let (lines, tot) = calc::price(&i.lines, &cur, tr)?;
    let start = util::parse_date(&i.starts_on)?;
    let day = i.day.unwrap_or(chrono::Datelike::day(&start)).clamp(1, 31);
    let mut f = Fields::new();
    put_totals(&mut f, &cur, &lines, &tot, tr)?;
    f.insert("title".into(), json!(i.title));
    f.insert("customer".into(), json!(i.customer));
    f.insert("every".into(), serde_json::to_value(i.every)?);
    f.insert("day".into(), json!(day));
    f.insert("starts_on".into(), json!(util::fmt_date(start)));
    f.insert("ends_on".into(), json!(i.ends_on));
    f.insert("due_days".into(), json!(i.due_days.unwrap_or(7)));
    f.insert("service".into(), json!(i.service));
    Ok(f)
}
pub fn recurring_content(fields: &Fields) -> String {
    hex::encode(Sha256::digest(Value::Object(fields.clone()).to_string()))
}

pub fn recurring_save(
    tx: &Tx,
    ws: &str,
    i: RecurringInput,
    mut f: Fields,
    approval: Option<&str>,
) -> Result<Object> {
    match i.id {
        None => {
            // A recovered approval job may already have committed its new plan.
            let origin = approval.map(|id| format!("approval:{id}"));
            if let Some(origin) = &origin
                && let Some(id) = tx
                    .query_row(
                        "SELECT id FROM objects WHERE workspace_id=? AND type='recurring_plan' AND origin=?",
                        params![ws, origin],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()?
            {
                return objects::load(tx, ws, &id);
            }
            let start = util::parse_date(&i.starts_on)?;
            let day = f["day"].as_u64().unwrap_or(1) as u32;
            f.insert("next_on".into(), json!(util::fmt_date(util::add_months(start, 0, day))));
            objects::create(
                tx,
                ws,
                NewObject { type_: "recurring_plan".into(), fields: f, links: vec![], origin, state: None },
                &src("money.recurring_save"),
                Managed::Yes,
            )
        }
        Some(id) => {
            load_typed(tx, ws, &id, "recurring_plan")?;
            objects::patch(tx, ws, &id, f, i.version, &src("money.recurring_save"), Managed::Yes)
        }
    }
}

/// Active plans whose next day has come.
pub fn recurring_due(c: &Connection, ws: &str, now: Ms) -> Result<Vec<Object>> {
    let today = util::fmt_date(util::place(c, ws)?.day(now));
    let mut q = c.prepare(&format!(
        "SELECT {} FROM objects WHERE workspace_id=? AND type='recurring_plan' AND state='active'
          AND archived_at IS NULL AND merged_into IS NULL AND json_extract(fields,'$.next_on') <= ?
          AND EXISTS (
            SELECT 1 FROM objects customer
             WHERE customer.id=json_extract(objects.fields,'$.customer')
               AND customer.workspace_id=objects.workspace_id AND customer.merged_into IS NULL
               AND NOT EXISTS (
                 SELECT 1 FROM object_changes h WHERE h.object_id=customer.id AND h.kind='forgotten'
               )
          )",
        objects::COLS
    ))?;
    Ok(q.query_map(params![ws, today], objects::row)?.collect::<rusqlite::Result<_>>()?)
}
/// Raise draft invoices for plans that are due. Never issues: issuing stays the owner's call.
pub fn recurring_run(tx: &Tx, ws: &str) -> Result<Vec<String>> {
    let today = util::fmt_date(util::place(tx, ws)?.day(tx.now));
    let mut made = Vec::new();
    for p in recurring_due(tx, ws, tx.now)? {
        let next = util::parse_date(text(&p.fields, "next_on").unwrap_or(&today))?;
        if let Some(end) = text(&p.fields, "ends_on").map(util::parse_date).transpose()?
            && next > end
        {
            step::<RecurringMachine>(tx, ws, &p.id, RecurringEvent::End, Some("reached its end date"))?;
            continue;
        }
        let period = util::fmt_date(next);
        let exists: i64 = tx.query_row(
            "SELECT count(*) FROM objects WHERE workspace_id=? AND type='invoice' AND json_extract(fields,'$.plan')=? AND json_extract(fields,'$.period')=?",
            params![ws, p.id, period],
            |r| r.get(0),
        )?;
        if exists == 0 {
            let mut f = Fields::new();
            for k in [
                "customer",
                "lines",
                "currency",
                "subtotal",
                "discount",
                "taxable",
                "tax",
                "total",
                "tax_treatment",
                "tax_lines",
                "due_days",
            ] {
                if let Some(v) = p.fields.get(k) {
                    f.insert(k.into(), v.clone());
                }
            }
            f.insert("plan".into(), json!(p.id));
            f.insert("period".into(), json!(period));
            f.insert("supply_date".into(), json!(period));
            let inv = objects::create(
                tx,
                ws,
                NewObject {
                    type_: "invoice".into(),
                    fields: f,
                    links: vec![],
                    origin: Some("recurring".into()),
                    state: None,
                },
                &src("money.recurring"),
                Managed::Yes,
            )?;
            made.push(inv.id);
        }
        let every: Every = p
            .fields
            .get("every")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or(Every::Month);
        let day = p.fields.get("day").and_then(Value::as_u64).unwrap_or(1) as u32;
        let after = util::add_months(next, every.months(), day);
        objects::patch(
            tx,
            ws,
            &p.id,
            Map::from_iter([("next_on".into(), json!(util::fmt_date(after)))]),
            None,
            &src("money.recurring"),
            Managed::Yes,
        )?;
    }
    Ok(made)
}
