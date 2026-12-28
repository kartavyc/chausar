//! The durable link between a playbook bill and the invoice created for it.

use chausar_business::money::{
    calc,
    docs::{self, InvoiceInput},
};
use chausar_business::objects::{self, Fields, Object};
use chausar_business::ops_money::InvoiceBilling;
use chausar_kernel::{Error, Result, Setup, Tx};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(super) fn register(s: &mut Setup) {
    s.provide(std::sync::Arc::new(InvoiceBilling { save, check_issue: check_draft }));
}

pub(super) fn changed() -> Error {
    Error::conflict("The draft invoice does not match the playbook bill.")
        .recovery("Check its customer, lines, currency and tax before billing again.")
}

fn fingerprint(fields: &Fields) -> String {
    // Compare the invoice fields as stored. Draft metadata and information added when issuing
    // are outside the billing terms.
    let mut terms = json!([
        fields.get("customer"),
        fields.get("order"),
        fields.get("part"),
        fields.get("lines"),
        fields.get("currency"),
        fields.get("subtotal"),
        fields.get("discount"),
        fields.get("taxable"),
        fields.get("tax"),
        fields.get("tax_lines"),
        fields.get("tax_treatment"),
        fields.get("total"),
        fields.get("due_days"),
        fields.get("notes"),
        fields.get("supply_date"),
        fields.get("seller_tax_id"),
        fields.get("buyer_tax_id"),
        fields.get("place_of_supply"),
        fields.get("reverse_charge"),
    ]);
    terms.sort_all_objects();
    hex::encode(Sha256::digest(terms.to_string()))
}

fn expected(i: &InvoiceInput) -> Result<String> {
    let Some(cur) = i.currency.as_deref() else { return Err(changed()) };
    if i.customer.is_none() || i.order.is_some() || i.part.is_some() {
        return Err(changed());
    }
    let cur = cur.to_uppercase();
    let treatment = i.tax_treatment.unwrap_or_else(|| {
        if i.lines.iter().any(|line| line.tax_bps > 0) {
            calc::Treatment::Single
        } else {
            calc::Treatment::None
        }
    });
    let (lines, totals) = calc::price(&i.lines, &cur, treatment)?;
    let fields = [
        ("customer", json!(i.customer)),
        ("lines", json!(lines)),
        ("currency", json!(cur)),
        ("subtotal", docs::m(totals.subtotal, &cur)),
        ("discount", docs::m(totals.discount, &cur)),
        ("taxable", docs::m(totals.taxable, &cur)),
        ("tax", docs::m(totals.tax, &cur)),
        ("tax_lines", json!(totals.tax_lines)),
        ("tax_treatment", json!(treatment)),
        ("total", docs::m(totals.total, &cur)),
        ("due_days", json!(i.due_days.unwrap_or(7))),
        ("notes", json!(i.notes)),
        ("supply_date", json!(i.supply_date)),
        ("seller_tax_id", json!(i.seller_tax_id)),
        ("buyer_tax_id", json!(i.buyer_tax_id)),
        ("place_of_supply", json!(i.place_of_supply)),
        ("reverse_charge", json!(i.reverse_charge)),
    ]
    .into_iter()
    .map(|(k, v)| (k.into(), v))
    .collect();
    Ok(fingerprint(&fields))
}

pub(super) fn planned(input: &Value) -> Result<String> {
    expected(&serde_json::from_value(input.clone())?)
}

fn verify(invoice: &Object, terms: &str) -> Result<()> {
    if invoice.type_ != "invoice"
        || invoice.state.as_deref() != Some("draft")
        || invoice.archived
        || invoice.merged_into.is_some()
        || fingerprint(&invoice.fields) != terms
    {
        return Err(changed());
    }
    Ok(())
}

/// A bill must be the only claimant of its invoice, including for data saved by the old recovery.
fn bound(db: &Connection, ws: &str, id: &str) -> Result<Option<(String, Option<String>)>> {
    let mut query = db.prepare(
        "SELECT key, invoice_terms FROM market_bills WHERE workspace_id=?1 AND invoice=?2 LIMIT 2",
    )?;
    let mut rows = query.query(params![ws, id])?;
    let Some(first) = rows.next()? else { return Ok(None) };
    let bill = (first.get(0)?, first.get(1)?);
    if rows.next()?.is_some() {
        return Err(changed());
    }
    Ok(Some(bill))
}

pub(super) fn check_draft(db: &Connection, ws: &str, id: &str) -> Result<()> {
    if let Some((_, terms)) = bound(db, ws, id)? {
        let terms = terms
            .ok_or_else(|| changed().recovery("Run playbook billing again to check this draft first."))?;
        verify(&objects::load(db, ws, id)?, &terms)?;
    }
    Ok(())
}

pub(super) fn prepare_correction(tx: &Tx, ws: &str, key: &str, id: &str, terms: &str) -> Result<()> {
    let Some((bill, current)) = bound(tx, ws, id)? else { return Err(changed()) };
    if bill != key {
        return Err(changed());
    }
    let current =
        current.ok_or_else(|| changed().recovery("Run playbook billing again to check this draft first."))?;
    verify(&objects::load(tx, ws, id)?, &current)?;
    tx.execute(
        "UPDATE market_bills SET pending_terms=?3 WHERE workspace_id=?1 AND key=?2",
        params![ws, key, terms],
    )?;
    Ok(())
}

/// Recheck the object and its link in one transaction. Older links can be confirmed against the
/// new plan if the actual invoice has those exact terms.
pub(super) fn verify_link(
    tx: &Tx,
    ws: &str,
    key: &str,
    id: &str,
    planned: &str,
    agreed_fee: bool,
) -> Result<()> {
    let Some((bill, terms)) = bound(tx, ws, id)? else { return Err(changed()) };
    if bill != key || (agreed_fee && terms.as_deref().is_some_and(|saved| saved != planned)) {
        return Err(changed());
    }
    verify(&objects::load(tx, ws, id)?, terms.as_deref().unwrap_or(planned))?;
    if terms.is_none() {
        tx.execute(
            "UPDATE market_bills SET invoice_terms=?3 WHERE workspace_id=?1 AND key=?2",
            params![ws, key, planned],
        )?;
    }
    Ok(())
}

type Bill = (String, Option<String>, Option<String>, Option<i64>, i64);

fn save(tx: &Tx, ws: &str, key: &str, i: InvoiceInput) -> Result<Object> {
    let row: Option<Bill> = tx
        .query_row(
            "SELECT invoice, invoice_terms, pending_terms, adjust_from, COALESCE(amount_minor,0)
         FROM market_bills WHERE workspace_id=?1 AND key=?2",
            params![ws, key],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    let Some((id, terms, pending, adjust_from, amount)) = row else { return Err(changed()) };
    let expected = expected(&i)?;

    if let Some(target) = i.id.as_deref() {
        if target != id || i.version.is_none() || bound(tx, ws, &id)?.is_none_or(|(link, _)| link != key) {
            return Err(changed());
        }
        let current = objects::load(tx, ws, &id)?;
        if terms.as_deref() == Some(&expected) {
            verify(&current, &expected)?;
            return Ok(current);
        }
        if pending.as_deref() != Some(&expected) {
            return Err(changed());
        }
        verify(&current, terms.as_deref().ok_or_else(changed)?)?;
        let invoice = docs::invoice_save(tx, ws, i)?;
        verify(&invoice, &expected)?;
        tx.execute(
            "UPDATE market_bills SET invoice_terms=?3, pending_terms=NULL, amount_minor=?4, currency=?5, notes=?6
             WHERE workspace_id=?1 AND key=?2",
            params![ws, key, expected, docs::minor(&invoice.fields, "taxable"), docs::currency(&invoice),
                docs::text(&invoice.fields, "notes").unwrap_or_default()],
        )?;
        return Ok(invoice);
    }

    if terms.as_deref() != Some(&expected) {
        return Err(changed());
    }
    if !id.is_empty() {
        if bound(tx, ws, &id)?.is_none_or(|(link, _)| link != key) {
            return Err(changed());
        }
        let invoice = objects::load(tx, ws, &id)?;
        if invoice.state.as_deref() == Some("draft") {
            verify(&invoice, &expected)?;
        }
        return Ok(invoice);
    }

    let invoice = docs::invoice_save(tx, ws, i)?;
    verify(&invoice, &expected)?;
    if let Some(from) = adjust_from {
        let (original, _) = key.rsplit_once(":adj:").ok_or_else(changed)?;
        let n = tx.execute(
            "UPDATE market_bills SET amount_minor=?3 WHERE workspace_id=?1 AND key=?2 AND COALESCE(amount_minor,0)=?4",
            params![ws, original, from + amount, from],
        )?;
        if n != 1 {
            return Err(changed());
        }
    }
    tx.execute(
        "UPDATE market_bills SET invoice=?3 WHERE workspace_id=?1 AND key=?2",
        params![ws, key, invoice.id],
    )?;
    Ok(invoice)
}
